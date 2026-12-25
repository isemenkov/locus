#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{
    Backdrop, BackdropConfig, BackdropMode, BarConfig, BarHandoff, BarPosition, BarStyle,
    BatteryOptions, Binding, ClickCommands, ClockOptions, Color, Config, CpuOptions, Decoration,
    ItemStyle, Key, KeyboardLayoutOptions, MinimapStyle, Modifiers, Polkit, PolkitConfig,
    PolkitHandoff, ScratchpadStates, Secrets, SecretsConfig, SecretsHandoff, SecretsMode,
    TitleOptions, VolumeOptions, Wallpaper, WallpaperHandoff, WallpaperMode, Wheel, WheelBinding,
    WidgetConfig, WidgetStyle, WorkspaceDef, WorkspaceStates, WorkspacesOptions, cmd,
};
use locus_core::{Action, LayoutKind, WorkspaceNumber};
use proptest::prelude::*;

fn round_trip(config: &Config) -> Config {
    let json = serde_json::to_string(config).unwrap();
    serde_json::from_str(&json).unwrap()
}

#[test]
fn default_round_trips() {
    assert_eq!(round_trip(&Config::default()), Config::default());
    assert_eq!(
        serde_json::from_str::<Config>("{}").unwrap(),
        Config::default()
    );
}

#[test]
fn partial_input_takes_defaults() {
    let config: Config = serde_json::from_str(
        r##"{
            "bindings": [{"mods": "SUPER | SHIFT", "key": 113, "action": {"type": "quit"}}],
            "appearance": {"border": {"active": "#ff0000"}},
            "keyboard": {"layout": "us"},
            "bar": {"position": "bottom", "right": [{"custom_script": {"command": ["date"]}}]}
        }"##,
    )
    .unwrap();
    assert_eq!(
        config.bindings,
        [Binding::new(
            Modifiers::SUPER | Modifiers::SHIFT,
            Key::q,
            Action::Quit
        )]
    );
    assert_eq!(config.appearance.border.active, Color::rgb(0xff, 0, 0));
    assert_eq!(
        config.appearance.border.width,
        Config::default().appearance.border.width
    );
    assert_eq!(config.bar.position, BarPosition::Bottom);
    assert_eq!(
        config.bar.right,
        [WidgetConfig::script(cmd(["date"]), None)]
    );
    assert_eq!(config.bar.left, Config::default().bar.left);
    assert_eq!(config.keyboard.layout, "us");
    assert!(!config.keyboard.numlock);
}

#[test]
fn unknown_widget_kind_is_rejected() {
    let err = serde_json::from_str::<Config>(r#"{"bar": {"left": ["weather"]}}"#).unwrap_err();
    assert!(
        err.to_string().contains("unknown variant `weather`"),
        "{err}"
    );
}

#[test]
fn widget_of_the_wrong_type_says_what_is_expected() {
    let err = serde_json::from_str::<Config>(r#"{"bar": {"left": [5]}}"#).unwrap_err();
    assert!(
        err.to_string()
            .contains("expected a widget kind or a map of one kind to its options"),
        "{err}"
    );
}

#[test]
fn every_kind_without_required_fields_parses_by_name() {
    let bar: BarConfig =
        serde_json::from_str(r#"{"right": ["keyboard_layout", "microphone"]}"#).unwrap();
    assert_eq!(
        bar.right,
        [
            WidgetConfig::KeyboardLayout(KeyboardLayoutOptions::default()),
            WidgetConfig::Microphone(VolumeOptions::microphone()),
        ]
    );
}

#[test]
fn widget_presets_differ_from_the_defaults() {
    assert_ne!(ClockOptions::date().format, ClockOptions::default().format);
    let microphone = VolumeOptions::microphone();
    let volume = VolumeOptions::default();
    assert_ne!(microphone.format_muted, volume.format_muted);
    assert_ne!(microphone.icons, volume.icons);
}

fn widget() -> impl Strategy<Value = WidgetConfig> {
    prop_oneof![
        prop::sample::select(vec![
            "workspaces",
            "layout",
            "title",
            "clock",
            "battery",
            "volume",
            "microphone",
            "network",
            "net_speed",
            "bluetooth",
            "temperature",
            "cpu",
            "memory",
            "tray",
            "mpris",
        ])
        .prop_map(|kind| WidgetConfig::with_defaults(kind).unwrap()),
        ("[a-z%: ]{1,8}", proptest::option::of(any::<[u8; 3]>())).prop_map(|(format, rgb)| {
            WidgetConfig::Clock(ClockOptions {
                format,
                style: WidgetStyle {
                    background: rgb.map(|[r, g, b]| Color::rgb(r, g, b)),
                    ..WidgetStyle::default()
                },
                ..ClockOptions::default()
            })
        }),
        (1u32..100).prop_map(|step| {
            WidgetConfig::Microphone(VolumeOptions {
                step,
                max: step * 2,
                ..VolumeOptions::microphone()
            })
        }),
        (1u32..10_000).prop_map(|interval_ms| WidgetConfig::Cpu(CpuOptions {
            interval_ms,
            ..CpuOptions::default()
        })),
        (
            "[a-z]{1,8}",
            proptest::option::of(1u32..10_000),
            any::<bool>()
        )
            .prop_map(|(program, interval_ms, click)| WidgetConfig::CustomScript {
                command: cmd([program.clone()]),
                interval_ms,
                style: WidgetStyle::default(),
                commands: ClickCommands {
                    left: click.then(|| cmd([program])),
                    ..ClickCommands::default()
                },
            }),
        ("[a-z]{1,8}", proptest::option::of(any::<[u8; 3]>())).prop_map(|(name, rgb)| {
            WidgetConfig::IpcText {
                name,
                style: WidgetStyle {
                    foreground: rgb.map(|[r, g, b]| Color::rgb(r, g, b)),
                    ..WidgetStyle::default()
                },
                commands: ClickCommands::default(),
            }
        }),
    ]
}

fn binding() -> impl Strategy<Value = Binding> {
    let action = prop_oneof![
        Just(Action::FocusNext),
        Just(Action::Close),
        Just(Action::CycleLayout),
        Just(Action::Quit),
        prop::sample::select(LayoutKind::ALL.to_vec()).prop_map(Action::SetLayout),
    ];
    (0u8..16, any::<u32>(), action).prop_map(|(mods, key, action)| {
        Binding::new(Modifiers::from_bits_truncate(mods), Key::new(key), action)
    })
}

fn config() -> impl Strategy<Value = Config> {
    (
        prop::collection::vec(binding(), 0..6),
        prop::collection::vec((1u8..=255, proptest::option::of("[a-z ]{0,6}")), 0..4),
        any::<[u8; 4]>(),
        prop::collection::vec(widget(), 0..4),
        prop::collection::vec("[A-Za-z ]{1,8}", 0..3),
    )
        .prop_map(|(bindings, labels, rgba, widgets, font)| {
            let mut config = Config::default();
            config.bindings = bindings;
            config.workspaces = labels
                .into_iter()
                .map(|(n, label)| WorkspaceDef {
                    number: WorkspaceNumber::new(n).unwrap(),
                    label,
                    icon: None,
                })
                .collect();
            config.appearance.background = Color::rgba(rgba[0], rgba[1], rgba[2], rgba[3]);
            config.bar.center = widgets;
            config.bar.font = font;
            config
        })
}

proptest! {
    #[test]
    fn json_round_trip(config in config()) {
        prop_assert_eq!(round_trip(&config), config);
    }
}

#[test]
fn step_11_widget_forms_still_parse() {
    let widgets: Vec<WidgetConfig> = serde_json::from_str(
        r#"["clock", "battery", {"custom_script": {"command": ["date"]}},
            {"custom_script": {"command": ["date"], "interval_ms": 500}},
            {"ipc_text": {"name": "mode"}}]"#,
    )
    .unwrap();
    assert_eq!(
        widgets,
        [
            WidgetConfig::Clock(ClockOptions::default()),
            WidgetConfig::Battery(BatteryOptions::default()),
            WidgetConfig::script(cmd(["date"]), None),
            WidgetConfig::script(cmd(["date"]), Some(500)),
            WidgetConfig::ipc_text("mode"),
        ]
    );
}

#[test]
fn system_widget_options_take_defaults() {
    let bar: BarConfig = serde_json::from_str(
        r#"{"right": [{"volume": {"step": 2, "commands": {"right": ["pavucontrol"]}}},
            {"clock": {"format": "%H:%M:%S"}}, "battery", {"microphone": {}},
            {"clock": {"format": "%d.%m."}}]}"#,
    )
    .unwrap();
    assert_eq!(
        bar.right,
        [
            WidgetConfig::Volume(VolumeOptions {
                step: 2,
                commands: ClickCommands {
                    right: Some(cmd(["pavucontrol"])),
                    ..ClickCommands::default()
                },
                ..VolumeOptions::default()
            }),
            WidgetConfig::Clock(ClockOptions {
                format: "%H:%M:%S".into(),
                ..ClockOptions::default()
            }),
            WidgetConfig::Battery(BatteryOptions::default()),
            WidgetConfig::Microphone(VolumeOptions::microphone()),
            WidgetConfig::Clock(ClockOptions {
                format: "%d.%m.".into(),
                ..ClockOptions::default()
            }),
        ]
    );
}

#[test]
fn state_icon_sizes_are_left_out_unless_set() {
    for kind in [
        "layout",
        "keyboard_layout",
        "battery",
        "volume",
        "microphone",
        "network",
        "bluetooth",
    ] {
        let json = serde_json::to_string(&WidgetConfig::with_defaults(kind).unwrap()).unwrap();
        assert!(!json.contains("icon_size_"), "{json}");
        assert!(!json.contains("icon_sizes"), "{json}");
    }
    let widgets: Vec<WidgetConfig> = serde_json::from_str(
        r#"[{"microphone": {"icon_size_muted": 18.0}},
            {"layout": {"icon_sizes": {"grid": 20.0}}},
            {"keyboard_layout": {"icon_sizes": {"ua": 16.0}}},
            {"network": {"icon_size_disconnected": 14.0}}]"#,
    )
    .unwrap();
    let WidgetConfig::Microphone(microphone) = &widgets[0] else {
        panic!("{widgets:?}");
    };
    assert_eq!(microphone.icon_size_muted, Some(18.0));
    assert_eq!(
        microphone.format_muted,
        VolumeOptions::microphone().format_muted
    );
    let json = serde_json::to_string(&widgets).unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<WidgetConfig>>(&json).unwrap(),
        widgets
    );
    assert_eq!(
        widgets
            .iter()
            .map(WidgetConfig::state_icon_sizes)
            .collect::<Vec<_>>(),
        [
            vec![("icon_size_muted".to_owned(), 18.0)],
            vec![("icon_sizes.grid".to_owned(), 20.0)],
            vec![("icon_sizes.ua".to_owned(), 16.0)],
            vec![("icon_size_disconnected".to_owned(), 14.0)],
        ]
    );
}

#[test]
fn workspace_item_styles_are_left_out_unless_set() {
    let json = serde_json::to_string(&WorkspacesOptions::default()).unwrap();
    for key in [
        "item_padding",
        "underline_width",
        "\"workspace\"",
        "\"scratchpad\"",
        "minimap_style",
    ] {
        assert!(!json.contains(key), "{json}");
    }
    let style = |n: u8| ItemStyle {
        foreground: Some(Color::rgb(n, 0, 0)),
        background: Some(Color::rgb(0, n, 0)),
        underline: Some(Color::rgb(0, 0, n)),
    };
    let options = WorkspacesOptions {
        item_padding: Some(12.0),
        underline_width: 3.0,
        workspace: WorkspaceStates {
            occupied: style(1),
            empty: style(2),
            active: style(3),
            urgent: style(4),
            hover: style(5),
        },
        scratchpad: ScratchpadStates {
            closed: style(6),
            pending: style(7),
            open: style(8),
            urgent: style(9),
            hover: style(10),
        },
        minimap_style: MinimapStyle {
            background: Some(Color::rgb(1, 2, 3)),
            column: Some(Color::rgb(4, 5, 6)),
            focused: Some(Color::rgb(7, 8, 9)),
            viewport: Some(Color::rgb(10, 11, 12)),
            height: 2.0,
            bottom: 1.0,
            label_gap: Some(3.0),
        },
        ..WorkspacesOptions::default()
    };
    let json = serde_json::to_string(&WidgetConfig::Workspaces(options.clone())).unwrap();
    assert_eq!(
        serde_json::from_str::<WidgetConfig>(&json).unwrap(),
        WidgetConfig::Workspaces(options)
    );
    let partial: WorkspacesOptions =
        serde_json::from_str(r##"{"workspace": {"active": {"background": "#102030"}}}"##).unwrap();
    assert_eq!(
        partial.workspace.active,
        ItemStyle {
            background: Some(Color::rgb(0x10, 0x20, 0x30)),
            ..ItemStyle::default()
        }
    );
    assert_eq!(
        partial.underline_width,
        WorkspacesOptions::DEFAULT_UNDERLINE_WIDTH
    );
    let json = serde_json::to_string(&partial).unwrap();
    assert!(
        json.contains(r##""workspace":{"active":{"background":"#102030"}}"##),
        "{json}"
    );
    assert!(!json.contains("scratchpad\""), "{json}");
}

#[test]
fn default_bar_wire_format() {
    insta::assert_json_snapshot!(BarConfig::default());
}

#[test]
fn bar_without_style_or_options_takes_defaults() {
    let bar: BarConfig =
        serde_json::from_str(r#"{"height": 30, "left": ["workspaces"], "font": ["Inter"]}"#)
            .unwrap();
    assert_eq!(bar.style, BarStyle::default());
    assert_eq!(
        bar.left,
        [WidgetConfig::Workspaces(WorkspacesOptions::default())]
    );
    let bar: BarConfig = serde_json::from_str(
        r##"{"style": {"accent": "#ff0000", "decoration": {"pill": {"radius": 6.0}}},
            "left": [{"title": {"max_chars": 20}}]}"##,
    )
    .unwrap();
    assert_eq!(bar.style.accent, Some(Color::rgb(0xff, 0, 0)));
    assert_eq!(bar.style.decoration, Decoration::Pill { radius: 6.0 });
    assert_eq!(bar.style.padding, BarStyle::default().padding);
    assert_eq!(
        bar.left,
        [WidgetConfig::Title(TitleOptions {
            max_chars: 20,
            ..TitleOptions::default()
        })]
    );
}

#[test]
fn style_colours_fall_back_to_the_border() {
    let appearance = locus_config::Appearance::default();
    let style = BarStyle::default();
    assert_eq!(style.accent(&appearance), appearance.border.active);
    assert_eq!(style.urgent(&appearance), appearance.border.urgent);
    let style = BarStyle {
        accent: Some(Color::rgb(1, 2, 3)),
        ..BarStyle::default()
    };
    assert_eq!(style.accent(&appearance), Color::rgb(1, 2, 3));
}

#[test]
fn handoff_round_trips() {
    let valid = Config::builder()
        .workspaces(3)
        .label(1, "web")
        .build()
        .validate()
        .unwrap();
    let handoff = BarHandoff::new(&valid, 7);
    assert_eq!(handoff.protocol, 7);
    assert_eq!(handoff.locus, env!("CARGO_PKG_VERSION"));
    assert_eq!(handoff.bar, *valid.bar());
    assert_eq!(handoff.workspaces, valid.workspaces());
    assert_eq!(handoff.appearance, *valid.appearance());
    let json = serde_json::to_string(&handoff).unwrap();
    assert_eq!(serde_json::from_str::<BarHandoff>(&json).unwrap(), handoff);
}

#[test]
fn outputs_and_input_have_a_wire_form() {
    let config: Config = serde_json::from_str(
        r#"{
            "outputs": [
                {"name": "eDP-1", "scale": 1.5, "mode": {"width": 2880, "height": 1800}},
                {"name": "DP-1", "enabled": false, "position": [2880, 0]}
            ],
            "input": {"touchpad": {"tap": false, "click_method": "button_areas"}, "mouse": {"accel_profile": "flat"}, "cursor": {"hide_after_ms": 5000}, "focus_follows_mouse": true, "input_method": true}
        }"#,
    )
    .unwrap();
    let expected = Config::builder()
        .output(
            locus_config::Output::new("eDP-1")
                .mode(2880, 1800)
                .scale(1.5),
        )
        .output(locus_config::Output::new("DP-1").position(2880, 0).off())
        .input(locus_config::InputConfig {
            touchpad: locus_config::TouchpadConfig {
                tap: false,
                click_method: locus_config::ClickMethod::ButtonAreas,
                ..Default::default()
            },
            mouse: locus_config::MouseConfig {
                accel_profile: locus_config::AccelProfile::Flat,
                ..Default::default()
            },
            cursor: locus_config::CursorConfig {
                hide_after_ms: 5000,
            },
            focus_follows_mouse: true,
            input_method: true,
        })
        .build();
    assert_eq!(config, expected);
    assert_eq!(round_trip(&expected), expected);
    assert_eq!(Config::default().outputs, []);
    assert!(Config::default().input.touchpad.tap);
    assert!(Config::default().input.touchpad.natural_scroll);
    assert!(!Config::default().input.mouse.natural_scroll);
    assert_eq!(Config::default().input.cursor.hide_after_ms, 0);
    assert!(!Config::default().input.focus_follows_mouse);
    assert!(!Config::default().input.input_method);
}

#[test]
fn wheel_bindings_round_trip() {
    let config = Config::builder()
        .bind(Modifiers::SUPER, Key::l, Action::FocusNext)
        .bind_wheel(Modifiers::SUPER, Wheel::Down, Action::FocusNext)
        .bind_wheel(
            Modifiers::SUPER | Modifiers::SHIFT,
            Wheel::Up,
            Action::Close,
        )
        .build();
    assert_eq!(
        config.wheel_bindings,
        [
            WheelBinding::new(Modifiers::SUPER, Wheel::Down, Action::FocusNext),
            WheelBinding::new(
                Modifiers::SUPER | Modifiers::SHIFT,
                Wheel::Up,
                Action::Close
            ),
        ]
    );
    assert_eq!(round_trip(&config), config);
    let parsed: Config = serde_json::from_str(r#"{"keyboard": {"layout": "de"}}"#).unwrap();
    assert_eq!(parsed.wheel_bindings, []);
}

#[test]
fn configs_without_outputs_or_input_still_parse() {
    let config: Config = serde_json::from_str(r#"{"keyboard": {"layout": "de"}}"#).unwrap();
    assert_eq!(config.outputs, []);
    assert_eq!(config.input, locus_config::InputConfig::default());
}

#[test]
fn xwayland_has_a_wire_form() {
    let config: Config = serde_json::from_str(r#"{"xwayland": {"enabled": false}}"#).unwrap();
    assert_eq!(config, Config::builder().xwayland(false).build());
    let config: Config = serde_json::from_str("{}").unwrap();
    assert!(config.xwayland.enabled);
}

#[test]
fn wallpaper_has_a_wire_form() {
    let config: Config = serde_json::from_str(
        r##"{
            "wallpaper": {
                "default": {"path": "~/a.jpg"},
                "workspaces": {"3": {"path": "/b.png", "mode": "fit", "color": "#000000"}}
            }
        }"##,
    )
    .unwrap();
    let expected = Config::builder()
        .wallpaper("~/a.jpg")
        .workspace_wallpaper_with(
            3,
            Wallpaper::new("/b.png")
                .mode(WallpaperMode::Fit)
                .color("#000000"),
        )
        .build();
    assert_eq!(config, expected);
    assert_eq!(round_trip(&expected), expected);
    assert!(Config::default().wallpaper.is_empty());
}

#[test]
fn wallpaper_handoff_round_trips() {
    let valid = Config::builder()
        .background("#102030")
        .wallpaper("/a.jpg")
        .workspace_wallpaper(2, "~/b.webp")
        .build()
        .validate()
        .unwrap();
    let handoff = WallpaperHandoff::new(&valid, 7);
    assert_eq!(handoff.protocol, 7);
    assert_eq!(handoff.locus, env!("CARGO_PKG_VERSION"));
    assert_eq!(handoff.wallpaper, *valid.wallpaper());
    assert_eq!(handoff.background, Color::rgb(0x10, 0x20, 0x30));
    let json = serde_json::to_string(&handoff).unwrap();
    assert!(json.contains(r#""workspaces":{"2":"#), "{json}");
    assert_eq!(
        serde_json::from_str::<WallpaperHandoff>(&json).unwrap(),
        handoff
    );
}

#[test]
fn polkit_has_a_wire_form() {
    let config: Config = serde_json::from_str(
        r##"{"polkit": {"enabled": false, "dim": 0.5, "accent": "#112233"}}"##,
    )
    .unwrap();
    let expected = Config::builder()
        .polkit(Polkit::new().enabled(false).dim(0.5).accent("#112233"))
        .build();
    assert_eq!(config, expected);
    assert_eq!(round_trip(&expected), expected);
    let config: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(config.polkit, PolkitConfig::default());
}

#[test]
fn polkit_handoff_resolves_fallbacks_and_round_trips() {
    let valid = Config::builder()
        .background("#102030")
        .build()
        .validate()
        .unwrap();
    let handoff = PolkitHandoff::new(&valid, 7);
    assert_eq!(handoff.protocol, 7);
    assert_eq!(handoff.locus, env!("CARGO_PKG_VERSION"));
    assert!(handoff.enabled);
    assert_eq!(handoff.font, valid.bar().font);
    assert_eq!(handoff.background, Color::rgb(0x10, 0x20, 0x30));
    assert_eq!(handoff.text, valid.bar().style.foreground);
    assert_eq!(handoff.accent, valid.appearance().border.active);
    assert_eq!(handoff.error, valid.appearance().border.urgent);
    let json = serde_json::to_string(&handoff).unwrap();
    assert_eq!(
        serde_json::from_str::<PolkitHandoff>(&json).unwrap(),
        handoff
    );

    let valid = Config::builder()
        .polkit(
            Polkit::new()
                .font(["Iosevka"])
                .background("#000000")
                .text("#ffffff")
                .accent("#00ff00")
                .error("#ff0000"),
        )
        .build()
        .validate()
        .unwrap();
    let handoff = PolkitHandoff::new(&valid, 7);
    assert_eq!(handoff.font, ["Iosevka"]);
    assert_eq!(handoff.background, Color::rgb(0, 0, 0));
    assert_eq!(handoff.text, Color::rgb(0xff, 0xff, 0xff));
    assert_eq!(handoff.accent, Color::rgb(0, 0xff, 0));
    assert_eq!(handoff.error, Color::rgb(0xff, 0, 0));
}

#[test]
fn secrets_default_to_auto_and_locking_with_the_session() {
    let config: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(
        config.secrets,
        SecretsConfig {
            mode: SecretsMode::Auto,
            lock_on_session_lock: true,
        }
    );
    let config: Config =
        serde_json::from_str(r#"{"secrets": {"mode": "always", "lock_on_session_lock": false}}"#)
            .unwrap();
    let expected = Config::builder()
        .secrets(
            Secrets::new()
                .mode(SecretsMode::Always)
                .lock_on_session_lock(false),
        )
        .build();
    assert_eq!(config, expected);
    assert_eq!(round_trip(&expected), expected);
    let off: Config = serde_json::from_str(r#"{"secrets": {"mode": "off"}}"#).unwrap();
    assert_eq!(off.secrets.mode, SecretsMode::Off);
    assert!(off.secrets.lock_on_session_lock);
    assert!(serde_json::from_str::<Config>(r#"{"secrets": {"mode": "sometimes"}}"#).is_err());
}

#[test]
fn the_secrets_handoff_carries_the_prompt_style_and_round_trips() {
    let valid = Config::builder()
        .secrets(Secrets::new().mode(SecretsMode::Always))
        .polkit(Polkit::new().accent("#112233"))
        .build()
        .validate()
        .unwrap();
    let handoff = SecretsHandoff::new(&valid, 7);
    assert_eq!(handoff.protocol, 7);
    assert_eq!(handoff.locus, env!("CARGO_PKG_VERSION"));
    assert_eq!(handoff.mode, SecretsMode::Always);
    assert!(handoff.lock_on_session_lock);
    assert_eq!(handoff.style, PolkitHandoff::new(&valid, 7).style());
    assert_eq!(handoff.style.accent, Color::rgb(0x11, 0x22, 0x33));
    let json = serde_json::to_string(&handoff).unwrap();
    assert_eq!(
        serde_json::from_str::<SecretsHandoff>(&json).unwrap(),
        handoff
    );
}

#[test]
fn the_backdrop_defaults_to_animated_and_f2_and_round_trips() {
    let config: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(config.backdrop, BackdropConfig::default());
    assert_eq!(config.backdrop.login, BackdropMode::Animated);
    assert_eq!(config.backdrop.lock, BackdropMode::Animated);
    let toggle = (config.backdrop.toggle_mods, config.backdrop.toggle_key);
    assert_eq!(toggle, (Modifiers::empty(), Key::F2));

    let built = Config::builder()
        .backdrop(
            Backdrop::new()
                .login(BackdropMode::Hidden)
                .toggle(Modifiers::CTRL, Key::b),
        )
        .build();
    assert_ne!(built, Config::default());
    let json = serde_json::to_string(&built).unwrap();
    assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), built);
    let hidden: Config = serde_json::from_str(r#"{"backdrop": {"login": "hidden"}}"#).unwrap();
    assert_eq!(hidden.backdrop.login, BackdropMode::Hidden);
    assert_eq!(hidden.backdrop.lock, BackdropMode::Animated);
}
