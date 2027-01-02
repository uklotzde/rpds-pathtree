<!-- SPDX-FileCopyrightText: The rpds-pathtree authors -->
<!-- SPDX-License-Identifier: MPL-2.0 -->

# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Changes before 0.15.0 are only documented by the Git history.

## [Unreleased]

## [0.15.2] - 2027-01-02

This release only improves the documentation.

## [0.15.1] - 2027-01-01

### Added

- `PathTree::rename_child()` for renaming a child node that is identified by its parent node and its
  current path segment.
- `PathTree::replace_subtree()` for inserting a subtree that replaces an existing child node. The
  replaced subtree is returned.

## [0.15.0] - 2026-12-31

This release re-designs the public API. Most code that uses this crate needs to be adapted.

### Added

- `PathTreeSync` and `PathTree::new_sync()` for trees that could be shared between threads. Requires
  the feature `"sync"`.
- `PathTree::new_with_ptr_kind()` for code that is generic over the kind of reference-counting
  pointer.
- `PathTree::move_node()` for renaming a node or moving it to a different parent. All node ids are
  retained.
- `PathTree::ensure_inner_node()` for creating all missing nodes along a path.
- `PathTree::child_nodes()` for iterating over the children of a node.

### Changed

- **Breaking**: `PathTree` uses `Rc` instead of `Arc` and is confined to a single thread. The
  feature `"sync"` no longer affects `PathTree`. Use `PathTreeSync` instead.
- **Breaking**: Methods accept node ids instead of references to nodes. Methods that modify the tree
  no longer return nodes, but only their ids where needed.
- **Breaking**: Inserting, updating, and renaming child nodes are now separate operations:
  - `insert_or_update_child_node_value()` has been replaced by `set_child()` and `move_node()`.
  - `update_node_value()` has been renamed to `set_value()`.
  - `insert_or_replace_subtree()` has been replaced by `insert_subtree()`, which fails if the child
    node already exists.
  - `remove_subtree_by_id()` has been renamed to `remove_subtree()`.
- **Breaking**: Each operation returns its own error type: `SetValueError`, `SetChildError`,
  `MoveNodeError`, `InsertSubtreeError`, or `LeafNodeConflict`.
- **Breaking**: `resolve_node_path()` and `resolve_relative_node_path()` always resolve the longest
  matching prefix of a path. `NodePathResolved::is_full` tells if the entire path matched.
- **Breaking**: The fields of `TreeNode` are private. Use the methods `id()`, `parent()`, `value()`,
  `children()`, and `find_child()` instead.
- **Breaking**: `NodeValue` is generic over the inner and leaf value types. `NodeValueOf<T>` is the
  corresponding type for a `PathTree<T>`.
- **Breaking**: Iterators over ancestors and descendants return the new type `Edge`, which replaces
  `HalfEdge`, `HalfEdgeOwned`, and `HalfEdgeTreeNode`.
- **Breaking**: `SegmentedPath` only requires `segments()`, which returns an unboxed iterator.
  `RootPath` is a marker trait without methods.
- `PathTreeTypes` no longer requires `Default`.
- Improved the performance of inserting, removing, and retaining nodes.
- Increased the minimum supported Rust version (MSRV) from 1.89 to 1.100.

### Removed

- **Breaking**: The trait `PathSegment`. Path segments only need to implement standard traits.
- **Breaking**: The types `Node`, `InnerNode`, `LeafNode`, `MatchNodePath`, and `NodePathMatched`,
  and the iterator types `AncestorTreeNodeIter` and `DepthFirstDescendantsIter`.
- **Breaking**: `ancestor_nodes_count()` and `descendant_nodes_count()`. Use `count()` on the
  corresponding iterator instead.

### Fixed

- Passing an outdated node silently reverted changes, returned wrong results, or panicked.
- Replacing an existing node with a subtree panicked.
- Replacing a node that has children with a subtree mixed the children of both.
- Renaming a missing node to an occupied path segment left unreachable nodes behind.
- Counting the descendants in very deep trees caused a stack overflow.
- Generating a node id that is already in use silently corrupted the tree in release builds. This
  now panics before any affected node is inserted.
- Returning a different path segment from `PathTreeTypes::path_segment_to_owned()`, e.g. by
  normalizing it, silently corrupted the tree. This now panics before any affected node is inserted
  or moved.

[Unreleased]: https://github.com/uklotzde/rpds-pathtree/compare/v0.15.2...HEAD
[0.15.2]: https://github.com/uklotzde/rpds-pathtree/compare/v0.15.1...v0.15.2
[0.15.1]: https://github.com/uklotzde/rpds-pathtree/compare/v0.15.0...v0.15.1
[0.15.0]: https://github.com/uklotzde/rpds-pathtree/compare/v0.14.0...v0.15.0
