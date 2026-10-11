#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, OUTPUT, drawn, us};
use locus_compositor::Layer;
use locus_config::{Color, Config, ConfigBuilder};
use locus_core::{Point, Rect, Size, WindowId};

/// The default appearance (2 px border, radius 8, scrim) without gaps.
fn decorated() -> ConfigBuilder {
    Config::builder().gaps(0.0, 0.0).keyboard(us())
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<locus_core::Logical> {
    Rect::new(Point::new(x, y), Size::new(w, h))
}

fn border_of(layers: &[Layer], window: WindowId) -> Option<(Rect<locus_core::Logical>, Color)> {
    layers.iter().find_map(|layer| match *layer {
        Layer::Border {
            window: w,
            frame,
            color,
            ..
        } if w == window => Some((frame, color)),
        _ => None,
    })
}

#[test]
fn tiles_are_configured_inside_their_border() {
    let mut h = Harness::new(decorated().default_width(0.5).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    assert_eq!(client.last_configure(&a).size, (956, 1076));
    client.draw(&mut h.comp, &a.surface, 956, 1076);
    let id = h.id("a");
    let frame = h.frame(OUTPUT);
    assert_eq!(drawn(&frame), [(id, rect(2.0, 2.0, 956.0, 1076.0))]);
    let border = Config::default().appearance.border;
    assert_eq!(
        border_of(&frame, id),
        Some((rect(0.0, 0.0, 960.0, 1080.0), border.active))
    );
}

#[test]
fn borders_follow_focus() {
    let mut h = Harness::new(decorated().default_width(0.5).build());
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    client.toplevel(&mut h.comp, "b");
    let frame = h.frame(OUTPUT);
    let border = Config::default().appearance.border;
    assert_eq!(border_of(&frame, h.id("a")).unwrap().1, border.inactive);
    assert_eq!(border_of(&frame, h.id("b")).unwrap().1, border.active);
}

#[test]
fn dialogs_get_a_border_around_their_size_and_a_scrim_below() {
    let mut h = Harness::new(decorated().build());
    let mut client = h.client();
    let parent = client.toplevel(&mut h.comp, "app");
    client.draw(&mut h.comp, &parent.surface, 1916, 1076);
    let dialog = client.toplevel_with(&mut h.comp, "app-dialog", |t| {
        t.set_parent(Some(&parent.role));
    });
    client.draw(&mut h.comp, &dialog.surface, 400, 300);
    assert_eq!(client.last_configure(&dialog).size, (400, 300));
    let id = h.id("app-dialog");
    let frame = h.frame(OUTPUT);
    let kinds: Vec<_> = frame
        .iter()
        .map(|layer| match layer {
            Layer::Solid { .. } => "solid",
            Layer::Border { .. } => "border",
            Layer::Surface { .. } => "surface",
            Layer::Scrim { .. } => "scrim",
            Layer::Shell { .. } => "shell",
        })
        .collect();
    assert_eq!(kinds, ["surface", "border", "scrim", "surface", "border"]);
    assert_eq!(
        frame[2],
        Layer::Scrim {
            rect: rect(0.0, 0.0, 1920.0, 1080.0),
            color: Color::rgba(0, 0, 0, 0x66),
        }
    );
    assert_eq!(drawn(&frame)[1], (id, rect(760.0, 390.0, 400.0, 300.0)));
    assert_eq!(
        border_of(&frame, id).unwrap().0,
        rect(758.0, 388.0, 404.0, 304.0)
    );
}

#[test]
fn a_transparent_scrim_is_off() {
    let mut h = Harness::new(decorated().scrim("#00000000").build());
    let mut client = h.client();
    let parent = client.toplevel(&mut h.comp, "app");
    client.toplevel_with(&mut h.comp, "app-dialog", |t| {
        t.set_parent(Some(&parent.role));
    });
    assert!(
        h.frame(OUTPUT)
            .iter()
            .all(|layer| !matches!(layer, Layer::Scrim { .. }))
    );
}

#[test]
fn square_corners_and_no_border() {
    let mut h = Harness::new(
        decorated()
            .border(0.0, "#ffffff", "#000000", "#ff0000")
            .corner_radius(0.0)
            .build(),
    );
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    assert_eq!(client.last_configure(&a).size, (1920, 1080));
    client.draw(&mut h.comp, &a.surface, 1920, 1080);
    assert_eq!(
        h.frame(OUTPUT),
        [Layer::Surface {
            window: h.id("a"),
            content: rect(0.0, 0.0, 1920.0, 1080.0),
            clip_radius: 0.0,
        }]
    );
}
