// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::{borrow::Borrow, fmt, hash::Hash, num::NonZeroUsize, sync::Arc};

use derive_more::{Display, Error};

use crate::{
    DepthFirstDescendantsIter, HalfEdge, HalfEdgeOwned, HalfEdgeTreeNode, HashMap, InnerNode,
    LeafNode, Node, NodeValue, PathSegment, RootPath, SegmentedPath,
};

pub trait NewNodeId<T> {
    fn new_node_id(&mut self) -> T;
}

/// Type system for [`PathTree`].
pub trait PathTreeTypes: Clone + Default + fmt::Debug {
    type NodeId: Clone + Copy + Eq + Hash + fmt::Debug + fmt::Display;
    type NewNodeId: NewNodeId<Self::NodeId> + Clone + fmt::Debug;
    type InnerValue: Clone + fmt::Debug;
    type LeafValue: Clone + fmt::Debug;
    type PathSegmentOwned: Clone + Eq + Hash + fmt::Debug + Borrow<Self::PathSegment>;
    type PathSegment: PathSegment + ?Sized;

    fn path_segment_to_owned(path_segment: &Self::PathSegment) -> Self::PathSegmentOwned;
}

/// A conflicting path from a parent to a child node.
#[derive(Debug)]
pub struct TreeNodeParentChildPathConflict<T>
where
    T: PathTreeTypes,
{
    pub parent_node: Arc<TreeNode<T>>,
    pub child_path_segment: T::PathSegmentOwned,
}

#[derive(Debug, Display, Error)]
pub enum InsertOrUpdateNodeValueError<T>
where
    T: PathTreeTypes,
{
    #[display("path conflict")]
    PathConflict {
        conflict: TreeNodeParentChildPathConflict<T>,
        value: NodeValue<T>,
    },
    #[display("value type mismatch")]
    ValueTypeMismatch { value: NodeValue<T> },
    /// The given node does not exist in the tree (anymore).
    #[display("node not found")]
    NodeNotFound { value: NodeValue<T> },
}

#[derive(Debug, Display, Error)]
pub enum UpdateNodeValueError<T>
where
    T: PathTreeTypes,
{
    #[display("value type mismatch")]
    ValueTypeMismatch { value: NodeValue<T> },
    /// The given node does not exist in the tree (anymore).
    #[display("node not found")]
    NodeNotFound { value: NodeValue<T> },
}

impl<T> From<UpdateNodeValueError<T>> for InsertOrUpdateNodeValueError<T>
where
    T: PathTreeTypes,
{
    fn from(from: UpdateNodeValueError<T>) -> Self {
        match from {
            UpdateNodeValueError::ValueTypeMismatch { value } => Self::ValueTypeMismatch { value },
            UpdateNodeValueError::NodeNotFound { value } => Self::NodeNotFound { value },
        }
    }
}

#[derive(Debug, Clone)]
pub struct NodeInsertedOrUpdated<T>
where
    T: PathTreeTypes,
{
    /// The new child node.
    ///
    /// The inserted or updated child node.
    pub node: Arc<TreeNode<T>>,

    /// The changes of the parent node.
    ///
    /// `None` if the node has no parent (i.e. is the root node of the tree)
    /// or if the parent node has not been updated.
    pub parent: Option<ParentNodeUpdated<T>>,
}

#[derive(Debug, Clone)]
pub struct ParentNodeUpdated<T>
where
    T: PathTreeTypes,
{
    /// The new parent node.
    pub node: Arc<TreeNode<T>>,

    /// The removed subtree.
    pub removed_subtree: Option<PathTree<T>>,
}

/// Return type when removing a node from the tree.
#[derive(Debug, Clone)]
pub struct SubtreeRemoved<T>
where
    T: PathTreeTypes,
{
    /// New parent node.
    ///
    /// Updated parent node of the removed node that remains in the tree.
    pub parent_node: Arc<TreeNode<T>>,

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

/// Return type when inserting or replacing a subtree.
#[derive(Debug, Clone)]
pub struct SubtreeInsertedOrReplaced<T>
where
    T: PathTreeTypes,
{
    /// The root node of the inserted subtree.
    pub child_node_id: T::NodeId,

    /// New parent node.
    ///
    /// Parent node that contains the subtree as child. Remains unchanged if
    /// an existing child node has been replaced without renaming it.
    pub parent: ParentNodeUpdated<T>,
}

impl<T> InsertOrUpdateNodeValueError<T>
where
    T: PathTreeTypes,
{
    pub fn into_value(self) -> NodeValue<T> {
        match self {
            Self::PathConflict { value, .. }
            | Self::ValueTypeMismatch { value }
            | Self::NodeNotFound { value } => value,
        }
    }
}

/// Cheaply clonable path tree structure.
///
/// Could be shared safely between multiple threads.
#[derive(Debug, Clone)]
pub struct PathTree<T>
where
    T: PathTreeTypes,
{
    root_node_id: T::NodeId,
    nodes: HashMap<T::NodeId, Arc<TreeNode<T>>>,
    new_node_id: T::NewNodeId,
}

#[derive(Debug)]
struct TreeNodeParentChildContext<'a, T>
where
    T: PathTreeTypes,
{
    parent_node: Arc<TreeNode<T>>,
    child_path_segment: &'a T::PathSegment,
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

    /// Look up the current version of a node that might be outdated.
    ///
    /// The node is identified by its id. Returns `None` if the tree does not
    /// contain a node with this id (anymore).
    fn lookup_current_node(&self, node: &TreeNode<T>) -> Option<&Arc<TreeNode<T>>> {
        self.lookup_node(node.id)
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

    /// Find a node by its path.
    #[must_use]
    #[cfg_attr(debug_assertions, allow(clippy::missing_panics_doc))] // Never panics
    pub fn find_node<P>(&self, path: &P) -> Option<&Arc<TreeNode<T>>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
    {
        self.resolve_node_path(path, MatchNodePath::Full).map(
            |NodePathResolved { node, matched_path }| {
                debug_assert_eq!(
                    matched_path,
                    NodePathMatched::Full {
                        number_of_segments: path.segments().count()
                    }
                );
                node
            },
        )
    }

    #[must_use]
    pub fn contains_node(&self, node: &Arc<TreeNode<T>>) -> bool {
        self.lookup_current_node(node)
            .is_some_and(|tree_node| Arc::ptr_eq(tree_node, node))
    }

    /// Find a node by its path.
    ///
    /// Returns the found node and the number of resolved path segments.
    #[must_use]
    #[cfg_attr(debug_assertions, allow(clippy::missing_panics_doc))] // Never panics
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
    /// The segments of `path` are resolved starting at `start_node`.
    /// An empty path resolves to the start node itself.
    ///
    /// The start node is identified by its id, i.e. the given node might be
    /// outdated. Returns `None` if the tree does not contain a node with this id.
    ///
    /// Also returns `None` if not even the first segment of a non-empty path
    /// matches, independent of `match_path`.
    ///
    /// Returns the found node and the number of resolved path segments,
    /// counted from `start_node`.
    #[must_use]
    #[cfg_attr(debug_assertions, allow(clippy::missing_panics_doc))] // Never panics
    pub fn resolve_relative_node_path<'a, P>(
        &'a self,
        start_node: &'a Arc<TreeNode<T>>,
        path: &P,
        match_path: MatchNodePath,
    ) -> Option<NodePathResolved<'a, T>>
    where
        P: SegmentedPath<T::PathSegment> + ?Sized,
    {
        let start_node = self.lookup_current_node(start_node)?;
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
            debug_assert!(!path_segment.is_empty());
            let Some(child_node_id) = last_visited_node.node.find_child(path_segment) else {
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
            last_visited_node = self.get_node(child_node_id);
            number_of_matched_path_segments += 1;
            debug_assert_eq!(
                path_segment,
                last_visited_node
                    .parent
                    .as_ref()
                    .expect("has parent")
                    .path_segment
                    .borrow()
            );
        }
        debug_assert_eq!(number_of_matched_path_segments, path.segments().count());
        Some(NodePathResolved {
            node: last_visited_node,
            matched_path: NodePathMatched::Full {
                number_of_segments: number_of_matched_path_segments,
            },
        })
    }

    fn create_missing_ancestor_nodes<'a, P>(
        &mut self,
        child_path: &'a P,
        mut new_inner_value: impl FnMut() -> T::InnerValue,
        try_clone_leaf_into_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<TreeNodeParentChildContext<'a, T>, TreeNodeParentChildPathConflict<T>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
    {
        debug_assert!(!child_path.is_root());
        let mut try_clone_leaf_into_inner_value = Some(try_clone_leaf_into_inner_value);
        let mut next_parent_node = Arc::clone(self.root_node());
        let (parent_path_segments, child_path_segment) = child_path.parent_child_segments();
        let child_path_segment = child_path_segment.expect("child path segment should exist");
        for path_segment in parent_path_segments {
            next_parent_node = try_replace_leaf_with_inner_node(
                &mut self.nodes,
                next_parent_node,
                &mut try_clone_leaf_into_inner_value,
            )
            .map_err(|parent_node| TreeNodeParentChildPathConflict {
                parent_node,
                child_path_segment: T::path_segment_to_owned(path_segment),
            })?;
            if let Some(child_node_id) = next_parent_node.node.find_child(path_segment) {
                let child_node = self.get_node(child_node_id);
                log::debug!("Found child node {child_node:?} for path segment {path_segment:?}");
                next_parent_node = Arc::clone(child_node);
            } else {
                // Add new, empty inner node
                let parent = HalfEdgeOwned {
                    path_segment: T::path_segment_to_owned(path_segment),
                    node_id: next_parent_node.id,
                };
                // Release the parent node to avoid cloning it when adding the child.
                drop(next_parent_node);
                let child_node_id = self.new_node_id();
                let child_node = Node::Inner(InnerNode::new(new_inner_value()));
                (next_parent_node, _) = self.insert_child_node(child_node_id, parent, child_node);
            }
            debug_assert_eq!(
                path_segment,
                next_parent_node
                    .parent
                    .as_ref()
                    .expect("has parent")
                    .path_segment
                    .borrow()
            );
        }
        let parent_node = try_replace_leaf_with_inner_node(
            &mut self.nodes,
            next_parent_node,
            &mut try_clone_leaf_into_inner_value,
        )
        .map_err(|parent_node| TreeNodeParentChildPathConflict {
            parent_node,
            child_path_segment: T::path_segment_to_owned(child_path_segment),
        })?;
        Ok(TreeNodeParentChildContext {
            parent_node,
            child_path_segment,
        })
    }

    /// Insert or update a node in the tree.
    ///
    /// All missing parent nodes are created recursively and initialized
    /// with the value returned by `new_inner_value`.
    ///
    /// If the parent node exists and is a leaf node then it is replaced
    /// with an inner node by calling `try_clone_leaf_into_inner_value`.
    ///
    /// Returns the updated parent node and the inserted/updated child node.
    /// The parent node is `None` if the root node has been updated.
    ///
    /// In case of an error, the new value is returned back to the caller.
    #[allow(clippy::missing_panics_doc)] // Never panics
    pub fn insert_or_update_node_value<P>(
        &mut self,
        path: &P,
        new_value: NodeValue<T>,
        new_inner_value: &mut impl FnMut() -> T::InnerValue,
        try_clone_leaf_into_inner_value: impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    ) -> Result<NodeInsertedOrUpdated<T>, InsertOrUpdateNodeValueError<T>>
    where
        P: RootPath<T::PathSegment> + ?Sized,
    {
        if path.is_root() {
            let old_root_node = Arc::clone(self.root_node());
            let node = self.update_node_value(&old_root_node, new_value)?;
            return Ok(NodeInsertedOrUpdated { node, parent: None });
        }
        match self.create_missing_ancestor_nodes(
            path,
            new_inner_value,
            try_clone_leaf_into_inner_value,
        ) {
            Ok(TreeNodeParentChildContext {
                parent_node,
                child_path_segment,
            }) => self.insert_or_update_child_node_value(
                &parent_node,
                child_path_segment,
                None,
                new_value,
            ),
            Err(conflict) => Err(InsertOrUpdateNodeValueError::PathConflict {
                conflict,
                value: new_value,
            }),
        }
    }

    /// Insert or update a child node in the tree.
    ///
    /// The parent node must exist and it must be an inner node. It is identified
    /// by its id, i.e. the given node might be outdated. Fails with
    /// [`InsertOrUpdateNodeValueError::NodeNotFound`] if the tree does not contain
    /// a node with this id.
    ///
    /// By providing `old_child_path_segment` an existing node could
    /// be renamed and updated. This will retain its `NodeId`. If no
    /// such node exists then a new node is inserted.
    ///
    /// If a different node already exists at `child_path_segment` then
    /// it is replaced, i.e. it is removed from the tree together with all
    /// its descendants and returned as [`ParentNodeUpdated::removed_subtree`].
    ///
    /// Returns the updated parent node and the inserted/updated child node.
    ///
    /// In case of an error, the new value is returned back to the caller.
    #[allow(clippy::missing_panics_doc)] // Never panics
    pub fn insert_or_update_child_node_value(
        &mut self,
        parent_node: &Arc<TreeNode<T>>,
        child_path_segment: &T::PathSegment,
        old_child_path_segment: Option<&T::PathSegment>,
        new_value: NodeValue<T>,
    ) -> Result<NodeInsertedOrUpdated<T>, InsertOrUpdateNodeValueError<T>> {
        let Some(parent_node) = &self.lookup_current_node(parent_node).map(Arc::clone) else {
            return Err(InsertOrUpdateNodeValueError::NodeNotFound { value: new_value });
        };
        if matches!(parent_node.node, Node::Leaf(_)) {
            return Err(InsertOrUpdateNodeValueError::PathConflict {
                conflict: TreeNodeParentChildPathConflict {
                    parent_node: Arc::clone(parent_node),
                    child_path_segment: T::path_segment_to_owned(child_path_segment),
                },
                value: new_value,
            });
        }
        let old_child_path_segment = old_child_path_segment.unwrap_or(child_path_segment);
        let old_child_node = parent_node
            .node
            .find_child(old_child_path_segment)
            .map(|node_id| Arc::clone(self.get_node(node_id)));
        let (child_node_id, child_node, removed_subtree) = if let Some(old_child_node) =
            old_child_node
        {
            let child_node_id = old_child_node.id;
            log::debug!("Updating value of existing child node {child_node_id}");
            if old_child_path_segment == child_path_segment {
                // No renaming, i.e. the parent node remains unchanged.
                let node = self.update_node_value(&old_child_node, new_value)?;
                return Ok(NodeInsertedOrUpdated { node, parent: None });
            }
            // Must not modify the tree on error.
            let child_node = try_clone_node_with_value(&old_child_node.node, new_value)?;
            let removed_subtree = self.remove_child_subtree(parent_node, child_path_segment);
            // Move the updated node to the new, empty location.
            log::debug!(
                "Moving child node {child_node_id} from {old_child_path_segment:?} to {child_path_segment:?}"
            );
            update_children(&mut self.nodes, parent_node.id, |children| {
                children.remove_mut(old_child_path_segment);
            });
            (child_node_id, child_node, removed_subtree)
        } else {
            // The child path segment might be occupied by a node/subtree if the node
            // with the old child path segment does not exist.
            let removed_subtree = self.remove_child_subtree(parent_node, child_path_segment);
            let child_node_id = self.new_node_id();
            debug_assert!(!self.nodes.contains_key(&child_node_id));
            let child_node = Node::from_value_without_children(new_value);
            (child_node_id, child_node, removed_subtree)
        };
        let (node, new_parent_node) = self.insert_child_node(
            child_node_id,
            HalfEdgeOwned {
                path_segment: T::path_segment_to_owned(child_path_segment),
                node_id: parent_node.id,
            },
            child_node,
        );
        Ok(NodeInsertedOrUpdated {
            node,
            parent: Some(ParentNodeUpdated {
                node: new_parent_node,
                removed_subtree,
            }),
        })
    }

    /// Insert or replace a node and add it as a child to its parent node.
    ///
    /// The parent node must exist, it must be an inner node, and the path segment
    /// must be vacant.
    ///
    /// Returns the inserted child node and the updated parent node.
    fn insert_child_node(
        &mut self,
        id: T::NodeId,
        parent: HalfEdgeOwned<T>,
        node: Node<T>,
    ) -> (Arc<TreeNode<T>>, Arc<TreeNode<T>>) {
        let HalfEdgeOwned {
            path_segment,
            node_id: parent_node_id,
        } = parent.clone();
        debug_assert_ne!(id, parent_node_id);
        let child_node = Arc::new(TreeNode {
            id,
            parent: Some(parent),
            node,
        });
        log::debug!("Inserting child node {child_node:?}");
        self.nodes.insert_mut(id, Arc::clone(&child_node));
        let parent_node = update_children(&mut self.nodes, parent_node_id, |children| {
            debug_assert!(!children.contains_key(path_segment.borrow()));
            children.insert_mut(path_segment, id);
        });
        (child_node, parent_node)
    }

    /// Vacate a child path segment of a parent node.
    ///
    /// Returns the removed subtree, if the child path segment was occupied.
    fn remove_child_subtree(
        &mut self,
        parent_node: &TreeNode<T>,
        child_path_segment: &T::PathSegment,
    ) -> Option<Self> {
        let child_node_id = parent_node.node.find_child(child_path_segment)?;
        log::debug!("Removing child node {child_node_id} with subtree from {child_path_segment:?}");
        let SubtreeRemoved {
            parent_node: _,
            child_path_segment: removed_child_path_segment,
            removed_subtree,
        } = self.remove_subtree_by_id(child_node_id)?;
        debug_assert_eq!(removed_child_path_segment.borrow(), child_path_segment);
        Some(removed_subtree)
    }

    /// Update a node value in the tree.
    ///
    /// Inner nodes with children could only be updated with an inner value.
    ///
    /// Returns the updated node with the new value.
    ///
    /// In case of an error, the new value is returned back to the caller.
    ///
    /// The node is identified by its id, i.e. the given node might be outdated.
    /// Fails with [`UpdateNodeValueError::NodeNotFound`] if the tree does not
    /// contain a node with this id.
    #[allow(clippy::missing_panics_doc)] // Never panics
    pub fn update_node_value(
        &mut self,
        node: &Arc<TreeNode<T>>,
        new_value: NodeValue<T>,
    ) -> Result<Arc<TreeNode<T>>, UpdateNodeValueError<T>> {
        let Some(node) = self.lookup_current_node(node) else {
            return Err(UpdateNodeValueError::NodeNotFound { value: new_value });
        };
        let node = Arc::clone(node);
        let new_node = Arc::new(TreeNode {
            id: node.id,
            parent: node.parent.clone(),
            node: try_clone_node_with_value(&node.node, new_value)?,
        });
        self.nodes.insert_mut(node.id, Arc::clone(&new_node));
        log::debug!("Updated node value: {node:?} -> {new_node:?}");
        Ok(new_node)
    }

    /// Remove a node and its children from the tree.
    ///
    /// Removes and returns the entire subtree rooted at the given node.
    ///
    /// The root node cannot be removed and the tree remains unchanged.
    ///
    /// Returns the removed subtree or `None` if unchanged.
    /// The node ids in the removed subtree remain unchanged.
    #[allow(clippy::missing_panics_doc)] // Never panics
    pub fn remove_subtree_by_id(&mut self, node_id: T::NodeId) -> Option<SubtreeRemoved<T>> {
        if node_id == self.root_node_id {
            // Cannot remove the root node.
            return None;
        }
        let nodes_count_before = self.nodes_count();
        let node = Arc::clone(self.lookup_node(node_id)?);
        let removed = self.nodes.remove_mut(&node_id);
        debug_assert!(removed);
        // Split off the nodes of the subtree from the remaining nodes. The descendants
        // of the removed node could still be collected, even though the tree is already
        // incomplete.
        let mut subtree_nodes: HashMap<_, _> = node
            .node
            .descendants(self)
            .map(
                |HalfEdge {
                     path_segment: _,
                     node_id,
                 }| (node_id, Arc::clone(self.get_node(node_id))),
            )
            .collect();
        for node_id in subtree_nodes.keys() {
            let removed = self.nodes.remove_mut(node_id);
            debug_assert!(removed);
        }
        let TreeNode { id, parent, node } = Arc::unwrap_or_clone(node);
        let HalfEdgeOwned {
            path_segment: child_path_segment,
            node_id: parent_node_id,
        } = parent.expect("has parent");
        // Disconnect the subtree from the parent node. The old parent node
        // still references the root node of the removed subtree as a child.
        let new_parent_node = update_children(&mut self.nodes, parent_node_id, |children| {
            children.remove_mut(child_path_segment.borrow());
        });
        // The tree is now back in a consistent state and we can use the public API again.
        let nodes_count_after = self.nodes_count();
        debug_assert!(nodes_count_before >= nodes_count_after);
        let removed_nodes_count = nodes_count_before.get() - nodes_count_after.get();
        let subtree_root_node = Arc::new(TreeNode {
            id,
            parent: None,
            node,
        });
        subtree_nodes.insert_mut(node_id, subtree_root_node);
        let removed_subtree = Self {
            root_node_id: node_id,
            nodes: subtree_nodes,
            new_node_id: self.new_node_id.clone(),
        };
        debug_assert_eq!(removed_nodes_count, removed_subtree.nodes_count().get());
        Some(SubtreeRemoved {
            parent_node: new_parent_node,
            child_path_segment,
            removed_subtree,
        })
    }

    /// Insert a subtree.
    ///
    /// The parent node must exist and it must be an inner node. It is identified
    /// by its id, i.e. the given node might be outdated. Fails with
    /// [`InsertOrUpdateNodeValueError::NodeNotFound`] if the tree does not contain
    /// a node with this id.
    ///
    /// The root node of the subtree will replace an existing node.
    /// The existing node must not have any children, otherwise the
    /// insertion will fail with [`InsertOrUpdateNodeValueError::PathConflict`]
    /// and the tree remains unchanged.
    ///
    /// The inserted nodes from the subtree will be assigned new ids
    /// that are generated by this tree.
    ///
    /// By providing `old_child_path_segment` an existing node could
    /// be renamed and replaced by the subtree. This will retain its
    /// `NodeId`. If a different node already exists at `child_path_segment`
    /// then it is removed from the tree together with all its descendants
    /// and returned as [`ParentNodeUpdated::removed_subtree`].
    ///
    /// In case of an error, the value of the subtree's root node is returned
    /// back to the caller.
    #[allow(clippy::missing_panics_doc)] // Never panics
    pub fn insert_or_replace_subtree(
        &mut self,
        parent_node: &Arc<TreeNode<T>>,
        child_path_segment: &T::PathSegment,
        old_child_path_segment: Option<&T::PathSegment>,
        mut subtree: Self,
    ) -> Result<SubtreeInsertedOrReplaced<T>, InsertOrUpdateNodeValueError<T>> {
        let Some(parent_node) = &self.lookup_current_node(parent_node).map(Arc::clone) else {
            return Err(InsertOrUpdateNodeValueError::NodeNotFound {
                value: subtree.root_node().node.clone().into_value(),
            });
        };
        let replaced_child_path_segment = old_child_path_segment.unwrap_or(child_path_segment);
        let replaced_node_has_children = parent_node
            .node
            .find_child(replaced_child_path_segment)
            .is_some_and(|node_id| self.get_node(node_id).node.children_count() > 0);
        if replaced_node_has_children {
            // The existing children must not be mixed with those of the subtree.
            return Err(InsertOrUpdateNodeValueError::PathConflict {
                conflict: TreeNodeParentChildPathConflict {
                    parent_node: Arc::clone(parent_node),
                    child_path_segment: T::path_segment_to_owned(replaced_child_path_segment),
                },
                value: subtree.root_node().node.clone().into_value(),
            });
        }
        let subtree_root_node_id = subtree.root_node_id();
        let descendant_node_ids = subtree
            .root_node()
            .node
            .descendants(&subtree)
            .map(
                |HalfEdge {
                     path_segment: _,
                     node_id,
                 }| node_id,
            )
            .collect::<Vec<_>>();
        // Ideally, the nodes in the subtree are not referenced in the outer
        // context to avoid cloning them. For most use cases this assumption
        // should be valid.
        let mut take_subtree_node = |node_id| {
            let node = Arc::clone(subtree.get_node(node_id));
            let removed = subtree.nodes.remove_mut(&node_id);
            debug_assert!(removed);
            Arc::unwrap_or_clone(node)
        };
        // Insertion could only fail for the root node of the subtree. This ensures
        // that `self` remains unchanged on error.
        let NodeInsertedOrUpdated {
            node: child_node,
            parent: parent_updated,
        } = self.insert_or_update_child_node_value(
            parent_node,
            child_path_segment,
            old_child_path_segment,
            take_subtree_node(subtree_root_node_id).node.into_value(),
        )?;
        let mut old_to_new_node_id =
            std::collections::HashMap::<T::NodeId, T::NodeId>::with_capacity(
                1 + descendant_node_ids.len(),
            );
        let child_node_id = child_node.id;
        // Release the child node to avoid cloning it when adding its children.
        drop(child_node);
        old_to_new_node_id.insert(subtree_root_node_id, child_node_id);
        for old_node_id in descendant_node_ids {
            let TreeNode {
                id: _,
                parent,
                node,
            } = take_subtree_node(old_node_id);
            let HalfEdgeOwned {
                path_segment,
                node_id: old_parent_node_id,
            } = parent.expect("has parent");
            let new_parent_node_id = old_to_new_node_id
                .get(&old_parent_node_id)
                .copied()
                .expect("parent node has already been inserted");
            let new_node_id = self.new_node_id();
            // The children are added one by one when visiting the descendants.
            self.insert_child_node(
                new_node_id,
                HalfEdgeOwned {
                    path_segment,
                    node_id: new_parent_node_id,
                },
                Node::from_value_without_children(node.into_value()),
            );
            let replaced = old_to_new_node_id.insert(old_node_id, new_node_id);
            debug_assert!(replaced.is_none());
        }
        // The parent node remains unchanged if an existing child node has been replaced
        // in place, i.e. without renaming it.
        let parent = parent_updated.unwrap_or_else(|| ParentNodeUpdated {
            node: Arc::clone(parent_node),
            removed_subtree: None,
        });
        Ok(SubtreeInsertedOrReplaced {
            child_node_id,
            parent,
        })
    }

    /// Retain only the nodes that match the given predicate.
    ///
    /// The root node is always retained and cannot be removed.
    ///
    /// Returns the number of nodes that have been removed.
    #[allow(clippy::missing_panics_doc)] // Never panics
    pub fn retain_nodes(&mut self, mut predicate: impl FnMut(&TreeNode<T>) -> bool) {
        // TODO: Optimize by traversing the tree structure instead of iterating over
        // all nodes in no particular order. If a subtree is removed then all its
        // children don't need to be visited.
        let mut node_ids_to_remove = Vec::new();
        for node in self.nodes() {
            if !predicate(node) && node.id != self.root_node_id() {
                node_ids_to_remove.push(node.id);
            }
        }
        // Remove the topmost subtrees first. Nodes that have already been removed
        // together with an ancestor are then skipped.
        node_ids_to_remove
            .sort_by_cached_key(|node_id| self.ancestor_nodes_count(self.get_node(*node_id)));
        for node_id in node_ids_to_remove {
            self.remove_subtree_by_id(node_id);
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
        debug_assert!(!self.nodes.is_empty());
        let nodes_count = self.nodes.size();
        #[cfg(feature = "expensive-debug-assertions")]
        {
            // Verify invariants
            debug_assert_eq!(
                nodes_count,
                1 + self.descendant_nodes_count(self.root_node())
            );
            debug_assert_eq!(nodes_count, self.nodes().count());
        }
        // SAFETY: A tree always contains at least a root node.
        debug_assert!(nodes_count > 0);
        #[allow(unsafe_code)]
        unsafe {
            NonZeroUsize::new_unchecked(nodes_count)
        }
    }

    /// Iterator over all ancestor nodes of the given node.
    ///
    /// Returns the parent node and the respective path segment from the child node
    /// in bottom-up order.
    ///
    /// The node is identified by its id, i.e. the given node might be outdated.
    /// The iterator is empty if the tree does not contain a node with this id.
    pub fn ancestor_nodes<'a>(
        &'a self,
        node: &'a Arc<TreeNode<T>>,
    ) -> impl Iterator<Item = HalfEdgeTreeNode<'a, T>> + Clone {
        AncestorTreeNodeIter::new(self, node)
    }

    /// The number of parent nodes of the given node up to the root node.
    ///
    /// The node is identified by its id, i.e. the given node might be outdated.
    /// Returns 0 if the tree does not contain a node with this id.
    #[must_use]
    pub fn ancestor_nodes_count(&self, node: &Arc<TreeNode<T>>) -> usize {
        self.ancestor_nodes(node).count()
    }

    /// Returns an iterator over all descendants of this node
    ///
    /// Recursively traverses the subtree.
    ///
    /// The ordering of nodes is undefined and an implementation detail. Only parent
    /// nodes are guaranteed to be visited before their children.
    ///
    /// The node is identified by its id, i.e. the given node might be outdated.
    /// The iterator is empty if the tree does not contain a node with this id.
    pub fn descendant_nodes<'a>(
        &'a self,
        node: &'a Arc<TreeNode<T>>,
    ) -> impl Iterator<Item = HalfEdge<'a, T>> {
        self.lookup_current_node(node).map_or_else(
            || DepthFirstDescendantsIter::empty(self),
            |node| node.node.descendants(self),
        )
    }

    /// Number of child nodes of the given node (recursively).
    ///
    /// The node is identified by its id, i.e. the given node might be outdated.
    /// Returns 0 if the tree does not contain a node with this id.
    #[must_use]
    pub fn descendant_nodes_count(&self, node: &Arc<TreeNode<T>>) -> usize {
        self.descendant_nodes(node).count()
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
) -> Result<Node<T>, UpdateNodeValueError<T>> {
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
            Err(UpdateNodeValueError::ValueTypeMismatch { value })
        }
        (Node::Inner(_) | Node::Leaf(_), value) => Ok(Node::from_value_without_children(value)),
    }
}

fn try_replace_leaf_with_inner_node<T: PathTreeTypes>(
    nodes: &mut HashMap<T::NodeId, Arc<TreeNode<T>>>,
    node: Arc<TreeNode<T>>,
    try_clone_leaf_into_inner_value: &mut Option<
        impl FnOnce(&T::LeafValue) -> Option<T::InnerValue>,
    >,
) -> Result<Arc<TreeNode<T>>, Arc<TreeNode<T>>> {
    let TreeNode {
        id,
        parent,
        node: Node::Leaf(LeafNode { value: leaf_value }),
    } = &*node
    else {
        return Ok(node);
    };
    let try_clone_leaf_into_inner_value = try_clone_leaf_into_inner_value
        .take()
        .expect("consumed at most once");
    let Some(inner_value) = try_clone_leaf_into_inner_value(leaf_value) else {
        // Keep this leaf node
        return Err(node);
    };
    // Replace leaf node with empty inner node
    let inner_node = TreeNode {
        id: *id,
        parent: parent.clone(),
        node: InnerNode::new(inner_value).into(),
    };
    log::debug!(
        "Replacing leaf node {leaf_node:?} with inner node {inner_node:?}",
        leaf_node = *node
    );
    let inner_node = Arc::new(inner_node);
    nodes.insert_mut(inner_node.id, Arc::clone(&inner_node));
    Ok(inner_node)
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
    /// The node is identified by its id, i.e. the given node might be outdated.
    /// The iterator is empty if the tree does not contain a node with this id.
    #[must_use]
    pub fn new(tree: &'a PathTree<T>, node: &'a Arc<TreeNode<T>>) -> Self {
        Self {
            tree,
            next_node: tree.lookup_current_node(node),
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
///
/// Returns the updated parent node.
fn update_children<T: PathTreeTypes>(
    nodes: &mut HashMap<T::NodeId, Arc<TreeNode<T>>>,
    parent_node_id: T::NodeId,
    update: impl FnOnce(&mut HashMap<T::PathSegmentOwned, T::NodeId>),
) -> Arc<TreeNode<T>> {
    let parent_node = nodes.get_mut(&parent_node_id).expect("parent node exists");
    let Node::Inner(InnerNode { children, value: _ }) = &mut Arc::make_mut(parent_node).node else {
        unreachable!("parent node is an inner node");
    };
    update(children);
    log::debug!("Updated parent node {parent_node:?}");
    Arc::clone(parent_node)
}
