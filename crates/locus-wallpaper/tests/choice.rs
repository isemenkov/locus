#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{WallpaperConfig, WallpaperImage};
use locus_core::{OutputName, WorkspaceNumber};
use locus_wallpaper::choice::choose;

fn ws(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

fn name(s: &str) -> OutputName {
    OutputName::new(s).unwrap()
}

#[test]
fn workspace_hit_default_fallback_and_none() {
    let edp = name("eDP-1");
    let dp = name("DP-1");
    let hdmi = name("HDMI-A-1");
    let mut config = WallpaperConfig::default();
    config
        .workspaces
        .insert(ws(3), WallpaperImage::new("/three.png"));
    let only_three = choose(&config, [(&edp, ws(3)), (&dp, ws(1))]);
    assert_eq!(only_three.len(), 1);
    assert_eq!(only_three[&edp].path, "/three.png");

    config.default = Some(WallpaperImage::new("~/default.jpg"));
    let cases = [
        (&edp, ws(3), "/three.png"),
        (&dp, ws(1), "~/default.jpg"),
        (&hdmi, ws(3), "/three.png"),
    ];
    let chosen = choose(&config, cases.iter().map(|&(n, w, _)| (n, w)));
    assert_eq!(chosen.len(), 3);
    for (output, _, path) in cases {
        assert_eq!(chosen[output].path, path, "{output}");
    }
}

#[test]
fn nothing_configured_chooses_nothing() {
    let edp = name("eDP-1");
    assert!(choose(&WallpaperConfig::default(), [(&edp, ws(1))]).is_empty());
}
