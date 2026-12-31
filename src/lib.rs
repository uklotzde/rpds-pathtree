// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

//! Immutable, path-addressable tree data structure.

mod edge;
pub use self::edge::Edge;

mod node;
pub use self::node::{NodeValue, NodeValueOf, TreeNode};

mod path;
pub use self::path::{RootPath, SegmentedPath};

mod tree;
pub use self::tree::{
    InsertSubtreeError, InsertedOrUpdated, LeafNodeConflict, MoveNodeError, NewNodeId, NodeMoved,
    NodePathResolved, PathTree, PathTreeTypes, SetChildError, SetValueError, SubtreeRemoved,
};

type HashMap<K, V> = rpds::HashTrieMapSync<K, V>;

#[cfg(test)]
mod tests;
