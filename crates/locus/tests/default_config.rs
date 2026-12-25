use std::collections::BTreeSet;

use locus::prelude::*;

fn kind(action: &Action) -> &'static str {
    match action {
        Action::FocusNext => "focus_next",
        Action::FocusPrev => "focus_prev",
        Action::FocusWindow(_) => "focus_window",
        Action::MoveColumn(_) => "move_column",
        Action::ResizeColumn(_) => "resize_column",
        Action::SetColumnWidth(_) => "set_column_width",
        Action::SetLayout(_) => "set_layout",
        Action::CycleLayout => "cycle_layout",
        Action::FocusWorkspace(_) => "focus_workspace",
        Action::SendToWorkspace { .. } => "send_to_workspace",
        Action::FocusOutput(_) => "focus_output",
        Action::SendToOutput { .. } => "send_to_output",
        Action::ToggleScratchpad(_) => "toggle_scratchpad",
        Action::RunPreset(_) => "run_preset",
        Action::Close => "close",
        Action::Spawn(_) => "spawn",
        Action::PowerOutputs(_) => "power_outputs",
        Action::ScaleOutput { .. } => "scale_output",
        Action::NextKeyboardLayout => "next_keyboard_layout",
        Action::PrevKeyboardLayout => "prev_keyboard_layout",
        Action::Lock => "lock",
        Action::Quit => "quit",
    }
}

/// Every kind but `focus_window` (window ids exist only at runtime),
/// `power_outputs` (idle daemons run it, not keys), the keyboard layout
/// switches (the default keymap has one layout), `lock` and
/// `scale_output` (left to the user to bind) and `run_preset` (the default
/// config has no presets).
const ALL_KINDS: [&str; 15] = [
    "focus_next",
    "focus_prev",
    "move_column",
    "resize_column",
    "set_column_width",
    "set_layout",
    "cycle_layout",
    "focus_workspace",
    "send_to_workspace",
    "focus_output",
    "send_to_output",
    "toggle_scratchpad",
    "close",
    "spawn",
    "quit",
];

#[test]
fn default_config_is_valid() {
    let valid = locus::default_config().validate().unwrap();
    assert_eq!(valid.wm().workspaces.get(), 9);
    assert_eq!(valid.wm().default_layout, LayoutKind::Scroll);
    assert_eq!(valid.wm().scratchpads.len(), 1);
}

#[test]
fn every_action_kind_has_a_default_binding() {
    let config = locus::default_config();
    let bound: BTreeSet<_> = config.bindings.iter().map(|b| kind(&b.action)).collect();
    let all: BTreeSet<_> = ALL_KINDS.into_iter().collect();
    assert_eq!(bound, all);
    for b in &config.bindings {
        let json = serde_json::to_value(&b.action).unwrap();
        assert_eq!(json["type"], kind(&b.action), "{b}");
        assert_eq!(serde_json::from_value::<Action>(json).unwrap(), b.action);
    }
}

#[test]
fn default_config_wire_format() {
    let config = locus::default_config();
    let json = serde_json::to_string(&config).unwrap();
    assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    insta::assert_json_snapshot!(config);
}

#[test]
fn architecture_sample_compiles_and_validates() {
    fn config() -> Config {
        Config::builder()
            .workspaces(9)
            .label(1, "web")
            .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
            .bind(SUPER, Key::l, Action::FocusNext)
            .scratchpad(
                Scratchpad::new("term", cmd(["foot", "--app-id", "scratch-term"]))
                    .app_id("scratch-term")
                    .key(SUPER, Key::grave),
            )
            .rule(
                Rule::app_id("firefox")
                    .workspace(1)
                    .example_match("firefox"),
            )
            .bar(BarConfig::default())
            .build()
    }
    config().validate().unwrap();
}

#[test]
fn run_rejects_an_invalid_config() {
    let config = Config::builder().workspaces(0).build();
    assert_eq!(locus::run(config), std::process::ExitCode::FAILURE);
}
