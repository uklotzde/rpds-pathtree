// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

/// Decomposition of a path into segments.
pub trait SegmentedPath<S: ?Sized + 'static> {
    /// Iterate over all path segments.
    ///
    /// The path is empty if it has no segments.
    fn segments(&self) -> impl Iterator<Item = &S>;
}

/// [`SegmentedPath`] that is anchored at the root.
///
/// Implementing this marker trait asserts that the [segments](SegmentedPath::segments)
/// of the path are relative to the root of the tree, i.e. the path is absolute.
/// The root path itself has no segments.
pub trait RootPath<S: ?Sized + 'static>: SegmentedPath<S> {}
