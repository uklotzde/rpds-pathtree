// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::borrow::Borrow as _;

use archery::{RcK, SharedPointerKind};

use crate::{Edge, HashMap, PathTree, PathTreeTypes, edge::ParentLink};

/// Value of either an inner or a leaf node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeValue<I, L> {
    Inner(I),
    Leaf(L),
}

/// The [`NodeValue`] type of a [`PathTree`].
pub type NodeValueOf<T> =
    NodeValue<<T as PathTreeTypes>::InnerValue, <T as PathTreeTypes>::LeafValue>;

impl<I, L> NodeValue<I, L> {
    /// The value of an inner node.
    pub fn inner(self) -> Option<I> {
        match self {
            Self::Inner(value) => Some(value),
            Self::Leaf(_) => None,
        }
    }

    /// The value of a leaf node.
    pub fn leaf(self) -> Option<L> {
        match self {
            Self::Inner(_) => None,
            Self::Leaf(value) => Some(value),
        }
    }
}

/// Immutable node in the tree.
#[derive(Debug)]
pub struct TreeNode<T: PathTreeTypes, P: SharedPointerKind = RcK> {
    pub(crate) id: T::NodeId,

    /// Link to the parent node.
    ///
    /// Must be `None` for the root node and `Some` for all other nodes.
    pub(crate) parent: Option<ParentLink<T>>,

    pub(crate) content: NodeContent<T, P>,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for TreeNode<T, P> {
    fn clone(&self) -> Self {
        let Self {
            id,
            parent,
            content,
        } = self;
        Self {
            id: *id,
            parent: parent.clone(),
            content: content.clone(),
        }
    }
}

impl<T: PathTreeTypes, P: SharedPointerKind> TreeNode<T, P> {
    /// Identifier for direct lookup.
    #[must_use]
    pub const fn id(&self) -> T::NodeId {
        self.id
    }

    /// The path segment from the parent node to this node and the id of the parent node.
    ///
    /// Returns `None` for the root node.
    #[must_use]
    pub fn parent(&self) -> Option<(&T::PathSegment, T::NodeId)> {
        self.parent.as_ref().map(
            |ParentLink {
                 path_segment,
                 node_id,
             }| (path_segment.borrow(), *node_id),
        )
    }

    /// The value of this node.
    #[must_use]
    pub const fn value(&self) -> NodeValue<&T::InnerValue, &T::LeafValue> {
        match &self.content {
            NodeContent::Inner(InnerNode { children: _, value }) => NodeValue::Inner(value),
            NodeContent::Leaf(value) => NodeValue::Leaf(value),
        }
    }

    /// The path segments and ids of all children.
    ///
    /// Only includes direct children, not grandchildren or other descendants.
    /// In arbitrary but stable ordering. Leaf nodes have no children.
    ///
    /// The number of children is available in constant time, i.e. O(1).
    pub fn children(&self) -> impl ExactSizeIterator<Item = (&T::PathSegment, T::NodeId)> {
        match &self.content {
            NodeContent::Inner(InnerNode { children, value: _ }) => itertools::Either::Left(
                children
                    .iter()
                    .map(|(path_segment, node_id)| (path_segment.borrow(), *node_id)),
            ),
            NodeContent::Leaf(_) => itertools::Either::Right(std::iter::empty()),
        }
    }

    /// Find a child node by its path segment.
    ///
    /// Returns the id of the child node or `None` if not found.
    #[must_use]
    pub fn find_child(&self, path_segment: &T::PathSegment) -> Option<T::NodeId> {
        match &self.content {
            NodeContent::Inner(inner_node) => inner_node.find_child(path_segment),
            NodeContent::Leaf(_) => None,
        }
    }

    /// Clones the node while replacing all node ids.
    pub(crate) fn clone_with_node_ids(&self, map_node_id: impl Fn(T::NodeId) -> T::NodeId) -> Self {
        let Self {
            id,
            parent,
            content,
        } = self;
        let parent = parent.as_ref().map(
            |ParentLink {
                 path_segment,
                 node_id,
             }| ParentLink {
                path_segment: path_segment.clone(),
                node_id: map_node_id(*node_id),
            },
        );
        let content = match content {
            NodeContent::Inner(InnerNode { children, value }) => NodeContent::Inner(InnerNode {
                children: children
                    .iter()
                    .map(|(path_segment, node_id)| (path_segment.clone(), map_node_id(*node_id)))
                    .collect(),
                value: value.clone(),
            }),
            NodeContent::Leaf(value) => NodeContent::Leaf(value.clone()),
        };
        Self {
            id: map_node_id(*id),
            parent,
            content,
        }
    }
}

/// The value and the children of a node.
#[derive(Debug)]
pub(crate) enum NodeContent<T: PathTreeTypes, P: SharedPointerKind> {
    Inner(InnerNode<T, P>),
    Leaf(T::LeafValue),
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for NodeContent<T, P> {
    fn clone(&self) -> Self {
        match self {
            Self::Inner(inner_node) => Self::Inner(inner_node.clone()),
            Self::Leaf(value) => Self::Leaf(value.clone()),
        }
    }
}

impl<T: PathTreeTypes, P: SharedPointerKind> NodeContent<T, P> {
    pub(crate) fn from_value_without_children(value: NodeValueOf<T>) -> Self {
        match value {
            NodeValue::Inner(value) => Self::Inner(InnerNode::new(value)),
            NodeValue::Leaf(value) => Self::Leaf(value),
        }
    }
}

#[derive(Debug)]
pub(crate) struct InnerNode<T: PathTreeTypes, P: SharedPointerKind> {
    pub(crate) children: HashMap<T::PathSegmentOwned, T::NodeId, P>,
    pub(crate) value: T::InnerValue,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for InnerNode<T, P> {
    fn clone(&self) -> Self {
        let Self { children, value } = self;
        Self {
            children: children.clone(),
            value: value.clone(),
        }
    }
}

impl<T: PathTreeTypes, P: SharedPointerKind> InnerNode<T, P> {
    /// Create an empty inner node with no children
    pub(crate) fn new(value: T::InnerValue) -> Self {
        Self {
            children: HashMap::default(),
            value,
        }
    }

    pub(crate) fn find_child(&self, path_segment: &T::PathSegment) -> Option<T::NodeId> {
        self.children.get(path_segment).copied()
    }
}

/// Depth-first iterator over descendants of a node.
#[derive(Debug)]
pub(crate) struct DescendantNodesIter<'a, T: PathTreeTypes, P: SharedPointerKind> {
    tree: &'a PathTree<T, P>,
    children_stack: Vec<(&'a T::PathSegment, T::NodeId)>,
}

impl<'a, T: PathTreeTypes, P: SharedPointerKind> DescendantNodesIter<'a, T, P> {
    /// Create a new iterator over all descendants of the given node.
    ///
    /// All descendants of the node must exist in the tree, but not the node itself.
    pub(crate) fn new(tree: &'a PathTree<T, P>, node: Option<&'a TreeNode<T, P>>) -> Self {
        let mut iter = Self {
            tree,
            children_stack: Vec::new(),
        };
        if let Some(node) = node {
            iter.push_children(node);
        }
        iter
    }

    fn push_children(&mut self, node: &'a TreeNode<T, P>) {
        let len_before = self.children_stack.len();
        self.children_stack.extend(node.children());
        // Reverse the order of children so that the first child ends up at the top of the stack.
        self.children_stack[len_before..].reverse();
    }
}

impl<'a, T: PathTreeTypes, P: SharedPointerKind> Iterator for DescendantNodesIter<'a, T, P> {
    type Item = Edge<'a, T, P>;

    fn next(&mut self) -> Option<Self::Item> {
        let (path_segment, node_id) = self.children_stack.pop()?;
        let node = self.tree.get_node(node_id);
        self.push_children(node);
        Some(Edge { path_segment, node })
    }
}
