#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{Config, WallpaperHandoff};
use locus_wallpaper::{WallpaperError, parse_handoff, read_handoff};

fn handoff(protocol: u32) -> WallpaperHandoff {
    let valid = Config::builder()
        .wallpaper("~/w.jpg")
        .workspace_wallpaper(2, "/two.png")
        .build()
        .validate()
        .unwrap();
    WallpaperHandoff::new(&valid, protocol)
}

#[test]
fn a_matching_handoff_is_read() {
    let expected = handoff(locus_ipc::PROTOCOL_VERSION);
    let json = serde_json::to_vec(&expected).unwrap();
    assert_eq!(read_handoff(json.as_slice()).unwrap(), expected);
}

#[test]
fn another_protocol_exits_3() {
    let json = serde_json::to_vec(&handoff(locus_ipc::PROTOCOL_VERSION + 1)).unwrap();
    let err = parse_handoff(&json).unwrap_err();
    assert!(matches!(err, WallpaperError::Incompatible { .. }), "{err}");
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.code(), "wallpaper_incompatible");
}

#[test]
fn anything_else_is_a_config_error() {
    for bad in [&b""[..], b"{}", b"[1]", br#"{"locus":"0","protocol":1}"#] {
        let err = parse_handoff(bad).unwrap_err();
        assert_eq!(err.code(), "wallpaper_config", "{err}");
        assert_eq!(err.exit_code(), 1);
    }
}
