#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{
    BTN_LEFT, Client, Harness, KeyboardInteractivity, OUTPUT, PointerEvent, PopupParent,
    ShellLayer, Toplevel, config, drawn, key,
};
use locus_render::ShellLevel;
use wayland_client::Proxy;
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    Anchor as PopupAnchor, ConstraintAdjustment, Gravity,
};

fn click(h: &mut Harness, x: f64, y: f64) {
    h.comp.pointer_move(OUTPUT, x, y);
    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
}

/// A drawn window `app` of `client`.
fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    window
}

/// The centre of `app`'s tile.
fn centre(h: &Harness, app: &str) -> (f64, f64) {
    let id = h.id(app);
    let (_, rect) = drawn(&h.frame(OUTPUT))
        .into_iter()
        .find(|(w, _)| *w == id)
        .expect("tile drawn");
    (rect.center().x, rect.center().y)
}

#[test]
fn grabbing_popup_takes_the_keyboard_and_an_outside_click_dismisses_it() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut gtk = h.client();
    let mut other = h.client();
    let a = window(&mut h, &mut gtk, "a");
    window(&mut h, &mut other, "b");
    let (ax, ay) = centre(&h, "a");
    click(&mut h, ax, ay);
    gtk.roundtrip(&mut h.comp);
    let serial = gtk.data.button_serial.expect("click delivered");

    let menu = gtk.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 100),
        (10, 10, 1, 1),
        |_| {},
        Some(serial),
    );
    gtk.draw(&mut h.comp, &menu.surface.clone(), 100, 100);
    h.idle();
    gtk.roundtrip(&mut h.comp);
    let menu_index = gtk.surface_index(&menu.surface);
    assert_eq!(gtk.data.focus.last(), Some(&Some(menu_index)));
    h.press(&[key::A]);
    gtk.roundtrip(&mut h.comp);
    assert_eq!(gtk.data.keys.last(), Some(&(key::A, false)));
    assert!(!gtk.data.popups[menu.index].done);

    let (bx, by) = centre(&h, "b");
    click(&mut h, bx, by);
    gtk.roundtrip(&mut h.comp);
    other.roundtrip(&mut h.comp);
    assert!(gtk.data.popups[menu.index].done, "outside click dismisses");
    assert_eq!(h.snapshot().focused_window, Some(h.id("b")));
    assert!(matches!(other.data.focus.last(), Some(Some(_))));
    assert_ne!(gtk.data.focus.last(), Some(&Some(menu_index)));
}

#[test]
fn click_inside_the_menu_keeps_it() {
    let mut h = Harness::new(config().build());
    let mut gtk = h.client();
    let a = window(&mut h, &mut gtk, "a");
    click(&mut h, 500.0, 500.0);
    gtk.roundtrip(&mut h.comp);
    let serial = gtk.data.button_serial.unwrap();
    let menu = gtk.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 100),
        (500, 500, 1, 1),
        |_| {},
        Some(serial),
    );
    gtk.draw(&mut h.comp, &menu.surface.clone(), 100, 100);
    h.idle();
    click(&mut h, 520.0, 520.0);
    gtk.roundtrip(&mut h.comp);
    assert!(!gtk.data.popups[menu.index].done);
    let menu_index = gtk.surface_index(&menu.surface);
    assert!(gtk.data.pointer_events.iter().any(|e| matches!(
        e,
        PointerEvent::Enter { surface: Some(s), .. } if *s == menu_index
    )));
}

#[test]
fn grab_with_a_stale_serial_is_dismissed() {
    let mut h = Harness::new(config().build());
    let mut gtk = h.client();
    let a = window(&mut h, &mut gtk, "a");
    click(&mut h, 100.0, 100.0);
    gtk.roundtrip(&mut h.comp);
    let stale = gtk.data.button_serial.unwrap();
    click(&mut h, 200.0, 200.0);
    gtk.roundtrip(&mut h.comp);
    let menu = gtk.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 100),
        (10, 10, 1, 1),
        |_| {},
        Some(stale),
    );
    gtk.roundtrip(&mut h.comp);
    assert!(gtk.data.popups[menu.index].done);
    assert_eq!(
        gtk.data.focus.last(),
        Some(&Some(a.surface_index(&gtk))),
        "the window keeps the keyboard"
    );
}

#[test]
fn popup_at_the_right_edge_flips_inside_the_output() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let popup = client.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (200, 100),
        (1900, 10, 10, 10),
        |positioner| {
            positioner.set_anchor(PopupAnchor::Right);
            positioner.set_gravity(Gravity::Right);
            positioner.set_constraint_adjustment(ConstraintAdjustment::FlipX);
        },
        None,
    );
    let &(x, _, w, _) = client.data.popups[popup.index].configures.last().unwrap();
    assert_eq!((x, w), (1700, 200), "flipped to the anchor's left");
}

/// `app`'s content rect.
fn content(h: &Harness, app: &str) -> locus_core::Rect<locus_core::Logical> {
    let id = h.id(app);
    drawn(&h.frame(OUTPUT))
        .into_iter()
        .find(|(w, _)| *w == id)
        .expect("tile drawn")
        .1
}

#[test]
fn shadowed_window_popup_is_drawn_where_it_takes_the_pointer() {
    let mut h = Harness::new(config().build());
    let mut firefox = h.client();
    let a = firefox.shadowed_toplevel(&mut h.comp, "a", 20);
    h.idle();
    let tile = content(&h, "a");
    let menu = firefox.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 100),
        (200, 200, 1, 1),
        |positioner| {
            positioner.set_anchor(PopupAnchor::TopLeft);
            positioner.set_gravity(Gravity::BottomRight);
        },
        None,
    );
    let configure = *firefox.data.popups[menu.index].configures.last().unwrap();
    assert_eq!(configure, (200, 200, 100, 100));
    firefox.draw(&mut h.comp, &menu.surface.clone(), 100, 100);
    h.idle();

    let at = (tile.origin.x + 200.0, tile.origin.y + 200.0);
    assert_eq!(
        h.comp.window_popups(OUTPUT),
        [(menu.surface.id().protocol_id(), at)],
        "drawn at the window geometry origin"
    );
    h.comp.pointer_move(OUTPUT, at.0 + 50.0, at.1 + 50.0);
    h.idle();
    firefox.roundtrip(&mut h.comp);
    let menu_index = firefox.surface_index(&menu.surface);
    assert!(firefox.data.pointer_events.iter().any(|e| matches!(
        e,
        PointerEvent::Enter { surface: Some(s), .. } if *s == menu_index
    )));
}

#[test]
fn shadowed_window_popup_flips_at_the_output_edge() {
    let mut h = Harness::new(config().build());
    let mut firefox = h.client();
    let a = firefox.shadowed_toplevel(&mut h.comp, "a", 20);
    h.idle();
    let tile = content(&h, "a");
    #[expect(clippy::cast_possible_truncation, reason = "tiles sit on whole pixels")]
    let right = (1920.0 - tile.origin.x) as i32;
    let anchor = right - 200;
    let popup = firefox.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (200, 100),
        (anchor, 10, 10, 10),
        |positioner| {
            positioner.set_anchor(PopupAnchor::Right);
            positioner.set_gravity(Gravity::Right);
            positioner.set_constraint_adjustment(ConstraintAdjustment::FlipX);
        },
        None,
    );
    let &(x, _, w, _) = firefox.data.popups[popup.index].configures.last().unwrap();
    assert_eq!(
        (x, w),
        (anchor - 200, 200),
        "10 px past the edge flips to the anchor's left"
    );
}

#[test]
fn window_popup_slides_out_of_the_bar() {
    let mut h = Harness::new(config().build());
    let mut bar = h.client();
    bar.bar(&mut h.comp, None, common::Anchor::Top, 30);
    h.idle();
    let mut apps = h.client();
    let a = window(&mut h, &mut apps, "a");
    let tile = content(&h, "a");
    let popup = apps.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 200),
        (100, 10, 1, 1),
        |positioner| {
            positioner.set_anchor(PopupAnchor::TopLeft);
            positioner.set_gravity(Gravity::TopRight);
            positioner.set_constraint_adjustment(ConstraintAdjustment::SlideY);
        },
        None,
    );
    let &(_, y, _, height) = apps.data.popups[popup.index].configures.last().unwrap();
    assert_eq!(
        (tile.origin.y + f64::from(y), height),
        (30.0, 200),
        "slid down to the bar's lower edge"
    );
}

#[test]
fn layer_popup_is_drawn_above_its_level_and_takes_the_pointer() {
    let mut h = Harness::new(config().build());
    let mut apps = h.client();
    window(&mut h, &mut apps, "a");
    let mut bar = h.client();
    let shell = bar.bar(&mut h.comp, None, common::Anchor::Top, 30);
    h.idle();
    click(&mut h, 100.0, 10.0);
    bar.roundtrip(&mut h.comp);
    let serial = bar.data.button_serial.unwrap();
    let menu = bar.popup_on(
        &mut h.comp,
        PopupParent::Layer(&shell),
        (150, 200),
        (100, 30, 1, 1),
        |positioner| {
            positioner.set_anchor(PopupAnchor::BottomRight);
            positioner.set_gravity(Gravity::BottomRight);
        },
        Some(serial),
    );
    let configure = *bar.data.popups[menu.index].configures.last().unwrap();
    assert_eq!(configure, (101, 31, 150, 200));
    bar.draw(&mut h.comp, &menu.surface.clone(), 150, 200);
    h.idle();

    let popups = h.comp.shell_popups(OUTPUT);
    assert_eq!(
        popups,
        [(
            menu.surface.id().protocol_id(),
            (101.0, 31.0),
            ShellLevel::Top
        )]
    );
    let menu_index = bar.surface_index(&menu.surface);
    assert_eq!(bar.data.focus.last(), Some(&Some(menu_index)));

    h.comp.pointer_move(OUTPUT, 150.0, 100.0);
    h.idle();
    bar.roundtrip(&mut h.comp);
    assert!(bar.data.pointer_events.iter().any(|e| matches!(
        e,
        PointerEvent::Enter { surface: Some(s), .. } if *s == menu_index
    )));

    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
    bar.roundtrip(&mut h.comp);
    assert!(!bar.data.popups[menu.index].done, "a click on the menu");
    click(&mut h, 900.0, 600.0);
    bar.roundtrip(&mut h.comp);
    assert!(bar.data.popups[menu.index].done, "a click on the window");
    h.idle();
    assert!(
        h.comp.shell_popups(OUTPUT).is_empty(),
        "a dismissed menu is not drawn"
    );
}

#[test]
fn exclusive_layer_beats_a_window_menu() {
    let mut h = Harness::new(config().build());
    let mut gtk = h.client();
    let a = window(&mut h, &mut gtk, "a");
    click(&mut h, 100.0, 100.0);
    gtk.roundtrip(&mut h.comp);
    let serial = gtk.data.button_serial.unwrap();
    let menu = gtk.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 100),
        (10, 10, 1, 1),
        |_| {},
        Some(serial),
    );
    gtk.draw(&mut h.comp, &menu.surface.clone(), 100, 100);
    h.idle();
    let mut fuzzel = h.client();
    let launcher = fuzzel.layer_surface(&mut h.comp, None, ShellLayer::Overlay, |role| {
        role.set_size(400, 300);
        role.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    });
    fuzzel.draw(&mut h.comp, &launcher.surface.clone(), 400, 300);
    h.idle();
    gtk.roundtrip(&mut h.comp);
    fuzzel.roundtrip(&mut h.comp);
    assert!(gtk.data.popups[menu.index].done);
    assert_eq!(
        fuzzel.data.focus.last(),
        Some(&Some(fuzzel.surface_index(&launcher.surface)))
    );
}

#[test]
fn menu_of_the_exclusive_layer_gets_the_keyboard() {
    let mut h = Harness::new(config().build());
    let mut fuzzel = h.client();
    let launcher = fuzzel.layer_surface(&mut h.comp, None, ShellLayer::Overlay, |role| {
        role.set_size(400, 300);
        role.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    });
    fuzzel.draw(&mut h.comp, &launcher.surface.clone(), 400, 300);
    h.idle();
    click(&mut h, 960.0, 540.0);
    fuzzel.roundtrip(&mut h.comp);
    let serial = fuzzel.data.button_serial.unwrap();
    let menu = fuzzel.popup_on(
        &mut h.comp,
        PopupParent::Layer(&launcher),
        (100, 100),
        (10, 10, 1, 1),
        |_| {},
        Some(serial),
    );
    fuzzel.draw(&mut h.comp, &menu.surface.clone(), 100, 100);
    h.idle();
    fuzzel.roundtrip(&mut h.comp);
    assert!(!fuzzel.data.popups[menu.index].done);
    assert_eq!(
        fuzzel.data.focus.last(),
        Some(&Some(fuzzel.surface_index(&menu.surface)))
    );
    menu.role.destroy();
    menu.xdg.destroy();
    fuzzel.roundtrip(&mut h.comp);
    h.idle();
    fuzzel.roundtrip(&mut h.comp);
    assert_eq!(
        fuzzel.data.focus.last(),
        Some(&Some(fuzzel.surface_index(&launcher.surface)))
    );
}
