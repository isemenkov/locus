#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{bar, engine, model, name, system};
use locus_bar::OutputView;
use locus_bar::engine::text::Line;
use locus_bar::engine::{Button, Click};
use locus_bar::model::View;
use locus_bar::widgets::Cx;
use locus_config::{
    BarConfig, BatteryOptions, KeyboardLayoutOptions, LayoutIconSizes, LayoutIcons, LayoutOptions,
    TrayOptions, WidgetConfig, WidgetStyle, WorkspacesOptions,
};
use locus_core::Action;
use locus_ipc::KeyboardLayout;
use tiny_skia::Pixmap;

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
        ..LayoutOptions::default()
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
fn layout_icons_take_their_own_size() {
    let sized = |sizes: LayoutIconSizes| {
        let mut config = right(layout(ICON, None));
        if let WidgetConfig::Layout(options) = &mut config.right[0] {
            options.icon_sizes = sizes;
        }
        width(config)
    };
    let plain = width(right(layout(ICON, None)));
    let scroll = sized(LayoutIconSizes {
        scroll: Some(24.0),
        ..LayoutIconSizes::default()
    });
    assert!(scroll > plain, "{scroll} <= {plain}");
    assert_eq!(scroll, width(right(layout(ICON, Some(24.0)))));
    let other = sized(LayoutIconSizes {
        stack: Some(24.0),
        grid: Some(24.0),
        ..LayoutIconSizes::default()
    });
    assert_eq!(other, plain);
}

#[test]
fn keyboard_layout_icons_take_their_own_size() {
    let sized = |sizes: &[(&str, f32)]| {
        let config = right(WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
            format: "{icon}".into(),
            icons: [("ua".to_owned(), ICON.to_owned())].into(),
            icon_sizes: sizes.iter().map(|&(k, v)| (k.to_owned(), v)).collect(),
            ..KeyboardLayoutOptions::default()
        }));
        let k = Keyboard::new(Some(ua()));
        engine(config)
            .place(k.view(), WIDTH, 1.0)
            .right
            .first()
            .copied()
            .flatten()
            .map_or(0.0, |span| span.width)
    };
    let plain = sized(&[]);
    let big = sized(&[("ua", 24.0)]);
    assert!(big > plain, "{big} <= {plain}");
    assert_eq!(sized(&[("de", 24.0)]), plain);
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

fn gapped(icon_gap: Option<f32>) -> WidgetStyle {
    WidgetStyle {
        icon_gap,
        ..WidgetStyle::default()
    }
}

fn gapped_layout(format: &str, style: WidgetStyle) -> WidgetConfig {
    WidgetConfig::Layout(LayoutOptions {
        format: format.into(),
        icons: LayoutIcons {
            scroll: ICON.into(),
            ..LayoutIcons::default()
        },
        style,
        ..LayoutOptions::default()
    })
}

#[test]
fn the_icon_gap_sits_between_icons_and_text() {
    let both = |style| width(right(gapped_layout("{icon} {name}", style)));
    let plain = both(WidgetStyle::default());
    assert_eq!(both(gapped(Some(5.0))), plain + 5.0);
    let sized_and_gapped = WidgetStyle {
        icon_size: Some(20.0),
        icon_gap: Some(5.0),
        ..WidgetStyle::default()
    };
    assert_eq!(both(sized_and_gapped), both(sized(Some(20.0))) + 5.0);

    for format in ["{icon}", "{name}"] {
        let alone = |style| width(right(gapped_layout(format, style)));
        assert_eq!(alone(gapped(Some(5.0))), alone(WidgetStyle::default()));
    }
}

#[test]
fn the_widget_gap_beats_the_bars() {
    let mut config = right(gapped_layout("{icon} {name}", WidgetStyle::default()));
    let plain = width(config.clone());
    config.style.icon_gap = 3.0;
    assert_eq!(width(config.clone()), plain + 3.0);
    config.right = vec![gapped_layout("{icon} {name}", gapped(Some(0.0)))];
    assert_eq!(width(config), plain);
}

fn with_cx<T>(config: BarConfig, f: impl FnOnce(&mut Cx<'_>) -> T) -> T {
    let handoff = common::handoff(config);
    let mut text = common::text();
    let mut cx = Cx {
        text: &mut text,
        handoff: &handoff,
        height: 28.0,
        scale: 1.0,
        pointer: None,
    };
    f(&mut cx)
}

#[test]
fn a_room_rebuilt_from_the_width_does_not_cut_the_text() {
    let line = Line::icon(ICON);
    for icon_size in [None, Some(14.0), Some(18.0), Some(20.0), Some(24.0)] {
        let style = WidgetStyle {
            icon_size,
            ..WidgetStyle::default()
        };
        with_cx(bar(), |cx| {
            let look = cx.resolve(&style);
            let natural = cx.measure(&look, &line);
            for tenth in 0..200_u16 {
                let padding = f32::from(tenth) / 10.0;
                for tip in [0.0, 7.0, 12.5, 14.0] {
                    let span = natural + 2.0 * padding + tip;
                    let room = span - tip - 2.0 * padding;
                    assert_eq!(
                        cx.limit(&look, &line, room),
                        None,
                        "icon size {icon_size:?}, padding {padding}, tip {tip}"
                    );
                }
            }
        });
    }
}

#[test]
fn a_limit_an_ulp_short_draws_the_whole_text() {
    let line = Line::from("ab");
    with_cx(bar(), |cx| {
        let look = cx.resolve(&WidgetStyle::default());
        let natural = cx.measure(&look, &line);
        let short = f32::from_bits(natural.to_bits() - 1);
        let mut whole = Pixmap::new(100, 28).unwrap();
        cx.draw(&mut whole, &look, &line, 0.0, None, look.foreground);
        let mut limited = Pixmap::new(100, 28).unwrap();
        cx.draw(
            &mut limited,
            &look,
            &line,
            0.0,
            Some(short),
            look.foreground,
        );
        assert_eq!(limited.data(), whole.data());
        let mut cut = Pixmap::new(100, 28).unwrap();
        cx.draw(
            &mut cut,
            &look,
            &line,
            0.0,
            Some(natural / 2.0),
            look.foreground,
        );
        assert_ne!(cut.data(), whole.data());
    });
}
