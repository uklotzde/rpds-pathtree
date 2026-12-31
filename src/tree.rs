// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::{borrow::Borrow, collections::HashSet, fmt, hash::Hash, num::NonZeroUsize};

use archery::{RcK, SharedPointer, SharedPointerKind};
use derive_more::{Display, Error};

use crate::{
    Edge, HashMap, NodeValue, NodeValueOf, RootPath, SegmentedPath, TreeNode,
    edge::ParentLink,
    node::{DescendantNodesIter, InnerNode, NodeContent},
};

/// Generator for node ids.
pub trait NewNodeId<T> {
    /// Generate a new node id.
    ///
    /// The returned id must not be in use by any node of the tree that owns this
    /// generator. This also applies to clones of the generator, which are owned
    /// by clones of the tree and by removed subtrees.
    ///
    /// Inserting nodes into a tree panics if this requirement is violated.
    fn new_node_id(&mut self) -> T;
}

/// Type system for [`PathTree`].
pub trait PathTreeTypes: Clone + fmt::Debug {
    type NodeId: Clone + Copy + Eq + Hash + fmt::Debug + fmt::Display;
    type NewNodeId: NewNodeId<Self::NodeId> + Clone + fmt::Debug;
    type InnerValue: Clone + fmt::Debug;
    type LeafValue: Clone + fmt::Debug;
    type PathSegmentOwned: Clone + Eq + Hash + fmt::Debug + Borrow<Self::PathSegment>;
    type PathSegment: Eq + Hash + fmt::Debug + ?Sized + 'static;

    /// Convert a path segment into its owned form.
    ///
    /// The returned path segment must be equal to the given path segment when
    /// borrowed. In particular, it must not be normalized, e.g. by converting it
    /// to lowercase. Normalize path segments before passing them to the tree or
    /// use a type that considers all variants of a path segment as equal.
    ///
    /// Inserting or moving nodes panics if this requirement is violated.
    fn path_segment_to_owned(path_segment: &Self::PathSegment) -> Self::PathSegmentOwned;
}

/// A leaf node that prevents adding children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, Error)]
#[display("node {leaf_node_id} is a leaf node")]
pub struct LeafNodeConflict<Id> {
    pub leaf_node_id: Id,
}

/// Error when setting the value of an existing node.
#[derive(Debug, Display, Error)]
pub enum SetValueError<T>
where
    T: PathTreeTypes,
{
    /// The node does not exist in the tree (anymore).
    #[display("node not found")]
    NodeNotFound { value: NodeValueOf<T> },
    /// An inner node with children cannot be turned into a leaf node.
    #[display("value type mismatch")]
    ValueTypeMismatch { value: NodeValueOf<T> },
}

/// Error when inserting or updating a child node.
#[derive(Debug, Display, Error)]
pub enum SetChildError<T>
where
    T: PathTreeTypes,
{
    /// The parent node does not exist in the tree (anymore).
    #[display("parent node not found")]
    ParentNotFound { value: NodeValueOf<T> },
    /// The parent or another ancestor node is a leaf node.
    #[display("node {leaf_node_id} is a leaf node")]
    LeafNodeConflict {
        leaf_node_id: T::NodeId,
        value: NodeValueOf<T>,
    },
    /// An inner node with children cannot be turned into a leaf node.
    #[display("value type mismatch")]
    ValueTypeMismatch { value: NodeValueOf<T> },
}

impl<T> SetChildError<T>
where
    T: PathTreeTypes,
{
    /// The value that has not been inserted or updated.
    pub fn into_value(self) -> NodeValueOf<T> {
        match self {
            Self::ParentNotFound { value }
            | Self::LeafNodeConflict {
                leaf_node_id: _,
                value,
            }
            | Self::ValueTypeMismatch { value } => value,
        }
    }
}

/// Error when moving a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, Error)]
pub enum MoveNodeError {
    /// The node does not exist in the tree (anymore).
    #[display("node not found")]
    NodeNotFound,
    /// The new parent node does not exist in the tree (anymore).
    #[display("parent node not found")]
    ParentNotFound,
    /// The new parent node is a leaf node.
    #[display("parent node is a leaf node")]
    ParentIsLeaf,
    /// The root node cannot be moved.
    #[display("root node cannot be moved")]
    RootNode,
    /// The new parent node is the node itself or one of its descendants.
    #[display("node cannot be moved into its own subtree")]
    OwnSubtree,
}

/// Error when inserting a subtree.
///
/// Returns the subtree back to the caller.
#[derive(Debug, Display, Error)]
pub enum InsertSubtreeError<T, P = RcK>
where
    T: PathTreeTypes,
    P: SharedPointerKind,
{
    /// The parent node does not exist in the tree (anymore).
    #[display("parent node not found")]
    ParentNotFound { subtree: PathTree<T, P> },
    /// The parent node is a leaf node.
    #[display("parent node is a leaf node")]
    ParentIsLeaf { subtree: PathTree<T, P> },
    /// The parent node already contains a child node with the same path segment.
    #[display("child node {child_node_id} already exists")]
    ChildExists {
        child_node_id: T::NodeId,
        subtree: PathTree<T, P>,
    },
}

/// The id of a node that has either been inserted or updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertedOrUpdated<Id> {
    Inserted(Id),
    Updated(Id),
}

impl<Id: Copy> InsertedOrUpdated<Id> {
    #[must_use]
    pub const fn node_id(&self) -> Id {
        match self {
            Self::Inserted(node_id) | Self::Updated(node_id) => *node_id,
        }
    }
}

/// Return type when moving a node.
#[derive(Debug)]
pub struct NodeMoved<T, P = RcK>
where
    T: PathTreeTypes,
    P: SharedPointerKind,
{
    /// Replaced subtree.
    ///
    /// A new tree built from the node that has previously been located at the
    /// new path and all its descendants.
    pub replaced_subtree: Option<PathTree<T, P>>,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for NodeMoved<T, P> {
    fn clone(&self) -> Self {
        let Self { replaced_subtree } = self;
        Self {
            replaced_subtree: replaced_subtree.clone(),
        }
    }
}

/// Return type when removing a node from the tree.
#[derive(Debug)]
pub struct SubtreeRemoved<T, P = RcK>
where
    T: PathTreeTypes,
    P: SharedPointerKind,
{
    /// The former parent node of the removed node.
    pub parent_node_id: T::NodeId,

    /// Child path segment.
    ///
    /// Path segment between the parent node and its former child node,
    /// which has become the root node of the removed subtree.
    pub child_path_segment: T::PathSegmentOwned,

    /// Removed subtree.
    ///
    /// A new tree built from the removed node and all its descendants.
    pub removed_subtree: PathTree<T, P>,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for SubtreeRemoved<T, P> {
    fn clone(&self) -> Self {
        let Self {
            parent_node_id,
            child_path_segment,
            removed_subtree,
        } = self;
        Self {
            parent_node_id: *parent_node_id,
            child_path_segment: child_path_segment.clone(),
            removed_subtree: removed_subtree.clone(),
        }
    }
}

/// The nodes of a subtree that have been removed from a tree.
struct DetachedSubtree<T: PathTreeTypes, P: SharedPointerKind> {
    /// The former link to the parent node.
    parent_link: ParentLink<T>,

    /// The unmodified root node of the subtree, i.e. still with its parent link.
    root_node: SharedPointer<TreeNode<T, P>, P>,

    /// All descendants of the root node.
    descendant_nodes: Vec<SharedPointer<TreeNode<T, P>, P>>,
}

/// Cheaply clonable path tree structure.
///
/// The type parameter `P` selects the kind of reference-counting pointer that is
/// used for sharing both the nodes and the internal data structures.
///
/// The default [`RcK`] is not thread-safe. Enable the feature `"sync"` and use
/// `PathTreeSync` for sharing trees between multiple threads. This requires that
/// all the types it contains are [`Send`] and [`Sync`].
#[derive(Debug)]
pub struct PathTree<T, P = RcK>
where
    T: PathTreeTypes,
    P: SharedPointerKind,
{
    root_node_id: T::NodeId,
    nodes: HashMap<T::NodeId, SharedPointer<TreeNode<T, P>, P>, P>,
    new_node_id: T::NewNodeId,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for PathTree<T, P> {
    fn clone(&self) -> Self {
        let Self {
            root_node_id,
            nodes,
            new_node_id,
        } = self;
        Self {
            root_node_id: *root_node_id,
            nodes: nodes.clone(),
            new_node_id: new_node_id.clone(),
        }
    }
}

/// [`PathTree`] that could be shared between multiple threads.
///
/// Uses atomic reference counting.
#[cfg(feature = "sync")]
pub type PathTreeSync<T> = PathTree<T, archery::ArcTK>;

/// The longest prefix of a path that could be resolved.
#[derive(Debug)]
pub struct NodePathResolved<'a, T, P = RcK>
where
    T: PathTreeTypes,
    P: SharedPointerKind,
{
    /// The last node on the path that exists.
    ///
    /// Equals the start node if none of the path segments matches.
    pub node: &'a SharedPointer<TreeNode<T, P>, P>,

    /// Number of matched path segments, counted from the start node.
    pub matched_segments: usize,

    /// Whether all path segments have been matched.
    pub is_full: bool,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for NodePathResolved<'_, T, P> {
    fn clone(&self) -> Self {
        let Self {
            node,
            matched_segments,
            is_full,
        } = self;
        Self {
            node,
            matched_segments: *matched_segments,
            is_full: *is_full,
        }
    }
}

impl<T: PathTreeTypes> PathTree<T> {
    /// Create a new path tree with the given root node.
    ///
    /// The tree is not thread-safe.
    #[must_use]
    pub fn new(new_node_id: T::NewNodeId, root_node_value: NodeValueOf<T>) -> Self {
        Self::new_with_ptr_kind(new_node_id, root_node_value)
    }
}

#[cfg(feature = "sync")]
impl<T: PathTreeTypes> PathTreeSync<T> {
    /// Create a new, thread-safe path tree with the given root node.
    #[must_use]
    pub fn new_sync(new_node_id: T::NewNodeId, root_node_value: NodeValueOf<T>) -> Self {
        Self::new_with_ptr_kind(new_node_id, root_node_value)
    }
}

impl<T: PathTreeTypes, P: SharedPointerKind> PathTree<T, P> {
    /// Create a new path tree with the given root node and kind of pointer.
    #[must_use]
    pub fn new_with_ptr_kind(
        mut new_node_id: T::NewNodeId,
        root_node_value: NodeValueOf<T>,
    ) -> Self {
        let root_node_id = new_node_id.new_node_id();
        let root_node = TreeNode {
            id: root_node_id,
            parent: None,
            content: NodeContent::from_value_without_children(root_node_value),
        };
        let mut nodes = HashMap::default();
        nodes.insert_mut(root_node_id, SharedPointer::new(root_node));
        Self {
            root_node_id,
            nodes,
            new_node_id,
        }
    }

    /// Generate an id for a new node.
    ///
    /// # Panics
    ///
    /// Panics if the generated id is already in use. Continuing would replace an
    /// existing node and corrupt the tree.
    fn new_node_id(&mut self) -> T::NodeId {
        let node_id = self.new_node_id.new_node_id();
        assert!(
            !self.nodes.contains_key(&node_id),
            "new node id {node_id} is already in use"
        );
        node_id
    }

    #[must_use]
    pub const fn root_node_id(&self) -> T::NodeId {
        self.root_node_id
    }

    #[must_use]
    pub fn root_node(&self) -> &SharedPointer<TreeNode<T, P>, P> {
        self.get_node(self.root_node_id)
    }

    #[must_use]
    pub fn lookup_node(&self, id: T::NodeId) -> Option<&SharedPointer<TreeNode<T, P>, P>> {
        self.nodes.get(&id)
    }

    /// Get an existing node by its id.
    ///
    /// Only used internally for node ids that must exist. If the node does not exist
    /// the tree is probably in an inconsistent state!
    ///
    /// # Panics
    ///
    /// Panics if the node does not exist.
    #[must_use]
    pub(crate) fn get_node(&self, id: T::NodeId) -> &SharedPointer<TreeNode<T, P>, P> {
        self.nodes.get(&id).expect("node exists")
    }

    /// Find a child node by its path segment.
    ///
    /// The parent node must not be outdated.
    fn find_child_node(
        &self,
        parent_node: &TreeNode<T, P>,
        path_segment: &T::PathSegment,
    ) -> Option<&SharedPointer<TreeNode<T, P>, P>> {
        let child_node = self.get_node(parent_node.find_child(path_segment)?);
        debug_assert!(child_node.parent.as_ref().is_some_and(|parent| {
            parent.node_id == parent_node.id && parent.path_segment.borrow() == path_segment
        }));
        Some(child_node)
    }

    /// Find a node by its path.
    #[must_use]
    pub fn find_node<Q>(&self, path: &Q) -> Option<&SharedPointer<TreeNode<T, P>, P>>
    where
        Q: RootPath<T::PathSegment> + ?Sized,
    {
        let NodePathResolved {
            node,
            matched_segments: _,
            is_full,
        } = self.resolve_node_path(path);
        is_full.then_some(node)
    }

    /// Check if the tree contains exactly this version of a node.
    ///
    /// Returns `false` if the given node is outdated.
    #[must_use]
    pub fn contains_node(&self, node: &SharedPointer<TreeNode<T, P>, P>) -> bool {
        self.lookup_node(node.id)
            .is_some_and(|tree_node| SharedPointer::ptr_eq(tree_node, node))
    }

    /// Resolve a path as far as possible.
    ///
    /// Use [`Self::find_node()`] if only full matches are relevant.
    #[must_use]
    pub fn resolve_node_path<Q>(&self, path: &Q) -> NodePathResolved<'_, T, P>
    where
        Q: RootPath<T::PathSegment> + ?Sized,
    {
        self.resolve_node_path_from(self.root_node(), path)
    }

    /// Resolve a path relative to the given start node as far as possible.
    ///
    /// An empty path resolves to the start node itself.
    ///
    /// Returns `None` if the tree does not contain the start node.
    #[must_use]
    pub fn resolve_relative_node_path<Q>(
        &self,
        start_node_id: T::NodeId,
        path: &Q,
    ) -> Option<NodePathResolved<'_, T, P>>
    where
        Q: SegmentedPath<T::PathSegment> + ?Sized,
    {
        self.lookup_node(start_node_id)
            .map(|start_node| self.resolve_node_path_from(start_node, path))
    }

    fn resolve_node_path_from<'a, Q>(
        &'a self,
        start_node: &'a SharedPointer<TreeNode<T, P>, P>,
        path: &Q,
    ) -> NodePathResolved<'a, T, P>
    where
        Q: SegmentedPath<T::PathSegment> + ?Sized,
    {
        // TODO: Use a trie data structure and Aho-Corasick algo for faster lookup?
        let mut node = start_node;
        let mut matched_segments = 0;
        for path_segment in path.segments() {
            let Some(child_node) = self.find_child_node(node, path_segment) else {
                // Path segment mismatch or path is too long, i.e. the remaining
                // path segments could not be resolved.
                return NodePathResolved {
                    node,
                    matched_segments,
                    is_full: false,
                };
            };
            node = child_node;
            matched_segments += 1;
        }
        NodePathResolved {
            node,
            matched_segments,
            is_full: true,
        }
    }

    /// Ensure that an inner node exists at the given path.
    ///
    /// All missing nodes along the path are created and initialized with the
    /// value returned by `new_inner_value`.
    ///
    /// If one of the nodes along the path is a leaf node then it is replaced with
    /// an inner node by calling `leaf_to_inner_value`. Fails if this function
    /// returns `None` and the tree remains unchanged.
    ///
    /// Returns the id of the inner node.
    ///
    /// # Panics
    ///
    /// Panics if [`NewNodeId`] generates an id that is already in use or if
    /// [`PathTreeTypes::path_segment_to_owned()`] returns a different path segment.
    pub fn ensure_inner_node<Q>(
        &mut self,
        path: &Q,
        new_inner_value: impl FnMut() -> T::InnerValue,
        leaf_to_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<T::NodeId, LeafNodeConflict<T::NodeId>>
    where
        Q: RootPath<T::PathSegment> + ?Sized,
    {
        self.ensure_inner_nodes(path.segments(), new_inner_value, leaf_to_inner_value)
    }

    fn ensure_inner_nodes<'a>(
        &mut self,
        path_segments: impl Iterator<Item = &'a T::PathSegment>,
        mut new_inner_value: impl FnMut() -> T::InnerValue,
        leaf_to_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<T::NodeId, LeafNodeConflict<T::NodeId>> {
        let mut path_segments = path_segments.peekable();
        // Descend to the last existing node.
        let mut node = self.root_node();
        while let Some(child_node) = path_segments
            .peek()
            .and_then(|path_segment| self.find_child_node(node, path_segment))
        {
            node = child_node;
            path_segments.next();
        }
        let mut node_id = node.id;
        // Only the last existing node could be a leaf node, because leaf nodes
        // have no children.
        if let NodeContent::Leaf(leaf_value) = &node.content {
            let Some(inner_value) = leaf_to_inner_value(leaf_value) else {
                // Keep this leaf node
                return Err(LeafNodeConflict {
                    leaf_node_id: node_id,
                });
            };
            // Replace leaf node with empty inner node
            self.replace_node_content(node_id, NodeContent::Inner(InnerNode::new(inner_value)));
        }
        // Add new, empty inner nodes for the remaining path segments.
        for path_segment in path_segments {
            node_id = self.insert_new_child_node(
                node_id,
                path_segment,
                NodeContent::Inner(InnerNode::new(new_inner_value())),
            );
        }
        Ok(node_id)
    }

    /// Insert or update a node in the tree.
    ///
    /// Combines [`Self::ensure_inner_node()`] for the parent path with
    /// [`Self::set_child()`]. For the root path the value of the root node
    /// is updated.
    ///
    /// In case of an error, the tree remains unchanged and the new value is
    /// returned back to the caller.
    ///
    /// # Panics
    ///
    /// Panics if [`NewNodeId`] generates an id that is already in use or if
    /// [`PathTreeTypes::path_segment_to_owned()`] returns a different path segment.
    pub fn insert_or_update_node_value<Q>(
        &mut self,
        path: &Q,
        new_value: NodeValueOf<T>,
        new_inner_value: impl FnMut() -> T::InnerValue,
        leaf_to_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<InsertedOrUpdated<T::NodeId>, SetChildError<T>>
    where
        Q: RootPath<T::PathSegment> + ?Sized,
    {
        let Some((parent_path_len, child_path_segment)) = path.segments().enumerate().last() else {
            // The root path has no segments.
            return self.update_child_node_value(self.root_node_id, new_value);
        };
        match self.ensure_inner_nodes(
            path.segments().take(parent_path_len),
            new_inner_value,
            leaf_to_inner_value,
        ) {
            Ok(parent_node_id) => self.set_child(parent_node_id, child_path_segment, new_value),
            Err(LeafNodeConflict { leaf_node_id }) => Err(SetChildError::LeafNodeConflict {
                leaf_node_id,
                value: new_value,
            }),
        }
    }

    /// Insert or update a child node.
    ///
    /// If the parent node already contains a child node with this path segment then
    /// only the value of this node is updated as by [`Self::set_value()`].
    /// Otherwise a new child node is inserted.
    ///
    /// In case of an error, the tree remains unchanged and the new value is
    /// returned back to the caller.
    ///
    /// # Panics
    ///
    /// Panics if [`NewNodeId`] generates an id that is already in use or if
    /// [`PathTreeTypes::path_segment_to_owned()`] returns a different path segment.
    pub fn set_child(
        &mut self,
        parent_node_id: T::NodeId,
        child_path_segment: &T::PathSegment,
        new_value: NodeValueOf<T>,
    ) -> Result<InsertedOrUpdated<T::NodeId>, SetChildError<T>> {
        let Some(parent_node) = self.lookup_node(parent_node_id) else {
            return Err(SetChildError::ParentNotFound { value: new_value });
        };
        let NodeContent::Inner(parent_node) = &parent_node.content else {
            return Err(SetChildError::LeafNodeConflict {
                leaf_node_id: parent_node_id,
                value: new_value,
            });
        };
        if let Some(child_node_id) = parent_node.find_child(child_path_segment) {
            return self.update_child_node_value(child_node_id, new_value);
        }
        let child_node_id = self.insert_new_child_node(
            parent_node_id,
            child_path_segment,
            NodeContent::from_value_without_children(new_value),
        );
        Ok(InsertedOrUpdated::Inserted(child_node_id))
    }

    /// Update the value of an existing node that has been looked up by its path.
    fn update_child_node_value(
        &mut self,
        node_id: T::NodeId,
        new_value: NodeValueOf<T>,
    ) -> Result<InsertedOrUpdated<T::NodeId>, SetChildError<T>> {
        let new_content = try_clone_content_with_value(&self.get_node(node_id).content, new_value)
            .map_err(|value| SetChildError::ValueTypeMismatch { value })?;
        self.replace_node_content(node_id, new_content);
        Ok(InsertedOrUpdated::Updated(node_id))
    }

    /// Set the value of an existing node.
    ///
    /// Inner nodes with children could only be updated with an inner value.
    ///
    /// In case of an error, the tree remains unchanged and the new value is
    /// returned back to the caller.
    pub fn set_value(
        &mut self,
        node_id: T::NodeId,
        new_value: NodeValueOf<T>,
    ) -> Result<(), SetValueError<T>> {
        let Some(node) = self.lookup_node(node_id) else {
            return Err(SetValueError::NodeNotFound { value: new_value });
        };
        let new_content = try_clone_content_with_value(&node.content, new_value)
            .map_err(|value| SetValueError::ValueTypeMismatch { value })?;
        self.replace_node_content(node_id, new_content);
        Ok(())
    }

    /// Replace the content of an existing node.
    ///
    /// Creates a new version of the node, i.e. nodes that are referenced from
    /// elsewhere never change.
    fn replace_node_content(&mut self, node_id: T::NodeId, new_content: NodeContent<T, P>) {
        let node = self.get_node(node_id);
        let new_node = TreeNode {
            id: node_id,
            parent: node.parent.clone(),
            content: new_content,
        };
        log::debug!(
            "Replacing value of node {node_id}: {old_value:?} -> {new_value:?}",
            old_value = node.value(),
            new_value = new_node.value()
        );
        self.nodes.insert_mut(node_id, SharedPointer::new(new_node));
    }

    /// Create a new node and add it as a child to its parent node.
    ///
    /// The parent node must exist, it must be an inner node, and the path segment
    /// must be vacant.
    ///
    /// Returns the id of the new node.
    fn insert_new_child_node(
        &mut self,
        parent_node_id: T::NodeId,
        path_segment: &T::PathSegment,
        content: NodeContent<T, P>,
    ) -> T::NodeId {
        let id = self.new_node_id();
        let path_segment = path_segment_to_owned::<T>(path_segment);
        let node = TreeNode {
            id,
            parent: Some(ParentLink {
                path_segment: path_segment.clone(),
                node_id: parent_node_id,
            }),
            content,
        };
        log::debug!("Inserting child node {node:?}");
        self.nodes.insert_mut(id, SharedPointer::new(node));
        insert_child(&mut self.nodes, parent_node_id, path_segment, id);
        id
    }

    /// Connect a node with its new parent node.
    ///
    /// Both nodes must exist, the parent node must be an inner node, and the
    /// path segment must be vacant.
    ///
    /// Receives the owned path segment, because the conversion could panic and
    /// must be done before modifying the tree.
    fn attach_child_node(
        &mut self,
        parent_node_id: T::NodeId,
        path_segment: T::PathSegmentOwned,
        child_node_id: T::NodeId,
    ) {
        debug_assert_ne!(parent_node_id, child_node_id);
        let child_node = self.nodes.get_mut(&child_node_id).expect("node exists");
        SharedPointer::make_mut(child_node).parent = Some(ParentLink {
            path_segment: path_segment.clone(),
            node_id: parent_node_id,
        });
        insert_child(&mut self.nodes, parent_node_id, path_segment, child_node_id);
    }

    /// Move a node with all its descendants.
    ///
    /// Moves the node to a different parent node and/or renames it. The ids of
    /// all nodes remain unchanged.
    ///
    /// If a different node already exists at the new location then it is removed
    /// from the tree together with all its descendants and returned as
    /// [`NodeMoved::replaced_subtree`]. This also works if the replaced node is
    /// an ancestor of the moved node.
    ///
    /// The new path segment always replaces the current one, even if both are equal.
    /// This matters if equal path segments could be distinguished, e.g. by their case.
    ///
    /// In case of an error, the tree remains unchanged.
    ///
    /// # Panics
    ///
    /// Panics if [`PathTreeTypes::path_segment_to_owned()`] returns a different
    /// path segment. The tree remains unchanged.
    pub fn move_node(
        &mut self,
        node_id: T::NodeId,
        new_parent_node_id: T::NodeId,
        new_path_segment: &T::PathSegment,
    ) -> Result<NodeMoved<T, P>, MoveNodeError> {
        let node = self
            .lookup_node(node_id)
            .ok_or(MoveNodeError::NodeNotFound)?;
        let new_parent_node = self
            .lookup_node(new_parent_node_id)
            .ok_or(MoveNodeError::ParentNotFound)?;
        let ParentLink {
            path_segment: old_path_segment,
            node_id: old_parent_node_id,
        } = node.parent.clone().ok_or(MoveNodeError::RootNode)?;
        let NodeContent::Inner(new_parent_node) = &new_parent_node.content else {
            return Err(MoveNodeError::ParentIsLeaf);
        };
        if new_parent_node_id == node_id
            || self
                .ancestor_nodes(new_parent_node_id)
                .any(|ancestor| ancestor.node.id == node_id)
        {
            return Err(MoveNodeError::OwnSubtree);
        }
        // The node itself is found if it is already at the desired location. It must
        // still be re-attached, because equal path segments are not necessarily
        // identical, e.g. if they are case-insensitive.
        let replaced_node_id = new_parent_node
            .find_child(new_path_segment)
            .filter(|replaced_node_id| *replaced_node_id != node_id);
        // Could panic and must be done before modifying the tree.
        let new_path_segment = path_segment_to_owned::<T>(new_path_segment);
        log::debug!(
            "Moving node {node_id} from {old_path_segment:?} in {old_parent_node_id} to {new_path_segment:?} in {new_parent_node_id}"
        );
        // The node must be detached before removing the replaced node, which
        // could be an ancestor.
        update_children(&mut self.nodes, old_parent_node_id, |children| {
            children.remove_mut(old_path_segment.borrow());
        });
        let replaced_subtree = replaced_node_id
            .and_then(|node_id| self.remove_subtree(node_id))
            .map(
                |SubtreeRemoved {
                     parent_node_id: _,
                     child_path_segment: _,
                     removed_subtree,
                 }| removed_subtree,
            );
        self.attach_child_node(new_parent_node_id, new_path_segment, node_id);
        Ok(NodeMoved { replaced_subtree })
    }

    /// Remove a node and its children from the tree.
    ///
    /// Removes and returns the entire subtree rooted at the given node.
    ///
    /// The root node cannot be removed and the tree remains unchanged.
    ///
    /// Returns the removed subtree or `None` if unchanged.
    /// The node ids in the removed subtree remain unchanged.
    pub fn remove_subtree(&mut self, node_id: T::NodeId) -> Option<SubtreeRemoved<T, P>> {
        let DetachedSubtree {
            parent_link:
                ParentLink {
                    path_segment: child_path_segment,
                    node_id: parent_node_id,
                },
            mut root_node,
            descendant_nodes,
        } = self.detach_subtree(node_id)?;
        SharedPointer::make_mut(&mut root_node).parent = None;
        let nodes = std::iter::once(root_node)
            .chain(descendant_nodes)
            .map(|node| (node.id, node))
            .collect();
        let removed_subtree = Self {
            root_node_id: node_id,
            nodes,
            new_node_id: self.new_node_id.clone(),
        };
        Some(SubtreeRemoved {
            parent_node_id,
            child_path_segment,
            removed_subtree,
        })
    }

    /// Remove a node and its descendants without building a new tree from them.
    ///
    /// Returns `None` if the node does not exist or if it is the root node. The
    /// tree remains unchanged in this case.
    fn detach_subtree(&mut self, node_id: T::NodeId) -> Option<DetachedSubtree<T, P>> {
        let root_node = SharedPointer::clone(self.lookup_node(node_id)?);
        // The root node of the tree has no parent and cannot be removed.
        let parent_link = root_node.parent.clone()?;
        let descendant_nodes = self
            .descendant_nodes(node_id)
            .map(
                |Edge {
                     path_segment: _,
                     node,
                 }| SharedPointer::clone(node),
            )
            .collect::<Vec<_>>();
        for node in std::iter::once(&root_node).chain(&descendant_nodes) {
            let removed = self.nodes.remove_mut(&node.id);
            debug_assert!(removed);
        }
        // Disconnect the subtree from the parent node.
        update_children(&mut self.nodes, parent_link.node_id, |children| {
            children.remove_mut(parent_link.path_segment.borrow());
        });
        Some(DetachedSubtree {
            parent_link,
            root_node,
            descendant_nodes,
        })
    }

    /// Insert a subtree as a new child node.
    ///
    /// The parent node must exist, it must be an inner node, and it must not
    /// contain a child node with the same path segment. Use
    /// [`Self::remove_subtree()`] for removing an existing child node beforehand.
    ///
    /// The inserted nodes from the subtree will be assigned new ids
    /// that are generated by this tree.
    ///
    /// Returns the id of the inserted child node, i.e. the former root node of
    /// the subtree.
    ///
    /// In case of an error, the tree remains unchanged and the subtree is
    /// returned back to the caller.
    ///
    /// # Panics
    ///
    /// Panics if [`NewNodeId`] generates an id that is already in use or if
    /// [`PathTreeTypes::path_segment_to_owned()`] returns a different path segment.
    /// The tree remains unchanged.
    pub fn insert_subtree(
        &mut self,
        parent_node_id: T::NodeId,
        child_path_segment: &T::PathSegment,
        subtree: Self,
    ) -> Result<T::NodeId, InsertSubtreeError<T, P>> {
        let Some(parent_node) = self.lookup_node(parent_node_id) else {
            return Err(InsertSubtreeError::ParentNotFound { subtree });
        };
        let NodeContent::Inner(parent_node) = &parent_node.content else {
            return Err(InsertSubtreeError::ParentIsLeaf { subtree });
        };
        if let Some(child_node_id) = parent_node.find_child(child_path_segment) {
            return Err(InsertSubtreeError::ChildExists {
                child_node_id,
                subtree,
            });
        }
        let Self {
            root_node_id,
            nodes,
            new_node_id: _,
        } = subtree;
        // Could panic and must be done before modifying the tree.
        let child_path_segment = path_segment_to_owned::<T>(child_path_segment);
        // Generate and check all new ids before modifying the tree.
        let mut unique_new_node_ids = HashSet::with_capacity(nodes.size());
        let new_node_ids = nodes
            .keys()
            .map(|node_id| {
                let new_node_id = self.new_node_id();
                assert!(
                    unique_new_node_ids.insert(new_node_id),
                    "new node id {new_node_id} is not unique"
                );
                (*node_id, new_node_id)
            })
            .collect::<std::collections::HashMap<_, _>>();
        // All ids that are referenced by nodes of the subtree belong to the subtree.
        let map_node_id = |node_id: T::NodeId| new_node_ids[&node_id];
        for node in nodes.values() {
            let node = node.clone_with_node_ids(map_node_id);
            self.nodes.insert_mut(node.id, SharedPointer::new(node));
        }
        let child_node_id = map_node_id(root_node_id);
        self.attach_child_node(parent_node_id, child_path_segment, child_node_id);
        Ok(child_node_id)
    }

    /// Retain only the nodes that match the given predicate.
    ///
    /// The root node is always retained and cannot be removed.
    pub fn retain_nodes(&mut self, mut predicate: impl FnMut(&TreeNode<T, P>) -> bool) {
        // Iterating over all nodes is cheaper than traversing the tree structure, which
        // requires a lookup for each node.
        let node_ids_to_remove = self
            .nodes()
            .filter(|node| !predicate(node) && node.id != self.root_node_id())
            .map(|node| node.id)
            .collect::<Vec<_>>();
        // The order of removal is irrelevant. Nodes that have already been removed
        // together with an ancestor are skipped.
        for node_id in node_ids_to_remove {
            self.detach_subtree(node_id);
        }
    }

    /// All nodes in no particular order.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = &SharedPointer<TreeNode<T, P>, P>> {
        self.nodes.values()
    }

    /// Total number of nodes in the tree.
    ///
    /// Executed in constant time, i.e. O(1). But only if not both
    /// debug assertions and the feature "expensive-debug-assertions"
    /// are enabled.
    ///
    /// # Panics
    ///
    /// Never panics, because a tree always contains at least a root node.
    #[must_use]
    pub fn nodes_count(&self) -> NonZeroUsize {
        let nodes_count = self.nodes.size();
        #[cfg(feature = "expensive-debug-assertions")]
        {
            // Verify invariants
            debug_assert_eq!(
                nodes_count,
                1 + self.descendant_nodes(self.root_node_id).count()
            );
            debug_assert_eq!(nodes_count, self.nodes().count());
        }
        NonZeroUsize::new(nodes_count).expect("a tree always contains a root node")
    }

    /// Iterator over all direct children of the given node.
    ///
    /// In arbitrary but stable ordering.
    ///
    /// The iterator is empty if the tree does not contain the node.
    pub fn child_nodes(&self, node_id: T::NodeId) -> impl Iterator<Item = Edge<'_, T, P>> {
        self.lookup_node(node_id)
            .into_iter()
            .flat_map(|node| node.children())
            .map(|(path_segment, node_id)| Edge {
                path_segment,
                node: self.get_node(node_id),
            })
    }

    /// Iterator over all ancestor nodes of the given node.
    ///
    /// Returns the parent nodes and the respective path segments to their child
    /// nodes in bottom-up order, i.e. the root node is returned last.
    ///
    /// The iterator is empty if the tree does not contain the node.
    pub fn ancestor_nodes(
        &self,
        node_id: T::NodeId,
    ) -> impl Iterator<Item = Edge<'_, T, P>> + Clone {
        let mut child_node = self.lookup_node(node_id);
        std::iter::from_fn(move || {
            let (path_segment, parent_node_id) = child_node?.parent()?;
            let node = self.get_node(parent_node_id);
            child_node = Some(node);
            Some(Edge { path_segment, node })
        })
    }

    /// Iterator over all descendants of the given node.
    ///
    /// Recursively traverses the subtree.
    ///
    /// The ordering of nodes is undefined and an implementation detail. Only parent
    /// nodes are guaranteed to be visited before their children.
    ///
    /// The iterator is empty if the tree does not contain the node.
    pub fn descendant_nodes(&self, node_id: T::NodeId) -> impl Iterator<Item = Edge<'_, T, P>> {
        DescendantNodesIter::new(self, self.lookup_node(node_id).map(AsRef::as_ref))
    }
}

/// Convert a path segment into its owned form.
///
/// # Panics
///
/// Panics if both path segments are not equal. Continuing could replace the link
/// to an existing child node and corrupt the tree, because only the borrowed path
/// segment has been checked for being vacant.
fn path_segment_to_owned<T: PathTreeTypes>(path_segment: &T::PathSegment) -> T::PathSegmentOwned {
    let path_segment_owned = T::path_segment_to_owned(path_segment);
    assert!(
        path_segment_owned.borrow() == path_segment,
        "owned path segment {path_segment_owned:?} differs from {path_segment:?}"
    );
    path_segment_owned
}

/// Clones the content of a node with a new value.
///
/// Leaf values could be replaced by both leaf and inner values.
/// An inner value could only be replaced by a leaf value, if the
/// node does not have any children.
///
/// Returns the new value as an error if its type is incompatible with
/// the current value type of the node, depending on its children.
fn try_clone_content_with_value<T: PathTreeTypes, P: SharedPointerKind>(
    content: &NodeContent<T, P>,
    new_value: NodeValueOf<T>,
) -> Result<NodeContent<T, P>, NodeValueOf<T>> {
    match (content, new_value) {
        // Remains an inner node with the current children and the new value.
        (NodeContent::Inner(InnerNode { children, value: _ }), NodeValue::Inner(value)) => {
            Ok(NodeContent::Inner(InnerNode {
                children: children.clone(),
                value,
            }))
        }
        (NodeContent::Inner(InnerNode { children, value: _ }), value @ NodeValue::Leaf(_))
            if !children.is_empty() =>
        {
            Err(value)
        }
        (NodeContent::Inner(_) | NodeContent::Leaf(_), value) => {
            Ok(NodeContent::from_value_without_children(value))
        }
    }
}

/// Add a child to an existing inner node.
///
/// The path segment must be vacant.
fn insert_child<T: PathTreeTypes, P: SharedPointerKind>(
    nodes: &mut HashMap<T::NodeId, SharedPointer<TreeNode<T, P>, P>, P>,
    parent_node_id: T::NodeId,
    path_segment: T::PathSegmentOwned,
    child_node_id: T::NodeId,
) {
    update_children(nodes, parent_node_id, |children| {
        debug_assert!(!children.contains_key(path_segment.borrow()));
        children.insert_mut(path_segment, child_node_id);
    });
}

/// Update the children of an existing inner node.
///
/// Modifies the node in place if it is not shared. Otherwise the node is cloned,
/// i.e. nodes that are referenced from elsewhere never change.
fn update_children<T: PathTreeTypes, P: SharedPointerKind>(
    nodes: &mut HashMap<T::NodeId, SharedPointer<TreeNode<T, P>, P>, P>,
    parent_node_id: T::NodeId,
    update: impl FnOnce(&mut HashMap<T::PathSegmentOwned, T::NodeId, P>),
) {
    let parent_node = nodes.get_mut(&parent_node_id).expect("parent node exists");
    let NodeContent::Inner(InnerNode { children, value: _ }) =
        &mut SharedPointer::make_mut(parent_node).content
    else {
        unreachable!("parent node is an inner node");
    };
    update(children);
    log::debug!(
        "Updated parent node {parent_node_id} with {children_count} children",
        children_count = children.size()
    );
}
