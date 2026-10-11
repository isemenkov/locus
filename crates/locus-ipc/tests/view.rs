#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{number, output, populated, window};
use locus_core::StateSnapshot;
use locus_ipc::{WindowInfo, WindowKind, windows, workspaces};

fn info(id: u64, kind: WindowKind, output_id: Option<u32>, workspace: Option<u8>) -> WindowInfo {
    WindowInfo {
        id: window(id),
        app_id: None,
        title: None,
        kind,
        output: output_id.map(output),
        workspace: workspace.map(number),
        focused: false,
    }
}

#[test]
fn workspaces_are_the_snapshot_list() {
    let state = populated();
    assert_eq!(workspaces(&state), state.workspaces);
}

#[test]
fn windows_list_tiles_dialogs_then_scratchpads() {
    let got = windows(&populated());
    let expected = vec![
        WindowInfo {
            app_id: Some("foot".into()),
            ..info(1, WindowKind::Tile, Some(1), Some(1))
        },
        WindowInfo {
            app_id: Some("firefox".into()),
            title: Some("Inbox".into()),
            ..info(2, WindowKind::Tile, Some(1), Some(1))
        },
        WindowInfo {
            app_id: Some("mpv".into()),
            ..info(3, WindowKind::Tile, Some(2), Some(2))
        },
        WindowInfo {
            app_id: Some("firefox".into()),
            title: Some("Save as".into()),
            ..info(4, WindowKind::Dialog, Some(1), Some(1))
        },
        WindowInfo {
            app_id: Some("firefox".into()),
            title: Some("Overwrite?".into()),
            ..info(5, WindowKind::Dialog, Some(1), Some(1))
        },
        WindowInfo {
            app_id: Some("polkit".into()),
            ..info(8, WindowKind::Dialog, Some(2), Some(1))
        },
        info(7, WindowKind::Dialog, Some(1), None),
        WindowInfo {
            app_id: Some("foot".into()),
            title: Some("~".into()),
            focused: true,
            ..info(6, WindowKind::Scratchpad, Some(1), None)
        },
        WindowInfo {
            app_id: Some("ncmpcpp".into()),
            ..info(9, WindowKind::Scratchpad, None, None)
        },
    ];
    assert_eq!(got, expected);
}

#[test]
fn focus_follows_the_snapshot() {
    let state = StateSnapshot {
        focused_window: Some(window(4)),
        ..populated()
    };
    let focused: Vec<_> = windows(&state)
        .into_iter()
        .filter(|w| w.focused)
        .map(|w| w.id)
        .collect();
    assert_eq!(focused, [window(4)]);
}

#[test]
fn dialog_of_an_unknown_owner_has_no_place() {
    let mut state = populated();
    state.overlays[0].owner = locus_core::OwnerSnapshot::Window(window(99));
    let dialogs: Vec<_> = windows(&state)
        .into_iter()
        .filter(|w| w.kind == WindowKind::Dialog)
        .map(|w| (w.id, w.output, w.workspace))
        .collect();
    assert_eq!(dialogs[0], (window(4), None, None));
    assert_eq!(dialogs[1], (window(5), None, None));
}

#[test]
fn empty_snapshot_has_no_windows() {
    let state = StateSnapshot {
        outputs: Vec::new(),
        workspaces: Vec::new(),
        overlays: Vec::new(),
        scratchpads: Vec::new(),
        focused_output: None,
        focused_window: None,
    };
    assert_eq!(windows(&state), []);
    assert_eq!(workspaces(&state), []);
}
