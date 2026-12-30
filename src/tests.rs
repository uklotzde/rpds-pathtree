// SPDX-FileCopyrightText: The rpds-pathtree authors
// SPDX-License-Identifier: MPL-2.0

use std::{borrow::Cow, sync::Arc};

use crate::{
    InsertOrUpdateNodeValueError, MatchNodePath, NodeInsertedOrUpdated, NodePathMatched, RootPath,
    SegmentedPath, SubtreeRemoved, UpdateNodeValueError,
};

/// A lazy path implementation for testing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SlashPath<'a>(Cow<'a, str>);

impl SlashPath<'_> {
    const PATH_SEPARATOR: char = '/';

    const PATH_SEPARATOR_STR: &'static str = "/";

    const ROOT: Self = Self(Cow::Borrowed(Self::PATH_SEPARATOR_STR));

    fn as_str(&self) -> &str {
        self.0.as_ref()
    }

    fn segments(&self) -> impl Iterator<Item = &str> + '_ {
        self.as_str()
            .split_terminator(Self::PATH_SEPARATOR)
            .filter(|segment| !segment.is_empty())
    }

    fn parent_child_segments(&self) -> (impl Iterator<Item = &str> + '_, Option<&str>) {
        let (num_segments, child_segment) = self
            .segments()
            .fold((0, None), |(count, _), next| (count + 1, Some(next)));
        (
            Box::new(self.segments().take(num_segments.max(1) - 1)),
            child_segment,
        )
    }
}

impl<'a> SlashPath<'a> {
    const fn new(inner: Cow<'a, str>) -> Self {
        Self(inner)
    }
}

impl RootPath<str> for SlashPath<'_> {
    fn is_root(&self) -> bool {
        *self == Self::ROOT
    }
}

impl SegmentedPath<str> for SlashPath<'_> {
    fn segments(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(self.segments())
    }

    fn parent_child_segments(&self) -> (Box<dyn Iterator<Item = &str> + '_>, Option<&str>) {
        let (parent_segments, child_segment) = self.parent_child_segments();
        (Box::new(parent_segments), child_segment)
    }
}

#[test]
fn slash_path() {
    assert_eq!(0, SlashPath::ROOT.segments().count());
    assert_eq!(0, SlashPath::new(Cow::Borrowed("//")).segments().count());
    assert_eq!(
        vec![" ", "\t", "\n"],
        SlashPath::new(Cow::Borrowed(" /\t/\n"))
            .segments()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        vec!["foo", "bar"],
        SlashPath::new(Cow::Borrowed("foo/bar"))
            .segments()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        vec!["foo", "bar"],
        SlashPath::new(Cow::Borrowed("/foo/bar"))
            .segments()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        vec!["foo", "bar"],
        SlashPath::new(Cow::Borrowed("foo/bar/"))
            .segments()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        vec!["foo", "bar"],
        SlashPath::new(Cow::Borrowed("//foo///bar"))
            .segments()
            .collect::<Vec<_>>()
    );
}

#[derive(Debug, Clone, Default)]
struct NewNodeId {
    next_node_id: usize,
}

impl crate::NewNodeId<usize> for NewNodeId {
    fn new_node_id(&mut self) -> usize {
        let next_node_id = self.next_node_id;
        self.next_node_id = self.next_node_id.checked_add(1).unwrap();
        next_node_id
    }
}

#[derive(Debug, Clone, Default)]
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

type PathTree = crate::PathTree<PathTreeTypes>;
type NodeValue = crate::NodeValue<PathTreeTypes>;

// <https://github.com/rust-lang/api-guidelines/issues/223#issuecomment-683346783>
#[cfg(feature = "sync")]
const _: () = {
    const fn assert_send<T: Send>() {}
    let _ = assert_send::<PathTree>;
};

// <https://github.com/rust-lang/api-guidelines/issues/223#issuecomment-683346783>
#[cfg(feature = "sync")]
const _: () = {
    const fn assert_sync<T: Sync>() {}
    let _ = assert_sync::<PathTree>;
};

// Finds a node by a SlashPath with an arbitrary lifetime.
// TODO: This is not possible yet!
// fn find_tree_node<'a>(tree: &'a PathTree, path: &SlashPath<'_>) -> Option<&'a Arc<crate::TreeNode<PathTreeTypes>>> {
//     tree.find_node(path)
// }

#[test]
fn single_leaf_node() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Leaf(23));

    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&23), path_tree.root_node().node.leaf_value());

    // Update the root (leaf) node.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::ROOT,
                NodeValue::Leaf(42),
                &mut Default::default,
                |_| None
            )
            .is_ok()
    );
    // Replacing a leaf node with an inner node should succeed.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::ROOT,
                NodeValue::Inner(-1),
                &mut Default::default,
                |_| None
            )
            .is_ok()
    );
    // Restore the root (leaf) node.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::ROOT,
                NodeValue::Leaf(42),
                &mut Default::default,
                |_| None
            )
            .is_ok()
    );

    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&42), path_tree.root_node().node.leaf_value());

    // Inserting a new leaf node with its parent should fail
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar")),
                NodeValue::Leaf(1),
                &mut || -2, // Creates the parent node "/foo" with value -2
                |_| None
            )
            .is_err()
    );
    // Replacing the leaf node with a new inner node should succeed
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar")),
                NodeValue::Leaf(1),
                &mut || -2, // Creates the parent node "/foo" with value -2
                |&leaf_value| leaf_value.try_into().ok()
            )
            .is_ok()
    );

    assert_eq!(3, path_tree.nodes_count().get());
    assert_eq!(2, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&42), path_tree.root_node().node.inner_value());
    assert_eq!(
        Some(&-2),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap()
            .node
            .inner_value()
    );
    assert_eq!(
        Some(&1),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
            .unwrap()
            .node
            .leaf_value()
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn multiple_nodes() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-23));

    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-23), path_tree.root_node().node.inner_value());

    // Insert a new leaf node with its parent
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar")),
                NodeValue::Leaf(1),
                &mut || -2, // Creates the parent node "/foo" with value -2
                |_| None
            )
            .is_ok()
    );

    assert_eq!(3, path_tree.nodes_count().get());
    assert_eq!(2, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-23), path_tree.root_node().node.inner_value());
    assert_eq!(
        Some(&-2),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap()
            .node
            .inner_value()
    );
    assert_eq!(
        Some(&1),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
            .unwrap()
            .node
            .leaf_value()
    );
    assert!(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/bar")))
            .is_none()
    );
    assert!(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar/baz")))
            .is_none()
    );

    // Update the root (inner) node.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::ROOT,
                NodeValue::Inner(-42),
                &mut Default::default,
                |_| None
            )
            .is_ok()
    );

    assert_eq!(3, path_tree.nodes_count().get());
    assert_eq!(2, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-42), path_tree.root_node().node.inner_value());
    assert_eq!(
        Some(&-2),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap()
            .node
            .inner_value()
    );
    assert_eq!(
        Some(&1),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
            .unwrap()
            .node
            .leaf_value()
    );

    // Inserting a new leaf node below a leaf node should fail.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar/baz")),
                NodeValue::Leaf(3),
                &mut || 0,
                |_| None
            )
            .is_err()
    );
    // Replacing the leaf node with a new inner node should succeed.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar/baz")),
                NodeValue::Leaf(3),
                &mut || 0,
                |&leaf_value| leaf_value.try_into().ok().map(|v: isize| -v)
            )
            .is_ok()
    );

    assert_eq!(4, path_tree.nodes_count().get());
    assert_eq!(3, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-42), path_tree.root_node().node.inner_value());
    assert_eq!(
        Some(&-2),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap()
            .node
            .inner_value()
    );
    assert_eq!(
        Some(&-1),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
            .unwrap()
            .node
            .inner_value()
    );
    assert_eq!(
        Some(&3),
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar/baz")))
            .unwrap()
            .node
            .leaf_value()
    );

    {
        // Remove subtree "/foo/bar/baz".
        let mut path_tree = path_tree.clone();
        assert_eq!(4, path_tree.nodes_count().get());
        let node = path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar/baz")))
            .unwrap();
        let descendant_nodes_count = path_tree.descendant_nodes_count(node);
        assert_eq!(0, descendant_nodes_count);
        let SubtreeRemoved {
            parent_node: _,
            child_path_segment,
            removed_subtree,
        } = path_tree.remove_subtree_by_id(node.id).unwrap();
        debug_assert_eq!(child_path_segment.as_ref(), "baz");
        debug_assert_eq!(
            1 + descendant_nodes_count,
            removed_subtree.nodes_count().get()
        );
        assert_eq!(3, path_tree.nodes_count().get());
    }

    {
        // Remove subtree "/foo/bar".
        let mut path_tree = path_tree.clone();
        assert_eq!(4, path_tree.nodes_count().get());
        let node = path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
            .unwrap();
        let descendant_nodes_count = path_tree.descendant_nodes_count(node);
        assert_eq!(1, descendant_nodes_count);
        let SubtreeRemoved {
            parent_node: _,
            child_path_segment,
            removed_subtree,
        } = path_tree.remove_subtree_by_id(node.id).unwrap();
        debug_assert_eq!(child_path_segment.as_ref(), "bar");
        debug_assert_eq!(
            1 + descendant_nodes_count,
            removed_subtree.nodes_count().get()
        );
        assert_eq!(2, path_tree.nodes_count().get());
    }

    {
        // Remove subtree "/foo".
        let mut path_tree = path_tree.clone();
        assert_eq!(4, path_tree.nodes_count().get());
        let node = path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap();
        let descendant_nodes_count = path_tree.descendant_nodes_count(node);
        assert_eq!(2, descendant_nodes_count);
        let SubtreeRemoved {
            parent_node: _,
            child_path_segment,
            removed_subtree,
        } = path_tree.remove_subtree_by_id(node.id).unwrap();
        debug_assert_eq!(child_path_segment.as_ref(), "foo");
        debug_assert_eq!(
            1 + descendant_nodes_count,
            removed_subtree.nodes_count().get()
        );
        // Only the root node remains.
        assert_eq!(1, path_tree.nodes_count().get());
    }

    {
        // The root node cannot be removed.
        let mut path_tree = path_tree.clone();
        assert_eq!(4, path_tree.nodes_count().get());
        assert!(
            path_tree
                .remove_subtree_by_id(path_tree.root_node_id())
                .is_none()
        );
        assert_eq!(4, path_tree.nodes_count().get());
    }

    // Transforming an inner node with children into a leaf node should fail.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::ROOT,
                NodeValue::Leaf(11),
                &mut Default::default,
                |_| None
            )
            .is_err()
    );
    let root_node_id = path_tree.root_node_id();
    path_tree.retain_nodes(|node| node.id == root_node_id);
    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    // Transforming an inner node without children into a leaf node should succeed.
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::ROOT,
                NodeValue::Leaf(11),
                &mut Default::default,
                |_| None
            )
            .is_ok()
    );
    assert_eq!(Some(&11), path_tree.root_node().node.leaf_value());
}

#[test]
#[allow(clippy::too_many_lines)]
fn resolve_node_path() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(0));
    let mut new_inner_value = {
        let mut inner_value = 0;
        move || {
            inner_value -= 1;
            inner_value
        }
    };

    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Borrowed("/one/two/three/four/five")),
            NodeValue::Leaf(55),
            &mut new_inner_value,
            |_| None,
        )
        .unwrap();
    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Borrowed("/one/two/3/4/5")),
            NodeValue::Leaf(5),
            &mut new_inner_value,
            |_| None,
        )
        .unwrap();
    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Borrowed("/one/two/3/4/6")),
            NodeValue::Leaf(6),
            &mut new_inner_value,
            |_| None,
        )
        .unwrap();

    for match_node_path in [MatchNodePath::Full, MatchNodePath::PartialOrFull] {
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 0
            },
            path_tree
                .resolve_node_path(&SlashPath::new(Cow::Borrowed("/")), match_node_path)
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 1
            },
            path_tree
                .resolve_node_path(&SlashPath::new(Cow::Borrowed("/one")), match_node_path)
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 2
            },
            path_tree
                .resolve_node_path(&SlashPath::new(Cow::Borrowed("/one/two")), match_node_path)
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 3
            },
            path_tree
                .resolve_node_path(
                    &SlashPath::new(Cow::Borrowed("/one/two/three")),
                    match_node_path
                )
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 3
            },
            path_tree
                .resolve_node_path(
                    &SlashPath::new(Cow::Borrowed("/one/two/3")),
                    match_node_path
                )
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 4
            },
            path_tree
                .resolve_node_path(
                    &SlashPath::new(Cow::Borrowed("/one/two/three/four")),
                    match_node_path
                )
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 4
            },
            path_tree
                .resolve_node_path(
                    &SlashPath::new(Cow::Borrowed("/one/two/3/4")),
                    match_node_path
                )
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 5
            },
            path_tree
                .resolve_node_path(
                    &SlashPath::new(Cow::Borrowed("/one/two/three/four/five")),
                    match_node_path
                )
                .unwrap()
                .matched_path
        );
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 5
            },
            path_tree
                .resolve_node_path(
                    &SlashPath::new(Cow::Borrowed("/one/two/3/4/5")),
                    match_node_path
                )
                .unwrap()
                .matched_path
        );
    }

    assert!(
        path_tree
            .resolve_node_path(
                &SlashPath::new(Cow::Borrowed("/one/two/foo")),
                MatchNodePath::Full
            )
            .is_none()
    );
    assert_eq!(
        NodePathMatched::Partial {
            number_of_matched_segments: 2.try_into().unwrap()
        },
        path_tree
            .resolve_node_path(
                &SlashPath::new(Cow::Borrowed("/one/two/foo")),
                MatchNodePath::PartialOrFull
            )
            .unwrap()
            .matched_path
    );

    assert!(
        path_tree
            .resolve_node_path(
                &SlashPath::new(Cow::Borrowed("/one/two/foo/four")),
                MatchNodePath::Full
            )
            .is_none()
    );
    assert_eq!(
        NodePathMatched::Partial {
            number_of_matched_segments: 2.try_into().unwrap()
        },
        path_tree
            .resolve_node_path(
                &SlashPath::new(Cow::Borrowed("/one/two/foo/four")),
                MatchNodePath::PartialOrFull
            )
            .unwrap()
            .matched_path
    );
}

/// Another root path type that relies on the default implementation of [`RootPath::is_root()`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SegmentsPath(Vec<&'static str>);

impl SegmentedPath<str> for SegmentsPath {
    fn segments(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(self.0.iter().copied())
    }

    fn parent_child_segments(&self) -> (Box<dyn Iterator<Item = &str> + '_>, Option<&str>) {
        let (child, parents) = self
            .0
            .split_last()
            .map_or((None, &[][..]), |(child, parents)| (Some(*child), parents));
        (Box::new(parents.iter().copied()), child)
    }
}

impl RootPath<str> for SegmentsPath {}

#[test]
fn resolve_node_path_with_other_root_path_type() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(0));
    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Borrowed("/one/two/three")),
            NodeValue::Leaf(3),
            &mut || -1,
            |_| None,
        )
        .unwrap();

    let resolved = path_tree
        .resolve_node_path(&SegmentsPath(vec![]), MatchNodePath::Full)
        .unwrap();
    assert!(Arc::ptr_eq(path_tree.root_node(), resolved.node));
    assert_eq!(
        NodePathMatched::Full {
            number_of_segments: 0
        },
        resolved.matched_path
    );

    let resolved = path_tree
        .resolve_node_path(
            &SegmentsPath(vec!["one", "two", "three"]),
            MatchNodePath::Full,
        )
        .unwrap();
    assert_eq!(Some(&3), resolved.node.node.leaf_value());
    assert_eq!(
        NodePathMatched::Full {
            number_of_segments: 3
        },
        resolved.matched_path
    );
    assert!(Arc::ptr_eq(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/one/two/three")))
            .unwrap(),
        resolved.node
    ));

    assert!(
        path_tree
            .resolve_node_path(&SegmentsPath(vec!["one", "foo"]), MatchNodePath::Full)
            .is_none()
    );
    assert_eq!(
        NodePathMatched::Partial {
            number_of_matched_segments: 1.try_into().unwrap()
        },
        path_tree
            .resolve_node_path(
                &SegmentsPath(vec!["one", "foo"]),
                MatchNodePath::PartialOrFull
            )
            .unwrap()
            .matched_path
    );
}

/// An unsized, relative path that only implements [`SegmentedPath`] but not [`RootPath`].
impl SegmentedPath<str> for [&str] {
    fn segments(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(self.iter().map(|segment| -> &str { segment }))
    }

    fn parent_child_segments(&self) -> (Box<dyn Iterator<Item = &str> + '_>, Option<&str>) {
        let (child, parents) = self
            .split_last()
            .map_or((None, &[][..]), |(child, parents)| (Some(*child), parents));
        (
            Box::new(parents.iter().map(|segment| -> &str { segment })),
            child,
        )
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn resolve_relative_node_path() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(0));
    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Borrowed("/one/two/three")),
            NodeValue::Leaf(3),
            &mut || -1,
            |_| None,
        )
        .unwrap();
    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Borrowed("/one/four")),
            NodeValue::Leaf(4),
            &mut || -1,
            |_| None,
        )
        .unwrap();
    let find = |path: &'static str| {
        Arc::clone(
            path_tree
                .find_node(&SlashPath::new(Cow::Borrowed(path)))
                .unwrap(),
        )
    };
    let root = Arc::clone(path_tree.root_node());
    let one = find("/one");
    let two = find("/one/two");
    let three = find("/one/two/three");
    let four = find("/one/four");

    // An empty path resolves to the start node itself.
    for start_node in [&root, &one, &two, &three, &four] {
        let resolved = path_tree
            .resolve_relative_node_path(start_node, &[][..], MatchNodePath::Full)
            .unwrap();
        assert!(Arc::ptr_eq(start_node, resolved.node));
        assert_eq!(
            NodePathMatched::Full {
                number_of_segments: 0
            },
            resolved.matched_path
        );
    }

    // Starting at the root node is equivalent to resolve_node_path().
    let resolved = path_tree
        .resolve_relative_node_path(&root, &["one", "two", "three"][..], MatchNodePath::Full)
        .unwrap();
    assert!(Arc::ptr_eq(&three, resolved.node));
    assert_eq!(
        path_tree
            .resolve_node_path(
                &SlashPath::new(Cow::Borrowed("/one/two/three")),
                MatchNodePath::Full
            )
            .unwrap()
            .matched_path,
        resolved.matched_path
    );

    // Matched segments are counted from the start node.
    let resolved = path_tree
        .resolve_relative_node_path(&one, &["two", "three"][..], MatchNodePath::Full)
        .unwrap();
    assert!(Arc::ptr_eq(&three, resolved.node));
    assert_eq!(
        NodePathMatched::Full {
            number_of_segments: 2
        },
        resolved.matched_path
    );
    let resolved = path_tree
        .resolve_relative_node_path(&one, &["four"][..], MatchNodePath::PartialOrFull)
        .unwrap();
    assert!(Arc::ptr_eq(&four, resolved.node));
    assert_eq!(
        NodePathMatched::Full {
            number_of_segments: 1
        },
        resolved.matched_path
    );

    // Segments are only resolved downwards, never from the root.
    assert!(
        path_tree
            .resolve_relative_node_path(&two, &["one"][..], MatchNodePath::PartialOrFull)
            .is_none()
    );
    assert!(
        path_tree
            .resolve_relative_node_path(&one, &["one", "two"][..], MatchNodePath::Full)
            .is_none()
    );

    // Segment mismatch.
    assert!(
        path_tree
            .resolve_relative_node_path(&one, &["two", "foo"][..], MatchNodePath::Full)
            .is_none()
    );
    let resolved = path_tree
        .resolve_relative_node_path(&one, &["two", "foo"][..], MatchNodePath::PartialOrFull)
        .unwrap();
    assert!(Arc::ptr_eq(&two, resolved.node));
    assert_eq!(
        NodePathMatched::Partial {
            number_of_matched_segments: 1.try_into().unwrap()
        },
        resolved.matched_path
    );
    // A partial match requires at least one matched segment.
    assert!(
        path_tree
            .resolve_relative_node_path(&one, &["foo"][..], MatchNodePath::PartialOrFull)
            .is_none()
    );

    // Path continues beyond a leaf node.
    assert!(
        path_tree
            .resolve_relative_node_path(&four, &["foo"][..], MatchNodePath::PartialOrFull)
            .is_none()
    );
    assert!(
        path_tree
            .resolve_relative_node_path(&two, &["three", "foo"][..], MatchNodePath::Full)
            .is_none()
    );
    let resolved = path_tree
        .resolve_relative_node_path(&two, &["three", "foo"][..], MatchNodePath::PartialOrFull)
        .unwrap();
    assert!(Arc::ptr_eq(&three, resolved.node));
    assert_eq!(
        NodePathMatched::Partial {
            number_of_matched_segments: 1.try_into().unwrap()
        },
        resolved.matched_path
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn update_node_value() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-23));

    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-23), path_tree.root_node().node.inner_value());

    // Insert a new leaf node with its parent
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar")),
                NodeValue::Leaf(1),
                &mut || -2, // Creates the parent node "/foo" with value -2
                |_| None
            )
            .is_ok()
    );

    assert_eq!(3, path_tree.nodes_count().get());
    assert_eq!(2, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert!(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar/baz")))
            .is_none()
    );

    let inner_node_id = path_tree
        .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
        .unwrap()
        .id;
    let leaf_node_id = path_tree
        .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
        .unwrap()
        .id;

    // Update the leaf node value.
    assert_eq!(
        Some(&1),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .leaf_value()
    );
    assert!(
        path_tree
            .update_node_value(
                &Arc::clone(path_tree.lookup_node(leaf_node_id).unwrap()),
                NodeValue::Leaf(2),
            )
            .is_ok()
    );
    assert_eq!(
        Some(&2),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .leaf_value()
    );

    // Update the inner node value.
    assert_eq!(
        Some(&-2),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .inner_value()
    );
    assert!(
        path_tree
            .update_node_value(
                &Arc::clone(path_tree.lookup_node(inner_node_id).unwrap()),
                NodeValue::Inner(-3),
            )
            .is_ok()
    );
    assert_eq!(
        Some(&-3),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .inner_value()
    );

    // Transform the leaf node into an inner node by updating its value.
    assert_eq!(
        Some(&2),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .leaf_value()
    );
    assert!(
        path_tree
            .update_node_value(
                &Arc::clone(path_tree.lookup_node(leaf_node_id).unwrap()),
                NodeValue::Inner(-4),
            )
            .is_ok()
    );
    assert_eq!(
        Some(&-4),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .inner_value()
    );

    // Transforming an inner node with children into a leaf node should fail.
    assert!(
        path_tree
            .update_node_value(
                &Arc::clone(path_tree.lookup_node(inner_node_id).unwrap()),
                NodeValue::Leaf(4),
            )
            .is_err()
    );

    // Delete child of inner node.
    path_tree.remove_subtree_by_id(leaf_node_id).unwrap();

    // Transforming an inner node without children into a leaf node should succeed.
    assert_ne!(
        Some(&-4),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .inner_value()
    );
    assert!(
        path_tree
            .update_node_value(
                &Arc::clone(path_tree.lookup_node(inner_node_id).unwrap()),
                NodeValue::Leaf(4),
            )
            .is_ok()
    );
    assert_eq!(
        Some(&4),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .leaf_value()
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn insert_or_update_child_node_value_leaf() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-23));

    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-23), path_tree.root_node().node.inner_value());

    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar")),
                NodeValue::Leaf(2),
                &mut || -1, // Creates the parent node "/foo" with value -1
                |_| None
            )
            .is_ok()
    );
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/baz")),
                NodeValue::Leaf(3),
                &mut || unreachable!(),
                |_| None
            )
            .is_ok()
    );

    assert_eq!(4, path_tree.nodes_count().get());

    let leaf_node_id = path_tree
        .find_node(&SlashPath::new(Cow::Borrowed("/foo/bar")))
        .unwrap()
        .id;
    assert_eq!(
        Some(&2),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .leaf_value()
    );

    // Update the value and rename the leaf node.
    let parent_node = Arc::clone(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap(),
    );
    let NodeInsertedOrUpdated { node: _, parent } = path_tree
        .insert_or_update_child_node_value(&parent_node, "bar2", Some("bar"), NodeValue::Leaf(4))
        .unwrap();
    assert_eq!(4, path_tree.nodes_count().get());
    assert_eq!(
        Some(&4),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .leaf_value()
    );
    // No subtree has been removed.
    assert!(parent.as_ref().unwrap().removed_subtree.is_none());

    // Update the value and rename the leaf node again, replacing the node "/foo/baz".
    let replaced_node_path = SlashPath::new(Cow::Borrowed("/foo/baz"));
    let replaced_node_id = path_tree.find_node(&replaced_node_path).unwrap().id;
    let parent_node = Arc::clone(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap(),
    );
    let NodeInsertedOrUpdated { node: _, parent } = path_tree
        .insert_or_update_child_node_value(&parent_node, "baz", Some("bar2"), NodeValue::Leaf(5))
        .unwrap();
    assert_eq!(3, path_tree.nodes_count().get());
    assert_eq!(
        Some(&5),
        path_tree
            .lookup_node(leaf_node_id)
            .unwrap()
            .node
            .leaf_value()
    );
    assert_eq!(
        leaf_node_id,
        path_tree.find_node(&replaced_node_path).unwrap().id
    );
    // The replaced node becomes the root node of the removed subtree.
    assert!(path_tree.lookup_node(replaced_node_id).is_none());
    assert_eq!(
        1,
        parent
            .as_ref()
            .unwrap()
            .removed_subtree
            .as_ref()
            .unwrap()
            .nodes_count()
            .get()
    );
    assert_eq!(
        replaced_node_id,
        parent
            .as_ref()
            .unwrap()
            .removed_subtree
            .as_ref()
            .unwrap()
            .root_node_id()
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn insert_or_update_child_node_value_inner() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-23));

    assert_eq!(1, path_tree.nodes_count().get());
    assert_eq!(0, path_tree.descendant_nodes_count(path_tree.root_node()));
    assert_eq!(Some(&-23), path_tree.root_node().node.inner_value());

    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/inner")),
                NodeValue::Leaf(2),
                &mut || -1, // Creates the parent node "/foo" with value -1
                |_| None
            )
            .is_ok()
    );
    //
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/inner/leaf")),
                NodeValue::Leaf(42),
                &mut || unreachable!(),
                |value| {
                    // Transform the former leaf node into an inner node.
                    assert_eq!(2, *value);
                    Some(-2)
                }
            )
            .is_ok()
    );
    assert!(
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed("/foo/bar")),
                NodeValue::Leaf(3),
                &mut || unreachable!(),
                |_| None
            )
            .is_ok()
    );

    assert_eq!(5, path_tree.nodes_count().get());

    let inner_node_id = path_tree
        .find_node(&SlashPath::new(Cow::Borrowed("/foo/inner")))
        .unwrap()
        .id;
    assert_eq!(
        Some(&-2),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .inner_value()
    );

    // Update the value and rename the inner node.
    let parent_node = Arc::clone(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap(),
    );
    let NodeInsertedOrUpdated { node: _, parent } = path_tree
        .insert_or_update_child_node_value(
            &parent_node,
            "inner2",
            Some("inner"),
            NodeValue::Inner(-4),
        )
        .unwrap();
    assert_eq!(5, path_tree.nodes_count().get());
    assert_eq!(
        Some(&-4),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .inner_value()
    );
    // No subtree has been removed.
    assert!(parent.as_ref().unwrap().removed_subtree.is_none());

    // Update the value and rename the inner node again, replacing the node "/foo/bar".
    let replaced_node_path = SlashPath::new(Cow::Borrowed("/foo/bar"));
    let replaced_node_id = path_tree.find_node(&replaced_node_path).unwrap().id;
    let parent_node = Arc::clone(
        path_tree
            .find_node(&SlashPath::new(Cow::Borrowed("/foo")))
            .unwrap(),
    );
    let NodeInsertedOrUpdated { node: _, parent } = path_tree
        .insert_or_update_child_node_value(
            &parent_node,
            "bar",
            Some("inner2"),
            NodeValue::Inner(-5),
        )
        .unwrap();
    assert_eq!(4, path_tree.nodes_count().get());
    assert_eq!(
        Some(&-5),
        path_tree
            .lookup_node(inner_node_id)
            .unwrap()
            .node
            .inner_value()
    );
    assert_eq!(
        inner_node_id,
        path_tree.find_node(&replaced_node_path).unwrap().id
    );
    // The replaced node becomes the root node of the removed subtree.
    assert!(path_tree.lookup_node(replaced_node_id).is_none());
    assert_eq!(
        1,
        parent
            .as_ref()
            .unwrap()
            .removed_subtree
            .as_ref()
            .unwrap()
            .nodes_count()
            .get()
    );
    assert_eq!(
        replaced_node_id,
        parent
            .as_ref()
            .unwrap()
            .removed_subtree
            .as_ref()
            .unwrap()
            .root_node_id()
    );
}

/// Creates a tree with the given leaf nodes and all their (inner) parent nodes.
fn new_tree_with_leaf_nodes(leaf_paths: &[&'static str]) -> PathTree {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-1));
    for (leaf_value, leaf_path) in leaf_paths.iter().enumerate() {
        path_tree
            .insert_or_update_node_value(
                &SlashPath::new(Cow::Borrowed(leaf_path)),
                NodeValue::Leaf(leaf_value),
                &mut || -1,
                |_| None,
            )
            .unwrap();
    }
    path_tree
}

fn find_node<'a>(
    path_tree: &'a PathTree,
    path: &'static str,
) -> Option<&'a Arc<crate::TreeNode<PathTreeTypes>>> {
    path_tree.find_node(&SlashPath::new(Cow::Borrowed(path)))
}

/// Verifies that all nodes are reachable from the root node.
fn assert_all_nodes_reachable(path_tree: &PathTree) {
    assert_eq!(
        path_tree.nodes_count().get(),
        1 + path_tree.descendant_nodes(path_tree.root_node()).count()
    );
}

#[test]
fn insert_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/bar"]);
    let subtree = new_tree_with_leaf_nodes(&["/a/b", "/c"]);
    let root_node = Arc::clone(path_tree.root_node());

    let inserted = path_tree
        .insert_or_replace_subtree(&root_node, "foo", None, subtree)
        .unwrap();

    assert_eq!(
        inserted.child_node_id,
        find_node(&path_tree, "/foo").unwrap().id
    );
    assert!(Arc::ptr_eq(&inserted.parent.node, path_tree.root_node()));
    assert!(inserted.parent.removed_subtree.is_none());
    assert!(find_node(&path_tree, "/foo/a/b").is_some());
    assert!(find_node(&path_tree, "/foo/c").is_some());
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn replace_leaf_node_with_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo", "/bar"]);
    let subtree = new_tree_with_leaf_nodes(&["/a/b", "/c"]);
    let root_node = Arc::clone(path_tree.root_node());
    let replaced_node_id = find_node(&path_tree, "/foo").unwrap().id;

    let replaced = path_tree
        .insert_or_replace_subtree(&root_node, "foo", None, subtree)
        .unwrap();

    // The replaced node retains its id and the parent node remains unchanged.
    assert_eq!(replaced_node_id, replaced.child_node_id);
    assert!(Arc::ptr_eq(&replaced.parent.node, path_tree.root_node()));
    assert!(replaced.parent.removed_subtree.is_none());
    assert_eq!(
        Some(&-1),
        find_node(&path_tree, "/foo").unwrap().node.inner_value()
    );
    assert!(find_node(&path_tree, "/foo/a/b").is_some());
    assert!(find_node(&path_tree, "/foo/c").is_some());
    assert_eq!(6, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn replace_and_rename_leaf_node_with_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo", "/bar"]);
    let subtree = new_tree_with_leaf_nodes(&["/a"]);
    let root_node = Arc::clone(path_tree.root_node());
    let replaced_node_id = find_node(&path_tree, "/foo").unwrap().id;

    let replaced = path_tree
        .insert_or_replace_subtree(&root_node, "baz", Some("foo"), subtree)
        .unwrap();

    assert_eq!(replaced_node_id, replaced.child_node_id);
    assert!(replaced.parent.removed_subtree.is_none());
    assert!(find_node(&path_tree, "/foo").is_none());
    assert!(find_node(&path_tree, "/baz/a").is_some());
    assert_eq!(4, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn insert_child_node_with_missing_old_child_replaces_occupying_subtree() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/b/x/y", "/c"]);
    let root_node = Arc::clone(path_tree.root_node());
    let occupying_node_id = find_node(&path_tree, "/b").unwrap().id;

    // The old child node "/a" does not exist.
    let NodeInsertedOrUpdated { node, parent } = path_tree
        .insert_or_update_child_node_value(&root_node, "b", Some("a"), NodeValue::Leaf(42))
        .unwrap();

    assert_ne!(occupying_node_id, node.id);
    assert!(Arc::ptr_eq(&node, find_node(&path_tree, "/b").unwrap()));
    // The occupying node has been removed with all its descendants.
    let removed_subtree = parent.unwrap().removed_subtree.unwrap();
    assert_eq!(occupying_node_id, removed_subtree.root_node_id());
    assert_eq!(3, removed_subtree.nodes_count().get());
    assert!(find_node(&removed_subtree, "/x/y").is_some());
    assert_all_nodes_reachable(&removed_subtree);
    assert!(path_tree.lookup_node(occupying_node_id).is_none());
    assert_eq!(3, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn replace_inner_node_with_children_by_subtree_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/x/y", "/bar"]);
    let root_node = Arc::clone(path_tree.root_node());
    let nodes_before = path_tree.nodes().map(Arc::clone).collect::<Vec<_>>();

    for (child_path_segment, old_child_path_segment) in [
        ("foo", None),
        // Rename
        ("baz", Some("foo")),
        // Rename and replace another node
        ("bar", Some("foo")),
    ] {
        // Subtrees with an inner root node, with and without conflicting children,
        // and with a leaf root node.
        for subtree in [
            new_tree_with_leaf_nodes(&["/x"]),
            new_tree_with_leaf_nodes(&["/z"]),
            PathTree::new(Default::default(), NodeValue::Leaf(42)),
        ] {
            let err = path_tree
                .insert_or_replace_subtree(
                    &root_node,
                    child_path_segment,
                    old_child_path_segment,
                    subtree,
                )
                .unwrap_err();

            let InsertOrUpdateNodeValueError::PathConflict { conflict, value: _ } = err else {
                panic!("unexpected error: {err:?}");
            };
            assert!(Arc::ptr_eq(&root_node, &conflict.parent_node));
            assert_eq!("foo", conflict.child_path_segment);
            // The tree remains unchanged.
            assert_eq!(nodes_before.len(), path_tree.nodes_count().get());
            assert!(
                nodes_before
                    .iter()
                    .all(|node| path_tree.contains_node(node))
            );
        }
    }
}

#[test]
fn replace_inner_node_without_children_by_subtree() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-1));
    let root_node = Arc::clone(path_tree.root_node());
    path_tree
        .insert_or_update_child_node_value(&root_node, "foo", None, NodeValue::Inner(-2))
        .unwrap();
    let root_node = Arc::clone(path_tree.root_node());

    path_tree
        .insert_or_replace_subtree(&root_node, "foo", None, new_tree_with_leaf_nodes(&["/x/y"]))
        .unwrap();

    assert!(find_node(&path_tree, "/foo/x/y").is_some());
    assert_eq!(4, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn modify_tree_with_outdated_nodes() {
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-1));
    let outdated_root_node = Arc::clone(path_tree.root_node());

    path_tree
        .insert_or_update_child_node_value(&outdated_root_node, "a", None, NodeValue::Leaf(1))
        .unwrap();
    assert!(!path_tree.contains_node(&outdated_root_node));
    path_tree
        .insert_or_update_child_node_value(&outdated_root_node, "b", None, NodeValue::Leaf(2))
        .unwrap();
    path_tree
        .insert_or_replace_subtree(
            &outdated_root_node,
            "c",
            None,
            new_tree_with_leaf_nodes(&["/x"]),
        )
        .unwrap();
    path_tree
        .update_node_value(&outdated_root_node, NodeValue::Inner(-2))
        .unwrap();

    assert_eq!(Some(&-2), path_tree.root_node().node.inner_value());
    for path in ["/a", "/b", "/c/x"] {
        assert!(find_node(&path_tree, path).is_some());
    }
    assert_eq!(5, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);

    // The children of the current node must be considered, not those of the outdated node.
    assert!(matches!(
        path_tree.update_node_value(&outdated_root_node, NodeValue::Leaf(3)),
        Err(UpdateNodeValueError::ValueTypeMismatch {
            value: NodeValue::Leaf(3)
        })
    ));
    let outdated_child_node = Arc::clone(find_node(&path_tree, "/c").unwrap());
    path_tree
        .insert_or_update_child_node_value(&outdated_child_node, "y", None, NodeValue::Leaf(4))
        .unwrap();
    assert!(
        path_tree
            .insert_or_replace_subtree(
                &outdated_root_node,
                "c",
                None,
                new_tree_with_leaf_nodes(&["/z"]),
            )
            .is_err()
    );
}

#[test]
fn modify_tree_with_removed_node_fails() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/baz"]);
    let removed_node = Arc::clone(find_node(&path_tree, "/foo").unwrap());
    path_tree.remove_subtree_by_id(removed_node.id).unwrap();

    assert!(matches!(
        path_tree.update_node_value(&removed_node, NodeValue::Inner(1)),
        Err(UpdateNodeValueError::NodeNotFound {
            value: NodeValue::Inner(1)
        })
    ));
    assert!(matches!(
        path_tree.insert_or_update_child_node_value(&removed_node, "a", None, NodeValue::Leaf(2)),
        Err(InsertOrUpdateNodeValueError::NodeNotFound {
            value: NodeValue::Leaf(2)
        })
    ));
    assert!(matches!(
        path_tree.insert_or_replace_subtree(
            &removed_node,
            "a",
            None,
            PathTree::new(Default::default(), NodeValue::Leaf(3)),
        ),
        Err(InsertOrUpdateNodeValueError::NodeNotFound {
            value: NodeValue::Leaf(3)
        })
    ));

    assert_eq!(2, path_tree.nodes_count().get());
    assert_all_nodes_reachable(&path_tree);
}

#[test]
fn descendants_of_outdated_nodes() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/baz"]);
    let outdated_root_node = Arc::clone(path_tree.root_node());
    let removed_node = Arc::clone(find_node(&path_tree, "/foo").unwrap());
    path_tree.remove_subtree_by_id(removed_node.id).unwrap();

    // The descendants of the current node are returned.
    let remaining_node_id = find_node(&path_tree, "/baz").unwrap().id;
    assert_eq!(
        vec![remaining_node_id],
        path_tree
            .descendant_nodes(&outdated_root_node)
            .map(|edge| edge.node_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(1, path_tree.descendant_nodes_count(&outdated_root_node));

    // Nodes that do not exist have no descendants.
    assert_eq!(0, path_tree.descendant_nodes(&removed_node).count());
    assert_eq!(0, path_tree.descendant_nodes_count(&removed_node));

    // Missing children of an outdated inner node are not counted.
    let crate::Node::Inner(outdated_inner_node) = &outdated_root_node.node else {
        unreachable!();
    };
    assert_eq!(2, outdated_inner_node.children_count());
    assert_eq!(1, outdated_inner_node.descendants_count(&path_tree));
}

#[test]
fn count_descendants_of_deep_tree() {
    // Deep enough to overflow the stack when using recursion.
    const DEPTH: usize = 100_000;
    let mut path_tree = PathTree::new(Default::default(), NodeValue::Inner(-1));
    path_tree
        .insert_or_update_node_value(
            &SlashPath::new(Cow::Owned("/x".repeat(DEPTH))),
            NodeValue::Leaf(1),
            &mut || -1,
            |_| None,
        )
        .unwrap();

    assert_eq!(
        DEPTH,
        path_tree.descendant_nodes_count(path_tree.root_node())
    );
    assert_eq!(1 + DEPTH, path_tree.nodes_count().get());
}

#[test]
fn resolve_relative_node_path_from_outdated_node() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar", "/foo/baz"]);
    let outdated_node = Arc::clone(find_node(&path_tree, "/foo").unwrap());
    let renamed_node_id = find_node(&path_tree, "/foo/bar").unwrap().id;
    let removed_node_id = find_node(&path_tree, "/foo/baz").unwrap().id;
    path_tree
        .insert_or_update_child_node_value(
            &outdated_node,
            "renamed",
            Some("bar"),
            NodeValue::Leaf(1),
        )
        .unwrap();
    path_tree.remove_subtree_by_id(removed_node_id).unwrap();

    let resolve = |path_tree: &PathTree, path: &'static str| {
        path_tree
            .resolve_relative_node_path(
                &outdated_node,
                &SlashPath::new(Cow::Borrowed(path)),
                MatchNodePath::Full,
            )
            .map(|resolved| {
                assert!(path_tree.contains_node(resolved.node));
                resolved.node.id
            })
    };
    assert_eq!(Some(outdated_node.id), resolve(&path_tree, ""));
    assert_eq!(Some(renamed_node_id), resolve(&path_tree, "renamed"));
    assert_eq!(None, resolve(&path_tree, "bar"));
    assert_eq!(None, resolve(&path_tree, "baz"));

    // Nothing could be resolved if the start node does not exist.
    path_tree.remove_subtree_by_id(outdated_node.id).unwrap();
    assert_eq!(None, resolve(&path_tree, ""));
    assert_eq!(None, resolve(&path_tree, "renamed"));
}

#[test]
fn ancestors_of_outdated_nodes() {
    let mut path_tree = new_tree_with_leaf_nodes(&["/foo/bar"]);
    let parent_node = Arc::clone(find_node(&path_tree, "/foo").unwrap());
    let outdated_node = Arc::clone(find_node(&path_tree, "/foo/bar").unwrap());
    path_tree
        .insert_or_update_child_node_value(&parent_node, "renamed", Some("bar"), NodeValue::Leaf(1))
        .unwrap();

    // The current path segment is returned.
    assert_eq!(
        vec!["renamed", "foo"],
        path_tree
            .ancestor_nodes(&outdated_node)
            .map(|edge| edge.path_segment)
            .collect::<Vec<_>>()
    );
    assert_eq!(2, path_tree.ancestor_nodes_count(&outdated_node));

    // Nodes that do not exist have no ancestors, even if their former parent still exists.
    path_tree.remove_subtree_by_id(outdated_node.id).unwrap();
    assert!(path_tree.lookup_node(parent_node.id).is_some());
    assert_eq!(0, path_tree.ancestor_nodes(&outdated_node).count());
    assert_eq!(0, path_tree.ancestor_nodes_count(&outdated_node));
}
