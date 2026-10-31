#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    reason = "benchmark fixtures"
)]

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Duration;

use common::{Client, Harness, Toplevel, config};
use locus_core::LayoutKind;
use locus_wm::anim::AnimationConfig;
use wayland_client::protocol::wl_buffer::WlBuffer;

fn main() {
    divan::main();
}

struct Window {
    client: Client,
    toplevel: Toplevel,
    buffer: WlBuffer,
    size: (i32, i32),
}

/// `count` clients with one grid window each, all on screen, drawn once.
fn session(count: usize) -> (Harness, Vec<Window>) {
    let mut h = Harness::new(
        config()
            .layout(LayoutKind::Grid)
            .border(2.0, "#7aa2f7", "#3b4261", "#f7768e")
            .gaps(4.0, 8.0)
            .animation(AnimationConfig {
                enabled: false,
                ..AnimationConfig::default()
            })
            .build(),
    );
    let opened: Vec<(Client, Toplevel)> = (0..count)
        .map(|i| {
            let mut client = h.client();
            let toplevel = client.toplevel(&mut h.comp, &format!("app-{i}"));
            (client, toplevel)
        })
        .collect();
    h.idle();
    let windows = opened
        .into_iter()
        .map(|(mut client, toplevel)| {
            let size = client.last_configure(&toplevel).size;
            let buffer = client.buffer(size.0, size.1);
            let surface = toplevel.surface.clone();
            client.draw(&mut h.comp, &surface, size.0, size.1);
            Window {
                client,
                toplevel,
                buffer,
                size,
            }
        })
        .collect();
    h.idle();
    (h, windows)
}

/// Every client commits a fully damaged buffer, then one loop turn
/// handles the commits and renders the frame; divan reports the time per
/// frame, the clients' share included.
#[divan::bench(args = [5, 20, 50])]
fn commit_all(bencher: divan::Bencher, count: usize) {
    let (mut h, mut windows) = session(count);
    let before = h.comp.renders();
    bencher.bench_local(|| {
        for window in &mut windows {
            let surface = &window.toplevel.surface;
            surface.attach(Some(&window.buffer), 0, 0);
            surface.damage_buffer(0, 0, window.size.0, window.size.1);
            surface.commit();
            window.client.flush();
        }
        h.comp.dispatch(Duration::ZERO).unwrap();
        for window in &mut windows {
            window.client.pump();
        }
    });
    assert!(h.comp.renders() > before, "the commits rendered no frame");
}
