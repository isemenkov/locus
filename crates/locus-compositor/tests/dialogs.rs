#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, OUTPUT, config};
use locus_compositor::Layer;
use locus_core::{Point, Rect, Size};

#[test]
fn child_with_parent_is_an_overlay_sized_by_the_client() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let parent = client.toplevel(&mut h.comp, "app");
    client.draw(&mut h.comp, &parent.surface, 1920, 1080);
    let dialog = client.pending_toplevel_with(&mut h.comp, "app-dialog", |t| {
        t.set_parent(Some(&parent.role));
    });
    assert_eq!(client.last_configure(&dialog).size, (0, 0));
    let id = h.id("app-dialog");
    assert!(h.snapshot().overlays.is_empty(), "placed when it draws");

    client.draw(&mut h.comp, &dialog.surface, 400, 300);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.overlays.len(), 1);
    assert_eq!(snapshot.overlays[0].window, id);
    assert_eq!(snapshot.focused_window, Some(id));
    assert_eq!(client.last_configure(&dialog).size, (400, 300));
    let frame = h.frame(OUTPUT);
    assert!(
        frame
            .iter()
            .all(|layer| !matches!(layer, Layer::Solid { .. })),
        "never a solid: {frame:#?}"
    );
    assert_eq!(
        frame.last().unwrap(),
        &Layer::Surface {
            window: id,
            content: Rect::new(Point::new(760.0, 390.0), Size::new(400.0, 300.0)),
            clip_radius: 8.0,
        }
    );
    assert!(
        matches!(frame[frame.len() - 2], Layer::Scrim { .. }),
        "the scrim dims the parent: {frame:#?}"
    );
}

#[test]
fn fixed_size_toplevel_is_a_dialog() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    client.toplevel(&mut h.comp, "app");
    let fixed = client.pending_toplevel_with(&mut h.comp, "picker", |t| {
        t.set_min_size(300, 200);
        t.set_max_size(300, 200);
    });
    assert_eq!(client.last_configure(&fixed).size, (0, 0));
    client.draw(&mut h.comp, &fixed.surface, 300, 200);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.overlays.len(), 1);
    assert_eq!(snapshot.overlays[0].window, h.id("picker"));
    assert_eq!(snapshot.workspaces[0].columns.len(), 1);
}

#[test]
fn closing_the_dialog_returns_focus_to_its_parent() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let parent = client.toplevel(&mut h.comp, "app");
    let dialog = client.toplevel_with(&mut h.comp, "app-dialog", |t| {
        t.set_parent(Some(&parent.role));
    });
    client.destroy(&mut h.comp, &dialog);
    assert_eq!(h.snapshot().focused_window, Some(h.id("app")));
    assert_eq!(client.data.focus.last(), Some(&Some(parent.index)));
}
