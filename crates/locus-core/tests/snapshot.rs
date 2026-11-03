#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::num::{NonZeroU32, NonZeroU64};

use locus_core::{
    ColumnInfo, ColumnSnapshot, ColumnWidth, LayoutKind, OutputId, OutputName, OutputSnapshot,
    OverlaySnapshot, OwnerSnapshot, Point, Proportion, Rect, ScratchpadName, ScratchpadSnapshot,
    ScratchpadStatus, ScrollOffset, Size, StateSnapshot, TrackSnapshot, WindowId, WorkspaceNumber,
    WorkspaceSnapshot,
};

fn window(n: u64) -> WindowId {
    WindowId::from_raw(NonZeroU64::new(n).unwrap())
}

fn output(n: u32) -> OutputId {
    OutputId::from_raw(NonZeroU32::new(n).unwrap())
}

fn number(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

fn column(id: u64, app: &str) -> ColumnSnapshot {
    ColumnSnapshot {
        window: window(id),
        width: ColumnWidth::FULL,
        app_id: Some(app.to_owned()),
        title: None,
    }
}

#[allow(clippy::too_many_lines, reason = "one literal fixture")]
fn populated() -> StateSnapshot {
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
                output: Some(output(1)),
                number: number(1),
                active: true,
                layout: LayoutKind::Scroll,
                scroll: ScrollOffset(960.0),
                focus: Some(window(2)),
                fullscreen: None,
                urgent: false,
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
            },
            WorkspaceSnapshot {
                output: Some(output(2)),
                number: number(2),
                active: true,
                layout: LayoutKind::Grid,
                scroll: ScrollOffset(0.0),
                focus: Some(window(3)),
                fullscreen: Some(window(3)),
                urgent: true,
                columns: vec![column(3, "mpv")],
                track: None,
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
                owner: OwnerSnapshot::Workspace {
                    output: Some(output(1)),
                    number: number(1),
                },
                app_id: Some("polkit".to_owned()),
                title: None,
            },
            OverlaySnapshot {
                window: window(7),
                owner: OwnerSnapshot::Scratchpad(ScratchpadName::new("term").unwrap()),
                app_id: None,
                title: None,
            },
        ],
        scratchpads: vec![
            ScratchpadSnapshot {
                name: ScratchpadName::new("term").unwrap(),
                status: ScratchpadStatus::Open,
                output: Some(output(1)),
                window: Some(window(6)),
                app_id: Some("foot".to_owned()),
                title: Some("~".to_owned()),
            },
            ScratchpadSnapshot {
                name: ScratchpadName::new("music").unwrap(),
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

#[test]
fn snapshot_round_trips_through_json() {
    let snapshot = populated();
    let json = serde_json::to_string(&snapshot).unwrap();
    assert_eq!(
        serde_json::from_str::<StateSnapshot>(&json).unwrap(),
        snapshot
    );
}

#[test]
fn snapshot_wire_format() {
    insta::assert_json_snapshot!(populated());
}

#[test]
fn snapshot_without_track_still_deserializes() {
    let mut value = serde_json::to_value(populated()).unwrap();
    for workspace in value["workspaces"].as_array_mut().unwrap() {
        workspace.as_object_mut().unwrap().remove("track");
    }
    let snapshot: StateSnapshot = serde_json::from_value(value).unwrap();
    assert!(snapshot.workspaces.iter().all(|w| w.track.is_none()));
}
