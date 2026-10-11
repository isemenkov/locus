#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, OUTPUT, ToplevelState, config};
use locus_compositor::Layer;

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
    let a = client.toplevel(&mut h.comp, "a");
    let configure = client.last_configure(&a);
    assert_eq!(configure.size, (960, 1080));
    for state in [
        ToplevelState::TiledLeft,
        ToplevelState::TiledRight,
        ToplevelState::TiledTop,
        ToplevelState::TiledBottom,
        ToplevelState::Activated,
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
}

#[test]
fn second_window_appends_and_takes_focus() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let b = client.toplevel(&mut h.comp, "b");
    let (a_id, b_id) = (h.id("a"), h.id("b"));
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
fn windows_draw_as_rects_until_they_have_a_buffer() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let id = h.id("a");
    let scene = h
        .comp
        .wm()
        .scene(h.comp.output_id(OUTPUT).unwrap())
        .unwrap();
    let content = scene.items[0].content;
    let frame = h.frame(OUTPUT);
    assert_eq!(
        frame,
        [Layer::Solid {
            window: id,
            rect: content,
            color: locus_config::Color::hex("#7aa2f7").unwrap(),
        }],
        "the focused window's border colour"
    );

    client.draw(&mut h.comp, &a.surface, 960, 1080);
    assert_eq!(
        h.frame(OUTPUT),
        [Layer::Surface {
            window: id,
            content,
            clip_radius: 8.0,
        }]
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
