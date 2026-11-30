#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Scenario, configure, configures, num, prop, rule, rules};
use locus_core::{Action, Clock, Command, ManualClock, PresetName, WindowProps};
use locus_rules::{Rule, RuleEffects, RuleSet};
use locus_wm::log::{Log, Recorder};
use locus_wm::{Effect, Event, PresetApp, PresetDef, State, WmConfig};

fn command(argv: &[&str]) -> Command {
    Command::new(argv.iter().copied()).unwrap()
}

fn app(preset: &str, n: usize, argv: &[&str], app_id: &str, then: RuleEffects) -> PresetApp {
    PresetApp {
        command: command(argv),
        rule: rule(&format!("preset:{preset}/{n}"), app_id, then),
    }
}

fn on(workspace: u8, slot: u8) -> RuleEffects {
    RuleEffects::default()
        .with_workspace(num(workspace))
        .with_slot(slot)
}

const NEW: &[&str] = &["firefox", "--new-window"];
const PRIVATE: &[&str] = &["firefox", "--private-window"];

/// Firefox and a private Firefox window on workspace 6, slots 1 and 2.
fn claude() -> PresetDef {
    PresetDef {
        name: PresetName::new("claude").unwrap(),
        at_start: true,
        apps: vec![
            app("claude", 1, NEW, "firefox", on(6, 1)),
            app("claude", 2, PRIVATE, "firefox", on(6, 2)),
        ],
    }
}

fn desk(presets: Vec<PresetDef>, global: Vec<Rule>) -> Scenario {
    let config = WmConfig {
        presets,
        ..WmConfig::default()
    };
    let rules = if global.is_empty() {
        RuleSet::empty()
    } else {
        rules(global)
    };
    let mut s = Scenario::new(&config, rules);
    s.output(1920.0, 1080.0);
    s
}

fn run(s: &mut Scenario, name: &str) -> Vec<Command> {
    let effects = s.act(Action::RunPreset(PresetName::new(name).unwrap()));
    spawns(&effects)
}

fn spawns(effects: &[Effect]) -> Vec<Command> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Spawn(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn apps_launch_one_at_a_time_and_land_where_the_preset_says() {
    let mut s = desk(vec![claude()], Vec::new());
    assert_eq!(run(&mut s, "claude"), [command(NEW)]);

    let first = s.map("firefox");
    assert_eq!(spawns(s.effects()), [command(PRIVATE)]);
    assert_eq!(s.columns(6), [first]);
    assert_eq!(s.columns(1), []);

    let second = s.map("firefox");
    assert_eq!(spawns(s.effects()), []);
    assert_eq!(s.columns(6), [first, second]);
    assert_eq!(s.active(), 1);
}

#[test]
fn slots_order_the_claimed_windows() {
    let preset = PresetDef {
        name: PresetName::new("claude").unwrap(),
        at_start: false,
        apps: vec![
            app("claude", 1, NEW, "firefox", on(6, 2)),
            app("claude", 2, PRIVATE, "firefox", on(6, 1)),
        ],
    };
    let mut s = desk(vec![preset], Vec::new());
    run(&mut s, "claude");
    let first = s.map("firefox");
    let second = s.map("firefox");
    assert_eq!(s.columns(6), [second, first]);
}

#[test]
fn a_window_opened_by_hand_does_not_count_as_open() {
    let global = vec![rule(
        "firefox",
        "firefox",
        RuleEffects::default().with_workspace(num(2)),
    )];
    let mut s = desk(vec![claude()], global);
    let jira = s.map("firefox");
    assert_eq!(s.columns(2), [jira]);

    assert_eq!(run(&mut s, "claude"), [command(NEW)]);
    let first = s.map("firefox");
    assert_eq!(spawns(s.effects()), [command(PRIVATE)]);
    let second = s.map("firefox");
    assert_eq!(s.columns(2), [jira]);
    assert_eq!(s.columns(6), [first, second]);
}

#[test]
fn other_windows_and_dialogs_claim_nothing() {
    let mut s = desk(vec![claude()], Vec::new());
    run(&mut s, "claude");

    let foot = s.map("foot");
    assert_eq!(spawns(s.effects()), []);
    assert_eq!(s.columns(1), [foot]);

    let dialog = s.map_dialog("firefox", None);
    assert_eq!(spawns(s.effects()), []);
    assert!(!s.columns(6).contains(&dialog));

    let first = s.map("firefox");
    assert_eq!(spawns(s.effects()), [command(PRIVATE)]);
    assert_eq!(s.columns(6), [first]);
}

#[test]
fn a_window_rules_make_a_dialog_claims_nothing() {
    let global = vec![rule(
        "firefox dialog",
        "firefox",
        RuleEffects::default().as_dialog(true),
    )];
    let mut s = desk(vec![claude()], global);
    run(&mut s, "claude");
    s.map("firefox");
    assert_eq!(s.columns(6), []);
    assert_eq!(spawns(s.effects()), []);
}

#[test]
fn a_claimed_window_is_a_tile_even_when_a_rule_sends_it_to_a_scratchpad() {
    let config = WmConfig {
        presets: vec![claude()],
        scratchpads: vec![common::pad_def("web", None)],
        ..WmConfig::default()
    };
    let global = rules(vec![rule(
        "web",
        "firefox",
        RuleEffects::default().with_scratchpad(common::pad_name("web")),
    )]);
    let mut s = Scenario::new(&config, global);
    s.output(1920.0, 1080.0);
    run(&mut s, "claude");
    let first = s.map("firefox");
    let second = s.map("firefox");
    assert_eq!(s.columns(6), [first, second]);
    let pad = s.map("firefox");
    assert_eq!(s.columns(6), [first, second]);
    assert!(!s.columns(1).contains(&pad));
}

#[test]
fn running_again_fills_only_the_gaps() {
    let mut s = desk(vec![claude()], Vec::new());
    run(&mut s, "claude");
    assert_eq!(run(&mut s, "claude"), []);
    let first = s.map("firefox");
    assert_eq!(spawns(s.effects()), [command(PRIVATE)]);
    let second = s.map("firefox");
    assert_eq!(run(&mut s, "claude"), []);

    s.unmap(first);
    assert_eq!(run(&mut s, "claude"), [command(NEW)]);
    let again = s.map("firefox");
    assert_eq!(spawns(s.effects()), []);
    assert_eq!(s.columns(6), [again, second]);
    assert_eq!(run(&mut s, "claude"), []);
}

#[test]
fn an_app_without_a_window_gives_up_after_the_timeout() {
    let mut s = desk(vec![claude()], Vec::new());
    run(&mut s, "claude");
    s.advance(Duration::from_millis(9_999));
    assert_eq!(spawns(&s.tick()), []);
    s.advance(Duration::from_millis(1));
    let effects = s.tick();
    assert_eq!(
        effects
            .iter()
            .filter(|e| matches!(e, Effect::PresetGaveUp { .. }))
            .collect::<Vec<_>>(),
        [&Effect::PresetGaveUp {
            preset: PresetName::new("claude").unwrap(),
            command: command(NEW),
        }]
    );
    assert_eq!(spawns(&effects), [command(PRIVATE)]);

    let second = s.map("firefox");
    assert_eq!(s.columns(6), [second]);
    assert_eq!(run(&mut s, "claude"), [command(NEW)]);
}

#[test]
fn a_pending_window_holds_off_the_timeout_once() {
    let mut s = desk(vec![claude()], Vec::new());
    run(&mut s, "claude");
    s.advance(Duration::from_secs(1));
    let first = s.pend("firefox");
    s.advance(Duration::from_millis(18_999));
    assert_eq!(spawns(&s.tick()), []);
    assert_eq!(s.fake.gave_up, [] as [Command; 0]);

    s.advance(Duration::from_millis(1));
    assert_eq!(spawns(&s.tick()), [command(PRIVATE)]);
    assert_eq!(s.fake.gave_up, [command(NEW)]);

    s.map_pending(first);
    assert_eq!(s.columns(6), [first]);
    assert_eq!(s.columns(1), []);
}

/// Telegram on workspace 4, then Spotify on workspace 9.
fn chat() -> PresetDef {
    PresetDef {
        name: PresetName::new("chat").unwrap(),
        at_start: false,
        apps: vec![
            app("chat", 1, &["telegram"], "telegram", on(4, 1)),
            app("chat", 2, &["spotify"], "spotify", on(9, 1)),
        ],
    }
}

fn give_up_on_telegram(s: &mut Scenario) {
    run(s, "chat");
    s.advance(Duration::from_secs(10));
    assert_eq!(spawns(&s.tick()), [command(&["spotify"])]);
    assert_eq!(s.fake.gave_up, [command(&["telegram"])]);
}

#[test]
fn a_late_window_lands_where_the_preset_says() {
    let mut s = desk(vec![chat()], Vec::new());
    give_up_on_telegram(&mut s);
    s.advance(Duration::from_secs(5));
    s.tick();
    let telegram = s.map("telegram");
    assert_eq!(s.columns(4), [telegram]);
    assert_eq!(s.columns(1), []);
    assert_eq!(spawns(s.effects()), []);

    let other = s.map("telegram");
    assert_eq!(s.columns(1), [other]);
}

#[test]
fn a_late_app_stops_claiming_after_the_late_period() {
    let mut s = desk(vec![chat()], Vec::new());
    give_up_on_telegram(&mut s);
    s.advance(Duration::from_millis(59_999));
    s.tick();
    let telegram = s.map("telegram");
    assert_eq!(s.columns(4), [telegram]);

    let mut s = desk(vec![chat()], Vec::new());
    give_up_on_telegram(&mut s);
    s.advance(Duration::from_secs(60));
    s.tick();
    let telegram = s.map("telegram");
    assert_eq!(s.columns(4), []);
    assert_eq!(s.columns(1), [telegram]);
}

#[test]
fn the_waiting_app_claims_before_a_late_one() {
    let mut s = desk(vec![claude()], Vec::new());
    run(&mut s, "claude");
    s.advance(Duration::from_secs(10));
    assert_eq!(spawns(&s.tick()), [command(PRIVATE)]);
    let private = s.map("firefox");
    let new = s.map("firefox");
    assert_eq!(s.columns(6), [new, private]);
    assert_eq!(s.columns(1), []);
}

#[test]
fn running_again_relaunches_a_late_app() {
    let mut s = desk(vec![chat()], Vec::new());
    give_up_on_telegram(&mut s);
    s.map("spotify");
    assert_eq!(run(&mut s, "chat"), [command(&["telegram"])]);
    let telegram = s.map("telegram");
    assert_eq!(s.columns(4), [telegram]);
}

#[test]
fn a_pending_claiming_window_is_configured_where_it_will_map() {
    let mut s = desk(vec![claude()], Vec::new());
    run(&mut s, "claude");
    let first = s.pend("firefox");
    assert_eq!(
        configures(s.effects()),
        [&configure(first, 1920.0, 1080.0, true)]
    );
    let effects = s.map_pending(first);
    assert_eq!(
        configures(&effects),
        [&configure(first, 1920.0, 1080.0, false)]
    );
    assert_eq!(s.columns(6), [first]);
}

#[test]
fn queued_presets_launch_in_order() {
    let terms = PresetDef {
        name: PresetName::new("terms").unwrap(),
        at_start: false,
        apps: vec![app("terms", 1, &["foot"], "foot", on(3, 1))],
    };
    let mut s = desk(vec![claude(), terms], Vec::new());
    assert_eq!(run(&mut s, "terms"), [command(&["foot"])]);
    assert_eq!(run(&mut s, "claude"), []);
    assert_eq!(run(&mut s, "missing"), []);

    let foot = s.map("foot");
    assert_eq!(spawns(s.effects()), [command(NEW)]);
    let first = s.map("firefox");
    assert_eq!(spawns(s.effects()), [command(PRIVATE)]);
    s.map("firefox");
    assert_eq!(s.columns(3), [foot]);
    assert_eq!(s.columns(6)[0], first);
}

#[test]
fn a_preset_run_replays_from_its_log() {
    let config = WmConfig {
        presets: vec![claude()],
        ..WmConfig::default()
    };
    let mut state = State::new(&config, RuleSet::empty());
    let clock = ManualClock::new();
    let mut recorder = Recorder::new(Vec::new(), clock.now(), &state).unwrap();
    let firefox = |n| Event::WindowMapped {
        id: common::window(n),
        props: WindowProps::toplevel("firefox"),
    };
    let events = [
        Event::OutputAdded {
            id: common::output_id(1),
            name: locus_core::OutputName::new("test").unwrap(),
            area: common::area(1920.0, 1080.0),
            bounds: None,
            scale: locus_core::Scale::new(1.0),
        },
        Event::Action(Action::RunPreset(PresetName::new("claude").unwrap())),
        firefox(1),
        Event::Tick,
        firefox(2),
        Event::WindowUnmapped(common::window(1)),
        Event::Action(Action::RunPreset(PresetName::new("claude").unwrap())),
        firefox(3),
    ];
    for event in &events {
        clock.advance(Duration::from_millis(7));
        recorder.event(clock.now(), event).unwrap();
        state.handle(event.clone(), &clock);
        recorder.handled(&state).unwrap();
    }
    let log = recorder.finish(&state).unwrap();
    let replay = Log::parse(log.as_slice()).unwrap().replay().unwrap();
    assert_eq!(replay.state.snapshot(), state.snapshot());
    assert_eq!(replay.effects.get("spawn"), Some(&3));
}

#[test]
fn a_pending_window_is_reconfigured_when_a_late_claim_ends() {
    let mut s = desk(
        vec![PresetDef {
            name: PresetName::new("chat").unwrap(),
            at_start: false,
            apps: vec![
                app(
                    "chat",
                    1,
                    &["telegram"],
                    "telegram",
                    on(4, 1).with_width(prop(0.3)),
                ),
                app("chat", 2, &["spotify"], "spotify", on(9, 1)),
            ],
        }],
        Vec::new(),
    );
    give_up_on_telegram(&mut s);
    s.map("spotify");
    let telegram = s.pend("telegram");
    let late = configures(s.effects())
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(late.len(), 1, "{late:?}");

    s.advance(Duration::from_secs(60));
    let effects = s.tick();
    let idle = configures(&effects);
    assert!(
        matches!(idle[..], [Effect::Configure { id, .. }] if *id == telegram),
        "{effects:?}"
    );
    assert_ne!(idle[0], &late[0]);
}
