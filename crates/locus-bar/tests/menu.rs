#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{bar, engine};
use locus_bar::engine::menu::{MenuNav, NavKey, NavOutcome};
use locus_bar::model::{Menu, MenuItem, Toggle};

fn item(id: i32, label: &str) -> MenuItem {
    MenuItem {
        id,
        label: label.into(),
        enabled: true,
        visible: true,
        toggle: Toggle::None,
        separator: false,
        children: Vec::new(),
    }
}

fn separator(id: i32) -> MenuItem {
    MenuItem {
        separator: true,
        ..item(id, "")
    }
}

/// Wi-Fi (check), Wired (radio, on), a separator, a disabled row, a
/// hidden row and a submenu of two.
fn sample() -> Menu {
    Menu {
        items: vec![
            MenuItem {
                toggle: Toggle::Check(true),
                ..item(1, "Enable Wi-Fi")
            },
            MenuItem {
                toggle: Toggle::Radio(true),
                ..item(2, "Wired")
            },
            separator(3),
            MenuItem {
                enabled: false,
                ..item(4, "VPN")
            },
            MenuItem {
                visible: false,
                ..item(5, "Hidden")
            },
            MenuItem {
                children: vec![item(7, "Edit…"), item(8, "Info")],
                ..item(6, "Connections")
            },
            item(9, "Quit"),
        ],
    }
}

#[test]
fn navigation_table() {
    let menu = sample();
    let mut nav = MenuNav::default();
    let press = |nav: &mut MenuNav, key| nav.key(&menu, key);
    assert_eq!(press(&mut nav, NavKey::Down), NavOutcome::Changed);
    assert_eq!(nav.levels, [Some(0)]);
    press(&mut nav, NavKey::Down);
    assert_eq!(nav.levels, [Some(1)]);
    press(&mut nav, NavKey::Down);
    assert_eq!(
        nav.levels,
        [Some(5)],
        "separator, disabled and hidden rows are skipped"
    );
    assert_eq!(press(&mut nav, NavKey::Right), NavOutcome::Changed);
    assert_eq!(nav.levels, [Some(5), Some(0)], "Right opens the submenu");
    press(&mut nav, NavKey::Down);
    assert_eq!(nav.levels, [Some(5), Some(1)]);
    assert_eq!(press(&mut nav, NavKey::Enter), NavOutcome::Activate(8));
    assert_eq!(press(&mut nav, NavKey::Escape), NavOutcome::Changed);
    assert_eq!(nav.levels, [Some(5)], "Esc closes one level");
    press(&mut nav, NavKey::Down);
    assert_eq!(nav.levels, [Some(6)]);
    press(&mut nav, NavKey::Down);
    assert_eq!(nav.levels, [Some(0)], "wraps around");
    press(&mut nav, NavKey::Up);
    assert_eq!(nav.levels, [Some(6)]);
    assert_eq!(press(&mut nav, NavKey::Left), NavOutcome::Nothing);
    assert_eq!(press(&mut nav, NavKey::Enter), NavOutcome::Activate(9));
    assert_eq!(press(&mut nav, NavKey::Escape), NavOutcome::CloseAll);
}

#[test]
fn pointer_selects_opens_and_chooses() {
    let menu = sample();
    let mut nav = MenuNav::default();
    assert_eq!(
        nav.hover(&menu, 0, Some(3)),
        NavOutcome::Nothing,
        "disabled"
    );
    assert_eq!(nav.hover(&menu, 0, Some(5)), NavOutcome::Changed);
    assert_eq!(nav.levels, [Some(5), None], "hover opens the submenu");
    assert_eq!(nav.hover(&menu, 1, Some(0)), NavOutcome::Changed);
    assert_eq!(nav.press(&menu, 1, 0), NavOutcome::Activate(7));
    assert_eq!(nav.hover(&menu, 0, Some(6)), NavOutcome::Changed);
    assert_eq!(nav.levels, [Some(6)], "moving away closes it");
}

#[test]
fn a_changed_menu_drops_what_is_gone() {
    let mut nav = MenuNav {
        levels: vec![Some(5), Some(1)],
    };
    let mut menu = sample();
    menu.items[5].children.truncate(1);
    nav.fit(&menu);
    assert_eq!(nav.levels, [Some(5), None]);
    menu.items.truncate(2);
    nav.fit(&menu);
    assert_eq!(nav.levels, [None]);
}

#[test]
fn layout_skips_hidden_rows() {
    let menu = sample();
    let mut engine = engine(bar());
    let layout = engine.menu_layout(&menu.items);
    let rows: Vec<usize> = layout.rows.iter().map(|r| r.index).collect();
    assert_eq!(rows, [0, 1, 2, 3, 5, 6]);
    assert!(
        layout.rows[2].height < layout.rows[0].height,
        "a thin separator"
    );
    let last = layout.rows.last().unwrap();
    assert!((layout.height - (last.y + last.height)).abs() < f32::EPSILON);
    assert_eq!(layout.item_at(&menu.items, layout.rows[3].y + 1.0), None);
    assert_eq!(layout.item_at(&menu.items, layout.rows[4].y + 1.0), Some(5));
}

fn png(scale: u32) -> Vec<u8> {
    let menu = sample();
    let mut engine = engine(bar());
    let layout = engine.menu_layout(&menu.items);
    engine
        .paint_menu(&menu.items, &layout, Some(5), scale)
        .unwrap()
        .encode_png()
        .unwrap()
}

#[test]
fn menu_at_scale_1() {
    insta::assert_binary_snapshot!(".png", png(1));
}

#[test]
fn menu_at_scale_2() {
    insta::assert_binary_snapshot!(".png", png(2));
}
