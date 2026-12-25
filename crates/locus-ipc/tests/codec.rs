#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::num::NonZeroU32;

use locus_core::{
    Action, ColumnInfo, ColumnSnapshot, ColumnWidth, Command, Direction, LayoutKind, Logical,
    OutputInfo, OutputName, OutputRef, OutputSnapshot, OverlaySnapshot, OwnerSnapshot, Point,
    PresetName, Proportion, Rect, ScaleChange, ScratchpadName, ScratchpadSnapshot,
    ScratchpadStatus, ScrollOffset, Size, StateChange, StateSnapshot, TrackDirection,
    TrackSnapshot, WidthDelta, WindowId, WorkspaceId, WorkspaceRef, WorkspaceSnapshot,
};
use locus_ipc::{
    Codec, Envelope, ErrorCode, Event, IpcError, JsonLines, KeyboardLayout, LineBuffer,
    LineTooLong, Message, Request, Topic, ToplevelState, ToplevelStatus, WindowInfo, WindowKind,
    XwaylandStatus, decode_request,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

fn window() -> impl Strategy<Value = WindowId> {
    (1..=u64::MAX).prop_map(common::window)
}

fn output() -> impl Strategy<Value = locus_core::OutputId> {
    (1..=u32::MAX).prop_map(common::output)
}

fn number() -> impl Strategy<Value = locus_core::WorkspaceNumber> {
    (1..=u8::MAX).prop_map(common::number)
}

fn workspace() -> impl Strategy<Value = WorkspaceId> {
    (output(), number()).prop_map(|(output, number)| WorkspaceId { output, number })
}

fn text() -> impl Strategy<Value = String> {
    "\\PC{0,12}"
}

fn name() -> impl Strategy<Value = ScratchpadName> {
    "[a-z][a-z0-9_-]{0,7}".prop_map(|s| ScratchpadName::new(s).unwrap())
}

fn output_name() -> impl Strategy<Value = OutputName> {
    "[A-Za-z0-9-]{1,8}".prop_map(|s| OutputName::new(s).unwrap())
}

fn coordinate() -> impl Strategy<Value = f64> {
    prop_oneof![
        -1e7..1e7f64,
        Just(0.0),
        any::<f64>().prop_filter("finite", |v| v.is_finite())
    ]
}

fn rect() -> impl Strategy<Value = Rect<Logical>> {
    (coordinate(), coordinate(), coordinate(), coordinate())
        .prop_map(|(x, y, w, h)| Rect::new(Point::new(x, y), Size::new(w, h)))
}

fn proportion() -> impl Strategy<Value = Proportion> {
    prop_oneof![Just(1.0f32), 0.0001f32..=1.0]
        .prop_filter_map("in (0, 1]", |v| Proportion::new(v).ok())
}

fn column_width() -> impl Strategy<Value = ColumnWidth> {
    prop_oneof![
        proportion().prop_map(ColumnWidth::Proportion),
        (1..=u32::MAX).prop_map(|px| ColumnWidth::Fixed(NonZeroU32::new(px).unwrap())),
    ]
}

fn layout() -> impl Strategy<Value = LayoutKind> {
    prop::sample::select(LayoutKind::ALL.to_vec())
}

fn workspace_ref() -> impl Strategy<Value = WorkspaceRef> {
    prop_oneof![
        number().prop_map(WorkspaceRef::Number),
        Just(WorkspaceRef::Next),
        Just(WorkspaceRef::Prev),
        Just(WorkspaceRef::Last),
    ]
}

fn output_ref() -> impl Strategy<Value = OutputRef> {
    prop_oneof![
        output_name().prop_map(OutputRef::Name),
        Just(OutputRef::Next),
        Just(OutputRef::Prev),
        prop::sample::select(vec![
            Direction::Left,
            Direction::Right,
            Direction::Up,
            Direction::Down
        ])
        .prop_map(OutputRef::Dir),
    ]
}

fn scale_change() -> impl Strategy<Value = ScaleChange> {
    prop_oneof![
        (0.25..8.0).prop_map(ScaleChange::Set),
        (-8.0..8.0).prop_map(ScaleChange::By),
        Just(ScaleChange::Reset),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        Just(Action::FocusNext),
        Just(Action::FocusPrev),
        prop::bool::ANY.prop_map(|left| Action::MoveColumn(if left {
            TrackDirection::Left
        } else {
            TrackDirection::Right
        })),
        prop_oneof![
            (-2.0f32..2.0).prop_map(WidthDelta::Proportion),
            any::<i32>().prop_map(WidthDelta::Pixels),
        ]
        .prop_map(Action::ResizeColumn),
        column_width().prop_map(Action::SetColumnWidth),
        layout().prop_map(Action::SetLayout),
        Just(Action::CycleLayout),
        workspace_ref().prop_map(Action::FocusWorkspace),
        (workspace_ref(), any::<bool>())
            .prop_map(|(target, follow)| Action::SendToWorkspace { target, follow }),
        output_ref().prop_map(Action::FocusOutput),
        (output_ref(), any::<bool>())
            .prop_map(|(target, follow)| Action::SendToOutput { target, follow }),
        name().prop_map(Action::ToggleScratchpad),
        name().prop_map(|n| Action::RunPreset(PresetName::new(n.as_str()).unwrap())),
        Just(Action::Close),
        vec(text(), 1..4).prop_map(|argv| Action::Spawn(Command::new(argv).unwrap())),
        any::<bool>().prop_map(Action::PowerOutputs),
        (prop::option::of(Just("DP-1")), scale_change()).prop_map(|(output, change)| {
            Action::ScaleOutput {
                output: output.map(|name| OutputName::new(name).unwrap()),
                change,
            }
        }),
        Just(Action::NextKeyboardLayout),
        Just(Action::PrevKeyboardLayout),
        Just(Action::Lock),
        Just(Action::Quit),
    ]
}

fn status() -> impl Strategy<Value = ScratchpadStatus> {
    prop::sample::select(vec![
        ScratchpadStatus::Closed,
        ScratchpadStatus::Pending,
        ScratchpadStatus::Open,
        ScratchpadStatus::Urgent,
    ])
}

fn track() -> impl Strategy<Value = TrackSnapshot> {
    (
        vec(
            (window(), coordinate()).prop_map(|(window, width)| ColumnInfo { window, width }),
            0..4,
        ),
        coordinate(),
        coordinate(),
        option::of(window()),
    )
        .prop_map(|(columns, scroll, viewport_width, focused)| TrackSnapshot {
            columns,
            scroll: ScrollOffset(scroll),
            viewport_width,
            focused,
        })
}

fn output_info() -> impl Strategy<Value = OutputInfo> {
    (output(), output_name(), any::<bool>(), rect()).prop_map(|(id, name, focused, area)| {
        OutputInfo {
            id,
            name,
            focused,
            area,
        }
    })
}

fn state_change() -> impl Strategy<Value = StateChange> {
    prop_oneof![
        workspace().prop_map(|workspace| StateChange::WorkspaceFocused { workspace }),
        (workspace(), layout())
            .prop_map(|(workspace, layout)| StateChange::LayoutChanged { workspace, layout }),
        option::of(window()).prop_map(|window| StateChange::FocusChanged { window }),
        (window(), option::of(text()))
            .prop_map(|(window, title)| StateChange::TitleChanged { window, title }),
        (workspace(), track())
            .prop_map(|(workspace, track)| StateChange::TrackChanged { workspace, track }),
        (name(), status())
            .prop_map(|(name, status)| StateChange::ScratchpadChanged { name, status }),
        window().prop_map(|window| StateChange::Urgent { window }),
        vec(output_info(), 0..3).prop_map(|outputs| StateChange::OutputsChanged { outputs }),
    ]
}

fn workspace_snapshot() -> impl Strategy<Value = WorkspaceSnapshot> {
    (
        option::of(output()),
        number(),
        any::<bool>(),
        layout(),
        coordinate(),
        option::of(window()),
        any::<bool>(),
        vec(
            (
                window(),
                column_width(),
                option::of(text()),
                option::of(text()),
            )
                .prop_map(|(window, width, app_id, title)| ColumnSnapshot {
                    window,
                    width,
                    app_id,
                    title,
                }),
            0..3,
        ),
        option::of(track()),
    )
        .prop_map(
            |(output, number, active, layout, scroll, focus, urgent, columns, track)| {
                WorkspaceSnapshot {
                    output,
                    number,
                    active,
                    layout,
                    scroll: ScrollOffset(scroll),
                    focus,
                    fullscreen: focus,
                    urgent,
                    columns,
                    track,
                }
            },
        )
}

fn owner() -> impl Strategy<Value = OwnerSnapshot> {
    prop_oneof![
        window().prop_map(OwnerSnapshot::Window),
        (option::of(output()), number())
            .prop_map(|(output, number)| OwnerSnapshot::Workspace { output, number }),
        name().prop_map(OwnerSnapshot::Scratchpad),
    ]
}

fn state_snapshot() -> impl Strategy<Value = StateSnapshot> {
    (
        vec(
            (output(), output_name(), any::<bool>(), rect(), number()).prop_map(
                |(id, name, focused, area, active_workspace)| OutputSnapshot {
                    id,
                    name,
                    focused,
                    area,
                    active_workspace,
                },
            ),
            0..3,
        ),
        vec(workspace_snapshot(), 0..4),
        vec(
            (window(), owner(), option::of(text()), option::of(text())).prop_map(
                |(window, owner, app_id, title)| OverlaySnapshot {
                    window,
                    owner,
                    app_id,
                    title,
                },
            ),
            0..3,
        ),
        vec(
            (
                name(),
                status(),
                option::of(output()),
                option::of(window()),
                option::of(text()),
                option::of(text()),
            )
                .prop_map(|(name, status, output, window, app_id, title)| {
                    ScratchpadSnapshot {
                        name,
                        status,
                        output,
                        window,
                        app_id,
                        title,
                    }
                }),
            0..3,
        ),
        option::of(output()),
        option::of(window()),
    )
        .prop_map(
            |(outputs, workspaces, overlays, scratchpads, focused_output, focused_window)| {
                StateSnapshot {
                    outputs,
                    workspaces,
                    overlays,
                    scratchpads,
                    focused_output,
                    focused_window,
                }
            },
        )
}

fn topics() -> impl Strategy<Value = Vec<Topic>> {
    vec(prop::sample::select(Topic::ALL.to_vec()), 0..4)
}

fn request() -> impl Strategy<Value = Request> {
    prop_oneof![
        Just(Request::Version),
        Just(Request::State),
        Just(Request::Workspaces),
        Just(Request::Windows),
        action().prop_map(|action| Request::Action { action }),
        topics().prop_map(|topics| Request::Subscribe { topics }),
        topics().prop_map(|topics| Request::Unsubscribe { topics }),
        (text(), option::of(text())).prop_map(|(name, text)| Request::SetBarText { name, text }),
        Just(Request::BarTexts),
        option::of(text()).prop_map(|filter| Request::LogFilter { filter }),
    ]
}

fn error_code() -> impl Strategy<Value = ErrorCode> {
    prop::sample::select(ErrorCode::ALL.to_vec())
}

fn xwayland_status() -> impl Strategy<Value = XwaylandStatus> {
    (text(), any::<bool>(), any::<u32>()).prop_map(|(display, running, client_windows)| {
        XwaylandStatus {
            display,
            running,
            client_windows,
        }
    })
}

fn keyboard_layout() -> impl Strategy<Value = KeyboardLayout> {
    (any::<u32>(), text(), text()).prop_map(|(index, short, name)| KeyboardLayout {
        index,
        short,
        name,
    })
}

fn toplevel_status() -> impl Strategy<Value = ToplevelStatus> {
    (
        option::of(window()),
        option::of(text()),
        option::of(text()),
        option::of(any::<u32>()),
        prop::sample::select(vec![
            ToplevelState::Unannounced,
            ToplevelState::Pending,
            ToplevelState::Mapped,
        ]),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(window, app_id, title, pid, status, configured, buffer)| ToplevelStatus {
                window,
                app_id,
                title,
                pid,
                status,
                configured,
                buffer,
            },
        )
}

fn window_info() -> impl Strategy<Value = WindowInfo> {
    (
        window(),
        option::of(text()),
        option::of(text()),
        prop::sample::select(vec![
            WindowKind::Tile,
            WindowKind::Dialog,
            WindowKind::Scratchpad,
        ]),
        option::of(output()),
        option::of(number()),
        any::<bool>(),
    )
        .prop_map(
            |(id, app_id, title, kind, output, workspace, focused)| WindowInfo {
                id,
                app_id,
                title,
                kind,
                output,
                workspace,
                focused,
            },
        )
}

fn message() -> impl Strategy<Value = Message> {
    prop_oneof![
        (any::<u32>(), text()).prop_map(|(protocol, compositor)| Message::Version {
            protocol,
            compositor
        }),
        (
            state_snapshot(),
            option::of(xwayland_status()),
            option::of(keyboard_layout()),
            vec(toplevel_status(), 0..3),
            any::<bool>()
        )
            .prop_map(
                |(state, xwayland, keyboard, toplevels, locked)| Message::State {
                    state,
                    xwayland,
                    keyboard,
                    toplevels,
                    locked,
                }
            ),
        vec(workspace_snapshot(), 0..3).prop_map(|workspaces| Message::Workspaces { workspaces }),
        vec(window_info(), 0..3).prop_map(|windows| Message::Windows { windows }),
        Just(Message::Ok),
        topics().prop_map(|topics| Message::Subscribed { topics }),
        (error_code(), text())
            .prop_map(|(code, message)| Message::Error(IpcError::new(code, message))),
        state_change().prop_map(|change| Message::Event {
            event: Event::from(change)
        }),
        (text(), option::of(text())).prop_map(|(name, text)| Message::Event {
            event: Event::BarTextChanged { name, text }
        }),
        keyboard_layout().prop_map(|layout| Message::Event {
            event: Event::KeyboardLayoutChanged { layout }
        }),
        prop::collection::btree_map(text(), text(), 0..3)
            .prop_map(|texts| Message::BarTexts { texts }),
        text().prop_map(|filter| Message::LogFilter { filter }),
    ]
}

proptest! {
    #[test]
    fn request_round_trips(id in option::of(any::<u64>()), body in request()) {
        let envelope = Envelope::new(id, body);
        let mut line = Vec::new();
        JsonLines.encode(&envelope, &mut line).unwrap();
        prop_assert_eq!(line.pop(), Some(b'\n'));
        prop_assert!(!line.contains(&b'\n'));
        prop_assert_eq!(&decode_request(&line).unwrap(), &envelope);
        prop_assert_eq!(&JsonLines.decode::<Envelope<Request>>(&line).unwrap(), &envelope);
    }

    #[test]
    fn message_round_trips(id in option::of(any::<u64>()), body in message()) {
        let envelope = Envelope::new(id, body);
        let mut line = Vec::new();
        JsonLines.encode(&envelope, &mut line).unwrap();
        prop_assert_eq!(line.pop(), Some(b'\n'));
        prop_assert!(!line.contains(&b'\n'));
        prop_assert_eq!(&JsonLines.decode::<Envelope<Message>>(&line).unwrap(), &envelope);
    }

    #[test]
    fn line_buffer_ignores_how_reads_split(
        lines in vec(vec(any::<u8>().prop_filter("no newline", |b| *b != b'\n'), 0..40), 0..8),
        tail in vec(any::<u8>().prop_filter("no newline", |b| *b != b'\n'), 0..40),
        cuts in vec(any::<prop::sample::Index>(), 0..10),
    ) {
        let mut stream: Vec<u8> = Vec::new();
        for line in &lines {
            stream.extend_from_slice(line);
            stream.push(b'\n');
        }
        stream.extend_from_slice(&tail);
        let mut cuts: Vec<usize> = cuts.iter().map(|i| i.index(stream.len() + 1)).collect();
        cuts.push(0);
        cuts.push(stream.len());
        cuts.sort_unstable();
        let mut buffer = LineBuffer::new(64);
        let mut got: Vec<Vec<u8>> = Vec::new();
        for pair in cuts.windows(2) {
            buffer.push(&stream[pair[0]..pair[1]]);
            while let Some(line) = buffer.pop().unwrap() {
                got.push(line);
                prop_assert!(got.len() <= lines.len(), "more lines than were written");
            }
        }
        prop_assert_eq!(got, lines);
        prop_assert_eq!(buffer.pending(), tail.len());
    }

    #[test]
    fn line_buffer_rejects_long_lines(
        max in 1usize..64,
        extra in 1usize..64,
        newline in any::<bool>(),
        cut in any::<prop::sample::Index>(),
    ) {
        let mut stream = vec![b'x'; max + extra];
        if newline {
            stream.push(b'\n');
        }
        let cut = cut.index(stream.len() + 1);
        let mut buffer = LineBuffer::new(max);
        buffer.push(&stream[..cut]);
        let mut first = buffer.pop();
        if first == Ok(None) {
            buffer.push(&stream[cut..]);
            first = buffer.pop();
        }
        prop_assert_eq!(first, Err(LineTooLong { max }));
        prop_assert_eq!(buffer.pop(), Err(LineTooLong { max }));
    }
}

#[test]
fn line_at_the_maximum_is_accepted() {
    let mut buffer = LineBuffer::new(4);
    buffer.push(b"abcd\nabcd");
    assert_eq!(buffer.pop(), Ok(Some(b"abcd".to_vec())));
    assert_eq!(buffer.pop(), Ok(None));
    buffer.push(b"e");
    assert_eq!(buffer.pop(), Err(LineTooLong { max: 4 }));
}

#[test]
fn empty_lines_are_lines() {
    let mut buffer = LineBuffer::default();
    buffer.push(b"\n\na\n");
    assert_eq!(buffer.pop(), Ok(Some(Vec::new())));
    assert_eq!(buffer.pop(), Ok(Some(Vec::new())));
    assert_eq!(buffer.pop(), Ok(Some(b"a".to_vec())));
    assert_eq!(buffer.pop(), Ok(None));
}
