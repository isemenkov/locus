#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{
    NONE, Scenario, broadcasts, configure, configures, output_id, pad_def, pad_name, rect, rule,
    rules,
};
use locus_core::{
    Action, Command, OutputName, OutputRef, ScratchpadStatus, StateChange, WindowId, WindowProps,
};
use locus_rules::RuleEffects;
use locus_wm::{Effect, SceneKind, ScratchpadDef, WmConfig};

fn pads(defs: Vec<ScratchpadDef>) -> Scenario {
    let config = WmConfig {
        scratchpads: defs,
        ..WmConfig::default()
    };
    let claim = |name: &str| {
        rule(
            name,
            name,
            RuleEffects::default().with_scratchpad(pad_name(name)),
        )
    };
    Scenario::new(
        &config,
        rules(vec![
            claim("term"),
            claim("music"),
            rule(
                "ghost",
                "ghost",
                RuleEffects::default().with_scratchpad(pad_name("ghost")),
            ),
            rule(
                "shot",
                "shot",
                RuleEffects::default().above_scratchpad(true),
            ),
        ]),
    )
}

/// `term` (global) and `music` (pinned to `test-2`) on one 1920×1080 output.
fn desktop() -> Scenario {
    let mut s = pads(vec![
        pad_def("term", None),
        pad_def("music", Some("test-2")),
    ]);
    s.output(1920.0, 1080.0);
    s
}

fn status(s: &Scenario, name: &str) -> ScratchpadStatus {
    s.snapshot()
        .scratchpads
        .iter()
        .find(|p| p.name.as_str() == name)
        .unwrap()
        .status
}

fn changed(name: &str, status: ScratchpadStatus) -> StateChange {
    StateChange::ScratchpadChanged {
        name: pad_name(name),
        status,
    }
}

/// Toggles `name` and maps its window.
fn open(s: &mut Scenario, name: &str) -> WindowId {
    s.toggle(name);
    s.map(name)
}

#[test]
fn toggle_spawns_once_and_the_window_claims_the_pad() {
    let mut s = desktop();
    let a = s.map("a");
    let effects = s.toggle("term");
    assert_eq!(
        effects,
        [
            Effect::Spawn(Command::new(["term-cmd"]).unwrap()),
            Effect::Broadcast(changed("term", ScratchpadStatus::Pending)),
        ]
    );
    assert_eq!(s.toggle("term"), NONE, "toggle while pending");

    let term = s.map("term");
    assert_eq!(status(&s, "term"), ScratchpadStatus::Open);
    assert_eq!(s.focused_window(), Some(term));
    assert_eq!(s.columns(1), [a]);
    assert!(broadcasts(s.effects()).contains(&&changed("term", ScratchpadStatus::Open)));
    let scene = s.state.scene(output_id(1)).unwrap();
    let item = scene.items.last().unwrap();
    assert_eq!((item.window, item.kind), (term, SceneKind::Scratchpad));
    assert_eq!(item.frame, rect(0.0, 0.0, 1920.0, 1080.0));

    let effects = s.toggle("term");
    assert_eq!(status(&s, "term"), ScratchpadStatus::Closed);
    assert!(effects.contains(&configure(term, 1920.0, 1080.0, false)));
    assert_eq!(
        s.focused_window(),
        Some(a),
        "hiding returns focus to the track"
    );
    s.toggle("term");
    assert_eq!(s.focused_window(), Some(term));
    assert_eq!(s.fake.spawned.len(), 1);
}

#[test]
fn pending_times_out_on_tick() {
    let mut s = desktop();
    s.toggle("term");
    s.advance(Duration::from_secs(9));
    assert_eq!(s.tick(), NONE);
    s.advance(Duration::from_secs(1));
    assert_eq!(
        s.tick(),
        [Effect::Broadcast(changed("term", ScratchpadStatus::Closed))]
    );
    assert_eq!(s.tick(), NONE);

    let late = s.map("term");
    assert_eq!(
        status(&s, "term"),
        ScratchpadStatus::Closed,
        "claimed hidden"
    );
    assert_eq!(s.fake.windows[&late], (common::size(1920.0, 1080.0), false));
    s.toggle("term");
    assert_eq!(s.focused_window(), Some(late));
    assert_eq!(
        s.fake.spawned.len(),
        1,
        "a held window is shown, not spawned"
    );
}

/// `term` pending past its timeout, held by a pending `term` window.
fn held_past_timeout() -> (Scenario, WindowId) {
    let mut s = desktop();
    s.toggle("term");
    let held = s.pend("term");
    s.advance(Duration::from_secs(10));
    assert_eq!(s.tick(), NONE);
    assert_eq!(status(&s, "term"), ScratchpadStatus::Pending);
    (s, held)
}

#[test]
fn an_unmapped_claimant_closes_an_expired_pending_pad() {
    let (mut s, held) = held_past_timeout();
    let effects = s.unmap(held);
    assert!(broadcasts(&effects).contains(&&changed("term", ScratchpadStatus::Closed)));
    assert_eq!(s.tick(), NONE);
}

#[test]
fn a_renamed_claimant_closes_an_expired_pending_pad() {
    let (mut s, held) = held_past_timeout();
    let effects = s.change_props(held, WindowProps::toplevel("foot"));
    assert!(broadcasts(&effects).contains(&&changed("term", ScratchpadStatus::Closed)));
    assert_eq!(s.tick(), NONE);
}

#[test]
fn a_second_claimant_goes_to_the_track() {
    let mut s = desktop();
    let first = open(&mut s, "term");
    let second = s.map("term");
    assert_eq!(s.columns(1), [second]);
    assert_eq!(
        s.snapshot().scratchpads[0].window,
        Some(first),
        "one window per pad"
    );
}

#[test]
fn undefined_names_are_ignored() {
    let mut s = desktop();
    assert_eq!(s.toggle("nope"), NONE);
    let ghost = s.map("ghost");
    assert_eq!(
        s.columns(1),
        [ghost],
        "a rule naming no pad places normally"
    );
}

fn kinds(s: &Scenario) -> Vec<(WindowId, SceneKind)> {
    s.state
        .scene(output_id(1))
        .unwrap()
        .items
        .iter()
        .map(|item| (item.window, item.kind))
        .collect()
}

#[test]
fn a_focused_above_scratchpad_tile_is_drawn_over_the_open_pad() {
    let mut s = desktop();
    let a = s.map("a");
    let term = open(&mut s, "term");
    let shot = s.map("shot");
    assert_eq!(
        kinds(&s),
        [(term, SceneKind::Scratchpad), (shot, SceneKind::Tile)]
    );
    assert_eq!(s.focused_window(), Some(shot));
    assert_eq!(status(&s, "term"), ScratchpadStatus::Open);

    s.act(Action::FocusPrev);
    assert_eq!(s.snapshot().workspaces[0].focus, Some(a));
    assert_eq!(
        kinds(&s).last(),
        Some(&(term, SceneKind::Scratchpad)),
        "a lifted tile that lost the track focus goes back under the pad"
    );
    assert_eq!(s.focused_window(), Some(term));
}

#[test]
fn an_above_scratchpad_fullscreen_window_covers_the_pad_until_it_closes() {
    let mut s = desktop();
    let a = s.map("a");
    let term = open(&mut s, "term");
    let shot = s.pend("shot");
    s.fullscreen(shot, true);
    s.map_pending(shot);
    assert_eq!(
        kinds(&s),
        [(term, SceneKind::Scratchpad), (shot, SceneKind::Fullscreen)]
    );
    assert_eq!(s.focused_window(), Some(shot));

    s.unmap(shot);
    assert_eq!(
        kinds(&s),
        [(a, SceneKind::Tile), (term, SceneKind::Scratchpad)]
    );
    assert_eq!(s.focused_window(), Some(term));
}

#[test]
fn a_fullscreen_window_without_the_rule_stays_under_the_pad() {
    let mut s = desktop();
    let term = open(&mut s, "term");
    let video = s.pend("video");
    s.fullscreen(video, true);
    s.map_pending(video);
    assert_eq!(
        kinds(&s),
        [
            (video, SceneKind::Fullscreen),
            (term, SceneKind::Scratchpad),
        ]
    );
    assert_eq!(s.focused_window(), Some(term));
}

#[test]
fn an_above_scratchpad_tile_keeps_its_dialogs_above_it() {
    let mut s = desktop();
    let term = open(&mut s, "term");
    let pad_dialog = s.map_dialog("ask", Some(term));
    let shot = s.map("shot");
    let save = s.map_dialog("save", Some(shot));
    assert_eq!(
        kinds(&s),
        [
            (term, SceneKind::Scratchpad),
            (pad_dialog, SceneKind::Dialog),
            (shot, SceneKind::Tile),
            (save, SceneKind::Dialog),
        ]
    );
    assert_eq!(s.focused_window(), Some(save));
}

#[test]
fn an_above_scratchpad_tile_without_the_track_focus_stays_under_the_pad() {
    let mut s = desktop();
    s.map("shot");
    let term = open(&mut s, "term");
    let b = s.map("b");
    assert_eq!(
        kinds(&s),
        [(b, SceneKind::Tile), (term, SceneKind::Scratchpad)]
    );
    assert_eq!(s.focused_window(), Some(term));
}

#[test]
fn unmapping_the_pad_window_closes_the_pad() {
    let mut s = desktop();
    let a = s.map("a");
    let term = open(&mut s, "term");
    let effects = s.unmap(term);
    assert!(broadcasts(&effects).contains(&&changed("term", ScratchpadStatus::Closed)));
    assert_eq!(s.focused_window(), Some(a));
    assert_eq!(s.snapshot().scratchpads[0].window, None);
    s.toggle("term");
    assert_eq!(status(&s, "term"), ScratchpadStatus::Pending);
}

#[test]
fn close_targets_the_pad_and_track_actions_the_track_underneath() {
    let mut s = desktop();
    let a = s.map("a");
    let b = s.map("b");
    let term = open(&mut s, "term");
    s.act(Action::Close);
    assert_eq!(s.fake.close_requests, [term]);
    s.act(Action::FocusPrev);
    assert_eq!(s.snapshot().workspaces[0].focus, Some(a));
    assert_eq!(s.focused_window(), Some(term));
    s.act(Action::SendToWorkspace {
        target: locus_core::WorkspaceRef::Next,
        follow: false,
    });
    assert_eq!(s.columns(1), [b]);
    assert_eq!(s.focused_window(), Some(term));
}

#[test]
fn send_to_output_with_a_pad_open_is_a_no_op() {
    let mut s = desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s.map("a");
    open(&mut s, "term");
    assert_eq!(
        s.act(Action::SendToOutput {
            target: OutputRef::Next,
            follow: false
        }),
        NONE
    );
}

#[test]
fn a_global_pad_follows_the_focused_output() {
    let mut s = desktop();
    s.output_at(1920.0, 0.0, 1280.0, 720.0);
    let term = open(&mut s, "term");
    assert_eq!(s.snapshot().scratchpads[0].output, Some(output_id(1)));

    s.act(Action::FocusOutput(OutputRef::Next));
    assert_eq!(s.focused_window(), None, "the pad stays on its output");
    let effects = s.toggle("term");
    assert_eq!(s.snapshot().scratchpads[0].output, Some(output_id(2)));
    assert_eq!(
        configures(&effects),
        [&configure(term, 1280.0, 720.0, true)]
    );
    assert_eq!(s.focused_window(), Some(term));
    assert!(
        s.state
            .scene(output_id(1))
            .unwrap()
            .items
            .iter()
            .all(|item| item.kind == SceneKind::Tile)
    );
}

#[test]
fn a_pinned_pad_shows_on_its_output_and_falls_back_when_absent() {
    let mut s = desktop();
    let music = open(&mut s, "music");
    assert_eq!(
        s.snapshot().scratchpads[1].output,
        Some(output_id(1)),
        "pinned output missing: focused output"
    );
    s.toggle("music");

    s.named_output("test-2", rect(1920.0, 0.0, 1280.0, 720.0));
    let effects = s.toggle("music");
    assert_eq!(s.snapshot().scratchpads[1].output, Some(output_id(2)));
    assert_eq!(
        s.focused_output(),
        Some(output_id(2)),
        "output focus follows"
    );
    assert_eq!(
        configures(&effects),
        [&configure(music, 1280.0, 720.0, true)]
    );

    s.act(Action::FocusOutput(OutputRef::Name(
        OutputName::new("test").unwrap(),
    )));
    s.toggle("music");
    assert_eq!(
        status(&s, "music"),
        ScratchpadStatus::Closed,
        "pinned: hide"
    );
}

#[test]
fn one_open_pad_per_output() {
    let mut s = desktop();
    let term = open(&mut s, "term");
    let music = open(&mut s, "music");
    assert_eq!(status(&s, "term"), ScratchpadStatus::Closed);
    assert_eq!(status(&s, "music"), ScratchpadStatus::Open);
    assert!(!s.fake.windows[&term].1);
    assert_eq!(s.focused_window(), Some(music));
}

#[test]
fn a_hidden_pad_turns_urgent_until_shown() {
    let mut s = desktop();
    let term = open(&mut s, "term");
    s.toggle("term");
    let effects = s.urgent(term);
    assert_eq!(
        broadcasts(&effects),
        [
            &changed("term", ScratchpadStatus::Urgent),
            &StateChange::Urgent { window: term },
        ]
    );
    s.toggle("term");
    assert_eq!(status(&s, "term"), ScratchpadStatus::Open);
    s.toggle("term");
    assert_eq!(
        status(&s, "term"),
        ScratchpadStatus::Closed,
        "urgency cleared"
    );
}

#[test]
fn removing_the_output_hides_its_pad() {
    let mut s = desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s.act(Action::FocusOutput(OutputRef::Next));
    let term = open(&mut s, "term");
    s.remove_output(output_id(2));
    assert_eq!(status(&s, "term"), ScratchpadStatus::Closed);
    assert!(!s.fake.windows[&term].1);

    s.toggle("term");
    s.remove_output(output_id(1));
    assert_eq!(
        status(&s, "term"),
        ScratchpadStatus::Closed,
        "parking hides"
    );
    assert_eq!(s.toggle("term"), NONE, "nowhere to show");
    s.output(1920.0, 1080.0);
    assert!(!s.fake.windows[&term].1);
}

#[test]
fn pending_pads_claim_hidden_while_parked() {
    let mut s = pads(vec![pad_def("term", None)]);
    s.toggle("term");
    let term = s.map("term");
    assert_eq!(status(&s, "term"), ScratchpadStatus::Closed);
    s.output(1280.0, 720.0);
    assert_eq!(s.fake.windows[&term], (common::size(1280.0, 720.0), false));
}

#[test]
fn scratchpad_session() {
    let mut s = desktop();
    s.map("firefox");
    s.toggle("term");
    s.map("term");
    s.toggle("term");
    s.toggle("music");
    s.advance(Duration::from_secs(11));
    s.tick();
    s.toggle("term");
    insta::assert_snapshot!(format!("{}\n{}", s.log(), s.render()));
}

#[test]
fn an_above_scratchpad_tile_keeps_nested_dialogs_above_it() {
    let mut s = desktop();
    let term = open(&mut s, "term");
    let shot = s.map("shot");
    let save = s.map_dialog("save", Some(shot));
    let confirm = s.map_dialog("confirm", Some(save));
    assert_eq!(
        kinds(&s),
        [
            (term, SceneKind::Scratchpad),
            (shot, SceneKind::Tile),
            (save, SceneKind::Dialog),
            (confirm, SceneKind::Dialog),
        ]
    );
}
