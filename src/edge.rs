// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::borrow::Borrow as _;

use archery::{RcK, SharedPointer, SharedPointerKind};

use crate::{PathTreeTypes, TreeNode};

/// Edge between a parent and a child node.
///
/// Returned when visiting nodes in the tree.
#[derive(Debug)]
pub struct Edge<'a, T: PathTreeTypes, P: SharedPointerKind = RcK> {
    /// Path segment from the parent to the child node.
    pub path_segment: &'a T::PathSegment,

    /// The visited node.
    ///
    /// Either the child node when descending or the parent node when ascending.
    pub node: &'a SharedPointer<TreeNode<T, P>, P>,
}

// Not derived to avoid the bound `P: Clone`.
impl<T: PathTreeTypes, P: SharedPointerKind> Clone for Edge<'_, T, P> {
    fn clone(&self) -> Self {
        let Self { path_segment, node } = self;
        Self { path_segment, node }
    }
}

/// Link from a child to its parent node.
#[derive(Debug, Clone)]
pub(crate) struct ParentLink<T: PathTreeTypes> {
    /// Path segment from the parent to the child node.
    pub(crate) path_segment: T::PathSegmentOwned,

    /// The id of the parent node.
    pub(crate) node_id: T::NodeId,
}

impl<T: PathTreeTypes> ParentLink<T> {
    /// Create a new link from a borrowed path segment.
    ///
    /// Must be invoked before modifying the tree, because it could panic.
    ///
    /// # Panics
    ///
    /// Panics if the owned path segment is not equal to the borrowed path segment.
    /// Continuing could replace the link to an existing child node and corrupt the
    /// tree, because only the borrowed path segment has been checked for being vacant.
    pub(crate) fn new(node_id: T::NodeId, path_segment: &T::PathSegment) -> Self {
        let path_segment_owned = T::path_segment_to_owned(path_segment);
        assert!(
            path_segment_owned.borrow() == path_segment,
            "owned path segment {path_segment_owned:?} differs from {path_segment:?}"
        );
        Self {
            path_segment: path_segment_owned,
            node_id,
        }
    }
}
