#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::{Anchor, Harness, OUTPUT, config};
use locus_compositor::Layer;
use locus_core::{Logical, Point, Rect, Size, WindowId};
use locus_wm::anim::AnimationConfig;
use serde_json::json;

fn still() -> Harness {
    Harness::new(
        config()
            .border(2.0, "#7aa2f7", "#3b4261", "#f7768e")
            .animation(AnimationConfig {
                enabled: false,
                ..AnimationConfig::default()
            })
            .default_width(1.0 / 3.0)
            .build(),
    )
}

fn border_of(frame: &[Layer], window: WindowId) -> Rect<Logical> {
    frame
        .iter()
        .find_map(|layer| match *layer {
            Layer::Border {
                window: w, frame, ..
            } if w == window => Some(frame),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no border for {window:?} in {frame:#?}"))
}

fn sorted(mut rects: Vec<Rect<Logical>>) -> Vec<Rect<Logical>> {
    rects.sort_by(|a, b| a.origin.x.total_cmp(&b.origin.x));
    rects
}

#[test]
fn an_idle_session_renders_nothing() {
    let mut h = still();
    let mut client = h.client();
    for app in ["a", "b"] {
        let window = client.toplevel(&mut h.comp, app);
        client.draw(&mut h.comp, &window.surface, 600, 1076);
    }
    h.idle();
    let renders = h.comp.renders();
    for _ in 0..50 {
        h.clock.advance(Duration::from_millis(100));
        h.comp.tick();
        h.idle();
    }
    assert_eq!(h.comp.renders(), renders, "5 s idle rendered frames");
}

/// A window no one captures gets no frame callbacks while hidden, so its
/// client idles.
#[test]
fn a_hidden_window_gets_no_frame_callbacks() {
    let mut h = still();
    let mut ipc = h.ipc();
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "a");
    client.draw(&mut h.comp, &window.surface, 600, 1076);
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "focus_workspace", "args": {"number": 2}}}),
    );
    assert_eq!(reply["type"], "ok");
    h.idle();
    let done = Arc::new(AtomicBool::new(false));
    window.surface.frame(client.qh(), Arc::clone(&done));
    client.draw(&mut h.comp, &window.surface, 600, 1076);
    for _ in 0..50 {
        h.clock.advance(Duration::from_millis(100));
        h.comp.tick();
        h.idle();
    }
    client.roundtrip(&mut h.comp);
    assert!(!done.load(Ordering::SeqCst));
}

#[test]
fn a_focus_move_damages_the_two_borders_only() {
    let mut h = still();
    let mut ipc = h.ipc();
    let mut client = h.client();
    for app in ["a", "b", "c"] {
        let window = client.toplevel(&mut h.comp, app);
        let size = client.last_configure(&window).size;
        client.draw(&mut h.comp, &window.surface, size.0, size.1);
    }
    h.idle();
    let before = h.frame(OUTPUT);
    let (b, c) = (h.id("b"), h.id("c"));
    let renders = h.comp.renders();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "focus_prev"}}),
    );
    assert_eq!(reply["type"], "ok");
    h.idle();
    assert_eq!(h.comp.renders(), renders + 1);
    assert_eq!(
        sorted(h.comp.damage(OUTPUT)),
        sorted(vec![border_of(&before, b), border_of(&before, c)])
    );
}

#[test]
fn a_commit_damages_only_its_surface() {
    let mut h = still();
    let mut client = h.client();
    let mut windows = Vec::new();
    for app in ["a", "b"] {
        let window = client.toplevel(&mut h.comp, app);
        let size = client.last_configure(&window).size;
        client.draw(&mut h.comp, &window.surface, size.0, size.1);
        windows.push((window, size));
    }
    h.idle();
    let (window, size) = &windows[0];
    let surface = window.surface.clone();
    client.draw(&mut h.comp, &surface, size.0, size.1);
    h.idle();
    let content = h
        .frame(OUTPUT)
        .iter()
        .find_map(|layer| match *layer {
            Layer::Surface {
                window, content, ..
            } if window == h.id("a") => Some(content),
            _ => None,
        })
        .unwrap();
    assert_eq!(h.comp.damage(OUTPUT), [content]);
}

#[test]
fn a_bar_redraw_damages_only_the_bar() {
    let mut h = still();
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "a");
    let size = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface, size.0, size.1);
    let bar = client.bar(&mut h.comp, Some(OUTPUT), Anchor::Top, 30);
    h.idle();
    let surface = bar.surface.clone();
    client.draw(&mut h.comp, &surface, 1920, 30);
    h.idle();
    assert_eq!(
        h.comp.damage(OUTPUT),
        [Rect::new(Point::origin(), Size::new(1920.0, 30.0))]
    );
}

#[test]
fn frame_stats_cover_rendered_frames_and_reset() {
    let mut h = still();
    let mut ipc = h.ipc();
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "a");
    let size = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface, size.0, size.1);
    h.idle();
    let reply = ipc.request(&mut h.comp, json!({"type": "frame_stats"}));
    assert_eq!(reply["type"], "frame_stats", "{reply}");
    let output = &reply["outputs"][0];
    assert_eq!(output["output"], OUTPUT);
    let frames = output["frames"].as_u64().unwrap();
    assert!(frames >= 1, "{reply}");
    assert!(output["cpu_us"]["max"].as_f64().unwrap() > 0.0, "{reply}");
    for part in ["build_us", "busy_us"] {
        assert!(output[part]["max"].as_f64().unwrap() > 0.0, "{reply}");
    }
    assert!(
        output["build_us"]["max"].as_f64() <= output["cpu_us"]["max"].as_f64(),
        "{reply}"
    );
    assert!(output["damage"]["max"].as_f64().unwrap() > 0.0, "{reply}");
    assert!(
        output["elements"]["max"].as_f64().unwrap() >= 2.0,
        "{reply}"
    );

    let reply = ipc.request(&mut h.comp, json!({"type": "frame_stats", "reset": true}));
    assert_eq!(reply["outputs"][0]["frames"], frames, "{reply}");
    let reply = ipc.request(&mut h.comp, json!({"type": "frame_stats"}));
    assert_eq!(reply["outputs"][0]["frames"], 0, "{reply}");
}
