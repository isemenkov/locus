#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::Color;
use locus_polkit::ui::paint::{Card, Theme, paint};
use locus_polkit::ui::text::Text;
use tiny_skia::Pixmap;

const FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../locus-bar/tests/fonts/JetBrainsMono-Regular.ttf"
));

const ERROR: Color = Color::rgb(0xf7, 0x76, 0x8e);
const BACKGROUND: Color = Color::rgb(0x1a, 0x1b, 0x26);

fn theme() -> Theme {
    Theme {
        font: vec!["monospace".into()],
        dim: 0.6,
        background: BACKGROUND,
        text: Color::rgb(0xc0, 0xca, 0xf5),
        accent: Color::rgb(0x7a, 0xa2, 0xf7),
        error: ERROR,
        radius: 8.0,
    }
}

fn idle() -> Card<'static> {
    Card {
        message: "Authentication is required to restart the SSH server.",
        action: "org.freedesktop.systemd1.manage-units",
        command: Some("systemctl restart sshd"),
        user: "ann",
        users: 1,
        prompt: "Password:",
        layout: Some("us"),
        ..Card::default()
    }
}

fn render(card: Option<&Card<'_>>, scale: f32) -> Pixmap {
    let mut text = Text::from_fonts([FONT.to_vec()]);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "small sizes"
    )]
    let (w, h) = ((600.0 * scale) as u32, (420.0 * scale) as u32);
    paint(w, h, scale, &theme(), card, &mut text).unwrap()
}

fn png(card: Option<&Card<'_>>, scale: f32) -> Vec<u8> {
    render(card, scale).encode_png().unwrap()
}

fn pixel(p: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let c = p.pixel(x, y).unwrap();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn count(p: &Pixmap, colour: Color) -> usize {
    p.pixels()
        .iter()
        .filter(|c| {
            let c = c.demultiply();
            c.alpha() == 0xff
                && c.red().abs_diff(colour.r) < 12
                && c.green().abs_diff(colour.g) < 12
                && c.blue().abs_diff(colour.b) < 12
        })
        .count()
}

#[test]
fn the_overlay_dims_and_the_card_is_opaque() {
    let plain = render(None, 1.0);
    assert_eq!(pixel(&plain, 0, 0), [0, 0, 0, 153]);
    assert_eq!(pixel(&plain, 300, 210), [0, 0, 0, 153]);
    let card = render(Some(&idle()), 1.0);
    assert_eq!(pixel(&card, 0, 0), [0, 0, 0, 153]);
    let [r, g, b, a] = pixel(&card, 80, 210);
    assert_eq!(a, 0xff);
    assert_eq!([r, g, b], [BACKGROUND.r, BACKGROUND.g, BACKGROUND.b]);
}

#[test]
fn errors_and_caps_lock_show_in_the_error_colour() {
    let calm = count(&render(Some(&idle()), 1.0), ERROR);
    assert_eq!(calm, 0);
    let failed = Card {
        error: Some("Authentication failed"),
        ..idle()
    };
    assert!(count(&render(Some(&failed), 1.0), ERROR) > 20);
    let caps = Card {
        caps_lock: true,
        ..idle()
    };
    assert!(count(&render(Some(&caps), 1.0), ERROR) > 20);
}

#[test]
fn snapshot_idle() {
    insta::assert_binary_snapshot!(".png", png(Some(&idle()), 1.0));
}

#[test]
fn snapshot_idle_at_2() {
    insta::assert_binary_snapshot!(".png", png(Some(&idle()), 2.0));
}

#[test]
fn snapshot_after_a_failure() {
    let card = Card {
        error: Some("Authentication failed"),
        shake: 6.0,
        ..idle()
    };
    insta::assert_binary_snapshot!(".png", png(Some(&card), 1.0));
}

#[test]
fn snapshot_caps_lock_layout_ua_and_two_users_at_2() {
    let card = Card {
        caps_lock: true,
        layout: Some("ua"),
        users: 2,
        pulse: 1.0,
        ..idle()
    };
    insta::assert_binary_snapshot!(".png", png(Some(&card), 2.0));
}
