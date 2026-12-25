#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::fmt::Debug;
use std::num::{NonZeroU8, NonZeroU32, NonZeroU64};

use locus_core::{
    Action, ColumnInfo, ColumnWidth, Command, Direction, LayoutKind, OutputId, OutputInfo,
    OutputName, OutputRef, Point, PresetName, Proportion, Rect, ScaleChange, ScratchpadName,
    ScratchpadStatus, ScrollOffset, Size, StateChange, TrackDirection, TrackSnapshot, WidthDelta,
    WindowId, WorkspaceId, WorkspaceNumber, WorkspaceRef,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

fn window(n: u64) -> WindowId {
    WindowId::from_raw(NonZeroU64::new(n).unwrap())
}

fn output(n: u32) -> OutputId {
    OutputId::from_raw(NonZeroU32::new(n).unwrap())
}

fn workspace(n: u8) -> WorkspaceId {
    WorkspaceId {
        output: output(1),
        number: WorkspaceNumber::from_raw(NonZeroU8::new(n).unwrap()),
    }
}

fn scratchpad() -> ScratchpadName {
    ScratchpadName::new("term").unwrap()
}

fn output_name() -> OutputName {
    OutputName::new("DP-1").unwrap()
}

fn action_fixture(witness: &Action) -> Action {
    match witness {
        Action::FocusNext => Action::FocusNext,
        Action::FocusPrev => Action::FocusPrev,
        Action::FocusWindow(_) => Action::FocusWindow(window(3)),
        Action::MoveColumn(_) => Action::MoveColumn(TrackDirection::Left),
        Action::ResizeColumn(_) => Action::ResizeColumn(WidthDelta::Proportion(-0.1)),
        Action::SetColumnWidth(_) => {
            Action::SetColumnWidth(ColumnWidth::Proportion(Proportion::new(0.5).unwrap()))
        }
        Action::SetLayout(_) => Action::SetLayout(LayoutKind::Grid),
        Action::CycleLayout => Action::CycleLayout,
        Action::FocusWorkspace(_) => {
            Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(3).unwrap()))
        }
        Action::SendToWorkspace { .. } => Action::SendToWorkspace {
            target: WorkspaceRef::Next,
            follow: true,
        },
        Action::FocusOutput(_) => Action::FocusOutput(OutputRef::Dir(Direction::Up)),
        Action::SendToOutput { .. } => Action::SendToOutput {
            target: OutputRef::Name(output_name()),
            follow: false,
        },
        Action::ToggleScratchpad(_) => Action::ToggleScratchpad(scratchpad()),
        Action::RunPreset(_) => Action::RunPreset(PresetName::new("claude").unwrap()),
        Action::Close => Action::Close,
        Action::Spawn(_) => Action::Spawn(Command::new(["foot", "-e", "htop"]).unwrap()),
        Action::PowerOutputs(_) => Action::PowerOutputs(false),
        Action::ScaleOutput { .. } => Action::ScaleOutput {
            output: Some(output_name()),
            change: ScaleChange::By(-0.25),
        },
        Action::NextKeyboardLayout => Action::NextKeyboardLayout,
        Action::PrevKeyboardLayout => Action::PrevKeyboardLayout,
        Action::Lock => Action::Lock,
        Action::Quit => Action::Quit,
    }
}

fn state_change_fixture(witness: &StateChange) -> StateChange {
    match witness {
        StateChange::WorkspaceFocused { .. } => StateChange::WorkspaceFocused {
            workspace: workspace(2),
        },
        StateChange::LayoutChanged { .. } => StateChange::LayoutChanged {
            workspace: workspace(1),
            layout: LayoutKind::Stack,
        },
        StateChange::FocusChanged { .. } => StateChange::FocusChanged {
            window: Some(window(7)),
        },
        StateChange::TitleChanged { .. } => StateChange::TitleChanged {
            window: window(7),
            title: Some("htop".to_owned()),
        },
        StateChange::TrackChanged { .. } => StateChange::TrackChanged {
            workspace: workspace(1),
            track: TrackSnapshot {
                columns: vec![
                    ColumnInfo {
                        window: window(1),
                        width: 960.0,
                    },
                    ColumnInfo {
                        window: window(2),
                        width: 1920.0,
                    },
                ],
                scroll: ScrollOffset(480.0),
                viewport_width: 1920.0,
                focused: Some(window(2)),
            },
        },
        StateChange::ScratchpadChanged { .. } => StateChange::ScratchpadChanged {
            name: scratchpad(),
            status: ScratchpadStatus::Pending,
        },
        StateChange::Urgent { .. } => StateChange::Urgent { window: window(3) },
        StateChange::OutputsChanged { .. } => StateChange::OutputsChanged {
            outputs: vec![OutputInfo {
                id: output(1),
                name: output_name(),
                focused: true,
                area: Rect::new(Point::new(0.0, 32.0), Size::new(1920.0, 1048.0)),
            }],
        },
    }
}

fn all_actions() -> Vec<Action> {
    let ws = WorkspaceRef::Prev;
    let out = OutputRef::Next;
    [
        Action::FocusNext,
        Action::FocusPrev,
        Action::FocusWindow(window(1)),
        Action::MoveColumn(TrackDirection::Right),
        Action::ResizeColumn(WidthDelta::Pixels(0)),
        Action::SetColumnWidth(ColumnWidth::FULL),
        Action::SetLayout(LayoutKind::Scroll),
        Action::CycleLayout,
        Action::FocusWorkspace(ws),
        Action::SendToWorkspace {
            target: ws,
            follow: false,
        },
        Action::FocusOutput(out.clone()),
        Action::SendToOutput {
            target: out,
            follow: false,
        },
        Action::ToggleScratchpad(scratchpad()),
        Action::RunPreset(PresetName::new("claude").unwrap()),
        Action::Close,
        Action::Spawn(Command::new(["true"]).unwrap()),
        Action::PowerOutputs(true),
        Action::ScaleOutput {
            output: None,
            change: ScaleChange::Reset,
        },
        Action::NextKeyboardLayout,
        Action::PrevKeyboardLayout,
        Action::Lock,
        Action::Quit,
    ]
    .iter()
    .map(action_fixture)
    .collect()
}

fn all_state_changes() -> Vec<StateChange> {
    [
        StateChange::WorkspaceFocused {
            workspace: workspace(1),
        },
        StateChange::LayoutChanged {
            workspace: workspace(1),
            layout: LayoutKind::Scroll,
        },
        StateChange::FocusChanged { window: None },
        StateChange::TitleChanged {
            window: window(1),
            title: None,
        },
        StateChange::TrackChanged {
            workspace: workspace(1),
            track: TrackSnapshot {
                columns: Vec::new(),
                scroll: ScrollOffset::default(),
                viewport_width: 0.0,
                focused: None,
            },
        },
        StateChange::ScratchpadChanged {
            name: scratchpad(),
            status: ScratchpadStatus::Closed,
        },
        StateChange::Urgent { window: window(1) },
        StateChange::OutputsChanged {
            outputs: Vec::new(),
        },
    ]
    .iter()
    .map(state_change_fixture)
    .collect()
}

fn assert_round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let json = serde_json::to_string(value).unwrap();
    let back: T = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, value, "{json}");
}

#[test]
fn action_wire_format() {
    let actions = all_actions();
    insta::assert_json_snapshot!(actions);
    actions.iter().for_each(assert_round_trip);
}

#[test]
fn state_change_wire_format() {
    let changes = all_state_changes();
    insta::assert_json_snapshot!(changes);
    changes.iter().for_each(assert_round_trip);
}

#[test]
fn scale_change_wire_format() {
    for (change, json) in [
        (ScaleChange::Set(1.5), r#"{"set":1.5}"#),
        (ScaleChange::By(0.25), r#"{"by":0.25}"#),
        (ScaleChange::Reset, r#""reset""#),
    ] {
        assert_eq!(serde_json::to_string(&change).unwrap(), json);
        assert_round_trip(&change);
    }
    let action = r#"{"type":"scale_output","args":{"change":"reset"}}"#;
    assert_eq!(
        serde_json::from_str::<Action>(action).unwrap(),
        Action::ScaleOutput {
            output: None,
            change: ScaleChange::Reset
        }
    );
}

#[test]
fn workspace_last_is_a_plain_string() {
    let json = serde_json::to_string(&WorkspaceRef::Last).unwrap();
    assert_eq!(json, r#""last""#);
    assert_round_trip(&WorkspaceRef::Last);
}
