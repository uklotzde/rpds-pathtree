// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::sync::Arc;

use crate::{PathTreeTypes, TreeNode};

/// Edge between a parent and a child node.
///
/// Returned when visiting nodes in the tree.
#[derive(Debug, Clone)]
pub struct Edge<'a, T: PathTreeTypes> {
    /// Path segment from the parent to the child node.
    pub path_segment: &'a T::PathSegment,

    /// The visited node.
    ///
    /// Either the child node when descending or the parent node when ascending.
    pub node: &'a Arc<TreeNode<T>>,
}

/// Link from a child to its parent node.
#[derive(Debug, Clone)]
pub(crate) struct ParentLink<T: PathTreeTypes> {
    /// Path segment from the parent to the child node.
    pub(crate) path_segment: T::PathSegmentOwned,

    /// The id of the parent node.
    pub(crate) node_id: T::NodeId,
}
