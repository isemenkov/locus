#![allow(
    dead_code,
    reason = "each test binary uses a different part of the fixtures"
)]

use std::num::{NonZeroU32, NonZeroU64};

use locus_core::{
    Action, ColumnInfo, ColumnSnapshot, ColumnWidth, Command, Direction, LayoutKind, OutputId,
    OutputInfo, OutputName, OutputRef, OutputSnapshot, OverlaySnapshot, OwnerSnapshot, Point,
    PresetName, Proportion, Rect, ScaleChange, ScratchpadName, ScratchpadSnapshot,
    ScratchpadStatus, ScrollOffset, Size, StateChange, StateSnapshot, TrackDirection,
    TrackSnapshot, WidthDelta, WindowId, WorkspaceId, WorkspaceNumber, WorkspaceRef,
    WorkspaceSnapshot,
};
use locus_ipc::{
    ErrorCode, Event, IpcError, KeyboardLayout, Message, OutputFrameStats, Request, Spread, Topic,
    ToplevelState, ToplevelStatus, WindowInfo, WindowKind, XwaylandStatus,
};

pub(crate) fn window(n: u64) -> WindowId {
    WindowId::from_raw(NonZeroU64::new(n).unwrap())
}

pub(crate) fn output(n: u32) -> OutputId {
    OutputId::from_raw(NonZeroU32::new(n).unwrap())
}

pub(crate) fn number(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

pub(crate) fn workspace(n: u8) -> WorkspaceId {
    WorkspaceId {
        output: output(1),
        number: number(n),
    }
}

pub(crate) fn pad(name: &str) -> ScratchpadName {
    ScratchpadName::new(name).unwrap()
}

pub(crate) fn column(id: u64, app: &str) -> ColumnSnapshot {
    ColumnSnapshot {
        window: window(id),
        width: ColumnWidth::FULL,
        app_id: Some(app.to_owned()),
        title: None,
    }
}

pub(crate) fn empty_workspace(output_id: u32, n: u8) -> WorkspaceSnapshot {
    WorkspaceSnapshot {
        output: Some(output(output_id)),
        number: number(n),
        active: n == 1,
        layout: LayoutKind::Scroll,
        scroll: ScrollOffset(0.0),
        focus: None,
        fullscreen: None,
        urgent: false,
        columns: Vec::new(),
        track: None,
    }
}

/// Two outputs; tiles on both, a dialog of a tile, a dialog of that
/// dialog, a dialog of a workspace, a dialog of the open scratchpad, an
/// open and a hidden scratchpad, focus on the open scratchpad's window.
#[allow(clippy::too_many_lines, reason = "one literal fixture")]
pub(crate) fn populated() -> StateSnapshot {
    StateSnapshot {
        outputs: vec![
            OutputSnapshot {
                id: output(1),
                name: OutputName::new("eDP-1").unwrap(),
                focused: true,
                area: Rect::new(Point::new(0.0, 32.0), Size::new(1920.0, 1048.0)),
                active_workspace: number(1),
            },
            OutputSnapshot {
                id: output(2),
                name: OutputName::new("DP-1").unwrap(),
                focused: false,
                area: Rect::new(Point::new(1920.0, 0.0), Size::new(2560.0, 1440.0)),
                active_workspace: number(2),
            },
        ],
        workspaces: vec![
            WorkspaceSnapshot {
                focus: Some(window(2)),
                scroll: ScrollOffset(960.0),
                columns: vec![
                    column(1, "foot"),
                    ColumnSnapshot {
                        width: ColumnWidth::Proportion(Proportion::new(0.5).unwrap()),
                        title: Some("Inbox".to_owned()),
                        ..column(2, "firefox")
                    },
                ],
                track: Some(TrackSnapshot {
                    columns: vec![
                        ColumnInfo {
                            window: window(1),
                            width: 1920.0,
                        },
                        ColumnInfo {
                            window: window(2),
                            width: 960.0,
                        },
                    ],
                    scroll: ScrollOffset(960.0),
                    viewport_width: 1920.0,
                    focused: Some(window(2)),
                }),
                ..empty_workspace(1, 1)
            },
            empty_workspace(1, 2),
            WorkspaceSnapshot {
                active: false,
                ..empty_workspace(2, 1)
            },
            WorkspaceSnapshot {
                active: true,
                layout: LayoutKind::Grid,
                focus: Some(window(3)),
                urgent: true,
                columns: vec![column(3, "mpv")],
                ..empty_workspace(2, 2)
            },
        ],
        overlays: vec![
            OverlaySnapshot {
                window: window(4),
                owner: OwnerSnapshot::Window(window(2)),
                app_id: Some("firefox".to_owned()),
                title: Some("Save as".to_owned()),
            },
            OverlaySnapshot {
                window: window(5),
                owner: OwnerSnapshot::Window(window(4)),
                app_id: Some("firefox".to_owned()),
                title: Some("Overwrite?".to_owned()),
            },
            OverlaySnapshot {
                window: window(8),
                owner: OwnerSnapshot::Workspace {
                    output: Some(output(2)),
                    number: number(1),
                },
                app_id: Some("polkit".to_owned()),
                title: None,
            },
            OverlaySnapshot {
                window: window(7),
                owner: OwnerSnapshot::Scratchpad(pad("term")),
                app_id: None,
                title: None,
            },
        ],
        scratchpads: vec![
            ScratchpadSnapshot {
                name: pad("term"),
                status: ScratchpadStatus::Open,
                output: Some(output(1)),
                window: Some(window(6)),
                app_id: Some("foot".to_owned()),
                title: Some("~".to_owned()),
            },
            ScratchpadSnapshot {
                name: pad("music"),
                status: ScratchpadStatus::Closed,
                output: None,
                window: Some(window(9)),
                app_id: Some("ncmpcpp".to_owned()),
                title: None,
            },
            ScratchpadSnapshot {
                name: pad("notes"),
                status: ScratchpadStatus::Pending,
                output: None,
                window: None,
                app_id: None,
                title: None,
            },
        ],
        focused_output: Some(output(1)),
        focused_window: Some(window(6)),
    }
}

pub(crate) fn action_fixture(witness: &Action) -> Action {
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
        Action::FocusWorkspace(_) => Action::FocusWorkspace(WorkspaceRef::Number(number(3))),
        Action::SendToWorkspace { .. } => Action::SendToWorkspace {
            target: WorkspaceRef::Next,
            follow: true,
        },
        Action::FocusOutput(_) => Action::FocusOutput(OutputRef::Dir(Direction::Up)),
        Action::SendToOutput { .. } => Action::SendToOutput {
            target: OutputRef::Name(OutputName::new("DP-1").unwrap()),
            follow: false,
        },
        Action::ToggleScratchpad(_) => Action::ToggleScratchpad(pad("term")),
        Action::RunPreset(_) => Action::RunPreset(PresetName::new("claude").unwrap()),
        Action::Close => Action::Close,
        Action::Spawn(_) => Action::Spawn(Command::new(["foot", "-e", "htop"]).unwrap()),
        Action::PowerOutputs(_) => Action::PowerOutputs(false),
        Action::ScaleOutput { .. } => Action::ScaleOutput {
            output: Some(OutputName::new("DP-1").unwrap()),
            change: ScaleChange::By(-0.25),
        },
        Action::NextKeyboardLayout => Action::NextKeyboardLayout,
        Action::PrevKeyboardLayout => Action::PrevKeyboardLayout,
        Action::Lock => Action::Lock,
        Action::Quit => Action::Quit,
    }
}

pub(crate) fn state_change_fixture(witness: &StateChange) -> StateChange {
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
            name: pad("term"),
            status: ScratchpadStatus::Pending,
        },
        StateChange::Urgent { .. } => StateChange::Urgent { window: window(3) },
        StateChange::OutputsChanged { .. } => StateChange::OutputsChanged {
            outputs: vec![OutputInfo {
                id: output(1),
                name: OutputName::new("DP-1").unwrap(),
                focused: true,
                area: Rect::new(Point::new(0.0, 32.0), Size::new(1920.0, 1048.0)),
            }],
        },
    }
}

/// One of each, so a new variant fails to compile here until it has a
/// fixture.
pub(crate) fn all_state_changes() -> Vec<StateChange> {
    let ws = workspace(1);
    [
        StateChange::WorkspaceFocused { workspace: ws },
        StateChange::LayoutChanged {
            workspace: ws,
            layout: LayoutKind::Scroll,
        },
        StateChange::FocusChanged { window: None },
        StateChange::TitleChanged {
            window: window(1),
            title: None,
        },
        StateChange::TrackChanged {
            workspace: ws,
            track: TrackSnapshot {
                columns: Vec::new(),
                scroll: ScrollOffset::default(),
                viewport_width: 0.0,
                focused: None,
            },
        },
        StateChange::ScratchpadChanged {
            name: pad("term"),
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

pub(crate) fn all_events() -> Vec<Event> {
    let mut events: Vec<Event> = all_state_changes().into_iter().map(Event::from).collect();
    events.push(Event::BarTextChanged {
        name: "mode".to_owned(),
        text: Some("resize".to_owned()),
    });
    events.push(Event::KeyboardLayoutChanged {
        layout: keyboard_layout(),
    });
    events.push(Event::LockChanged { locked: true });
    events
}

pub(crate) fn keyboard_layout() -> KeyboardLayout {
    KeyboardLayout {
        index: 1,
        short: "ua".to_owned(),
        name: "Ukrainian".to_owned(),
    }
}

fn request_fixture(witness: &Request) -> Request {
    match witness {
        Request::Version => Request::Version,
        Request::State => Request::State,
        Request::Workspaces => Request::Workspaces,
        Request::Windows => Request::Windows,
        Request::Action { .. } => Request::Action {
            action: Action::FocusNext,
        },
        Request::Subscribe { .. } => Request::Subscribe {
            topics: vec![Topic::Track, Topic::Focus],
        },
        Request::Unsubscribe { .. } => Request::Unsubscribe {
            topics: vec![Topic::All],
        },
        Request::SetBarText { .. } => Request::SetBarText {
            name: "mode".to_owned(),
            text: Some("resize".to_owned()),
        },
        Request::BarTexts => Request::BarTexts,
        Request::FrameStats { .. } => Request::FrameStats { reset: true },
        Request::LogFilter { .. } => Request::LogFilter {
            filter: Some("locus=info,locus_compositor=debug".to_owned()),
        },
        _ => unreachable!("every request has a fixture"),
    }
}

pub(crate) fn all_requests() -> Vec<Request> {
    let topics = Vec::new();
    [
        Request::Version,
        Request::State,
        Request::Workspaces,
        Request::Windows,
        Request::Action {
            action: Action::Quit,
        },
        Request::Subscribe {
            topics: topics.clone(),
        },
        Request::Unsubscribe { topics },
        Request::SetBarText {
            name: String::new(),
            text: None,
        },
        Request::BarTexts,
        Request::FrameStats { reset: false },
        Request::LogFilter { filter: None },
    ]
    .iter()
    .map(request_fixture)
    .collect()
}

fn spread(p50: f64, p95: f64, p99: f64, max: f64) -> Spread {
    Spread { p50, p95, p99, max }
}

fn message_fixture(witness: &Message) -> Message {
    match witness {
        Message::Version { .. } => Message::Version {
            protocol: locus_ipc::PROTOCOL_VERSION,
            compositor: "0.1.0".to_owned(),
        },
        Message::State { .. } => Message::State {
            state: populated(),
            xwayland: Some(XwaylandStatus {
                display: ":1".to_owned(),
                running: true,
                client_windows: 2,
            }),
            keyboard: Some(keyboard_layout()),
            locked: false,
            toplevels: vec![
                ToplevelStatus {
                    window: Some(window(2)),
                    app_id: Some("firefox".to_owned()),
                    title: Some("Inbox".to_owned()),
                    pid: Some(4242),
                    status: ToplevelState::Mapped,
                    configured: true,
                    buffer: true,
                },
                ToplevelStatus {
                    window: None,
                    app_id: Some("flameshot".to_owned()),
                    title: None,
                    pid: None,
                    status: ToplevelState::Unannounced,
                    configured: true,
                    buffer: false,
                },
            ],
        },
        Message::Workspaces { .. } => Message::Workspaces {
            workspaces: vec![populated().workspaces[0].clone()],
        },
        Message::Windows { .. } => Message::Windows {
            windows: vec![WindowInfo {
                id: window(2),
                app_id: Some("firefox".to_owned()),
                title: Some("Inbox".to_owned()),
                kind: WindowKind::Tile,
                output: Some(output(1)),
                workspace: Some(number(1)),
                focused: true,
            }],
        },
        Message::Ok => Message::Ok,
        Message::Subscribed { .. } => Message::Subscribed {
            topics: vec![Topic::Focus, Topic::Track],
        },
        Message::Error(_) => Message::Error(IpcError::new(
            ErrorCode::UnknownRequest,
            "unknown request type \"frobnicate\"",
        )),
        Message::Event { .. } => Message::Event {
            event: Event::FocusChanged {
                window: Some(window(3)),
            },
        },
        Message::BarTexts { .. } => Message::BarTexts {
            texts: [("mode".to_owned(), "resize".to_owned())].into(),
        },
        Message::FrameStats { .. } => Message::FrameStats {
            outputs: vec![OutputFrameStats {
                output: locus_core::OutputName::new("DP-1").unwrap(),
                frames: 600,
                cpu_us: spread(210.0, 480.0, 730.0, 1250.0),
                build_us: Some(spread(120.0, 260.0, 400.0, 700.0)),
                render_us: Some(spread(90.0, 220.0, 330.0, 550.0)),
                busy_us: Some(spread(180.0, 400.0, 610.0, 900.0)),
                damage: Some(spread(0.02, 0.5, 1.0, 1.0)),
                elements: spread(12.0, 14.0, 14.0, 15.0),
            }],
        },
        Message::LogFilter { .. } => Message::LogFilter {
            filter: "locus=info".to_owned(),
        },
        _ => unreachable!("every message has a fixture"),
    }
}

pub(crate) fn all_messages() -> Vec<Message> {
    [
        Message::Version {
            protocol: 0,
            compositor: String::new(),
        },
        Message::State {
            state: populated(),
            xwayland: None,
            keyboard: Some(keyboard_layout()),
            toplevels: Vec::new(),
            locked: true,
        },
        Message::Workspaces {
            workspaces: Vec::new(),
        },
        Message::Windows {
            windows: Vec::new(),
        },
        Message::Ok,
        Message::Subscribed { topics: Vec::new() },
        Message::Error(IpcError::new(ErrorCode::Internal, "")),
        Message::Event {
            event: Event::Urgent { window: window(1) },
        },
        Message::BarTexts {
            texts: std::collections::BTreeMap::new(),
        },
        Message::FrameStats {
            outputs: Vec::new(),
        },
        Message::LogFilter {
            filter: String::new(),
        },
    ]
    .iter()
    .map(message_fixture)
    .collect()
}
