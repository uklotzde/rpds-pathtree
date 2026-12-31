// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

//! Immutable, path-addressable tree data structure.

mod edge;
pub use self::edge::{HalfEdge, HalfEdgeOwned, HalfEdgeTreeNode};

mod node;
pub use self::node::{DepthFirstDescendantsIter, InnerNode, LeafNode, Node, NodeValue};

mod path;
pub use self::path::{RootPath, SegmentedPath};

mod tree;
pub use self::tree::{
    AncestorTreeNodeIter, InsertSubtreeError, InsertedOrUpdated, LeafNodeConflict, MatchNodePath,
    MoveNodeError, NewNodeId, NodeMoved, NodePathMatched, NodePathResolved, PathTree,
    PathTreeTypes, SetChildError, SetValueError, SubtreeRemoved, TreeNode,
};

type HashMap<K, V> = rpds::HashTrieMapSync<K, V>;

#[cfg(test)]
mod tests;
