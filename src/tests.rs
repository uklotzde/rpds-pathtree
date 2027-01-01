// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::{
    assert_matches,
    borrow::Cow,
    hash::{Hash, Hasher},
    panic::{AssertUnwindSafe, catch_unwind},
};

use archery::{SharedPointer, SharedPointerKind};

use crate::{
    Edge, InsertSubtreeError, InsertedOrUpdated, LeafNodeConflict, MoveNodeError, NodeMoved,
    NodePathResolved, RenameChildError, ReplaceSubtreeError, RootPath, SegmentedPath,
    SetChildError, SetValueError, SubtreeRemoved, SubtreeReplaced,
};

/// A lazy path implementation for testing.
struct SlashPath<'a>(&'a str);

impl SlashPath<'_> {
    const ROOT: Self = Self("/");
}

impl RootPath<str> for SlashPath<'_> {}

impl SegmentedPath<str> for SlashPath<'_> {
    fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|segment| !segment.is_empty())
    }
}

#[test]
fn slash_path() {
    assert_eq!(0, SlashPath::ROOT.segments().count());
    assert_eq!(0, SlashPath("//").segments().count());
    assert_eq!(
        vec![" ", "\t", "\n"],
        SlashPath(" /\t/\n").segments().collect::<Vec<_>>()
    );
    for path in ["foo/bar", "/foo/bar", "foo/bar/", "//foo///bar"] {
        assert_eq!(
            vec!["foo", "bar"],
            SlashPath(path).segments().collect::<Vec<_>>(),
            "{path}"
        );
    }
}

#[derive(Debug, Clone, Default)]
struct NewNodeId {
    next_node_id: usize,
}

impl crate::NewNodeId<usize> for NewNodeId {
    fn new_node_id(&mut self) -> usize {
        let next_node_id = self.next_node_id;
        self.next_node_id = self.next_node_id.strict_add(1);
        next_node_id
    }
}

#[derive(Debug, Clone)]
struct PathTreeTypes;

impl crate::PathTreeTypes for PathTreeTypes {
    type NodeId = usize;
    type NewNodeId = NewNodeId;
    type PathSegmentOwned = Cow<'static, str>;
    type PathSegment = str;
    type InnerValue = isize;
    type LeafValue = usize;

    fn path_segment_to_owned(path_segment: &Self::PathSegment) -> Self::PathSegmentOwned {
        Cow::Owned(path_segment.to_owned())
    }
}

// Both kinds of pointers are covered by running the tests with and without "sync".
cfg_select! {
    feature = "sync" => { type PtrKind = crate::ArcTK; }
    _ => { type PtrKind = crate::RcK; }
}

type PathTree = crate::PathTree<PathTreeTypes, PtrKind>;
type TreeNode = crate::TreeNode<PathTreeTypes, PtrKind>;
type NodeValue = crate::NodeValueOf<PathTreeTypes>;

// <https://github.com/rust-lang/api-guidelines/issues/223#issuecomment-683346783>
#[cfg(feature = "sync")]
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    let _ = assert_send_sync::<crate::PathTreeSync<PathTreeTypes>>;
};

#[test]
fn new_uses_rc_by_default() {
    let path_tree: crate::PathTree<PathTreeTypes, crate::RcK> =
        crate::PathTree::new(Default::default(), NodeValue::Leaf(1));
    assert_eq!(Some(&1), path_tree.root_node().value().leaf());
}

#[cfg(feature = "sync")]
#[test]
fn share_snapshot_between_threads() {
    let mut path_tree =
        crate::PathTreeSync::<PathTreeTypes>::new_sync(Default::default(), NodeValue::Leaf(1));
    let snapshot = path_tree.clone();
    let thread = std::thread::spawn(move || snapshot.root_node().value().leaf().copied());
    path_tree
        .set_value(path_tree.root_node_id(), NodeValue::Leaf(2))
        .unwrap();
    assert_eq!(Some(1), thread.join().unwrap());
    assert_eq!(Some(&2), path_tree.root_node().value().leaf());
}

#[test]
fn single_leaf_node() {
    let mut path_tree = PathTree::new_with_ptr_kind(Default::default(), NodeValue::Leaf(23));
    assert_nodes(&path_tree, &[("/", NodeValue::Leaf(23))]);

    // Update the root node, which could be replaced by both leaf and inner nodes.
    for value in [
        NodeValue::Leaf(42),
        NodeValue::Inner(-1),
        NodeValue::Leaf(42),
    ] {
        insert_or_update(&mut path_tree, "/", value, 0).unwrap();
        assert_nodes(&path_tree, &[("/", value)]);
    }

    // Inserting a new leaf node with its parent should fail
    insert_or_update(&mut path_tree, "/foo/bar", NodeValue::Leaf(1), -2).unwrap_err();
    // Replacing the leaf node with a new inner node should succeed
    path_tree
        .insert_or_update_node_value(
            &SlashPath("/foo/bar"),
            NodeValue::Leaf(1),
            || -2, // Creates the parent node "/foo" with value -2
            |&leaf_value| leaf_value.try_into().ok(),
        )
        .unwrap();
    assert_nodes(
        &path_tree,
        &[
            ("/", NodeValue::Inner(42)),
            ("/foo", NodeValue::Inner(-2)),
            ("/foo/bar", NodeValue::Leaf(1)),
        ],
    );
}

#[test]
fn multiple_nodes() {
    let mut path_tree = PathTree::new_with_ptr_kind(Default::default(), NodeValue::Inner(-23));
    assert_nodes(&path_tree, &[("/", NodeValue::Inner(-23))]);

    // Insert a new leaf node with its parent
    insert_or_update(&mut path_tree, "/foo/bar", NodeValue::Leaf(1), -2).unwrap();
    assert_nodes(
        &path_tree,
        &[
            ("/", NodeValue::Inner(-23)),
            ("/foo", NodeValue::Inner(-2)),
            ("/foo/bar", NodeValue::Leaf(1)),
        ],
    );
    assert!(find_node(&path_tree, "/bar").is_none());
    assert!(find_node(&path_tree, "/foo/bar/baz").is_none());

    // Update the root (inner) node.
    insert_or_update(&mut path_tree, "/", NodeValue::Inner(-42), 0).unwrap();
    assert_nodes(
        &path_tree,
        &[
            ("/", NodeValue::Inner(-42)),
            ("/foo", NodeValue::Inner(-2)),
            ("/foo/bar", NodeValue::Leaf(1)),
        ],
    );

    // Inserting a new leaf node below a leaf node should fail.
    insert_or_update(&mut path_tree, "/foo/bar/baz", NodeValue::Leaf(3), 0).unwrap_err();
    // Replacing the leaf node with a new inner node should succeed.
    path_tree
        .insert_or_update_node_value(
            &SlashPath("/foo/bar/baz"),
            NodeValue::Leaf(3),
            || 0,
            |&leaf_value| leaf_value.try_into().ok().map(|v: isize| -v),
        )
        .unwrap();
    assert_nodes(
        &path_tree,
        &[
            ("/", NodeValue::Inner(-42)),
            ("/foo", NodeValue::Inner(-2)),
            ("/foo/bar", NodeValue::Inner(-1)),
            ("/foo/bar/baz", NodeValue::Leaf(3)),
        ],
    );

    for (path, path_segment, descendant_nodes_count) in [
        ("/foo/bar/baz", "baz", 0),
        ("/foo/bar", "bar", 1),
        ("/foo", "foo", 2),
    ] {
        // Remove the subtree.
        let mut path_tree = path_tree.clone();
        assert_eq!(4, path_tree.nodes_count().get(), "{path}");
        let node_id = find_node_id(&path_tree, path);
        assert_eq!(
            descendant_nodes_count,
            path_tree.descendant_nodes(node_id).count(),
            "{path}"
        );
        let SubtreeRemoved {
            parent_node_id: _,
            child_path_segment,
            removed_subtree,
        } = path_tree.remove_subtree(node_id).unwrap();
        assert_eq!(path_segment, child_path_segment.as_ref(), "{path}");
        let removed_nodes_count = 1 + descendant_nodes_count;
        assert_eq!(
            removed_nodes_count,
            removed_subtree.nodes_count().get(),
            "{path}"
        );
        assert_eq!(
            4 - removed_nodes_count,
            path_tree.nodes_count().get(),
            "{path}"
        );
    }

    {
        // The root node cannot be removed.
        let mut path_tree = path_tree.clone();
        assert_eq!(4, path_tree.nodes_count().get());
        assert!(path_tree.remove_subtree(path_tree.root_node_id()).is_none());
        assert_eq!(4, path_tree.nodes_count().get());
    }

    // Transforming an inner node with children into a leaf node should fail.
    insert_or_update(&mut path_tree, "/", NodeValue::Leaf(11), 0).unwrap_err();
    let root_node_id = path_tree.root_node_id();
    path_tree.retain_nodes(|node| node.id() == root_node_id);
    assert_nodes(&path_tree, &[("/", NodeValue::Inner(-42))]);
    // Transforming an inner node without children into a leaf node should succeed.
    insert_or_update(&mut path_tree, "/", NodeValue::Leaf(11), 0).unwrap();
    assert_nodes(&path_tree, &[("/", NodeValue::Leaf(11))]);
}

/// Verifies the outcome of resolving a path.
#[track_caller]
fn assert_resolved(
    resolved: &NodePathResolved<'_, PathTreeTypes, PtrKind>,
    expected_node: &SharedPointer<TreeNode, PtrKind>,
    expected_matched_segments: usize,
    expected_is_full: bool,
) {
    let NodePathResolved {
        node,
        matched_segments,
        is_full,
    } = resolved;
    assert!(SharedPointer::ptr_eq(expected_node, node));
    assert_eq!(expected_matched_segments, *matched_segments);
    assert_eq!(expected_is_full, *is_full);
}

#[test]
fn resolve_node_path() {
    let path_tree = new_tree_with_leaf_nodes(&[
        "/one/two/three/four/five",
        "/one/two/3/4/5",
        "/one/two/3/4/6",
    ]);

    for (path, resolved_path, matched_segments) in [
        // Full
        ("/", "/", 0),
        ("/one", "/one", 1),
        ("/one/two", "/one/two", 2),
        ("/one/two/three", "/one/two/three", 3),
        ("/one/two/3", "/one/two/3", 3),
        ("/one/two/3/4", "/one/two/3/4", 4),
        ("/one/two/three/four/five", "/one/two/three/four/five", 5),
        ("/one/two/3/4/5", "/one/two/3/4/5", 5),
        // Partial
        ("/foo", "/", 0),
        ("/one/two/foo", "/one/two", 2),
        ("/one/two/foo/four", "/one/two", 2),
        ("/one/two/3/4/5/6", "/one/two/3/4/5", 5),
    ] {
        let is_full = path == resolved_path;
        assert_resolved(
            &path_tree.resolve_node_path(&SlashPath(path)),
            find_node(&path_tree, resolved_path).unwrap(),
            matched_segments,
            is_full,
        );
        assert_eq!(is_full, find_node(&path_tree, path).is_some());
    }
}

/// Another root path type.
struct SegmentsPath(Vec<&'static str>);

impl SegmentedPath<str> for SegmentsPath {
    fn segments(&self) -> impl Iterator<Item = &str> {
        SegmentedPath::segments(self.0.as_slice())
    }
}

impl RootPath<str> for SegmentsPath {}

#[test]
fn resolve_node_path_with_other_root_path_type() {
    let path_tree = new_tree_with_leaf_nodes(&["/one/two/three"]);

    for (segments, resolved_path, matched_segments, is_full) in [
        (vec![], "/", 0, true),
        (vec!["one", "two", "three"], "/one/two/three", 3, true),
        (vec!["one", "foo"], "/one", 1, false),
    ] {
        assert_resolved(
            &path_tree.resolve_node_path(&SegmentsPath(segments)),
            find_node(&path_tree, resolved_path).unwrap(),
            matched_segments,
            is_full,
        );
    }
}

/// An unsized, relative path that only implements [`SegmentedPath`] but not [`RootPath`].
impl SegmentedPath<str> for [&str] {
    fn segments(&self) -> impl Iterator<Item = &str> {
        self.iter().copied()
    }
}

#[test]
fn insert_or_update_node_value_with_empty_path() {
    // All paths without segments refer to the root node.
    for path in ["", "/", "//"] {
        let mut path_tree = new_tree_with_leaf_nodes(&["/foo"]);
        path_tree
            .insert_or_update_node_value(
                &SlashPath(path),
                NodeValue::Inner(1),
                || unreachable!(),
                |_| None,
            )
            .unwrap();
        assert_eq!(Some(&1), path_tree.root_node().value().inner());
        assert_eq!(2, path_tree.nodes_count().get());
    }
}

#[test]
fn resolve_relative_node_path() {
    let path_tree = new_tree_with_leaf_nodes(&["/one/two/three", "/one/four"]);

    for (start_path, relative_path, resolved_path, matched_segments, is_full) in [
        // An empty path resolves to the start node itself.
        ("/", &[][..], "/", 0, true),
        ("/one", &[], "/one", 0, true),
        ("/one/four", &[], "/one/four", 0, true),
        // Matched segments are counted from the start node.
        ("/", &["one", "two", "three"], "/one/two/three", 3, true),
        ("/one", &["two", "three"], "/one/two/three", 2, true),
        ("/one", &["four"], "/one/four", 1, true),
        // Segments are only resolved downwards, never from the root.
        ("/one/two", &["one"], "/one/two", 0, false),
        ("/one", &["one", "two"], "/one", 0, false),
        // Segment mismatch.
        ("/one", &["two", "foo"], "/one/two", 1, false),
        ("/one", &["foo"], "/one", 0, false),
        // Path continues beyond a leaf node.
        ("/one/four", &["foo"], "/one/four", 0, false),
        ("/one/two", &["three", "foo"], "/one/two/three", 1, false),
    ] {
        let start_node_id = find_node_id(&path_tree, start_path);
        assert_resolved(
            &path_tree
                .resolve_relative_node_path(start_node_id, relative_path)
                .unwrap(),
            find_node(&path_tree, resolved_path).unwrap(),
            matched_segments,
            is_full,
        );
    }
}

#[test]
fn set_value() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar"]);
    let inner_node_id = find_node_id(&path_tree, "/foo");
    let leaf_node_id = find_node_id(&path_tree, "/foo/bar");

    // Update the leaf node value.
    path_tree
        .set_value(leaf_node_id, NodeValue::Leaf(2))
        .unwrap();
    assert_eq!(Some(&2), leaf_value(&path_tree, leaf_node_id));

    // Update the inner node value.
    path_tree
        .set_value(inner_node_id, NodeValue::Inner(-3))
        .unwrap();
    assert_eq!(Some(&-3), inner_value(&path_tree, inner_node_id));

    // Transform the leaf node into an inner node by updating its value.
    path_tree
        .set_value(leaf_node_id, NodeValue::Inner(-4))
        .unwrap();
    assert_eq!(Some(&-4), inner_value(&path_tree, leaf_node_id));

    // Transforming an inner node with children into a leaf node should fail.
    path_tree
        .set_value(inner_node_id, NodeValue::Leaf(4))
        .unwrap_err();
    assert_eq!(Some(&-3), inner_value(&path_tree, inner_node_id));

    // Transforming an inner node without children into a leaf node should succeed.
    path_tree.remove_subtree(leaf_node_id).unwrap();
    path_tree
        .set_value(inner_node_id, NodeValue::Leaf(4))
        .unwrap();
    assert_eq!(Some(&4), leaf_value(&path_tree, inner_node_id));
}

#[test]
fn set_child() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar"]);
    let root_id = path_tree.root_node_id();
    let foo_id = find_node_id(&path_tree, "/foo");
    let bar_id = find_node_id(&path_tree, "/foo/bar");

    // Insert a new child node.
    let inserted = path_tree
        .set_child(foo_id, "baz", NodeValue::Leaf(2))
        .unwrap();
    let other_id = find_node_id(&path_tree, "/foo/baz");
    assert_eq!(InsertedOrUpdated::Inserted(other_id), inserted);
    assert_eq!(other_id, inserted.node_id());
    assert_eq!(Some(&2), leaf_value(&path_tree, other_id));

    // Update existing child nodes, which retain their id and children.
    assert_eq!(
        InsertedOrUpdated::Updated(bar_id),
        path_tree
            .set_child(foo_id, "bar", NodeValue::Leaf(3))
            .unwrap()
    );
    assert_eq!(Some(&3), leaf_value(&path_tree, bar_id));
    assert_eq!(
        InsertedOrUpdated::Updated(foo_id),
        path_tree
            .set_child(root_id, "foo", NodeValue::Inner(-2))
            .unwrap()
    );
    assert_eq!(Some(&-2), inner_value(&path_tree, foo_id));
    assert_eq!(4, path_tree.nodes_count().get());

    // Inner nodes with children cannot be turned into leaf nodes.
    assert_matches!(
        path_tree.set_child(root_id, "foo", NodeValue::Leaf(4)),
        Err(SetChildError::ValueTypeMismatch {
            value: NodeValue::Leaf(4)
        })
    );
    // Leaf nodes have no children.
    let err = path_tree
        .set_child(bar_id, "x", NodeValue::Leaf(5))
        .unwrap_err();
    assert_matches!(
        err,
        SetChildError::LeafNodeConflict {
            leaf_node_id,
            value: _
        } if leaf_node_id == bar_id
    );
    assert_matches!(err.into_value(), NodeValue::Leaf(5));
    assert_eq!(4, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn ensure_inner_node() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar"]);
    let root_id = path_tree.root_node_id();
    let foo_id = find_node_id(&path_tree, "/foo");
    let bar_id = find_node_id(&path_tree, "/foo/bar");

    // Existing inner nodes remain unchanged.
    for (path, node_id) in [("/", root_id), ("/foo", foo_id)] {
        assert_eq!(
            Ok(node_id),
            path_tree.ensure_inner_node(&SlashPath(path), || unreachable!(), |_| unreachable!())
        );
    }

    // Conflicts with a leaf node, either at or along the path.
    for path in ["/foo/bar", "/foo/bar/x/y"] {
        assert_eq!(
            Err(LeafNodeConflict {
                leaf_node_id: bar_id
            }),
            path_tree.ensure_inner_node(&SlashPath(path), || unreachable!(), |_| None)
        );
    }
    assert_eq!(3, path_tree.nodes_count().get());

    // Convert the leaf node and create the missing nodes.
    let y_id = path_tree
        .ensure_inner_node(&SlashPath("/foo/bar/x/y"), || -2, |_| Some(-3))
        .unwrap();
    assert_eq!(y_id, find_node_id(&path_tree, "/foo/bar/x/y"));
    assert_eq!(Some(&-2), inner_value(&path_tree, y_id));
    assert_eq!(Some(&-3), inner_value(&path_tree, bar_id));
    assert_eq!(5, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn rename_node() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar/x", "/foo/baz/y"]);
    let foo_id = find_node_id(&path_tree, "/foo");
    let bar_id = find_node_id(&path_tree, "/foo/bar");
    let other_id = find_node_id(&path_tree, "/foo/baz");

    let NodeMoved { replaced_subtree } = path_tree.move_node(bar_id, foo_id, "bar2").unwrap();
    assert!(replaced_subtree.is_none());
    assert!(find_node(&path_tree, "/foo/bar").is_none());
    assert_eq!(bar_id, find_node_id(&path_tree, "/foo/bar2"));
    assert!(find_node(&path_tree, "/foo/bar2/x").is_some());
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // Renaming a node to its current name preserves the tree structure.
    let NodeMoved { replaced_subtree } = path_tree.move_node(bar_id, foo_id, "bar2").unwrap();
    assert!(replaced_subtree.is_none());
    assert_eq!(bar_id, find_node_id(&path_tree, "/foo/bar2"));
    assert!(find_node(&path_tree, "/foo/bar2/x").is_some());
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // Replace a sibling.
    let NodeMoved { replaced_subtree } = path_tree.move_node(bar_id, foo_id, "baz").unwrap();
    let replaced_subtree = replaced_subtree.unwrap();
    assert_eq!(other_id, replaced_subtree.root_node_id());
    assert!(find_node(&replaced_subtree, "/y").is_some());
    assert_all_nodes_reachable(&replaced_subtree);
    assert!(path_tree.lookup_node(other_id).is_none());
    assert_eq!(bar_id, find_node_id(&path_tree, "/foo/baz"));
    assert!(find_node(&path_tree, "/foo/baz/x").is_some());
    assert_eq!(4, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn rename_child() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar/x", "/foo/baz/y"]);
    let snapshot = path_tree.clone();
    let foo_id = find_node_id(&path_tree, "/foo");
    let bar_id = find_node_id(&path_tree, "/foo/bar");
    let other_id = find_node_id(&path_tree, "/foo/baz");

    // Rename to a vacant path segment and then to the same path segment again.
    for old_path_segment in ["bar", "bar2"] {
        let NodeMoved { replaced_subtree } = path_tree
            .rename_child(foo_id, old_path_segment, "bar2")
            .unwrap();
        assert!(replaced_subtree.is_none());
        assert!(find_node(&path_tree, "/foo/bar").is_none());
        assert_eq!(bar_id, find_node_id(&path_tree, "/foo/bar2"));
        assert!(find_node(&path_tree, "/foo/bar2/x").is_some());
        assert_eq!(6, path_tree.nodes_count().get());
        assert_all_nodes_reachable(&path_tree);
    }

    // Replace a sibling.
    let NodeMoved { replaced_subtree } = path_tree.rename_child(foo_id, "bar2", "baz").unwrap();
    let replaced_subtree = replaced_subtree.unwrap();
    assert_eq!(other_id, replaced_subtree.root_node_id());
    assert!(find_node(&replaced_subtree, "/y").is_some());
    assert_all_nodes_reachable(&replaced_subtree);
    assert_eq!(bar_id, find_node_id(&path_tree, "/foo/baz"));
    assert!(find_node(&path_tree, "/foo/baz/x").is_some());
    assert_eq!(4, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // The snapshot is not affected.
    assert_eq!(bar_id, find_node_id(&snapshot, "/foo/bar"));
    assert_eq!(other_id, find_node_id(&snapshot, "/foo/baz"));
    assert_all_nodes_reachable(&snapshot);
}

#[test]
fn rename_child_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/a/b", "/c", "/d"]);
    let root_id = path_tree.root_node_id();
    let [c_id, d_id] = ["/c", "/d"].map(|path| find_node_id(&path_tree, path));
    path_tree.remove_subtree(d_id).unwrap();
    let snapshot = path_tree.clone();

    for (parent_node_id, old_path_segment, expected_err) in [
        (d_id, "a", RenameChildError::ParentNotFound),
        (c_id, "a", RenameChildError::ParentIsLeaf),
        (root_id, "b", RenameChildError::ChildNotFound),
        (root_id, "d", RenameChildError::ChildNotFound),
    ] {
        // Both a vacant and an occupied path segment.
        for new_path_segment in ["x", "a"] {
            assert_eq!(
                expected_err,
                path_tree
                    .rename_child(parent_node_id, old_path_segment, new_path_segment)
                    .unwrap_err()
            );
            assert_unchanged(&path_tree, &snapshot);
        }
    }
}

#[derive(Debug, Clone)]
struct CaseInsensitive(&'static str);

impl PartialEq for CaseInsensitive {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(other.0)
    }
}

impl Eq for CaseInsensitive {}

impl Hash for CaseInsensitive {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_ascii_lowercase().hash(state);
    }
}

#[derive(Debug, Clone)]
struct CaseInsensitiveTypes;

impl crate::PathTreeTypes for CaseInsensitiveTypes {
    type NodeId = usize;
    type NewNodeId = NewNodeId;
    type PathSegmentOwned = CaseInsensitive;
    type PathSegment = CaseInsensitive;
    type InnerValue = ();
    type LeafValue = ();

    fn path_segment_to_owned(path_segment: &Self::PathSegment) -> Self::PathSegmentOwned {
        path_segment.clone()
    }
}

#[test]
fn rename_node_to_equal_path_segment() {
    let mut path_tree = crate::PathTree::<CaseInsensitiveTypes>::new(
        Default::default(),
        crate::NodeValue::Inner(()),
    );
    let root_id = path_tree.root_node_id();
    let node_id = path_tree
        .set_child(root_id, &CaseInsensitive("foo"), crate::NodeValue::Leaf(()))
        .unwrap()
        .node_id();

    let NodeMoved { replaced_subtree } = path_tree
        .move_node(node_id, root_id, &CaseInsensitive("Foo"))
        .unwrap();

    assert!(replaced_subtree.is_none());
    assert_eq!(2, path_tree.nodes_count().get());
    // Both the link to the parent and the link to the child are updated.
    let (path_segment, parent_node_id) = path_tree.lookup_node(node_id).unwrap().parent().unwrap();
    assert_eq!(("Foo", root_id), (path_segment.0, parent_node_id));
    assert_eq!(
        vec![("Foo", node_id)],
        path_tree
            .root_node()
            .children()
            .map(|(path_segment, node_id)| (path_segment.0, node_id))
            .collect::<Vec<_>>()
    );
}

#[test]
fn move_node_to_other_parent() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/a/b/c", "/d/e"]);
    let snapshot = path_tree.clone();
    let b_id = find_node_id(&path_tree, "/a/b");
    let c_id = find_node_id(&path_tree, "/a/b/c");
    let d_id = find_node_id(&path_tree, "/d");

    let NodeMoved { replaced_subtree } = path_tree.move_node(b_id, d_id, "x").unwrap();

    assert!(replaced_subtree.is_none());
    assert!(find_node(&path_tree, "/a/b").is_none());
    assert_eq!(b_id, find_node_id(&path_tree, "/d/x"));
    assert_eq!(c_id, find_node_id(&path_tree, "/d/x/c"));
    assert_eq!(
        vec!["c", "x", "d"],
        path_tree
            .ancestor_nodes(c_id)
            .map(|edge| edge.path_segment)
            .collect::<Vec<_>>()
    );
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // The snapshot is not affected.
    assert!(find_node(&snapshot, "/a/b/c").is_some());
    assert!(find_node(&snapshot, "/d/x").is_none());
    assert_all_nodes_reachable(&snapshot);
}

#[test]
fn move_node_replacing_its_ancestor() {
    for path in ["/a/b", "/a/b/c"] {
        let mut path_tree = new_tree_with_leaf_nodes(&["/a/b/c/d", "/a/e"]);
        let root_id = path_tree.root_node_id();
        let a_id = find_node_id(&path_tree, "/a");
        let node_id = find_node_id(&path_tree, path);

        let NodeMoved { replaced_subtree } = path_tree.move_node(node_id, root_id, "a").unwrap();

        let replaced_subtree = replaced_subtree.unwrap();
        assert_eq!(a_id, replaced_subtree.root_node_id());
        assert!(replaced_subtree.lookup_node(node_id).is_none());
        assert!(find_node(&replaced_subtree, "/e").is_some());
        assert_all_nodes_reachable(&replaced_subtree);
        assert_eq!(node_id, find_node_id(&path_tree, "/a"));
        assert_eq!(
            6,
            path_tree.nodes_count().get() + replaced_subtree.nodes_count().get()
        );
        assert_all_nodes_reachable(&path_tree);
    }
}

#[test]
fn move_node_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/a/b/c", "/d", "/e"]);
    let root_id = path_tree.root_node_id();
    let [a_id, b_id, c_id, d_id, e_id] =
        ["/a", "/a/b", "/a/b/c", "/d", "/e"].map(|path| find_node_id(&path_tree, path));
    path_tree.remove_subtree(e_id).unwrap();
    let snapshot = path_tree.clone();

    for (node_id, new_parent_node_id, expected_err) in [
        (e_id, root_id, MoveNodeError::NodeNotFound),
        (d_id, e_id, MoveNodeError::ParentNotFound),
        (a_id, d_id, MoveNodeError::ParentIsLeaf),
        (b_id, c_id, MoveNodeError::ParentIsLeaf),
        (root_id, a_id, MoveNodeError::RootNode),
        (a_id, a_id, MoveNodeError::OwnSubtree),
        (a_id, b_id, MoveNodeError::OwnSubtree),
    ] {
        assert_eq!(
            expected_err,
            path_tree
                .move_node(node_id, new_parent_node_id, "x")
                .unwrap_err()
        );
        assert_unchanged(&path_tree, &snapshot);
    }
}

/// Creates a tree with the given leaf nodes and all their (inner) parent nodes.
fn new_tree_with_leaf_nodes(leaf_paths: &[&str]) -> PathTree {
    let mut path_tree = PathTree::new_with_ptr_kind(Default::default(), NodeValue::Inner(-1));
    for (leaf_value, leaf_path) in leaf_paths.iter().enumerate() {
        insert_or_update(&mut path_tree, leaf_path, NodeValue::Leaf(leaf_value), -1).unwrap();
    }
    path_tree
}

/// Inserts or updates a node while rejecting leaf nodes along the path.
fn insert_or_update(
    path_tree: &mut PathTree,
    path: &str,
    value: NodeValue,
    new_inner_value: isize,
) -> Result<InsertedOrUpdated<usize>, SetChildError<PathTreeTypes>> {
    path_tree.insert_or_update_node_value(&SlashPath(path), value, || new_inner_value, |_| None)
}

fn find_node<'a>(
    path_tree: &'a PathTree,
    path: &str,
) -> Option<&'a SharedPointer<TreeNode, PtrKind>> {
    path_tree.find_node(&SlashPath(path))
}

fn find_node_id(path_tree: &PathTree, path: &str) -> usize {
    find_node(path_tree, path).unwrap().id()
}

fn inner_value(path_tree: &PathTree, node_id: usize) -> Option<&isize> {
    path_tree.lookup_node(node_id).unwrap().value().inner()
}

fn leaf_value(path_tree: &PathTree, node_id: usize) -> Option<&usize> {
    path_tree.lookup_node(node_id).unwrap().value().leaf()
}

/// Verifies that all nodes are reachable from the root node.
fn assert_all_nodes_reachable(path_tree: &PathTree) {
    assert_eq!(
        path_tree.nodes_count().get(),
        1 + path_tree.descendant_nodes(path_tree.root_node_id()).count()
    );
}

/// Verifies the paths and values of all nodes in the tree.
#[track_caller]
fn assert_nodes(path_tree: &PathTree, expected_nodes: &[(&str, NodeValue)]) {
    assert_eq!(expected_nodes.len(), path_tree.nodes_count().get());
    assert_all_nodes_reachable(path_tree);
    for (path, expected_value) in expected_nodes {
        let value = find_node(path_tree, path).unwrap().value();
        assert_eq!(expected_value.inner(), value.inner().copied(), "{path}");
        assert_eq!(expected_value.leaf(), value.leaf().copied(), "{path}");
    }
}

/// Verifies that the tree contains exactly the same nodes as the snapshot.
fn assert_unchanged<T: crate::PathTreeTypes, P: SharedPointerKind>(
    path_tree: &crate::PathTree<T, P>,
    snapshot: &crate::PathTree<T, P>,
) {
    assert_eq!(snapshot.nodes_count(), path_tree.nodes_count());
    assert!(snapshot.nodes().all(|node| path_tree.contains_node(node)));
}

#[test]
fn insert_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/bar"]);
    let subtree = new_tree_with_leaf_nodes(&["/a/b", "/c"]);

    let child_node_id = path_tree
        .insert_subtree(path_tree.root_node_id(), "foo", subtree)
        .unwrap();

    assert_eq!(child_node_id, find_node_id(&path_tree, "/foo"));
    assert_eq!(
        Some(&0),
        leaf_value(&path_tree, find_node_id(&path_tree, "/foo/a/b"))
    );
    assert_eq!(
        Some(&1),
        leaf_value(&path_tree, find_node_id(&path_tree, "/foo/c"))
    );
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn insert_clone_of_tree_as_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/a/b"]);
    let subtree = path_tree.clone();
    let a_id = find_node_id(&path_tree, "/a");

    path_tree.insert_subtree(a_id, "x", subtree).unwrap();

    assert_eq!(a_id, find_node_id(&path_tree, "/a"));
    assert!(find_node(&path_tree, "/a/b").is_some());
    assert!(find_node(&path_tree, "/a/x/a/b").is_some());
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn insert_subtree_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/x", "/bar"]);
    let root_id = path_tree.root_node_id();
    let foo_id = find_node_id(&path_tree, "/foo");
    let bar_id = find_node_id(&path_tree, "/bar");
    let snapshot = path_tree.clone();
    let subtree = new_tree_with_leaf_nodes(&["/y"]);

    // The subtree is returned on error and could be reused.
    let Err(InsertSubtreeError::ParentIsLeaf { subtree }) =
        path_tree.insert_subtree(bar_id, "a", subtree)
    else {
        panic!("parent is a leaf node");
    };
    let Err(InsertSubtreeError::ChildExists {
        child_node_id,
        subtree,
    }) = path_tree.insert_subtree(root_id, "foo", subtree)
    else {
        panic!("child exists");
    };
    assert_eq!(foo_id, child_node_id);
    assert_unchanged(&path_tree, &snapshot);

    // Replace the existing child node.
    path_tree.remove_subtree(foo_id).unwrap();
    path_tree.insert_subtree(root_id, "foo", subtree).unwrap();
    assert!(find_node(&path_tree, "/foo/x").is_none());
    assert!(find_node(&path_tree, "/foo/y").is_some());
    assert_eq!(4, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn replace_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/x/y", "/bar"]);
    let snapshot = path_tree.clone();
    let root_id = path_tree.root_node_id();
    let foo_id = find_node_id(&path_tree, "/foo");
    let y_id = find_node_id(&path_tree, "/foo/x/y");
    let subtree = new_tree_with_leaf_nodes(&["/a/b"]);

    // Insert at a vacant path segment.
    let SubtreeReplaced {
        child_node_id,
        replaced_subtree,
    } = path_tree
        .replace_subtree(root_id, "baz", subtree.clone())
        .unwrap();
    assert!(replaced_subtree.is_none());
    assert_eq!(child_node_id, find_node_id(&path_tree, "/baz"));
    assert!(find_node(&path_tree, "/baz/a/b").is_some());
    assert_eq!(8, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // Replace an inner node with children.
    let SubtreeReplaced {
        child_node_id,
        replaced_subtree,
    } = path_tree.replace_subtree(root_id, "foo", subtree).unwrap();
    let replaced_subtree = replaced_subtree.unwrap();
    assert_eq!(foo_id, replaced_subtree.root_node_id());
    assert_eq!(y_id, find_node_id(&replaced_subtree, "/x/y"));
    assert_eq!(3, replaced_subtree.nodes_count().get());
    assert_all_nodes_reachable(&replaced_subtree);
    assert_ne!(foo_id, child_node_id);
    assert_eq!(child_node_id, find_node_id(&path_tree, "/foo"));
    assert!(find_node(&path_tree, "/foo/a/b").is_some());
    assert!(find_node(&path_tree, "/foo/x").is_none());
    assert_eq!(8, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // Replace a leaf node with the subtree that has been replaced before.
    let SubtreeReplaced {
        child_node_id: _,
        replaced_subtree,
    } = path_tree
        .replace_subtree(root_id, "bar", replaced_subtree)
        .unwrap();
    assert_eq!(1, replaced_subtree.unwrap().nodes_count().get());
    assert!(find_node(&path_tree, "/bar/x/y").is_some());
    assert_eq!(10, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // The snapshot is not affected.
    assert_eq!(y_id, find_node_id(&snapshot, "/foo/x/y"));
    assert_eq!(5, snapshot.nodes_count().get());
    assert_all_nodes_reachable(&snapshot);
}

#[test]
fn replace_subtree_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo", "/bar"]);
    let foo_id = find_node_id(&path_tree, "/foo");
    let removed_id = find_node_id(&path_tree, "/bar");
    path_tree.remove_subtree(removed_id).unwrap();
    let snapshot = path_tree.clone();
    let subtree = new_tree_with_leaf_nodes(&["/y"]);
    let subtree_snapshot = subtree.clone();

    // The subtree is returned on error and could be reused.
    let Err(ReplaceSubtreeError::ParentNotFound { subtree }) =
        path_tree.replace_subtree(removed_id, "a", subtree)
    else {
        panic!("parent does not exist");
    };
    let Err(ReplaceSubtreeError::ParentIsLeaf { subtree }) =
        path_tree.replace_subtree(foo_id, "a", subtree)
    else {
        panic!("parent is a leaf node");
    };
    assert_unchanged(&subtree, &subtree_snapshot);
    assert_unchanged(&path_tree, &snapshot);
}

/// Generates the given ids in reverse order.
#[derive(Debug, Clone)]
struct PredefinedNodeIds(Vec<usize>);

impl crate::NewNodeId<usize> for PredefinedNodeIds {
    fn new_node_id(&mut self) -> usize {
        self.0.pop().unwrap()
    }
}

#[derive(Debug, Clone)]
struct PredefinedNodeIdTypes;

impl crate::PathTreeTypes for PredefinedNodeIdTypes {
    type NodeId = usize;
    type NewNodeId = PredefinedNodeIds;
    type PathSegmentOwned = String;
    type PathSegment = str;
    type InnerValue = ();
    type LeafValue = ();

    fn path_segment_to_owned(path_segment: &Self::PathSegment) -> Self::PathSegmentOwned {
        path_segment.to_owned()
    }
}

/// Creates a tree with the nodes "/" (id 0) and "/a" (id 1).
///
/// The given ids are generated for new nodes in reverse order.
fn new_tree_with_predefined_node_ids(
    mut new_node_ids: Vec<usize>,
) -> crate::PathTree<PredefinedNodeIdTypes> {
    new_node_ids.extend([1, 0]);
    let mut path_tree =
        crate::PathTree::new(PredefinedNodeIds(new_node_ids), crate::NodeValue::Inner(()));
    path_tree
        .set_child(0, "a", crate::NodeValue::Inner(()))
        .unwrap();
    path_tree
}

/// Verifies that an operation panics without modifying the tree.
fn assert_panics_unchanged<T: crate::PathTreeTypes>(
    path_tree: &mut crate::PathTree<T>,
    operation: impl FnOnce(&mut crate::PathTree<T>),
) {
    let snapshot = path_tree.clone();
    assert!(catch_unwind(AssertUnwindSafe(|| operation(path_tree))).is_err());
    assert_unchanged(path_tree, &snapshot);
}

#[test]
fn set_child_panics_if_new_node_id_is_in_use() {
    let mut path_tree = new_tree_with_predefined_node_ids(vec![0]);
    assert_panics_unchanged(&mut path_tree, |path_tree| {
        let _ = path_tree.set_child(1, "b", crate::NodeValue::Leaf(()));
    });
}

#[test]
fn insert_subtree_panics_if_new_node_ids_are_not_unique() {
    let subtree = new_tree_with_predefined_node_ids(vec![]);
    // Either an existing id or the same new id twice.
    for new_node_ids in [vec![0, 2], vec![2, 2]] {
        let mut path_tree = new_tree_with_predefined_node_ids(new_node_ids);
        let subtree = subtree.clone();
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            drop(path_tree.insert_subtree(1, "b", subtree));
        });
    }
}

#[test]
fn replace_subtree_panics_if_new_node_ids_are_not_unique() {
    let subtree = new_tree_with_predefined_node_ids(vec![]);
    // Either the id of the replaced node or the same new id twice.
    for new_node_ids in [vec![1, 2], vec![2, 2]] {
        let mut path_tree = new_tree_with_predefined_node_ids(new_node_ids);
        let subtree = subtree.clone();
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            drop(path_tree.replace_subtree(0, "a", subtree));
        });
    }
}

/// Violates the contract of `path_segment_to_owned()` for path segments that are
/// not lowercase.
#[derive(Debug, Clone)]
struct LowercasePathSegmentTypes;

impl crate::PathTreeTypes for LowercasePathSegmentTypes {
    type NodeId = usize;
    type NewNodeId = NewNodeId;
    type PathSegmentOwned = String;
    type PathSegment = str;
    type InnerValue = ();
    type LeafValue = ();

    fn path_segment_to_owned(path_segment: &Self::PathSegment) -> Self::PathSegmentOwned {
        path_segment.to_lowercase()
    }
}

/// Creates a tree with the nodes "/", "/foo", and "/foo/bar".
///
/// Returns the ids of "/foo" and "/foo/bar" together with the tree.
fn new_tree_with_lowercase_path_segments()
-> (crate::PathTree<LowercasePathSegmentTypes>, [usize; 2]) {
    let mut path_tree = crate::PathTree::new(Default::default(), crate::NodeValue::Inner(()));
    let foo_id = path_tree
        .ensure_inner_node(&SlashPath("/foo"), || (), |()| None)
        .unwrap();
    let bar_id = path_tree
        .set_child(foo_id, "bar", crate::NodeValue::Leaf(()))
        .unwrap()
        .node_id();
    (path_tree, [foo_id, bar_id])
}

#[test]
fn insert_child_node_panics_if_owned_path_segment_differs() {
    let (mut path_tree, _) = new_tree_with_lowercase_path_segments();
    let root_id = path_tree.root_node_id();

    // Both an occupied and a vacant path segment after the conversion.
    for path_segment in ["Foo", "Bar"] {
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            let _ = path_tree.set_child(root_id, path_segment, crate::NodeValue::Leaf(()));
        });
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            let _ = path_tree.ensure_inner_node(&SlashPath(path_segment), || (), |()| None);
        });
    }
}

#[test]
fn move_node_panics_if_owned_path_segment_differs() {
    let (mut path_tree, [foo_id, bar_id]) = new_tree_with_lowercase_path_segments();
    let root_id = path_tree.root_node_id();

    // Rename the node or move it to a different parent, where the path segment is
    // either vacant or occupied after the conversion.
    for (node_id, new_path_segment) in [(foo_id, "Baz"), (bar_id, "Baz"), (bar_id, "Foo")] {
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            drop(path_tree.move_node(node_id, root_id, new_path_segment));
        });
    }
}

#[test]
fn rename_child_panics_if_owned_path_segment_differs() {
    let (mut path_tree, _) = new_tree_with_lowercase_path_segments();
    let root_id = path_tree.root_node_id();

    assert_panics_unchanged(&mut path_tree, |path_tree| {
        drop(path_tree.rename_child(root_id, "foo", "Baz"));
    });
}

#[test]
fn insert_subtree_panics_if_owned_path_segment_differs() {
    let (mut path_tree, [foo_id, _]) = new_tree_with_lowercase_path_segments();
    let subtree = path_tree.clone();

    // Both an occupied and a vacant path segment after the conversion.
    for path_segment in ["Bar", "Baz"] {
        let subtree = subtree.clone();
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            drop(path_tree.insert_subtree(foo_id, path_segment, subtree));
        });
    }
}

#[test]
fn replace_subtree_panics_if_owned_path_segment_differs() {
    let (mut path_tree, [foo_id, _]) = new_tree_with_lowercase_path_segments();
    let subtree = path_tree.clone();

    // Both an occupied and a vacant path segment after the conversion.
    for path_segment in ["Bar", "Baz"] {
        let subtree = subtree.clone();
        assert_panics_unchanged(&mut path_tree, |path_tree| {
            drop(path_tree.replace_subtree(foo_id, path_segment, subtree));
        });
    }
}

#[test]
fn modify_tree_with_removed_node_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/baz"]);
    let removed_node_id = find_node_id(&path_tree, "/foo");
    path_tree.remove_subtree(removed_node_id).unwrap();

    assert!(path_tree.remove_subtree(removed_node_id).is_none());
    assert_matches!(
        path_tree.set_value(removed_node_id, NodeValue::Inner(1)),
        Err(SetValueError::NodeNotFound {
            value: NodeValue::Inner(1)
        })
    );
    assert_matches!(
        path_tree.set_child(removed_node_id, "a", NodeValue::Leaf(2)),
        Err(SetChildError::ParentNotFound {
            value: NodeValue::Leaf(2)
        })
    );
    assert_matches!(
        path_tree.insert_subtree(
            removed_node_id,
            "a",
            PathTree::new_with_ptr_kind(Default::default(), NodeValue::Leaf(3)),
        ),
        Err(InsertSubtreeError::ParentNotFound { subtree: _ })
    );

    assert_eq!(2, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn child_nodes() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar/x", "/foo/baz"]);
    let foo = SharedPointer::clone(find_node(&path_tree, "/foo").unwrap());

    let mut children = path_tree
        .child_nodes(foo.id())
        .map(|Edge { path_segment, node }| {
            assert_eq!(Some((path_segment, foo.id())), node.parent());
            assert_eq!(Some(node.id()), foo.find_child(path_segment));
            path_segment
        })
        .collect::<Vec<_>>();
    children.sort_unstable();
    assert_eq!(vec!["bar", "baz"], children);
    assert_eq!(2, foo.children().len());

    // Neither leaf nodes nor missing nodes have children.
    let leaf_node = find_node(&path_tree, "/foo/baz").unwrap();
    assert_eq!(0, leaf_node.children().len());
    assert_eq!(0, path_tree.child_nodes(leaf_node.id()).count());
    path_tree.remove_subtree(foo.id()).unwrap();
    assert_eq!(0, path_tree.child_nodes(foo.id()).count());
}

#[test]
fn descendant_nodes() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/baz"]);
    let removed_node_id = find_node_id(&path_tree, "/foo");
    assert_eq!(
        vec!["bar"],
        path_tree
            .descendant_nodes(removed_node_id)
            .map(|Edge { path_segment, node }| {
                assert!(SharedPointer::ptr_eq(
                    find_node(&path_tree, "/foo/bar").unwrap(),
                    node
                ));
                path_segment
            })
            .collect::<Vec<_>>()
    );
    path_tree.remove_subtree(removed_node_id).unwrap();

    assert_eq!(
        1,
        path_tree.descendant_nodes(path_tree.root_node_id()).count()
    );
    // Nodes that do not exist have no descendants.
    assert_eq!(0, path_tree.descendant_nodes(removed_node_id).count());
}

#[test]
fn count_descendants_of_deep_tree() {
    // Deep enough to overflow the stack when using recursion.
    const DEPTH: usize = 100_000;
    let path_tree = new_tree_with_leaf_nodes(&[&"/x".repeat(DEPTH)]);

    assert_eq!(1 + DEPTH, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn resolve_relative_node_path_from_outdated_node() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/foo/baz"]);
    let outdated_node = SharedPointer::clone(find_node(&path_tree, "/foo").unwrap());
    let renamed_node_id = find_node_id(&path_tree, "/foo/bar");
    let removed_node_id = find_node_id(&path_tree, "/foo/baz");
    path_tree
        .move_node(renamed_node_id, outdated_node.id(), "renamed")
        .unwrap();
    path_tree.remove_subtree(removed_node_id).unwrap();

    let resolve = |path_tree: &PathTree, path: &'static str| {
        path_tree
            .resolve_relative_node_path(outdated_node.id(), &SlashPath(path))
            .filter(|resolved| resolved.is_full)
            .map(|resolved| {
                assert!(path_tree.contains_node(resolved.node));
                resolved.node.id()
            })
    };
    assert_eq!(Some(outdated_node.id()), resolve(&path_tree, ""));
    assert_eq!(Some(renamed_node_id), resolve(&path_tree, "renamed"));
    assert_eq!(None, resolve(&path_tree, "bar"));
    assert_eq!(None, resolve(&path_tree, "baz"));

    // Nothing could be resolved if the start node does not exist.
    path_tree.remove_subtree(outdated_node.id()).unwrap();
    assert_eq!(None, resolve(&path_tree, ""));
    assert_eq!(None, resolve(&path_tree, "renamed"));
}

#[test]
fn ancestors_of_outdated_nodes() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar"]);
    let parent_node = SharedPointer::clone(find_node(&path_tree, "/foo").unwrap());
    let outdated_node = SharedPointer::clone(find_node(&path_tree, "/foo/bar").unwrap());
    path_tree
        .move_node(outdated_node.id(), parent_node.id(), "renamed")
        .unwrap();

    // The current path segment is returned.
    assert_eq!(
        vec!["renamed", "foo"],
        path_tree
            .ancestor_nodes(outdated_node.id())
            .map(|edge| edge.path_segment)
            .collect::<Vec<_>>()
    );
    assert_eq!(2, path_tree.ancestor_nodes(outdated_node.id()).count());

    // Nodes that do not exist have no ancestors, even if their former parent still exists.
    path_tree.remove_subtree(outdated_node.id()).unwrap();
    assert!(path_tree.lookup_node(parent_node.id()).is_some());
    assert_eq!(0, path_tree.ancestor_nodes(outdated_node.id()).count());
}

#[test]
fn modifying_tree_does_not_affect_snapshots() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/foo/baz"]);
    let snapshot = path_tree.clone();
    let foo = SharedPointer::clone(find_node(&path_tree, "/foo").unwrap());

    // Add, rename, graft, and remove children of "/foo".
    insert_or_update(&mut path_tree, "/foo/new/leaf", NodeValue::Leaf(1), -1).unwrap();
    let bar_id = find_node_id(&path_tree, "/foo/bar");
    path_tree.move_node(bar_id, foo.id(), "bar2").unwrap();
    path_tree.set_value(bar_id, NodeValue::Leaf(2)).unwrap();
    path_tree
        .insert_subtree(foo.id(), "sub", new_tree_with_leaf_nodes(&["/a/b"]))
        .unwrap();
    let other_id = find_node_id(&path_tree, "/foo/baz");
    path_tree.remove_subtree(other_id).unwrap();

    assert_all_nodes_reachable(&path_tree);
    assert!(find_node(&path_tree, "/foo/sub/a/b").is_some());
    assert!(!path_tree.contains_node(&foo));

    assert_all_nodes_reachable(&snapshot);
    assert_eq!(4, snapshot.nodes_count().get());
    assert!(snapshot.contains_node(&foo));
    assert_eq!(2, foo.children().len());
    assert!(find_node(&snapshot, "/foo/bar").is_some());
    assert!(find_node(&snapshot, "/foo/baz").is_some());
}
