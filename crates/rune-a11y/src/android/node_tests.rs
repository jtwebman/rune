//! Host-runnable snapshot tests for Android `AccessibilityNodeInfo` boolean flags and actions.

#![forbid(unsafe_code)]

use crate::geometry::Rect;
use crate::model::{Node, NodeId, TreeId, TreeInfo, TreeUpdate, UpdateKind};
use crate::roles::{Action, Role};
use crate::tree::A11yTree;

use super::node::{BOOL_PROP_METHODS, NodeInfoSnapshot, NodeWrapper};
use super::util::NodeIdMap;

fn bool_prop(snap: &NodeInfoSnapshot, method: &core::ffi::CStr) -> Option<bool> {
    BOOL_PROP_METHODS
        .iter()
        .zip(snap.bool_props)
        .find_map(|(name, value)| (*name == method).then_some(value))
}

#[test]
fn snapshot_sets_clickable_flag_matching_action_click() {
    let root_id = NodeId(0);
    let btn_id = NodeId(1);
    let disabled_click_id = NodeId(2);
    let disabled_plain_id = NodeId(3);
    let label_id = NodeId(4);
    let focusable_id = NodeId(5);
    let focused_id = NodeId(6);
    let slider_id = NodeId(7);
    let scroll_id = NodeId(8);

    let mut root = Node::new(Role::RootWebArea);
    root.set_children([
        btn_id,
        disabled_click_id,
        disabled_plain_id,
        label_id,
        focusable_id,
        focused_id,
        slider_id,
        scroll_id,
    ]);

    let mut btn = Node::new(Role::Button);
    btn.set_label("Save");
    btn.add_action(Action::Click);

    let mut disabled_click = Node::new(Role::Button);
    disabled_click.set_label("Disabled Clickable");
    disabled_click.set_disabled();
    disabled_click.add_action(Action::Click);

    let mut disabled_plain = Node::new(Role::Button);
    disabled_plain.set_label("Disabled Plain");
    disabled_plain.set_disabled();

    let mut label = Node::new(Role::Label);
    label.set_label("Static text");

    let mut focusable = Node::new(Role::Button);
    focusable.set_label("Focusable");
    focusable.add_action(Action::Focus);

    let mut focused = Node::new(Role::Button);
    focused.set_label("Focused");
    focused.add_action(Action::Focus);

    let mut slider = Node::new(Role::Slider);
    slider.set_label("Volume");
    slider.add_action(Action::Focus);
    slider.add_action(Action::Increment);
    slider.add_action(Action::Decrement);

    let mut scroll = Node::new(Role::ScrollView);
    scroll.add_action(Action::Focus);

    let update = TreeUpdate {
        nodes: vec![
            (root_id, root),
            (btn_id, btn),
            (disabled_click_id, disabled_click),
            (disabled_plain_id, disabled_plain),
            (label_id, label),
            (focusable_id, focusable),
            (focused_id, focused),
            (slider_id, slider),
            (scroll_id, scroll),
        ],
        tree: Some(TreeInfo::new(root_id)),
        tree_id: TreeId::ROOT,
        focus: focused_id,
        kind: UpdateKind::Full,
    };

    let tree = A11yTree::new(update, true);
    let mut id_map = NodeIdMap::default();
    let snapshot = |id: NodeId, map: &mut NodeIdMap| -> NodeInfoSnapshot {
        let node = tree.node_by_id(id).expect("node present");
        NodeWrapper(&node).snapshot_node_info(map)
    };

    let cases = [
        (btn_id, true, true, "enabled button with Action::Click"),
        (
            disabled_click_id,
            true,
            false,
            "disabled button still exposing Action::Click",
        ),
        (
            disabled_plain_id,
            false,
            false,
            "disabled button without Action::Click",
        ),
        (label_id, false, true, "plain static label"),
        (
            focusable_id,
            true,
            true,
            "unfocused focusable non-range node",
        ),
        (
            focused_id,
            false,
            true,
            "already-focused node without Action::Click",
        ),
        (slider_id, false, true, "focusable range control"),
        (
            scroll_id,
            false,
            true,
            "scroll view excluded from focusability",
        ),
    ];

    for (id, want_clickable, want_enabled, desc) in cases {
        let snap = snapshot(id, &mut id_map);
        assert_eq!(snap.add_click, want_clickable, "{desc}: add_click");
        assert_eq!(
            bool_prop(&snap, c"setClickable"),
            Some(want_clickable),
            "{desc}: setClickable"
        );
        assert_eq!(
            bool_prop(&snap, c"setEnabled"),
            Some(want_enabled),
            "{desc}: setEnabled"
        );
    }
}

#[test]
fn snapshot_bounds_stop_at_the_scroll_view_that_clips_them() {
    let [root_id, scroll_id, whole_id, cut_id, buffered_id] = [1, 2, 3, 4, 5].map(NodeId);
    let node = |role, rect: Rect| {
        let mut node = Node::new(role);
        node.set_bounds(rect);
        node
    };
    let mut root = node(Role::Window, Rect::new(0.0, 0.0, 100.0, 300.0));
    root.set_children(vec![scroll_id]);
    let mut scroll = node(Role::ScrollView, Rect::new(0.0, 50.0, 100.0, 200.0));
    scroll.set_clips_children();
    scroll.set_children(vec![whole_id, cut_id, buffered_id]);
    let button = |y0, y1| {
        let mut button = node(Role::Button, Rect::new(0.0, y0, 100.0, y1));
        button.set_label("Tile");
        button
    };
    let tree = A11yTree::new(
        TreeUpdate {
            nodes: vec![
                (root_id, root),
                (scroll_id, scroll),
                (whole_id, button(60.0, 160.0)),
                (cut_id, button(170.0, 270.0)),
                (buffered_id, button(280.0, 380.0)),
            ],
            tree: Some(TreeInfo::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: root_id,
            kind: UpdateKind::Full,
        },
        true,
    );
    let mut id_map = NodeIdMap::default();
    let mut bounds = |id| {
        let node = tree.node_by_id(id).expect("node present");
        NodeWrapper(&node).snapshot_node_info(&mut id_map).bounds.expect("bounds").0
    };
    assert_eq!(bounds(scroll_id), Rect::new(0.0, 50.0, 100.0, 200.0));
    assert_eq!(bounds(whole_id), Rect::new(0.0, 60.0, 100.0, 160.0));
    assert_eq!(bounds(cut_id), Rect::new(0.0, 170.0, 100.0, 200.0));
    assert!(bounds(buffered_id).is_empty());
}
