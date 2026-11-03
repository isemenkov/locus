#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Anchor, Harness, OUTPUT, ToplevelState, config};
use locus_compositor::Layer;
use locus_core::{LayoutKind, Point, Rect, Size};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;

#[test]
fn globals_are_advertised() {
    let mut h = Harness::new(config().build());
    let client = h.client();
    for global in [
        "wl_compositor",
        "wl_subcompositor",
        "wl_shm",
        "xdg_wm_base",
        "wl_seat",
        "wl_output",
        "zxdg_output_manager_v1",
        "wl_data_device_manager",
    ] {
        assert!(
            client.data.globals.iter().any(|g| g == global),
            "{global} missing from {:?}",
            client.data.globals
        );
    }
}

#[test]
fn first_configure_carries_the_tile_size() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.pending_toplevel(&mut h.comp, "a");
    let configure = client.last_configure(&a);
    assert_eq!(configure.size, (960, 1080));
    for state in [
        ToplevelState::TiledLeft,
        ToplevelState::TiledRight,
        ToplevelState::TiledTop,
        ToplevelState::TiledBottom,
    ] {
        assert!(
            configure.states.contains(&state),
            "{state:?} in {configure:?}"
        );
    }
    assert_eq!(
        client.window(&a).configures.len(),
        1,
        "one configure per batch"
    );

    client.draw(&mut h.comp, &a.surface, 960, 1080);
    let configure = client.last_configure(&a);
    assert_eq!(configure.size, (960, 1080));
    assert!(configure.states.contains(&ToplevelState::Activated));
}

#[test]
fn second_window_appends_and_takes_focus_when_it_draws() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let b = client.pending_toplevel(&mut h.comp, "b");
    let (a_id, b_id) = (h.id("a"), h.id("b"));
    assert_eq!(
        h.snapshot().focused_window,
        Some(a_id),
        "not before it draws"
    );
    assert_eq!(client.data.focus.last(), Some(&Some(a.index)));

    client.draw(&mut h.comp, &b.surface, 960, 1080);
    let snapshot = h.snapshot();
    let columns: Vec<_> = snapshot.workspaces[0]
        .columns
        .iter()
        .map(|c| c.window)
        .collect();
    assert_eq!(columns, [a_id, b_id]);
    assert_eq!(snapshot.focused_window, Some(b_id));
    assert_eq!(client.last_configure(&b).size, (960, 1080));
    assert!(
        !client
            .last_configure(&a)
            .states
            .contains(&ToplevelState::Activated)
    );
    assert!(
        client
            .last_configure(&b)
            .states
            .contains(&ToplevelState::Activated)
    );
    assert_eq!(client.data.focus.last(), Some(&Some(b.index)));
}

#[test]
fn a_window_joins_the_layout_in_the_frame_of_its_first_buffer() {
    let mut h = Harness::new(config().layout(LayoutKind::Grid).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let a_id = h.id("a");
    let full = Rect::new(Point::new(0.0, 0.0), Size::new(1920.0, 1080.0));
    let half = |x| Rect::new(Point::new(x, 0.0), Size::new(960.0, 1080.0));
    let a_configures = client.window(&a).configures.len();

    let b = client.pending_toplevel(&mut h.comp, "b");
    let b_id = h.id("b");
    assert_eq!(client.last_configure(&b).size, (960, 1080));
    assert_eq!(
        client.window(&a).configures.len(),
        a_configures,
        "the neighbour waits"
    );
    h.idle();
    assert_eq!(
        common::drawn(&h.frame(OUTPUT)),
        [(a_id, full)],
        "no placeholder"
    );

    client.draw(&mut h.comp, &b.surface, 960, 1080);
    assert_eq!(client.last_configure(&a).size, (960, 1080));
    h.clock.advance(Duration::from_secs(1));
    h.idle();
    assert_eq!(
        common::drawn(&h.frame(OUTPUT)),
        [(a_id, half(0.0)), (b_id, half(960.0))]
    );
    assert!(
        h.frame(OUTPUT)
            .iter()
            .all(|layer| !matches!(layer, Layer::Solid { .. })),
        "never a solid"
    );
}

#[test]
fn destroying_the_focus_focuses_the_neighbour() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let b = client.toplevel(&mut h.comp, "b");
    let a_id = h.id("a");
    client.destroy(&mut h.comp, &b);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.focused_window, Some(a_id));
    assert_eq!(snapshot.workspaces[0].columns.len(), 1);
    assert_eq!(client.data.focus.last(), Some(&Some(a.index)));
    assert!(
        client
            .last_configure(&a)
            .states
            .contains(&ToplevelState::Activated)
    );
}

#[test]
fn null_buffer_unmaps_and_a_new_initial_commit_maps_again() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let first = h.id("a");
    client.draw(&mut h.comp, &a.surface, 1920, 1080);
    client.unmap(&mut h.comp, &a.surface);
    assert_eq!(h.snapshot().workspaces[0].columns, []);
    assert_eq!(h.comp.window("a"), None);

    let before = client.window(&a).configures.len();
    a.surface.commit();
    client.roundtrip(&mut h.comp);
    let second = h.id("a");
    assert!(second > first, "ids are never reused");
    assert_eq!(client.window(&a).configures.len(), before + 1);
}

#[test]
fn title_changes_reach_wm_without_moving_the_window() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    a.role.set_title("hello".into());
    client.roundtrip(&mut h.comp);
    let snapshot = h.snapshot();
    assert_eq!(
        snapshot.workspaces[0].columns[0].title.as_deref(),
        Some("hello")
    );
}

#[test]
fn popups_are_configured_inside_the_output() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.draw(&mut h.comp, &a.surface, 1920, 1080);
    let popup = client.popup(&mut h.comp, &a, (200, 100), (1900, 10, 10, 10));
    let &(left, top, width, height) = client.data.popups[popup]
        .configures
        .last()
        .expect("popup configured");
    assert_eq!((width, height), (200, 100));
    assert!(
        left >= 0 && top >= 0 && left + width <= 1920 && top + height <= 1080,
        "popup at {left},{top} leaves the output"
    );
    assert!(h.snapshot().overlays.is_empty(), "popups never reach wm");
}

#[test]
fn fullscreen_before_the_first_commit_covers_the_output() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    let b = client.pending_toplevel_with(&mut h.comp, "b", |t| t.set_fullscreen(None));
    assert_eq!(client.window(&b).configures.len(), 1, "one configure");
    let configure = client.last_configure(&b);
    assert_eq!(configure.size, (1920, 1080));
    assert!(configure.states.contains(&ToplevelState::Fullscreen));

    client.draw(&mut h.comp, &b.surface, 1920, 1080);
    let (a_id, b_id) = (h.id("a"), h.id("b"));
    let snapshot = h.snapshot();
    let columns: Vec<_> = snapshot.workspaces[0]
        .columns
        .iter()
        .map(|c| c.window)
        .collect();
    assert_eq!(columns, [a_id, b_id], "it keeps its column");
    assert_eq!(snapshot.workspaces[0].fullscreen, Some(b_id));
    assert_eq!(snapshot.focused_window, Some(b_id));
    let frame = h.frame(OUTPUT);
    assert!(frame.iter().all(|l| l.window() != Some(a_id)), "{frame:#?}");
    assert!(
        frame.contains(&Layer::Surface {
            window: b_id,
            content: Rect::new(Point::origin(), Size::new(1920.0, 1080.0)),
            clip_radius: 0.0,
        }),
        "{frame:#?}"
    );
    assert!(
        !frame.iter().any(|l| matches!(l, Layer::Border { .. })),
        "{frame:#?}"
    );
}

#[test]
fn maximize_before_the_first_commit_opens_a_tile() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    let b = client.pending_toplevel_with(&mut h.comp, "b", XdgToplevel::set_maximized);
    assert_eq!(client.window(&b).configures.len(), 1, "one configure");
    assert_eq!(client.last_configure(&b).size, (960, 1080));

    client.draw(&mut h.comp, &b.surface, 960, 1080);
    let (a_id, b_id) = (h.id("a"), h.id("b"));
    let snapshot = h.snapshot();
    let columns: Vec<_> = snapshot.workspaces[0]
        .columns
        .iter()
        .map(|c| c.window)
        .collect();
    assert_eq!(columns, [a_id, b_id]);
    assert_eq!(snapshot.focused_window, Some(b_id));
    assert_eq!(client.data.focus.last(), Some(&Some(b.index)));
}

#[test]
fn fullscreen_after_mapping_covers_the_output_until_unset() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let a_id = h.id("a");

    a.role.set_fullscreen(None);
    client.roundtrip(&mut h.comp);
    let configure = client.last_configure(&a);
    assert_eq!(configure.size, (1920, 1080));
    assert!(configure.states.contains(&ToplevelState::Fullscreen));
    assert_eq!(h.snapshot().workspaces[0].fullscreen, Some(a_id));

    a.role.unset_fullscreen();
    client.roundtrip(&mut h.comp);
    let configure = client.last_configure(&a);
    assert_eq!(configure.size, (960, 1080));
    assert!(!configure.states.contains(&ToplevelState::Fullscreen));
    assert_eq!(h.snapshot().workspaces[0].fullscreen, None);
}

#[test]
fn a_fullscreen_request_not_granted_still_gets_a_configure() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.toplevel(&mut h.comp, "b");
    let before = client.window(&a).configures.len();

    a.role.set_fullscreen(None);
    client.roundtrip(&mut h.comp);
    assert_eq!(client.window(&a).configures.len(), before + 1);
    let configure = client.last_configure(&a);
    assert!(!configure.states.contains(&ToplevelState::Fullscreen));
    assert_eq!(h.snapshot().workspaces[0].fullscreen, None);
}

#[test]
fn a_fullscreen_window_is_drawn_above_the_bar() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    client.bar(&mut h.comp, None, Anchor::Top, 28);
    let a = client.toplevel(&mut h.comp, "a");
    a.role.set_fullscreen(None);
    client.roundtrip(&mut h.comp);
    assert_eq!(client.last_configure(&a).size, (1920, 1080));
    client.draw(&mut h.comp, &a.surface, 1920, 1080);
    let a_id = h.id("a");

    let frame = h.frame(OUTPUT);
    let shell = frame
        .iter()
        .position(|l| matches!(l, Layer::Shell { .. }))
        .expect("bar drawn");
    let window = frame
        .iter()
        .position(|l| l.window() == Some(a_id))
        .expect("window drawn");
    assert!(shell < window, "{frame:#?}");
}

#[test]
fn maximize_after_mapping_changes_nothing() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let before = client.window(&a).configures.len();
    let column = h.snapshot().workspaces[0].columns[0].clone();

    a.role.set_maximized();
    client.roundtrip(&mut h.comp);
    assert_eq!(client.window(&a).configures.len(), before, "no configure");
    assert_eq!(h.snapshot().workspaces[0].columns[0], column);
}
