#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{bar, engine, model, name, system};
use locus_bar::OutputView;
use locus_bar::engine::{Button, Click};
use locus_bar::model::View;
use locus_config::{
    BarConfig, BatteryOptions, KeyboardLayoutOptions, LayoutIcons, LayoutOptions, TrayOptions,
    WidgetConfig, WidgetStyle, WorkspacesOptions,
};
use locus_core::Action;
use locus_ipc::KeyboardLayout;

const WIDTH: f32 = 1920.0;
const ICON: &str = "\u{f0db}";

fn right(widget: WidgetConfig) -> BarConfig {
    BarConfig {
        left: Vec::new(),
        center: Vec::new(),
        right: vec![widget],
        ..bar()
    }
}

fn layout(format: &str, icon_size: Option<f32>) -> WidgetConfig {
    WidgetConfig::Layout(LayoutOptions {
        format: format.into(),
        icons: LayoutIcons {
            scroll: ICON.into(),
            ..LayoutIcons::default()
        },
        style: WidgetStyle {
            icon_size,
            ..WidgetStyle::default()
        },
    })
}

/// The width the lone right widget takes on `eDP-1`.
fn width(config: BarConfig) -> f32 {
    let model = model();
    let output = OutputView::new(&model, &name("eDP-1"));
    let system = system();
    let view = View {
        output: &output,
        system: &system,
    };
    engine(config)
        .place(view, WIDTH, 1.0)
        .right
        .first()
        .copied()
        .flatten()
        .map_or(0.0, |span| span.width)
}

#[test]
fn icons_grow_with_their_size_and_text_does_not() {
    let plain = width(right(layout(ICON, None)));
    let big = width(right(layout(ICON, Some(24.0))));
    assert!(big > plain, "{big} <= {plain}");

    let text = width(right(layout("{name}", None)));
    assert_eq!(width(right(layout("{name}", Some(24.0)))), text);

    let mixed = width(right(layout("{icon} {name}", Some(24.0))));
    let mixed_plain = width(right(layout("{icon} {name}", None)));
    assert_eq!(mixed - mixed_plain, big - plain);
}

#[test]
fn the_bar_size_applies_unless_the_widget_sets_its_own() {
    let plain = width(right(layout(ICON, None)));
    let mut config = right(layout(ICON, None));
    config.style.icon_size = Some(24.0);
    let from_bar = width(config.clone());
    assert!(from_bar > plain);
    config.right = vec![layout(ICON, Some(14.0))];
    assert_eq!(width(config), plain);
}

fn sized(icon_size: Option<f32>) -> WidgetStyle {
    WidgetStyle {
        icon_size,
        ..WidgetStyle::default()
    }
}

#[test]
fn icon_placeholders_take_the_icon_size_whatever_their_characters() {
    let battery = |icon_size| {
        right(WidgetConfig::Battery(BatteryOptions {
            icons: vec!["BAT".into()],
            style: sized(icon_size),
            ..BatteryOptions::default()
        }))
    };
    let plain = width(battery(None));
    let big = width(battery(Some(24.0)));
    assert!(big > plain, "{big} <= {plain}");
}

#[test]
fn workspace_icons_take_the_icon_size() {
    let workspaces = |icon_size| {
        right(WidgetConfig::Workspaces(WorkspacesOptions {
            style: sized(icon_size),
            ..WorkspacesOptions::default()
        }))
    };
    let plain = width(workspaces(None));
    let big = width(workspaces(Some(24.0)));
    assert!(big > plain, "{big} <= {plain}");
}

#[test]
fn tray_icons_follow_the_icon_size() {
    let tray = |icon_size| {
        right(WidgetConfig::Tray(TrayOptions {
            style: sized(icon_size),
            ..TrayOptions::default()
        }))
    };
    let handoff = |config| locus_bar::widgets::tray_icon_size(&common::handoff(config));
    let config = tray(None);
    let fallback = f32::from(u16::try_from(config.height).unwrap()) - 2.0 * config.style.padding;
    assert_eq!(handoff(config.clone()), fallback);
    assert_eq!(handoff(tray(Some(12.0))), 12.0);
    let mut from_bar = config;
    from_bar.style.icon_size = Some(20.0);
    assert_eq!(handoff(from_bar.clone()), 20.0);
    from_bar.right = vec![WidgetConfig::Tray(TrayOptions {
        style: sized(Some(10.0)),
        ..TrayOptions::default()
    })];
    assert_eq!(handoff(from_bar), 10.0);
    assert!(width(tray(Some(24.0))) > width(tray(None)));
}

#[test]
fn layout_shows_its_name_icon_or_both() {
    let name = width(right(layout("{name}", None)));
    let icon = width(right(layout("{icon}", None)));
    let both = width(right(layout("{icon} {name}", None)));
    assert!(name > icon);
    assert!(both > name);
    assert_eq!(width(right(layout("", None))), 0.0);
}

struct Keyboard {
    output: OutputView,
    system: locus_bar::model::SystemState,
}

impl Keyboard {
    fn new(layout: Option<KeyboardLayout>) -> Self {
        let model = model();
        let mut system = system();
        system.keyboard = layout;
        Self {
            output: OutputView::new(&model, &name("eDP-1")),
            system,
        }
    }

    fn view(&self) -> View<'_> {
        View {
            output: &self.output,
            system: &self.system,
        }
    }
}

fn ua() -> KeyboardLayout {
    KeyboardLayout {
        index: 1,
        short: "ua".into(),
        name: "Ukrainian".into(),
    }
}

fn keyboard(format: &str) -> BarConfig {
    right(WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
        format: format.into(),
        icons: [("ua".to_owned(), "UKR".to_owned())].into(),
        ..KeyboardLayoutOptions::default()
    }))
}

fn keyboard_width(format: &str, layout: Option<KeyboardLayout>) -> f32 {
    let k = Keyboard::new(layout);
    engine(keyboard(format))
        .place(k.view(), WIDTH, 1.0)
        .right
        .first()
        .copied()
        .flatten()
        .map_or(0.0, |span| span.width)
}

#[test]
fn keyboard_layout_fills_its_placeholders_and_hides_without_one() {
    let padding = 2.0 * bar().style.padding;
    let short = keyboard_width("{short}", Some(ua()));
    let icon = keyboard_width("{icon}", Some(ua()));
    let name = keyboard_width("{name}", Some(ua()));
    let mono = (short - padding) / 2.0;
    assert_eq!(icon - padding, 3.0 * mono);
    assert_eq!(name - padding, 9.0 * mono);
    let unmapped = KeyboardLayout {
        short: "de".into(),
        ..ua()
    };
    assert_eq!(keyboard_width("{icon}", Some(unmapped)), short);
    assert_eq!(keyboard_width("{short}", None), 0.0);
}

#[test]
fn keyboard_layout_switches_on_click_and_wheel() {
    let k = Keyboard::new(Some(ua()));
    let mut engine = engine(keyboard("{short}"));
    let span = engine.place(k.view(), WIDTH, 1.0).right[0].unwrap();
    let x = span.x + span.width / 2.0;
    let wm = |clicks: Vec<Click>| common::wm(clicks);
    assert_eq!(
        wm(engine.click(k.view(), WIDTH, x, Button::Left, 1.0)),
        [Action::NextKeyboardLayout]
    );
    assert_eq!(
        wm(engine.scroll(k.view(), WIDTH, x, 2, 1.0)),
        [Action::NextKeyboardLayout, Action::NextKeyboardLayout]
    );
    assert_eq!(
        wm(engine.scroll(k.view(), WIDTH, x, -1, 1.0)),
        [Action::PrevKeyboardLayout]
    );
    assert_eq!(wm(engine.click(k.view(), WIDTH, x, Button::Right, 1.0)), []);
}
