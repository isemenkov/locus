#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{
    BTN_LEFT, Harness, KeyboardInteractivity, OUTPUT, ShellLayer, ToplevelState, config, key,
};
use locus_config::{Key, Modifiers};
use locus_core::{Action, WorkspaceNumber, WorkspaceRef};

fn harness() -> Harness {
    Harness::new(
        config()
            .bind(
                Modifiers::SUPER,
                Key::_2,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .build(),
    )
}

/// A 400×300 layer surface centred on the output with `interactivity`.
fn launcher(
    h: &mut Harness,
    client: &mut common::Client,
    layer: ShellLayer,
    interactivity: KeyboardInteractivity,
) -> common::ShellSurface {
    let shell = client.layer_surface(&mut h.comp, None, layer, |role| {
        role.set_size(400, 300);
        role.set_keyboard_interactivity(interactivity);
    });
    let surface = shell.surface.clone();
    client.draw(&mut h.comp, &surface, 400, 300);
    h.idle();
    client.roundtrip(&mut h.comp);
    shell
}

fn click(h: &mut Harness, x: f64, y: f64) {
    h.comp.pointer_move(OUTPUT, x, y);
    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
}

#[test]
fn exclusive_overlay_takes_the_keyboard_and_gives_it_back() {
    let mut h = harness();
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    apps.draw(&mut h.comp, &window.surface.clone(), 1920, 1080);
    let window_index = window.surface_index(&apps);
    assert_eq!(apps.data.focus.last(), Some(&Some(window_index)));

    let mut fuzzel = h.client();
    let shell = launcher(
        &mut h,
        &mut fuzzel,
        ShellLayer::Overlay,
        KeyboardInteractivity::Exclusive,
    );
    apps.roundtrip(&mut h.comp);
    let shell_index = fuzzel.surface_index(&shell.surface);
    assert_eq!(fuzzel.data.focus.last(), Some(&Some(shell_index)));
    assert_eq!(
        apps.data.focus.last(),
        Some(&None),
        "the window lost the keys"
    );
    assert!(
        apps.last_configure(&window)
            .states
            .contains(&ToplevelState::Activated),
        "the window stays activated under a launcher"
    );

    h.press(&[key::A]);
    fuzzel.roundtrip(&mut h.comp);
    assert_eq!(fuzzel.data.keys, [(key::A, true), (key::A, false)]);

    fuzzel.unmap(&mut h.comp, &shell.surface.clone());
    h.idle();
    apps.roundtrip(&mut h.comp);
    assert_eq!(apps.data.focus.last(), Some(&Some(window_index)));
}

#[test]
fn exclusive_layer_destroyed_returns_the_keyboard() {
    let mut h = harness();
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    apps.draw(&mut h.comp, &window.surface.clone(), 1920, 1080);
    let mut fuzzel = h.client();
    let shell = launcher(
        &mut h,
        &mut fuzzel,
        ShellLayer::Top,
        KeyboardInteractivity::Exclusive,
    );
    shell.role.destroy();
    shell.surface.destroy();
    fuzzel.roundtrip(&mut h.comp);
    h.idle();
    apps.roundtrip(&mut h.comp);
    assert_eq!(
        apps.data.focus.last(),
        Some(&Some(window.surface_index(&apps)))
    );
}

#[test]
fn bindings_still_fire_while_a_layer_has_the_keyboard() {
    let mut h = harness();
    let mut fuzzel = h.client();
    launcher(
        &mut h,
        &mut fuzzel,
        ShellLayer::Overlay,
        KeyboardInteractivity::Exclusive,
    );
    h.press(&[key::LEFTMETA, key::N2]);
    fuzzel.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().outputs[0].active_workspace.get().get(), 2);
    assert!(
        fuzzel.data.keys.iter().all(|&(k, _)| k != key::N2),
        "{:?}",
        fuzzel.data.keys
    );
}

#[test]
fn the_polkit_prompt_gets_bindings_except_layout_switches() {
    let mut h = Harness::new(
        config()
            .bind(
                Modifiers::SUPER,
                Key::_2,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .bind(Modifiers::SUPER, Key::l, Action::NextKeyboardLayout)
            .build(),
    );
    let mut agent = h.client();
    let shell = agent.layer_surface_named(
        &mut h.comp,
        None,
        ShellLayer::Overlay,
        "locus-polkit",
        |role| {
            role.set_size(400, 300);
            role.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        },
    );
    let surface = shell.surface.clone();
    agent.draw(&mut h.comp, &surface, 400, 300);
    h.idle();
    agent.roundtrip(&mut h.comp);
    assert_eq!(
        agent.data.focus.last(),
        Some(&Some(agent.surface_index(&surface)))
    );

    h.press(&[key::LEFTMETA, key::N2]);
    agent.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().outputs[0].active_workspace.get().get(), 1);
    assert!(
        agent.data.keys.contains(&(key::N2, true)),
        "the prompt gets the key: {:?}",
        agent.data.keys
    );

    agent.data.keys.clear();
    h.press(&[key::LEFTMETA, key::L]);
    agent.roundtrip(&mut h.comp);
    assert!(
        agent.data.keys.iter().all(|&(k, _)| k != key::L),
        "the layout switch runs: {:?}",
        agent.data.keys
    );

    agent.unmap(&mut h.comp, &surface);
    h.idle();
    h.press(&[key::LEFTMETA, key::N2]);
    assert_eq!(h.snapshot().outputs[0].active_workspace.get().get(), 2);
}

#[test]
fn on_demand_layer_takes_the_keyboard_on_click_only() {
    let mut h = harness();
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    apps.draw(&mut h.comp, &window.surface.clone(), 1920, 1080);
    let window_index = window.surface_index(&apps);
    let mut panel = h.client();
    let shell = launcher(
        &mut h,
        &mut panel,
        ShellLayer::Top,
        KeyboardInteractivity::OnDemand,
    );
    let shell_index = panel.surface_index(&shell.surface);
    assert!(panel.data.focus.is_empty(), "mapping alone gives nothing");

    click(&mut h, 960.0, 540.0);
    panel.roundtrip(&mut h.comp);
    apps.roundtrip(&mut h.comp);
    assert_eq!(panel.data.focus.last(), Some(&Some(shell_index)));
    assert_eq!(apps.data.focus.last(), Some(&None));

    click(&mut h, 20.0, 20.0);
    panel.roundtrip(&mut h.comp);
    apps.roundtrip(&mut h.comp);
    assert_eq!(panel.data.focus.last(), Some(&None));
    assert_eq!(apps.data.focus.last(), Some(&Some(window_index)));
}

#[test]
fn exclusive_below_the_scene_acts_on_demand() {
    let mut h = harness();
    let mut desktop = h.client();
    let shell = launcher(
        &mut h,
        &mut desktop,
        ShellLayer::Bottom,
        KeyboardInteractivity::Exclusive,
    );
    assert!(desktop.data.focus.is_empty(), "nothing until a click");
    click(&mut h, 960.0, 540.0);
    desktop.roundtrip(&mut h.comp);
    assert_eq!(
        desktop.data.focus.last(),
        Some(&Some(desktop.surface_index(&shell.surface)))
    );
}

#[test]
fn interactivity_none_never_takes_the_keyboard() {
    let mut h = harness();
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    apps.draw(&mut h.comp, &window.surface.clone(), 1920, 1080);
    let mut bar = h.client();
    launcher(
        &mut h,
        &mut bar,
        ShellLayer::Top,
        KeyboardInteractivity::None,
    );
    click(&mut h, 960.0, 540.0);
    bar.roundtrip(&mut h.comp);
    apps.roundtrip(&mut h.comp);
    assert!(bar.data.focus.is_empty(), "never focused");
    assert_eq!(
        apps.data.focus.last(),
        Some(&Some(window.surface_index(&apps)))
    );
}

#[test]
fn newest_exclusive_layer_wins() {
    let mut h = harness();
    let mut first = h.client();
    launcher(
        &mut h,
        &mut first,
        ShellLayer::Overlay,
        KeyboardInteractivity::Exclusive,
    );
    let mut second = h.client();
    let shell = launcher(
        &mut h,
        &mut second,
        ShellLayer::Top,
        KeyboardInteractivity::Exclusive,
    );
    first.roundtrip(&mut h.comp);
    assert_eq!(first.data.focus.last(), Some(&None));
    assert_eq!(
        second.data.focus.last(),
        Some(&Some(second.surface_index(&shell.surface)))
    );
}
