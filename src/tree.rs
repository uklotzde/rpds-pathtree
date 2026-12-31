// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::{borrow::Borrow, fmt, hash::Hash, num::NonZeroUsize, sync::Arc};

use derive_more::{Display, Error};

use crate::{
    DepthFirstDescendantsIter, HalfEdge, HalfEdgeOwned, HalfEdgeTreeNode, HashMap, InnerNode,
    LeafNode, Node, NodeValue, RootPath, SegmentedPath,
};

pub trait NewNodeId<T> {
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
    NodeNotFound { value: NodeValue<T> },
    /// An inner node with children cannot be turned into a leaf node.
    #[display("value type mismatch")]
    ValueTypeMismatch { value: NodeValue<T> },
}

/// Error when inserting or updating a child node.
#[derive(Debug, Display, Error)]
pub enum SetChildError<T>
where
    T: PathTreeTypes,
{
    /// The parent node does not exist in the tree (anymore).
    #[display("parent node not found")]
    ParentNotFound { value: NodeValue<T> },
    /// The parent or another ancestor node is a leaf node.
    #[display("node {leaf_node_id} is a leaf node")]
    LeafNodeConflict {
        leaf_node_id: T::NodeId,
        value: NodeValue<T>,
    },
    /// An inner node with children cannot be turned into a leaf node.
    #[display("value type mismatch")]
    ValueTypeMismatch { value: NodeValue<T> },
}

impl<T> SetChildError<T>
where
    T: PathTreeTypes,
{
    /// The value that has not been inserted or updated.
    pub fn into_value(self) -> NodeValue<T> {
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
pub enum InsertSubtreeError<T>
where
    T: PathTreeTypes,
{
    /// The parent node does not exist in the tree (anymore).
    #[display("parent node not found")]
    ParentNotFound { subtree: PathTree<T> },
    /// The parent node is a leaf node.
    #[display("parent node is a leaf node")]
    ParentIsLeaf { subtree: PathTree<T> },
    /// The parent node already contains a child node with the same path segment.
    #[display("child node {child_node_id} already exists")]
    ChildExists {
        child_node_id: T::NodeId,
        subtree: PathTree<T>,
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
#[derive(Debug, Clone)]
pub struct NodeMoved<T>
where
    T: PathTreeTypes,
{
    /// Replaced subtree.
    ///
    /// A new tree built from the node that has previously been located at the
    /// new path and all its descendants.
    pub replaced_subtree: Option<PathTree<T>>,
}

/// Return type when removing a node from the tree.
#[derive(Debug, Clone)]
pub struct SubtreeRemoved<T>
where
    T: PathTreeTypes,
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
    pub removed_subtree: PathTree<T>,
}

/// Cheaply clonable path tree structure.
///
/// Could be shared safely between multiple threads, if all the types that
/// it contains are [`Send`] and [`Sync`].
#[derive(Debug, Clone)]
pub struct PathTree<T>
where
    T: PathTreeTypes,
{
    root_node_id: T::NodeId,
    nodes: HashMap<T::NodeId, Arc<TreeNode<T>>>,
    new_node_id: T::NewNodeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchNodePath {
    Full,
    PartialOrFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodePathMatched {
    Full {
        /// Number of path segments.
        ///
        /// Both the total and matched number of path segments are equals.
        number_of_segments: usize,
    },
    Partial {
        /// Number of matched path segments.
        ///
        /// Strictly less than the total number of path segments.
        number_of_matched_segments: NonZeroUsize,
    },
}

#[derive(Debug, Clone)]
pub struct NodePathResolved<'a, T>
where
    T: PathTreeTypes,
{
    pub node: &'a Arc<TreeNode<T>>,
    pub matched_path: NodePathMatched,
}

impl<T: PathTreeTypes> PathTree<T> {
    /// Create a new path tree with the given root node.
    #[must_use]
    pub fn new(mut new_node_id: T::NewNodeId, root_node_value: NodeValue<T>) -> Self {
        let root_node_id = new_node_id.new_node_id();
        let root_node = TreeNode {
            id: root_node_id,
            parent: None,
            node: Node::from_value_without_children(root_node_value),
        };
        let mut nodes = HashMap::default();
        nodes.insert_mut(root_node_id, Arc::new(root_node));
        Self {
            root_node_id,
            nodes,
            new_node_id,
        }
    }

    fn new_node_id(&mut self) -> T::NodeId {
        self.new_node_id.new_node_id()
    }

    #[must_use]
    pub const fn root_node_id(&self) -> T::NodeId {
        self.root_node_id
    }

    #[must_use]
    pub fn root_node(&self) -> &Arc<TreeNode<T>> {
        self.get_node(self.root_node_id)
    }

    #[must_use]
    pub fn lookup_node(&self, id: T::NodeId) -> Option<&Arc<TreeNode<T>>> {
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
    fn get_node(&self, id: T::NodeId) -> &Arc<TreeNode<T>> {
        self.nodes.get(&id).expect("node exists")
    }

    /// Find a child node by its path segment.
    ///
    /// The parent node must not be outdated.
    fn find_child_node(
        &self,
        parent_node: &TreeNode<T>,
        path_segment: &T::PathSegment,
    ) -> Option<&Arc<TreeNode<T>>> {
        let child_node = self.get_node(parent_node.node.find_child(path_segment)?);
        debug_assert!(child_node.parent.as_ref().is_some_and(|parent| {
            parent.node_id == parent_node.id && parent.path_segment.borrow() == path_segment
        }));
        Some(child_node)
    }

    /// Find a node by its path.
    #[must_use]
    pub fn find_node<P>(&self, path: &P) -> Option<&Arc<TreeNode<T>>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
    {
        self.resolve_node_path(path, MatchNodePath::Full).map(
            |NodePathResolved {
                 node,
                 matched_path: _,
             }| node,
        )
    }

    /// Check if the tree contains exactly this version of a node.
    ///
    /// Returns `false` if the given node is outdated.
    #[must_use]
    pub fn contains_node(&self, node: &Arc<TreeNode<T>>) -> bool {
        self.lookup_node(node.id)
            .is_some_and(|tree_node| Arc::ptr_eq(tree_node, node))
    }

    /// Find a node by its path.
    ///
    /// Returns the found node and the number of resolved path segments.
    #[must_use]
    pub fn resolve_node_path<'a, P>(
        &'a self,
        path: &P,
        match_path: MatchNodePath,
    ) -> Option<NodePathResolved<'a, T>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
    {
        self.resolve_node_path_from(self.root_node(), path, match_path)
    }

    /// Find a node by its path relative to the given start node.
    ///
    /// The segments of `path` are resolved starting at the start node.
    /// An empty path resolves to the start node itself.
    ///
    /// Returns `None` if the tree does not contain the start node.
    ///
    /// Also returns `None` if not even the first segment of a non-empty path
    /// matches, independent of `match_path`.
    ///
    /// Returns the found node and the number of resolved path segments,
    /// counted from the start node.
    #[must_use]
    pub fn resolve_relative_node_path<'a, P>(
        &'a self,
        start_node_id: T::NodeId,
        path: &P,
        match_path: MatchNodePath,
    ) -> Option<NodePathResolved<'a, T>>
    where
        P: SegmentedPath<T::PathSegment> + ?Sized,
    {
        let start_node = self.lookup_node(start_node_id)?;
        self.resolve_node_path_from(start_node, path, match_path)
    }

    fn resolve_node_path_from<'a, P>(
        &'a self,
        start_node: &'a Arc<TreeNode<T>>,
        path: &P,
        match_path: MatchNodePath,
    ) -> Option<NodePathResolved<'a, T>>
    where
        P: SegmentedPath<T::PathSegment> + ?Sized,
    {
        // TODO: Use a trie data structure and Aho-Corasick algo for faster lookup?
        let mut last_visited_node = start_node;
        let mut number_of_matched_path_segments = 0;
        for path_segment in path.segments() {
            let Some(child_node) = self.find_child_node(last_visited_node, path_segment) else {
                // Path segment mismatch or path is too long, i.e. the remaining
                // path segments could not be resolved.
                return match match_path {
                    MatchNodePath::Full => None,
                    MatchNodePath::PartialOrFull => {
                        // At least 1 segment must match for a partial match.
                        let number_of_matched_segments =
                            NonZeroUsize::new(number_of_matched_path_segments)?;
                        debug_assert!(number_of_matched_segments.get() < path.segments().count());
                        Some(NodePathResolved {
                            node: last_visited_node,
                            matched_path: NodePathMatched::Partial {
                                number_of_matched_segments,
                            },
                        })
                    }
                };
            };
            last_visited_node = child_node;
            number_of_matched_path_segments += 1;
        }
        debug_assert_eq!(number_of_matched_path_segments, path.segments().count());
        Some(NodePathResolved {
            node: last_visited_node,
            matched_path: NodePathMatched::Full {
                number_of_segments: number_of_matched_path_segments,
            },
        })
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
    pub fn ensure_inner_node<P>(
        &mut self,
        path: &P,
        new_inner_value: impl FnMut() -> T::InnerValue,
        leaf_to_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<T::NodeId, LeafNodeConflict<T::NodeId>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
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
        if let Node::Leaf(LeafNode { value: leaf_value }) = &node.node {
            let Some(inner_value) = leaf_to_inner_value(leaf_value) else {
                // Keep this leaf node
                return Err(LeafNodeConflict {
                    leaf_node_id: node_id,
                });
            };
            // Replace leaf node with empty inner node
            let inner_node = TreeNode {
                id: node_id,
                parent: node.parent.clone(),
                node: InnerNode::new(inner_value).into(),
            };
            log::debug!("Replacing leaf node {node:?} with inner node {inner_node:?}");
            self.nodes.insert_mut(node_id, Arc::new(inner_node));
        }
        // Add new, empty inner nodes for the remaining path segments.
        for path_segment in path_segments {
            node_id = self.insert_new_child_node(
                node_id,
                path_segment,
                InnerNode::new(new_inner_value()).into(),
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
    pub fn insert_or_update_node_value<P>(
        &mut self,
        path: &P,
        new_value: NodeValue<T>,
        new_inner_value: impl FnMut() -> T::InnerValue,
        leaf_to_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<InsertedOrUpdated<T::NodeId>, SetChildError<T>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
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
    pub fn set_child(
        &mut self,
        parent_node_id: T::NodeId,
        child_path_segment: &T::PathSegment,
        new_value: NodeValue<T>,
    ) -> Result<InsertedOrUpdated<T::NodeId>, SetChildError<T>> {
        let Some(parent_node) = self.lookup_node(parent_node_id) else {
            return Err(SetChildError::ParentNotFound { value: new_value });
        };
        let Node::Inner(parent_node) = &parent_node.node else {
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
            Node::from_value_without_children(new_value),
        );
        Ok(InsertedOrUpdated::Inserted(child_node_id))
    }

    /// Update the value of an existing node that has been looked up by its path.
    fn update_child_node_value(
        &mut self,
        node_id: T::NodeId,
        new_value: NodeValue<T>,
    ) -> Result<InsertedOrUpdated<T::NodeId>, SetChildError<T>> {
        match self.set_value(node_id, new_value) {
            Ok(()) => Ok(InsertedOrUpdated::Updated(node_id)),
            Err(SetValueError::ValueTypeMismatch { value }) => {
                Err(SetChildError::ValueTypeMismatch { value })
            }
            Err(SetValueError::NodeNotFound { value: _ }) => unreachable!("node exists"),
        }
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
        new_value: NodeValue<T>,
    ) -> Result<(), SetValueError<T>> {
        let Some(node) = self.lookup_node(node_id) else {
            return Err(SetValueError::NodeNotFound { value: new_value });
        };
        let new_node = Arc::new(TreeNode {
            id: node_id,
            parent: node.parent.clone(),
            node: try_clone_node_with_value(&node.node, new_value)?,
        });
        log::debug!("Updating node value: {node:?} -> {new_node:?}");
        self.nodes.insert_mut(node_id, new_node);
        Ok(())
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
        node: Node<T>,
    ) -> T::NodeId {
        let id = self.new_node_id();
        debug_assert!(!self.nodes.contains_key(&id));
        let node = TreeNode {
            id,
            parent: None,
            node,
        };
        log::debug!("Inserting child node {node:?}");
        self.nodes.insert_mut(id, Arc::new(node));
        self.attach_child_node(parent_node_id, path_segment, id);
        id
    }

    /// Connect a node with its new parent node.
    ///
    /// Both nodes must exist, the parent node must be an inner node, and the
    /// path segment must be vacant.
    fn attach_child_node(
        &mut self,
        parent_node_id: T::NodeId,
        path_segment: &T::PathSegment,
        child_node_id: T::NodeId,
    ) {
        debug_assert_ne!(parent_node_id, child_node_id);
        let path_segment = T::path_segment_to_owned(path_segment);
        let child_node = self.nodes.get_mut(&child_node_id).expect("node exists");
        Arc::make_mut(child_node).parent = Some(HalfEdgeOwned {
            path_segment: path_segment.clone(),
            node_id: parent_node_id,
        });
        update_children(&mut self.nodes, parent_node_id, |children| {
            debug_assert!(!children.contains_key(path_segment.borrow()));
            children.insert_mut(path_segment, child_node_id);
        });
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
    /// In case of an error, the tree remains unchanged.
    pub fn move_node(
        &mut self,
        node_id: T::NodeId,
        new_parent_node_id: T::NodeId,
        new_path_segment: &T::PathSegment,
    ) -> Result<NodeMoved<T>, MoveNodeError> {
        let node = self
            .lookup_node(node_id)
            .ok_or(MoveNodeError::NodeNotFound)?;
        let new_parent_node = self
            .lookup_node(new_parent_node_id)
            .ok_or(MoveNodeError::ParentNotFound)?;
        let HalfEdgeOwned {
            path_segment: old_path_segment,
            node_id: old_parent_node_id,
        } = node.parent.clone().ok_or(MoveNodeError::RootNode)?;
        let Node::Inner(new_parent_node) = &new_parent_node.node else {
            return Err(MoveNodeError::ParentIsLeaf);
        };
        if new_parent_node_id == node_id
            || self
                .ancestor_nodes(new_parent_node_id)
                .any(|ancestor| ancestor.node.id == node_id)
        {
            return Err(MoveNodeError::OwnSubtree);
        }
        let replaced_node_id = new_parent_node.find_child(new_path_segment);
        if replaced_node_id == Some(node_id) {
            // Already at the desired location.
            return Ok(NodeMoved {
                replaced_subtree: None,
            });
        }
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
    pub fn remove_subtree(&mut self, node_id: T::NodeId) -> Option<SubtreeRemoved<T>> {
        let node = Arc::clone(self.lookup_node(node_id)?);
        // The root node has no parent and cannot be removed.
        let HalfEdgeOwned {
            path_segment: child_path_segment,
            node_id: parent_node_id,
        } = node.parent.clone()?;
        let nodes_count_before = self.nodes.size();
        let removed = self.nodes.remove_mut(&node_id);
        debug_assert!(removed);
        // Split off the nodes of the subtree from the remaining nodes. The descendants
        // of the removed node could still be collected, even though the tree is already
        // incomplete.
        let mut descendants = node.node.descendants(self);
        let mut subtree_nodes: HashMap<_, _> = std::iter::from_fn(|| descendants.next_node())
            .map(|(_, node)| (node.id, Arc::clone(node)))
            .collect();
        for node_id in subtree_nodes.keys() {
            let removed = self.nodes.remove_mut(node_id);
            debug_assert!(removed);
        }
        // Disconnect the subtree from the parent node.
        update_children(&mut self.nodes, parent_node_id, |children| {
            children.remove_mut(child_path_segment.borrow());
        });
        let mut subtree_root_node = Arc::unwrap_or_clone(node);
        subtree_root_node.parent = None;
        subtree_nodes.insert_mut(node_id, Arc::new(subtree_root_node));
        let removed_subtree = Self {
            root_node_id: node_id,
            nodes: subtree_nodes,
            new_node_id: self.new_node_id.clone(),
        };
        debug_assert_eq!(
            nodes_count_before,
            self.nodes.size() + removed_subtree.nodes.size()
        );
        Some(SubtreeRemoved {
            parent_node_id,
            child_path_segment,
            removed_subtree,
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
    pub fn insert_subtree(
        &mut self,
        parent_node_id: T::NodeId,
        child_path_segment: &T::PathSegment,
        subtree: Self,
    ) -> Result<T::NodeId, InsertSubtreeError<T>> {
        let Some(parent_node) = self.lookup_node(parent_node_id) else {
            return Err(InsertSubtreeError::ParentNotFound { subtree });
        };
        let Node::Inner(parent_node) = &parent_node.node else {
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
        let new_node_ids = nodes
            .keys()
            .map(|node_id| (*node_id, self.new_node_id()))
            .collect::<std::collections::HashMap<_, _>>();
        let map_node_id =
            |node_id: T::NodeId| new_node_ids.get(&node_id).copied().unwrap_or(node_id);
        for node in nodes.values() {
            let node = node.clone_with_node_ids(map_node_id);
            self.nodes.insert_mut(node.id, Arc::new(node));
        }
        let child_node_id = map_node_id(root_node_id);
        self.attach_child_node(parent_node_id, child_path_segment, child_node_id);
        Ok(child_node_id)
    }

    /// Retain only the nodes that match the given predicate.
    ///
    /// The root node is always retained and cannot be removed.
    pub fn retain_nodes(&mut self, mut predicate: impl FnMut(&TreeNode<T>) -> bool) {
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
            self.remove_subtree(node_id);
        }
    }

    /// All nodes in no particular order.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = &Arc<TreeNode<T>>> {
        self.nodes.values()
    }

    /// Total number of nodes in the tree.
    ///
    /// Executed in constant time, i.e. O(1). But only if not both
    /// debug assertions and the feature "expensive-debug-assertions"
    /// are enabled.
    #[must_use]
    pub fn nodes_count(&self) -> NonZeroUsize {
        let nodes_count = self.nodes.size();
        #[cfg(feature = "expensive-debug-assertions")]
        {
            // Verify invariants
            debug_assert_eq!(
                nodes_count,
                1 + self.descendant_nodes_count(self.root_node_id)
            );
            debug_assert_eq!(nodes_count, self.nodes().count());
        }
        // SAFETY: A tree always contains at least a root node.
        debug_assert!(nodes_count > 0);
        #[expect(unsafe_code, reason = "a tree is never empty")]
        unsafe {
            NonZeroUsize::new_unchecked(nodes_count)
        }
    }

    /// Iterator over all ancestor nodes of the given node.
    ///
    /// Returns the parent node and the respective path segment from the child node
    /// in bottom-up order.
    ///
    /// The iterator is empty if the tree does not contain the node.
    pub fn ancestor_nodes(
        &self,
        node_id: T::NodeId,
    ) -> impl Iterator<Item = HalfEdgeTreeNode<'_, T>> + Clone {
        AncestorTreeNodeIter::new(self, node_id)
    }

    /// The number of parent nodes of the given node up to the root node.
    ///
    /// Returns 0 if the tree does not contain the node.
    #[must_use]
    pub fn ancestor_nodes_count(&self, node_id: T::NodeId) -> usize {
        self.ancestor_nodes(node_id).count()
    }

    /// Returns an iterator over all descendants of this node
    ///
    /// Recursively traverses the subtree.
    ///
    /// The ordering of nodes is undefined and an implementation detail. Only parent
    /// nodes are guaranteed to be visited before their children.
    ///
    /// The iterator is empty if the tree does not contain the node.
    pub fn descendant_nodes(&self, node_id: T::NodeId) -> impl Iterator<Item = HalfEdge<'_, T>> {
        self.lookup_node(node_id).map_or_else(
            || DepthFirstDescendantsIter::empty(self),
            |node| node.node.descendants(self),
        )
    }

    /// Number of child nodes of the given node (recursively).
    ///
    /// Returns 0 if the tree does not contain the node.
    #[must_use]
    pub fn descendant_nodes_count(&self, node_id: T::NodeId) -> usize {
        self.descendant_nodes(node_id).count()
    }
}

/// Immutable node in the tree.
#[derive(Debug, Clone)]
pub struct TreeNode<T: PathTreeTypes> {
    /// Identifier for direct lookup.
    pub id: T::NodeId,

    /// Link to the parent node.
    ///
    /// Must be `None` for the root node and `Some` for all other nodes.
    pub parent: Option<HalfEdgeOwned<T>>,

    /// The actual content of this node.
    pub node: Node<T>,
}

impl<T: PathTreeTypes> TreeNode<T> {
    /// Clones the node while replacing all node ids.
    fn clone_with_node_ids(&self, map_node_id: impl Fn(T::NodeId) -> T::NodeId) -> Self {
        let Self { id, parent, node } = self;
        let parent = parent.as_ref().map(
            |HalfEdgeOwned {
                 path_segment,
                 node_id,
             }| HalfEdgeOwned {
                path_segment: path_segment.clone(),
                node_id: map_node_id(*node_id),
            },
        );
        let node = match node {
            Node::Inner(InnerNode { children, value }) => Node::Inner(InnerNode {
                children: children
                    .iter()
                    .map(|(path_segment, node_id)| (path_segment.clone(), map_node_id(*node_id)))
                    .collect(),
                value: value.clone(),
            }),
            Node::Leaf(leaf_node) => Node::Leaf(leaf_node.clone()),
        };
        Self {
            id: map_node_id(*id),
            parent,
            node,
        }
    }
}

/// Clones the node with a new value.
///
/// Leaf values could be replaced by both leaf and inner values.
/// An inner value could only be replaced by a leaf value, if the
/// node does not have any children.
///
/// Fails if the type of the new value is incompatible with the
/// current value type of the node, depending on its children.
fn try_clone_node_with_value<T: PathTreeTypes>(
    node: &Node<T>,
    new_value: NodeValue<T>,
) -> Result<Node<T>, SetValueError<T>> {
    match (node, new_value) {
        // Remains an inner node with the current children and the new value.
        (Node::Inner(InnerNode { children, value: _ }), NodeValue::Inner(value)) => {
            Ok(Node::Inner(InnerNode {
                children: children.clone(),
                value,
            }))
        }
        (Node::Inner(inner_node), value @ NodeValue::Leaf(_))
            if inner_node.children_count() > 0 =>
        {
            Err(SetValueError::ValueTypeMismatch { value })
        }
        (Node::Inner(_) | Node::Leaf(_), value) => Ok(Node::from_value_without_children(value)),
    }
}

/// Iterator over all ancestor nodes of the given node.
///
/// Returns the node and the respective path segment from the child node.
#[derive(Debug, Clone)]
pub struct AncestorTreeNodeIter<'a, T: PathTreeTypes> {
    tree: &'a PathTree<T>,
    next_node: Option<&'a Arc<TreeNode<T>>>,
}

impl<'a, T: PathTreeTypes> AncestorTreeNodeIter<'a, T> {
    /// Create a new iterator over all ancestor nodes of the given node.
    ///
    /// The iterator is empty if the tree does not contain the node.
    #[must_use]
    pub fn new(tree: &'a PathTree<T>, node_id: T::NodeId) -> Self {
        Self {
            tree,
            next_node: tree.lookup_node(node_id),
        }
    }
}

impl<'a, T: PathTreeTypes> Iterator for AncestorTreeNodeIter<'a, T> {
    type Item = HalfEdgeTreeNode<'a, T>;

    fn next(&mut self) -> Option<Self::Item> {
        let parent = self.next_node.as_ref()?.parent.as_ref()?;
        self.next_node = self.tree.lookup_node(parent.node_id);
        self.next_node.map(|node| HalfEdgeTreeNode {
            path_segment: parent.path_segment.borrow(),
            node,
        })
    }
}

/// Update the children of an existing inner node.
///
/// Modifies the node in place if it is not shared. Otherwise the node is cloned,
/// i.e. nodes that are referenced from elsewhere never change.
fn update_children<T: PathTreeTypes>(
    nodes: &mut HashMap<T::NodeId, Arc<TreeNode<T>>>,
    parent_node_id: T::NodeId,
    update: impl FnOnce(&mut HashMap<T::PathSegmentOwned, T::NodeId>),
) {
    let parent_node = nodes.get_mut(&parent_node_id).expect("parent node exists");
    let Node::Inner(InnerNode { children, value: _ }) = &mut Arc::make_mut(parent_node).node else {
        unreachable!("parent node is an inner node");
    };
    update(children);
    log::debug!("Updated parent node {parent_node:?}");
}
