#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{Scenario, configure_fullscreen, configures, num, prop, rect};
use locus_core::{Action, Logical, Rect, Size, WindowId, WorkspaceRef};
use locus_rules::RuleSet;
use locus_wm::{Effect, SceneKind, WmConfig};

fn bounds() -> Rect<Logical> {
    rect(0.0, 0.0, 1920.0, 1080.0)
}

fn desk() -> Scenario {
    let config = WmConfig {
        default_width: prop(0.5),
        ..WmConfig::default()
    };
    let mut s = Scenario::new(&config, RuleSet::empty());
    s.output_in("test", rect(0.0, 28.0, 1920.0, 1052.0), Some(bounds()));
    s
}

fn kinds(s: &Scenario) -> Vec<(WindowId, SceneKind)> {
    s.state
        .scene(s.outputs()[0])
        .unwrap()
        .items
        .iter()
        .map(|item| (item.window, item.kind))
        .collect()
}

fn fullscreen_of(s: &Scenario, n: u8) -> Option<WindowId> {
    s.snapshot().workspaces[usize::from(n) - 1].fullscreen
}

fn configured(s: &Scenario, id: WindowId) -> (Size<Logical>, bool) {
    s.fake.windows[&id]
}

#[test]
fn a_focused_tile_covers_the_output_until_it_leaves_fullscreen() {
    let mut s = desk();
    let a = s.map("a");
    let b = s.map("b");
    let tile = configured(&s, b);
    let columns = s.columns(1);

    let effects = s.fullscreen(b, true);
    assert!(
        configures(&effects).contains(&&configure_fullscreen(b, 1920.0, 1080.0, true)),
        "{effects:?}"
    );
    assert!(!configured(&s, a).1, "the other tile is not drawn");
    assert_eq!(fullscreen_of(&s, 1), Some(b));
    assert_eq!(s.columns(1), columns, "the track is unchanged");
    let scene = s.state.scene(s.outputs()[0]).unwrap();
    assert_eq!(scene.items.len(), 1);
    assert_eq!(scene.items[0].window, b);
    assert_eq!(scene.items[0].kind, SceneKind::Fullscreen);
    assert_eq!(scene.items[0].frame, bounds());
    assert_eq!(scene.items[0].content, bounds());
    assert_eq!(scene.focus, Some(b));

    s.fullscreen(b, false);
    assert_eq!(configured(&s, b), tile);
    assert!(configured(&s, a).1);
    assert!(!s.fake.fullscreen.contains(&b));
    assert_eq!(fullscreen_of(&s, 1), None);
    assert_eq!(kinds(&s), [(a, SceneKind::Tile), (b, SceneKind::Tile)]);
}

#[test]
fn a_smaller_buffer_is_centred() {
    let mut s = desk();
    let a = s.map("a");
    s.fullscreen(a, true);
    let effects = s.resize(a, 1280.0, 720.0);
    assert!(effects.contains(&Effect::Redraw(s.outputs()[0])));
    let scene = s.state.scene(s.outputs()[0]).unwrap();
    assert_eq!(scene.items[0].frame, bounds());
    assert_eq!(scene.items[0].content, rect(320.0, 180.0, 1280.0, 720.0));
    s.resize(a, 4000.0, 720.0);
    let scene = s.state.scene(s.outputs()[0]).unwrap();
    assert_eq!(scene.items[0].content, rect(0.0, 180.0, 1920.0, 720.0));
}

#[test]
fn a_tile_without_the_track_focus_is_not_made_fullscreen() {
    let mut s = desk();
    let a = s.map("a");
    s.map("b");
    assert_eq!(s.fullscreen(a, true), []);
    assert_eq!(fullscreen_of(&s, 1), None);
}

#[test]
fn losing_the_track_focus_ends_fullscreen() {
    let mut s = desk();
    let a = s.map("a");
    let b = s.map("b");
    s.fullscreen(b, true);
    s.act(Action::FocusPrev);
    assert_eq!(fullscreen_of(&s, 1), None);
    assert_eq!(s.focused_window(), Some(a));
    assert!(!s.fake.fullscreen.contains(&b));
    s.act(Action::FocusNext);
    assert_eq!(fullscreen_of(&s, 1), None, "it does not come back");
}

#[test]
fn unmapping_ends_fullscreen() {
    let mut s = desk();
    let a = s.map("a");
    let b = s.map("b");
    s.fullscreen(b, true);
    s.unmap(b);
    assert_eq!(fullscreen_of(&s, 1), None);
    assert_eq!(kinds(&s), [(a, SceneKind::Tile)]);
}

#[test]
fn sending_to_another_workspace_ends_fullscreen() {
    let mut s = desk();
    s.map("a");
    let b = s.map("b");
    s.fullscreen(b, true);
    s.act(Action::SendToWorkspace {
        target: WorkspaceRef::Number(num(2)),
        follow: true,
    });
    assert_eq!(fullscreen_of(&s, 1), None);
    assert_eq!(fullscreen_of(&s, 2), None);
    assert_eq!(kinds(&s), [(b, SceneKind::Tile)]);
}

#[test]
fn a_new_focused_window_ends_fullscreen() {
    let mut s = desk();
    let a = s.map("a");
    s.fullscreen(a, true);
    let b = s.map("b");
    assert_eq!(fullscreen_of(&s, 1), None);
    assert_eq!(s.focused_window(), Some(b));
}

#[test]
fn fullscreen_stays_across_a_workspace_switch() {
    let mut s = desk();
    let a = s.map("a");
    s.fullscreen(a, true);
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(2))));
    assert_eq!(configured(&s, a), (bounds().size, false));
    assert!(s.fake.fullscreen.contains(&a));
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(1))));
    assert_eq!(fullscreen_of(&s, 1), Some(a));
    assert_eq!(kinds(&s), [(a, SceneKind::Fullscreen)]);
}

#[test]
fn a_pending_window_asking_for_fullscreen_maps_into_it() {
    let mut s = desk();
    let a = s.map("a");
    let p = s.pend("p");
    let effects = s.fullscreen(p, true);
    assert_eq!(effects, [configure_fullscreen(p, 1920.0, 1080.0, true)]);
    assert_eq!(fullscreen_of(&s, 1), None, "not placed yet");

    s.map_pending(p);
    assert_eq!(fullscreen_of(&s, 1), Some(p));
    assert_eq!(s.columns(1), [a, p]);
    assert_eq!(kinds(&s), [(p, SceneKind::Fullscreen)]);
    assert!(!configured(&s, a).1);
}

#[test]
fn a_pending_window_can_take_its_request_back() {
    let mut s = desk();
    s.map("a");
    let p = s.pend("p");
    let tile = configured(&s, p);
    s.fullscreen(p, true);
    s.fullscreen(p, false);
    assert_eq!(configured(&s, p), tile);
    s.map_pending(p);
    assert_eq!(fullscreen_of(&s, 1), None);
}

#[test]
fn dialogs_of_a_fullscreen_window_are_drawn_above_it() {
    let mut s = desk();
    let a = s.map("a");
    s.fullscreen(a, true);
    let d = s.map_dialog("d", Some(a));
    assert_eq!(
        kinds(&s),
        [(a, SceneKind::Fullscreen), (d, SceneKind::Dialog)]
    );
    assert_eq!(
        fullscreen_of(&s, 1),
        Some(a),
        "a dialog keeps it fullscreen"
    );
    assert_eq!(s.focused_window(), Some(d));
}

#[test]
fn dialogs_ignore_fullscreen_requests() {
    let mut s = desk();
    let a = s.map("a");
    let d = s.map_dialog("d", Some(a));
    assert_eq!(s.fullscreen(d, true), []);
    assert_eq!(fullscreen_of(&s, 1), None);
}

#[test]
fn an_unfocused_tile_leaving_fullscreen_keeps_the_focus_fullscreen() {
    let mut s = desk();
    let a = s.map("a");
    let b = s.map("b");
    s.fullscreen(b, true);
    assert_eq!(s.fullscreen(a, false), []);
    assert_eq!(fullscreen_of(&s, 1), Some(b));
}

#[test]
fn dialogs_of_a_tile_under_a_fullscreen_window_are_hidden() {
    let mut s = desk();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::FocusPrev);
    let d = s.map_dialog("d", Some(a));
    s.act(Action::FocusNext);
    assert!(kinds(&s).contains(&(d, SceneKind::Dialog)));
    s.fullscreen(b, true);
    assert_eq!(kinds(&s), [(b, SceneKind::Fullscreen)]);
}

#[test]
fn a_dialog_of_a_fullscreen_window_centres_on_the_output() {
    let mut s = desk();
    s.map("a");
    let b = s.map("b");
    s.fullscreen(b, true);
    let d = s.map_dialog("d", Some(b));
    s.resize(d, 400.0, 300.0);
    let scene = s.state.scene(s.outputs()[0]).unwrap();
    assert_eq!(
        scene.item(d).unwrap().content,
        rect(760.0, 390.0, 400.0, 300.0)
    );
}
