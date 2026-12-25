#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::rc::Rc;

use locus_config::Color;
use locus_prompt::ui::paint::{Theme, paint, paint_lock};
use locus_prompt::ui::text::Text;
use locus_prompt::{Card, Field, LockView, Logo};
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

/// The polkit agent's card.
fn idle() -> Card {
    Card {
        title: "Authentication is required to restart the SSH server.".into(),
        details: vec![
            "org.freedesktop.systemd1.manage-units".into(),
            "systemctl restart sshd".into(),
        ],
        identity: Some("Authenticate as ann".into()),
        fields: vec![Field::new("Password:")],
        hints: "Enter: authenticate \u{b7} Esc: cancel".into(),
        layout: Some("us".into()),
        ..Card::default()
    }
}

/// The keyring's create card.
fn create() -> Card {
    Card {
        title: "Create the keyring \u{201c}login\u{201d}".into(),
        message: Some("An application wants to store a password.".into()),
        details: vec!["secret-tool store --label=x service gramdy".into()],
        fields: vec![Field::new("New password:"), Field::new("Repeat it:")],
        focus: 1,
        hints: "Tab: next field \u{b7} Enter: create \u{b7} Esc: cancel".into(),
        layout: Some("us".into()),
        ..Card::default()
    }
}

fn render(card: Option<&Card>, scale: f32) -> Pixmap {
    let mut text = Text::from_fonts([FONT.to_vec()]);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "small sizes"
    )]
    let (w, h) = ((600.0 * scale) as u32, (420.0 * scale) as u32);
    paint(w, h, scale, &theme(), card, &mut text).unwrap()
}

fn png(card: Option<&Card>, scale: f32) -> Vec<u8> {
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
        error: Some("Authentication failed".into()),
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
        error: Some("Authentication failed".into()),
        shake: 6.0,
        ..idle()
    };
    insta::assert_binary_snapshot!(".png", png(Some(&card), 1.0));
}

#[test]
fn snapshot_caps_lock_layout_ua_and_two_users_at_2() {
    let card = Card {
        caps_lock: true,
        layout: Some("ua".into()),
        identity: Some("Authenticate as ann  (Tab: 2 users)".into()),
        pulse: 1.0,
        ..idle()
    };
    insta::assert_binary_snapshot!(".png", png(Some(&card), 2.0));
}

#[test]
fn snapshot_create() {
    insta::assert_binary_snapshot!(".png", png(Some(&create()), 1.0));
}

#[test]
fn snapshot_create_mismatch_at_2() {
    let card = Card {
        error: Some("The passwords do not match".into()),
        focus: 0,
        shake: 6.0,
        pulse: 1.0,
        ..create()
    };
    insta::assert_binary_snapshot!(".png", png(Some(&card), 2.0));
}

#[test]
fn a_second_field_makes_the_card_taller() {
    let one = Card {
        fields: vec![Field::new("Password:")],
        ..create()
    };
    let rows = |p: &Pixmap| {
        (0..p.height())
            .filter(|&y| pixel(p, 300, y)[3] == 0xff)
            .count()
    };
    assert!(rows(&render(Some(&create()), 1.0)) > rows(&render(Some(&one), 1.0)) + 40);
}

const LOGO: &[u8] = include_bytes!("../../../assets/locus_logo.png");

/// The login screen's card.
fn login() -> Card {
    Card {
        logo: Some(Rc::new(Logo::from_png(LOGO).unwrap())),
        title: "workstation".into(),
        identity: Some("Log in as ann".into()),
        fields: vec![Field::new("Password:")],
        hints: "Enter: log in \u{b7} Esc: clear".into(),
        layout: Some("us".into()),
        ..Card::default()
    }
}

fn login_png(card: &Card, height: u32, scale: f32) -> Vec<u8> {
    let mut text = Text::from_fonts([FONT.to_vec()]);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "small sizes"
    )]
    let (w, h) = ((800.0 * scale) as u32, (height as f32 * scale) as u32);
    paint(w, h, scale, &theme(), Some(card), &mut text)
        .unwrap()
        .encode_png()
        .unwrap()
}

#[test]
fn snapshot_login() {
    insta::assert_binary_snapshot!(".png", login_png(&login(), 620, 1.0));
}

#[test]
fn snapshot_login_at_2() {
    insta::assert_binary_snapshot!(".png", login_png(&login(), 620, 2.0));
}

#[test]
fn a_low_output_shows_the_padlock_instead_of_the_logo() {
    let plain = Card {
        logo: None,
        ..login()
    };
    assert_eq!(login_png(&login(), 420, 1.0), login_png(&plain, 420, 1.0));
    assert_ne!(login_png(&login(), 620, 1.0), login_png(&plain, 620, 1.0));
}

fn lock_view() -> LockView {
    LockView {
        logo: Some(Rc::new(Logo::from_png(LOGO).unwrap())),
        clock: "06:59".into(),
        date: "Fri, Dec 25".into(),
    }
}

/// The lock screen's field.
fn unlock() -> Card {
    Card {
        fields: vec![Field::new("Password:")],
        layout: Some("us".into()),
        ..Card::default()
    }
}

fn lock(view: &LockView, card: Option<&Card>, height: u32, scale: f32) -> Pixmap {
    let mut text = Text::from_fonts([FONT.to_vec()]);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "small sizes"
    )]
    let (w, h) = ((800.0 * scale) as u32, (height as f32 * scale) as u32);
    paint_lock(w, h, scale, &theme(), view, card, &mut text).unwrap()
}

fn lock_png(card: Option<&Card>, height: u32, scale: f32) -> Vec<u8> {
    lock(&lock_view(), card, height, scale)
        .encode_png()
        .unwrap()
}

#[test]
fn snapshot_lock() {
    insta::assert_binary_snapshot!(".png", lock_png(Some(&unlock()), 500, 1.0));
}

#[test]
fn snapshot_lock_at_2() {
    insta::assert_binary_snapshot!(".png", lock_png(Some(&unlock()), 500, 2.0));
}

#[test]
fn snapshot_lock_after_a_failure_with_caps_lock() {
    let card = Card {
        error: Some("Authentication failed".into()),
        caps_lock: true,
        shake: 6.0,
        ..unlock()
    };
    insta::assert_binary_snapshot!(".png", lock_png(Some(&card), 500, 1.0));
}

#[test]
fn snapshot_lock_without_the_field() {
    insta::assert_binary_snapshot!(".png", lock_png(None, 500, 1.0));
}

#[test]
fn snapshot_lock_on_a_low_output() {
    let png = lock_png(Some(&unlock()), 300, 1.0);
    insta::assert_binary_snapshot!(".png", png);
}

#[test]
fn a_low_output_shows_no_logo_and_a_high_one_does() {
    let plain = LockView {
        logo: None,
        ..lock_view()
    };
    for card in [Some(unlock()), None] {
        let png = |view: &LockView, height| lock(view, card.as_ref(), height, 1.0);
        assert_eq!(png(&lock_view(), 300), png(&plain, 300));
        assert_ne!(png(&lock_view(), 500), png(&plain, 500));
    }
}

#[test]
fn a_locked_output_is_opaque_and_an_error_moves_nothing_above_it() {
    let translucent = Theme {
        background: Color {
            a: 0x40,
            ..BACKGROUND
        },
        ..theme()
    };
    let mut text = Text::from_fonts([FONT.to_vec()]);
    let shown = paint_lock(
        800,
        500,
        1.0,
        &translucent,
        &lock_view(),
        Some(&unlock()),
        &mut text,
    )
    .unwrap();
    assert!(shown.pixels().iter().all(|p| p.alpha() == 0xff));

    let failed = Card {
        error: Some("Authentication failed".into()),
        ..unlock()
    };
    let calm = lock(&lock_view(), Some(&unlock()), 500, 1.0);
    let failed = lock(&lock_view(), Some(&failed), 500, 1.0);
    let changed = (0..500).find(|&y| (0..800).any(|x| pixel(&calm, x, y) != pixel(&failed, x, y)));
    let last = (0..500).rfind(|&y| {
        (0..800).any(|x| pixel(&calm, x, y) != [BACKGROUND.r, BACKGROUND.g, BACKGROUND.b, 0xff])
    });
    assert!(changed.unwrap() > last.unwrap(), "{changed:?} {last:?}");
}
