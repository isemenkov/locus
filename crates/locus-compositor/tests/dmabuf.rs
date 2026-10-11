#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, config};

#[test]
fn headless_has_no_gpu_so_no_dmabuf() {
    let mut h = Harness::new(config().build());
    let client = h.client();
    let globals = &client.data.globals;
    assert!(
        !globals.iter().any(|g| g == "zwp_linux_dmabuf_v1"),
        "{globals:?}"
    );
    assert!(
        globals.iter().any(|g| g == "wp_cursor_shape_manager_v1"),
        "{globals:?}"
    );
}
