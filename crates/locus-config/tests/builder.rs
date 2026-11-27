#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::num::NonZeroU8;

use locus_config::anim::{AnimationConfig, Easing};
use locus_config::rules::{Matcher, Pattern, Rule, RuleEffects, RuleExample, RuleName};
use locus_config::{
    Appearance, BarConfig, Binding, Color, Config, InputConfig, Key, KeyboardConfig, Modifiers,
    Output, Polkit, PolkitConfig, RuleBuilder, Scratchpad, ScratchpadDef, Wallpaper,
    WallpaperImage, WallpaperMode, WorkspaceDef, cmd,
};
use locus_core::{
    Action, ColumnWidth, LayoutKind, OutputName, Proportion, ScratchpadName, WindowProps,
    WindowRole, WorkspaceNumber,
};

const SUPER: Modifiers = Modifiers::SUPER;

fn sample() -> Config {
    Config::builder()
        .workspaces(9)
        .label(1, "web")
        .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
        .bind(SUPER, Key::l, Action::FocusNext)
        .scratchpad(
            Scratchpad::new("term", cmd(["foot", "--app-id", "scratch-term"]))
                .app_id("scratch-term")
                .key(SUPER, Key::grave),
        )
        .rule(
            RuleBuilder::app_id("firefox")
                .workspace(1)
                .example_match("firefox"),
        )
        .bar(BarConfig::default())
        .build()
}

fn term() -> ScratchpadName {
    ScratchpadName::new("term").unwrap()
}

#[test]
fn architecture_sample_builds_plain_data() {
    let mut expected = Config::default();
    expected.wm.workspaces = NonZeroU8::new(9).unwrap();
    expected.wm.scratchpads.push(ScratchpadDef {
        name: term(),
        command: cmd(["foot", "--app-id", "scratch-term"]),
        output: None,
        icon: None,
        label: None,
    });
    expected.workspaces.push(WorkspaceDef {
        number: WorkspaceNumber::new(1).unwrap(),
        label: Some("web".into()),
        icon: None,
    });
    expected.bindings = vec![
        Binding::new(SUPER, Key::Return, Action::Spawn(cmd(["foot"]))),
        Binding::new(SUPER, Key::l, Action::FocusNext),
        Binding::new(SUPER, Key::grave, Action::ToggleScratchpad(term())),
    ];
    expected.rules = vec![
        Rule::new(
            RuleName::new("scratchpad:term").unwrap(),
            Matcher::app_id(Pattern::exact("scratch-term")),
            RuleEffects::default().with_scratchpad(term()),
        )
        .example(RuleExample::matches(WindowProps::toplevel("scratch-term"))),
        Rule::new(
            RuleName::new("app_id=firefox").unwrap(),
            Matcher::app_id(Pattern::exact("firefox")),
            RuleEffects::default().with_workspace(WorkspaceNumber::new(1).unwrap()),
        )
        .example(RuleExample::matches(WindowProps::toplevel("firefox"))),
    ];
    assert_eq!(sample(), expected);
    sample().validate().unwrap();
}

#[test]
fn scratchpad_sugar() {
    let config = Config::builder()
        .scratchpad(
            Scratchpad::new("term", cmd(["foot"]))
                .app_id("pad-term")
                .output("DP-1")
                .icon("x")
                .label("y")
                .key(SUPER, Key::grave),
        )
        .scratchpad(Scratchpad::new("music", cmd(["ncspot"])).app_id("pad-music"))
        .build();
    assert_eq!(
        config.wm.scratchpads[0].output,
        Some(OutputName::new("DP-1").unwrap())
    );
    assert_eq!(config.wm.scratchpads[0].icon.as_deref(), Some("x"));
    assert_eq!(config.wm.scratchpads[0].label.as_deref(), Some("y"));
    assert_eq!(config.wm.scratchpads[1].icon, None);
    assert_eq!(config.wm.scratchpads[1].label, None);
    assert_eq!(
        config.bindings.len(),
        1,
        "a pad without a key binds nothing"
    );
    let names: Vec<_> = config.rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["scratchpad:term", "scratchpad:music"]);
    let valid = config.validate().unwrap();
    let placement = valid.rules().resolve(&WindowProps::toplevel("pad-music"));
    assert_eq!(
        placement.effects.scratchpad,
        Some(ScratchpadName::new("music").unwrap())
    );
}

#[test]
fn rule_sugar() {
    let config = Config::builder()
        .rule(
            RuleBuilder::all([
                Matcher::app_id("firefox"),
                Matcher::title(Pattern::glob("*Picture-in-Picture*")),
            ])
            .name("firefox pip")
            .as_dialog(true)
            .focus(false)
            .example_match(WindowProps::toplevel("firefox").with_title("Picture-in-Picture"))
            .example_reject("firefox"),
        )
        .rule(
            RuleBuilder::role(WindowRole::Dialog)
                .layout(LayoutKind::Stack)
                .width(0.5)
                .output("DP-2")
                .example_match(WindowProps {
                    role: WindowRole::Dialog,
                    ..WindowProps::toplevel("x")
                }),
        )
        .rule(
            RuleBuilder::not(Matcher::app_id("a"))
                .width(ColumnWidth::FULL)
                .example_match("b"),
        )
        .rule(
            RuleBuilder::any([Matcher::app_id("a"), Matcher::app_id("b")])
                .focus(true)
                .above_scratchpad(true)
                .slot(4)
                .example_match("a"),
        )
        .build();
    let names: Vec<_> = config.rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "firefox pip",
            "role=dialog",
            "not(app_id=a)",
            "any(app_id=a, app_id=b)"
        ]
    );
    assert_eq!(
        config.rules[1].then,
        RuleEffects::default()
            .with_layout(LayoutKind::Stack)
            .with_width(ColumnWidth::Proportion(Proportion::new(0.5).unwrap()))
            .with_output(OutputName::new("DP-2").unwrap())
    );
    assert_eq!(
        config.rules[3].then,
        RuleEffects::default()
            .focus(true)
            .above_scratchpad(true)
            .with_slot(4)
    );
    assert_eq!(config.rules[0].examples.len(), 2);
    config.validate().unwrap();
}

#[test]
fn wm_and_appearance_setters() {
    let config = Config::builder()
        .layout(LayoutKind::Grid)
        .default_width(0.5)
        .focus_new(false)
        .gaps(4.0, 8.0)
        .border(3.0, "#ffffff", "#00000080", "#ff0000")
        .corner_radius(0.0)
        .background("#101010")
        .autostart(cmd(["waybar"]))
        .build();
    assert_eq!(config.wm.default_layout, LayoutKind::Grid);
    assert_eq!(
        config.wm.default_width,
        ColumnWidth::Proportion(Proportion::new(0.5).unwrap())
    );
    assert!(!config.wm.focus_new);
    assert_eq!(config.wm.style.inner_gap(), 4.0);
    assert_eq!(config.wm.style.outer_gap(), 8.0);
    let a = config.appearance;
    assert_eq!(a.border.width, 3.0);
    assert_eq!(a.border.inactive, Color::rgba(0, 0, 0, 0x80));
    assert_eq!(a.background, Color::rgb(0x10, 0x10, 0x10));
    assert_eq!(config.autostart, [cmd(["waybar"])]);
    config.validate().unwrap();
}

#[test]
fn whole_section_setters() {
    let animation = AnimationConfig {
        enabled: false,
        curve: Easing::Linear,
        ..AnimationConfig::default()
    };
    let appearance = Appearance {
        corner_radius: 3.0,
        ..Appearance::default()
    };
    let keyboard = KeyboardConfig {
        layout: "de".into(),
        ..KeyboardConfig::default()
    };
    let config = Config::builder()
        .animation(animation)
        .appearance(appearance)
        .keyboard(keyboard.clone())
        .build();
    assert_eq!(config.wm.animation, animation);
    assert_eq!(config.appearance, appearance);
    assert_eq!(config.keyboard, keyboard);

    let config = Config::builder().scrim("#00000080").build();
    assert_eq!(config.appearance.scrim, Color::rgba(0, 0, 0, 0x80));
    assert_ne!(Config::default().appearance.scrim, config.appearance.scrim);
}

#[test]
fn equality_compares_every_section() {
    let mut input = InputConfig::default();
    input.touchpad.tap = !input.touchpad.tap;
    let mut bar = BarConfig::default();
    bar.height += 1;
    let changed = [
        ("wm", Config::builder().workspaces(3).build()),
        (
            "rules",
            Config::builder()
                .rule(RuleBuilder::app_id("a").workspace(1))
                .build(),
        ),
        (
            "bindings",
            Config::builder()
                .bind(SUPER, Key::l, Action::FocusNext)
                .build(),
        ),
        ("workspaces", Config::builder().label(1, "web").build()),
        ("appearance", Config::builder().corner_radius(3.0).build()),
        (
            "keyboard",
            Config::builder()
                .keyboard(KeyboardConfig {
                    layout: "de".into(),
                    ..KeyboardConfig::default()
                })
                .build(),
        ),
        (
            "autostart",
            Config::builder().autostart(cmd(["waybar"])).build(),
        ),
        ("bar", Config::builder().bar(bar).build()),
        (
            "outputs",
            Config::builder().output(Output::new("DP-1")).build(),
        ),
        ("input", Config::builder().input(input).build()),
        ("xwayland", Config::builder().xwayland(false).build()),
        ("wallpaper", Config::builder().wallpaper("/w.png").build()),
    ];
    for (section, config) in changed {
        assert_ne!(config, Config::default(), "{section}");
        assert_eq!(config, config.clone(), "{section}");
    }
}

#[test]
fn bad_input_leaves_previous_value() {
    let config = Config::builder()
        .workspaces(4)
        .workspaces(0)
        .default_width(0.5)
        .default_width(2.0)
        .background("#nope")
        .build();
    assert_eq!(config.wm.workspaces.get(), 4);
    assert_eq!(
        config.wm.default_width,
        ColumnWidth::Proportion(Proportion::new(0.5).unwrap())
    );
    assert_eq!(
        config.appearance.background,
        Config::default().appearance.background
    );
    assert_eq!(
        config.validate().unwrap_err().codes(),
        ["no_workspaces", "invalid_proportion", "invalid_color"]
    );
}

#[test]
fn invalid_pad_name_records_one_error() {
    let line = line!() + 3;
    let errors = Config::builder()
        .scratchpad(
            Scratchpad::new("my term", cmd(["foot"]))
                .app_id("t")
                .key(SUPER, Key::grave),
        )
        .build()
        .validate()
        .unwrap_err();
    assert_eq!(errors.codes(), ["invalid_scratchpad_name"]);
    assert_eq!(errors.errors()[0].location().unwrap().line(), line);
}

#[test]
fn xwayland_is_on_by_default_and_can_be_switched_off() {
    assert!(Config::default().xwayland.enabled);
    assert!(Config::builder().build().xwayland.enabled);
    let off = Config::builder().xwayland(false).build();
    assert!(!off.xwayland.enabled);
    assert!(!off.validate().unwrap().xwayland().enabled);
}

#[test]
fn wallpapers_default_and_per_workspace_last_call_wins() {
    let config = Config::builder()
        .wallpaper("/first.jpg")
        .wallpaper_with(Wallpaper::new("~/default.jpg").mode(WallpaperMode::Tile))
        .workspace_wallpaper(2, "/two.png")
        .workspace_wallpaper_with(2, Wallpaper::new("/again.png").color("#112233"))
        .workspace_wallpaper(5, "/five.webp")
        .build();
    let wallpaper = &config.wallpaper;
    assert_eq!(
        wallpaper.default,
        Some(WallpaperImage {
            path: "~/default.jpg".into(),
            mode: WallpaperMode::Tile,
            color: None,
        })
    );
    assert_eq!(
        wallpaper
            .workspaces
            .keys()
            .map(|n| n.get().get())
            .collect::<Vec<_>>(),
        [2, 5]
    );
    assert_eq!(
        wallpaper.workspaces[&WorkspaceNumber::new(2).unwrap()],
        WallpaperImage {
            path: "/again.png".into(),
            mode: WallpaperMode::Fill,
            color: Some(Color::rgb(0x11, 0x22, 0x33)),
        }
    );
    config.validate().unwrap();
}

#[test]
fn polkit_defaults_and_builder() {
    let config = Config::builder().build();
    assert_eq!(config.polkit, PolkitConfig::default());
    assert!(config.polkit.enabled);
    assert!((config.polkit.dim - 0.6).abs() < f32::EPSILON);
    let config = Config::builder()
        .polkit(
            Polkit::new()
                .enabled(false)
                .font(["Iosevka", "monospace"])
                .dim(0.8)
                .background("#101010")
                .text("#eeeeee")
                .accent("#7aa2f7")
                .error("#ff0000"),
        )
        .build();
    assert_eq!(
        config.polkit,
        PolkitConfig {
            enabled: false,
            font: Some(vec!["Iosevka".into(), "monospace".into()]),
            dim: 0.8,
            background: Some(Color::rgb(0x10, 0x10, 0x10)),
            text: Some(Color::rgb(0xee, 0xee, 0xee)),
            accent: Some(Color::rgb(0x7a, 0xa2, 0xf7)),
            error: Some(Color::rgb(0xff, 0, 0)),
        }
    );
    assert!(!config.validate().unwrap().polkit().enabled);
}
