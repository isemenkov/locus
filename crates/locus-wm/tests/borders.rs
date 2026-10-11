#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{
    Scenario, animations, configure, configures, output_id, pad_def, pad_name, prop, rect, rule,
    rules,
};
use locus_core::{Action, WindowId};
use locus_rules::{RuleEffects, RuleSet};
use locus_wm::{SceneItem, SceneKind, WmConfig};

fn bordered(width: f64) -> Scenario {
    let config = WmConfig {
        border_width: width,
        default_width: prop(0.5),
        ..WmConfig::default()
    };
    let mut s = Scenario::new(&config, RuleSet::empty());
    s.output(1600.0, 1000.0);
    s
}

fn item(s: &Scenario, window: WindowId) -> SceneItem {
    *s.state.scene(output_id(1)).unwrap().item(window).unwrap()
}

#[test]
fn tiles_are_configured_to_their_frame_less_the_border() {
    let mut s = bordered(2.0);
    let a = s.map("a");
    assert_eq!(s.fake.windows[&a].0, common::size(796.0, 996.0));
    let tile = item(&s, a);
    assert_eq!(tile.kind, SceneKind::Tile);
    assert_eq!(tile.frame, rect(0.0, 0.0, 800.0, 1000.0));
    assert_eq!(tile.content, rect(2.0, 2.0, 796.0, 996.0));
}

#[test]
fn no_border_keeps_frame_and_content_equal() {
    let mut s = bordered(0.0);
    let a = s.map("a");
    assert_eq!(s.fake.windows[&a].0, common::size(800.0, 1000.0));
    let tile = item(&s, a);
    assert_eq!(tile.frame, tile.content);
}

#[test]
fn dialogs_keep_their_client_size_and_grow_a_frame() {
    let mut s = bordered(2.0);
    let a = s.map("a");
    let d = s.map_dialog("save", Some(a));
    let effects = s.resize(d, 400.0, 300.0);
    assert_eq!(configures(&effects), [&configure(d, 400.0, 300.0, true)]);
    let dialog = item(&s, d);
    assert_eq!(dialog.kind, SceneKind::Dialog);
    assert_eq!(dialog.content, rect(200.0, 350.0, 400.0, 300.0));
    assert_eq!(dialog.frame, rect(198.0, 348.0, 404.0, 304.0));
}

#[test]
fn oversized_dialogs_shrink_so_the_frame_fits_the_area() {
    let mut s = bordered(4.0);
    let d = s.map_dialog("huge", None);
    let effects = s.resize(d, 5000.0, 5000.0);
    assert_eq!(configures(&effects), [&configure(d, 1592.0, 992.0, true)]);
    assert_eq!(item(&s, d).frame, rect(0.0, 0.0, 1600.0, 1000.0));
}

#[test]
fn scratchpads_are_configured_inside_the_border() {
    let config = WmConfig {
        border_width: 3.0,
        scratchpads: vec![pad_def("term", None)],
        ..WmConfig::default()
    };
    let mut s = Scenario::new(
        &config,
        rules(vec![rule(
            "term",
            "term",
            RuleEffects::default().with_scratchpad(pad_name("term")),
        )]),
    );
    s.output(1600.0, 1000.0);
    s.toggle("term");
    let term = s.map("term");
    assert_eq!(s.fake.windows[&term], (common::size(1594.0, 994.0), true));
    let pad = item(&s, term);
    assert_eq!(pad.kind, SceneKind::Scratchpad);
    assert_eq!(pad.frame, rect(0.0, 0.0, 1600.0, 1000.0));
}

#[test]
fn animations_move_frames() {
    let mut s = bordered(2.0);
    for app in ["a", "b", "c", "d"] {
        s.map(app);
    }
    let effects = s.act(Action::FocusPrev);
    let effects = [effects, s.act(Action::FocusPrev)].concat();
    let scene = s.state.scene(output_id(1)).unwrap();
    let requests = animations(&effects);
    assert_ne!(requests, []);
    let last = requests
        .iter()
        .rev()
        .find(|r| scene.item(r.window).is_some())
        .unwrap();
    assert_eq!(last.to, item(&s, last.window).frame);
}

#[test]
fn urgent_windows_are_listed_in_their_scene() {
    let mut s = bordered(2.0);
    let a = s.map("a");
    s.map("b");
    s.urgent(a);
    assert_eq!(s.state.scene(output_id(1)).unwrap().urgent, [a]);
    s.act(Action::FocusPrev);
    assert_eq!(
        s.state.scene(output_id(1)).unwrap().urgent,
        [],
        "focus clears urgency"
    );
}
