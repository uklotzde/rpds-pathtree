// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

//! Immutable, path-addressable tree data structure.
//!
//! Trees are generic over the kind of reference-counting pointer, adopting the strategy
//! of the [`rpds`] crate. By default they use [`Rc`](std::rc::Rc) and are confined to a
//! single thread. The feature `"sync"` adds `PathTreeSync` that uses atomic reference
//! counting and could be shared between threads.

#[cfg(feature = "sync")]
pub use archery::ArcTK;
pub use archery::{RcK, SharedPointer, SharedPointerKind};

mod edge;
pub use self::edge::Edge;

mod node;
pub use self::node::{NodeValue, NodeValueOf, TreeNode};

mod path;
pub use self::path::{RootPath, SegmentedPath};

mod tree;
pub use self::tree::{
    InsertSubtreeError, InsertedOrUpdated, LeafNodeConflict, MoveNodeError, NewNodeId, NodeMoved,
    NodePathResolved, PathTree, PathTreeTypes, RenameChildError, ReplaceSubtreeError,
    SetChildError, SetValueError, SubtreeRemoved, SubtreeReplaced,
};

#[cfg(feature = "sync")]
pub use self::tree::PathTreeSync;

type HashMap<K, V, P> = rpds::HashTrieMap<K, V, P>;

#[cfg(test)]
mod tests;
