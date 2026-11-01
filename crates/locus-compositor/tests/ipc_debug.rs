#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, config};
use locus_compositor::LogControl;
use serde_json::{Value, json};

fn plain() -> Harness {
    Harness::new(config().build())
}

fn toplevels(h: &mut Harness) -> Vec<Value> {
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    reply["toplevels"].as_array().unwrap().clone()
}

#[test]
fn state_lists_toplevels_from_pending_to_gone() {
    let mut h = plain();
    let mut client = h.client();
    let window = client.pending_toplevel(&mut h.comp, "slow");
    let pid = std::process::id();
    let listed = toplevels(&mut h);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["app_id"], "slow");
    assert_eq!(listed[0]["status"], "pending");
    assert_eq!(listed[0]["configured"], true);
    assert_eq!(listed[0]["buffer"], false);
    assert_eq!(listed[0]["pid"], pid);
    assert!(listed[0]["window"].is_u64(), "{listed:?}");

    let (width, height) = client.last_configure(&window).size;
    client.draw(
        &mut h.comp,
        &window.surface.clone(),
        width.max(1),
        height.max(1),
    );
    let listed = toplevels(&mut h);
    assert_eq!(listed[0]["status"], "mapped");
    assert_eq!(listed[0]["buffer"], true);
    assert_eq!(listed[0]["window"], json!(h.id("slow")));

    client.destroy(&mut h.comp, &window);
    assert_eq!(toplevels(&mut h), Vec::<Value>::new());
}

#[test]
fn state_lists_an_unmapped_toplevel_as_unannounced() {
    let mut h = plain();
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "gone");
    client.unmap(&mut h.comp, &window.surface.clone());
    let listed = toplevels(&mut h);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["status"], "unannounced");
    assert_eq!(listed[0]["window"], Value::Null);
    assert_eq!(listed[0]["buffer"], false);
}

#[test]
fn log_filter_reads_and_stores_without_a_control() {
    let mut h = plain();
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "log_filter"}));
    assert_eq!(reply["type"], "log_filter");
    assert_eq!(reply["filter"], "locus=info");
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "log_filter", "filter": "locus=debug"}),
    );
    assert_eq!(reply["filter"], "locus=debug");
    let reply = ipc.request(&mut h.comp, json!({"type": "log_filter"}));
    assert_eq!(reply["filter"], "locus=debug");
}

/// Accepts filters without `[`.
struct Strict(String);

impl LogControl for Strict {
    fn filter(&self) -> String {
        self.0.clone()
    }

    fn set_filter(&mut self, filter: &str) -> Result<(), String> {
        if filter.contains('[') {
            return Err("unbalanced `[`".to_owned());
        }
        filter.clone_into(&mut self.0);
        Ok(())
    }
}

#[test]
fn an_invalid_log_filter_is_refused_and_kept() {
    let mut h = plain();
    h.comp
        .set_log_control(Box::new(Strict("locus=warn".to_owned())));
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "log_filter", "filter": "locus=nonsense["}),
    );
    assert_eq!(reply["code"], "invalid_request", "{reply}");
    assert!(
        reply["message"].as_str().unwrap().contains("unbalanced"),
        "{reply}"
    );
    let reply = ipc.request(&mut h.comp, json!({"type": "log_filter"}));
    assert_eq!(reply["filter"], "locus=warn");
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "log_filter", "filter": "locus=trace"}),
    );
    assert_eq!(reply["filter"], "locus=trace");
}
