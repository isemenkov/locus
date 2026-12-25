#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::rc::Rc;
use std::time::Duration;

use locus_config::Color;
use locus_prompt::backdrop::{Level, Phase, UPDATE};
use locus_prompt::ui::damage::{Px, Stale};
use locus_prompt::ui::paint::{Content, Theme, paint, paint_lock};
use locus_prompt::ui::scene::Scene;
use locus_prompt::ui::text::Text;
use locus_prompt::{Card, Field, LockView, Logo};
use tiny_skia::Pixmap;

const FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../locus-bar/tests/fonts/JetBrainsMono-Regular.ttf"
));
const LOGO: &[u8] = include_bytes!("../../../assets/locus_logo.png");

fn theme() -> Theme {
    Theme {
        font: vec!["monospace".into()],
        dim: 0.6,
        background: Color::rgb(0x1a, 0x1b, 0x26),
        text: Color::rgb(0xc0, 0xca, 0xf5),
        accent: Color::rgb(0x7a, 0xa2, 0xf7),
        error: Color::rgb(0xf7, 0x76, 0x8e),
        radius: 8.0,
    }
}

fn text() -> Text {
    Text::from_fonts([FONT.to_vec()])
}

fn login() -> Card {
    Card {
        logo: Some(Rc::new(Logo::from_png(LOGO).unwrap())),
        title: "workstation".into(),
        identity: Some("Log in as ann".into()),
        fields: vec![Field::new("Password:")],
        hints: "Enter: log in \u{b7} Esc: clear \u{b7} F2: background".into(),
        layout: Some("us".into()),
        ..Card::default()
    }
}

fn unlock() -> Card {
    Card {
        fields: vec![Field::new("Password:")],
        layout: Some("us".into()),
        ..Card::default()
    }
}

fn view(clock: &str) -> LockView {
    LockView {
        logo: Some(Rc::new(Logo::from_png(LOGO).unwrap())),
        clock: clock.into(),
        date: "Fri, Dec 25".into(),
    }
}

/// Cards as a screen goes through them, each different from the last.
fn cards(calm: &Card) -> Vec<Card> {
    let long = "The account is locked after too many failed logins. ".repeat(8);
    vec![
        calm.clone(),
        Card {
            pulse: 1.0,
            caps_lock: true,
            ..calm.clone()
        },
        Card {
            shake: 10.0,
            error: Some("Authentication failed".into()),
            ..calm.clone()
        },
        Card {
            shake: -10.0,
            error: Some(long),
            ..calm.clone()
        },
        Card {
            busy: true,
            layout: Some("ua".into()),
            ..calm.clone()
        },
    ]
}

/// Without printing megabytes of pixels when they differ.
fn same(a: &Pixmap, b: &Pixmap) -> bool {
    a.data() == b.data()
}

/// The two buffers of a surface, padded as the shm pool pads them.
struct Pair([(Vec<u8>, Stale); 2]);

impl Pair {
    fn new(picture: &Pixmap) -> Self {
        let len = picture.data().len().next_multiple_of(64);
        let one = || (vec![0u8; len], Stale::all(picture));
        Self([one(), one()])
    }

    fn changed(&mut self, picture: &Pixmap, areas: &[Px]) {
        for (_, stale) in &mut self.0 {
            stale.add(picture, areas);
        }
    }

    /// Shows the next buffer; it must hold `picture`.
    fn show(&mut self, picture: &Pixmap) {
        self.0.swap(0, 1);
        let (bytes, stale) = &mut self.0[0];
        stale.copy(picture, bytes);
        let shown = bytes.as_chunks::<4>().0.iter();
        let same = shown
            .zip(picture.data().as_chunks::<4>().0)
            .all(|(a, b)| *a == [b[2], b[1], b[0], b[3]]);
        assert!(same, "a buffer missed a change");
    }
}

/// Runs a screen through its cards and a whole round of its maze, showing
/// the changes in two buffers in turn.
fn run(w: u32, h: u32, scale: f32, calm: &Card, lock: bool) {
    let (theme, mut text) = (theme(), text());
    let (morning, evening) = (view("06:59"), view("20:48"));
    let cards = cards(calm);
    let content = |i: usize| {
        let card = Some(&cards[i % cards.len()]);
        match (lock, i % 2) {
            (true, 0) => Content::Lock(&morning, card),
            (true, _) => Content::Lock(&evening, card),
            (false, _) => Content::Card(card),
        }
    };
    let mut scene = Scene::new(w, h, scale, &theme, content(0), &mut text).unwrap();
    let mut pair = Pair::new(scene.picture());
    pair.show(scene.picture());
    scene.start(&theme, 5);
    let mut i = 0;
    let mut phases = vec![scene.maze().unwrap().phase()];
    while phases.len() < 6 {
        let phase = scene.maze().unwrap().phase();
        let areas = scene.advance(phase.length() / 3 + UPDATE, false);
        pair.changed(scene.picture(), &areas);
        i += 1;
        if scene.covered() || i % 2 == 0 {
            let area = scene.redraw(&theme, content(i), &mut text);
            pair.changed(scene.picture(), &[area]);
            let expected = scene.from_scratch(&theme, content(i), &mut text).unwrap();
            assert!(
                same(scene.picture(), &expected),
                "{w}x{h}@{scale}: redraw {i}"
            );
        }
        pair.show(scene.picture());
        let next = scene.maze().unwrap().phase();
        if next != phase {
            phases.push(next);
        }
    }

    let area = scene.stop();
    pair.changed(scene.picture(), &[area]);
    assert!(scene.covered());
    let area = scene.redraw(&theme, content(0), &mut text);
    pair.changed(scene.picture(), &[area]);
    pair.show(scene.picture());
    let plain = match content(0) {
        Content::Lock(view, card) => paint_lock(w, h, scale, &theme, view, card, &mut text),
        Content::Card(card) => paint(w, h, scale, &theme, card, &mut text),
    };
    assert!(
        scene.picture() == &plain.unwrap(),
        "hidden is the plain screen"
    );
}

#[test]
fn the_lock_screen_updated_by_damage_equals_one_painted_at_once() {
    for (w, h, scale) in [(800, 500, 1.0), (1919, 1079, 1.4)] {
        run(w, h, scale, &unlock(), true);
    }
}

#[test]
fn it_does_at_other_scales() {
    for (w, h, scale) in [(1200, 751, 1.5), (1600, 1001, 2.0)] {
        run(w, h, scale, &unlock(), true);
    }
}

#[test]
fn the_login_screen_updated_by_damage_equals_one_painted_at_once() {
    for (w, h, scale) in [(800, 620, 1.0), (1919, 1079, 1.4)] {
        run(w, h, scale, &login(), false);
    }
}

#[test]
fn a_key_press_damages_the_content_only() {
    let (theme, mut text, view) = (theme(), text(), view("06:59"));
    let calm = unlock();
    let mut scene = Scene::new(
        1920,
        1080,
        1.0,
        &theme,
        Content::Lock(&view, Some(&calm)),
        &mut text,
    )
    .unwrap();
    let pulse = Card {
        pulse: 1.0,
        ..unlock()
    };
    let area = scene.redraw(&theme, Content::Lock(&view, Some(&pulse)), &mut text);
    assert!(area.x0 > 700 && area.x1 < 1220, "{area:?}");
    assert!(area.y0 > 300 && area.y1 < 780, "{area:?}");
}

/// Dark lines of the maze would show in the text: no cell may touch what
/// a calm screen draws, nor the lock screen's line for notes.
#[test]
fn the_maze_keeps_clear_of_the_content() {
    let (theme, mut text, view) = (theme(), text(), view("06:59"));
    let (unlock, login) = (unlock(), login());
    let failed = Card {
        error: Some("Authentication failed".into()),
        ..unlock.clone()
    };
    for (content, later) in [
        (
            Content::Lock(&view, Some(&unlock)),
            Content::Lock(&view, Some(&failed)),
        ),
        (Content::Lock(&view, None), Content::Lock(&view, None)),
        (Content::Card(Some(&login)), Content::Card(Some(&login))),
    ] {
        let mut scene = Scene::new(1280, 800, 1.0, &theme, content, &mut text).unwrap();
        scene.start(&theme, 9);
        scene.redraw(&theme, later, &mut text);
        for phase in [Phase::Grow, Phase::Search, Phase::Trace] {
            assert_ne!(scene.advance(phase.length(), false), []);
            assert!(!scene.covered());
        }
    }
}

#[test]
fn a_picture_without_room_has_no_maze() {
    let (theme, mut text, view) = (theme(), text(), view("06:59"));
    let content = Content::Lock(&view, None);
    let mut scene = Scene::new(200, 100, 1.0, &theme, content, &mut text).unwrap();
    let plain = scene.picture().clone();
    scene.start(&theme, 1);
    assert!(scene.started() && scene.maze().is_none());
    assert_eq!(scene.advance(Duration::from_secs(9), false), []);
    assert!(same(scene.picture(), &plain));
}

/// Grown a good part, and solved.
fn pictures(content: Content<'_>) -> [Vec<u8>; 2] {
    let (theme, mut text) = (theme(), text());
    let mut scene = Scene::new(1000, 700, 1.0, &theme, content, &mut text).unwrap();
    scene.start(&theme, 2);
    scene.advance(Phase::Grow.length() * 3 / 5, false);
    let grown = scene.picture().encode_png().unwrap();
    for phase in [Phase::Grow, Phase::Search, Phase::Trace] {
        assert_eq!(scene.maze().unwrap().phase(), phase);
        scene.advance(phase.length(), false);
    }
    let maze = scene.maze().unwrap();
    assert!(
        maze.cells()
            .iter()
            .any(|cell| cell.level == Level::Solution)
    );
    [grown, scene.picture().encode_png().unwrap()]
}

#[test]
fn snapshot_lock_screen_mazes() {
    let view = view("06:59");
    let [grown, solved] = pictures(Content::Lock(&view, Some(&unlock())));
    insta::assert_binary_snapshot!("lock_grown.png", grown);
    insta::assert_binary_snapshot!("lock_solved.png", solved);
}

#[test]
fn snapshot_login_screen_mazes() {
    let [grown, solved] = pictures(Content::Card(Some(&login())));
    insta::assert_binary_snapshot!("login_grown.png", grown);
    insta::assert_binary_snapshot!("login_solved.png", solved);
}
