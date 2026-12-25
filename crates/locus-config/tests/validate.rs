#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::num::NonZeroU8;
use std::time::Duration;

use locus_config::rules::{Matcher, Rule, RuleEffects, RuleExample, RuleName};
use locus_config::{
    Backdrop, BarConfig, BatteryOptions, Binding, BluetoothOptions, ClickCommands, ClockOptions,
    Config, ConfigErrors, CpuOptions, Decoration, InputConfig, Key, KeyboardConfig,
    KeyboardLayoutOptions, LayoutIconSizes, LayoutOptions, MemoryOptions, MinimapStyle, ModeConfig,
    Modifiers, MprisOptions, NetSpeedOptions, NetworkOptions, Output, Polkit, RuleBuilder,
    Scratchpad, ScratchpadDef, TemperatureOptions, TitleOptions, TrayOptions, VolumeOptions,
    Wallpaper, WallpaperImage, Wheel, WidgetConfig, WidgetStyle, WorkspaceDef, WorkspacesOptions,
    cmd,
};
use locus_core::{Action, ScaleChange, ScratchpadName, WindowProps, WorkspaceNumber, WorkspaceRef};

fn errors(config: Config) -> ConfigErrors {
    config.validate().unwrap_err()
}

fn only(config: Config) -> String {
    let errors = errors(config);
    assert_eq!(errors.errors().len(), 1, "{errors}");
    errors.to_string()
}

fn assert_only(config: Config, code: &str, needle: &str) {
    let rendered = only(config);
    assert!(
        rendered.starts_with(&format!("error[{code}]: ")),
        "{rendered}"
    );
    assert!(rendered.contains(needle), "{needle:?} not in {rendered}");
}

fn ws(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

fn pad_name(s: &str) -> ScratchpadName {
    ScratchpadName::new(s).unwrap()
}

fn pad_rule(name: &str, pad: &str) -> Rule {
    Rule::new(
        RuleName::new(name).unwrap(),
        Matcher::app_id(pad),
        RuleEffects::default().with_scratchpad(pad_name(pad)),
    )
    .example(RuleExample::matches(WindowProps::toplevel(pad)))
}

fn pad_def(name: &str) -> ScratchpadDef {
    ScratchpadDef {
        name: pad_name(name),
        command: cmd(["foot"]),
        output: None,
        icon: None,
        label: None,
    }
}

#[test]
fn defaults_are_valid() {
    Config::default().validate().unwrap();
    Config::builder().build().validate().unwrap();
}

#[test]
fn valid_config_exposes_every_section() {
    let mut input = InputConfig::default();
    input.touchpad.tap = !input.touchpad.tap;
    let keyboard = KeyboardConfig {
        layout: "de".into(),
        ..KeyboardConfig::default()
    };
    let mut bar = BarConfig::default();
    bar.height += 1;
    let valid = Config::builder()
        .bind(Modifiers::SUPER, Key::l, Action::FocusNext)
        .label(1, "web")
        .keyboard(keyboard.clone())
        .autostart(cmd(["waybar"]))
        .bar(bar.clone())
        .output(Output::new("DP-1"))
        .input(input.clone())
        .build()
        .validate()
        .unwrap();
    assert_eq!(
        valid.bindings(),
        [Binding::new(Modifiers::SUPER, Key::l, Action::FocusNext)]
    );
    assert_eq!(valid.workspaces()[0].label.as_deref(), Some("web"));
    assert_eq!(valid.keyboard(), &keyboard);
    assert_eq!(valid.autostart(), [cmd(["waybar"])]);
    assert_eq!(valid.bar(), &bar);
    assert_eq!(valid.outputs()[0].name.as_str(), "DP-1");
    assert_eq!(valid.input(), &input);
}

#[test]
fn errors_into_vec_keeps_every_error() {
    let errors = errors(
        Config::builder()
            .workspaces(2)
            .label(3, "a")
            .label(4, "b")
            .build(),
    );
    let codes = errors.codes();
    let all = errors.into_vec();
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.iter()
            .map(locus_config::ConfigError::code)
            .collect::<Vec<_>>(),
        codes
    );
}

#[test]
fn valid_config_compiles_rules() {
    let valid = Config::builder()
        .rule(
            RuleBuilder::app_id("firefox")
                .workspace(2)
                .example_match("firefox"),
        )
        .build()
        .validate()
        .unwrap();
    let placement = valid.rules().resolve(&WindowProps::toplevel("firefox"));
    assert_eq!(placement.effects.workspace, Some(ws(2)));
    assert_eq!(placement.matched[0].as_str(), "app_id=firefox");
    let (wm, rules, shell) = valid.into_parts();
    let _state = locus_wm::State::new(&wm, rules);
    assert_eq!(shell.bindings, []);
}

#[test]
fn builder_errors_point_at_the_call() {
    let line = line!() + 1;
    let errors = errors(Config::builder().workspaces(0).label(0, "x").build());
    assert_eq!(
        errors.codes(),
        ["no_workspaces", "invalid_workspace_number"]
    );
    for e in errors.errors() {
        let at = e.location().unwrap();
        assert_eq!((at.file(), at.line()), (file!(), line));
    }
}

#[test]
fn builder_error_codes() {
    let cases: Vec<(Config, &str, &str)> = vec![
        (
            Config::builder().workspaces(0).build(),
            "no_workspaces",
            "at least one",
        ),
        (
            Config::builder().icon(0, "x").build(),
            "invalid_workspace_number",
            "got 0",
        ),
        (
            Config::builder()
                .scratchpad(Scratchpad::new("my term", cmd(["foot"])))
                .build(),
            "invalid_scratchpad_name",
            "\"my term\"",
        ),
        (
            Config::builder()
                .rule(
                    RuleBuilder::app_id("a")
                        .output("")
                        .focus(true)
                        .example_match("a"),
                )
                .build(),
            "empty_output_name",
            "output name",
        ),
        (
            Config::builder().default_width(1.5).build(),
            "invalid_proportion",
            "1.5",
        ),
        (
            Config::builder()
                .default_width(locus_config::Width::Fixed(0))
                .build(),
            "invalid_width",
            "1 px",
        ),
        (
            Config::builder().gaps(-4.0, 0.0).build(),
            "invalid_gap",
            "-4",
        ),
        (
            Config::builder()
                .rule(
                    RuleBuilder::app_id("a")
                        .name("bad\nname")
                        .focus(false)
                        .example_match("a"),
                )
                .build(),
            "invalid_name",
            "bad\\nname",
        ),
        (
            Config::builder().background("blue").build(),
            "invalid_color",
            "\"blue\"",
        ),
    ];
    for (config, code, needle) in cases {
        let rendered = only(config);
        assert!(
            rendered.starts_with(&format!("error[{code}]: ")),
            "{rendered}"
        );
        assert!(rendered.contains(needle), "{needle:?} not in {rendered}");
        assert!(
            rendered.contains(&format!("--> {}:", file!())),
            "{rendered}"
        );
    }
}

#[test]
fn invalid_explicit_rule_name_keeps_the_rule() {
    let config = Config::builder()
        .scratchpad(Scratchpad::new("term", cmd(["foot"])))
        .rule(
            RuleBuilder::app_id("term")
                .name("")
                .scratchpad("term")
                .example_match("term"),
        )
        .build();
    assert_eq!(config.rules[0].name.as_str(), "app_id=term");
    assert_eq!(errors(config).codes(), ["invalid_name"]);
}

#[test]
fn empty_command() {
    let mut config = Config::builder()
        .bind(Modifiers::SUPER, Key::Return, Action::Spawn(cmd([""; 0])))
        .build();
    assert_only(config.clone(), "empty_command", "binding 0 `SUPER+Return`");
    config.bindings.clear();
    config.autostart.push(cmd([""]));
    assert_only(config.clone(), "empty_command", "autostart 0");
    config.autostart.clear();
    config.wm.scratchpads.push(ScratchpadDef {
        command: cmd([""]),
        ..pad_def("term")
    });
    config.rules.push(pad_rule("r", "term"));
    assert_only(config.clone(), "empty_command", "scratchpad `term`");
    config.wm.scratchpads.clear();
    config.rules.clear();
    config.bar.right.push(WidgetConfig::script(cmd([""]), None));
    assert_only(config.clone(), "empty_command", "bar widget right[3]");
    config.bar.right.pop();
    config.bar.right.push(WidgetConfig::IpcText {
        name: "mode".into(),
        style: WidgetStyle::default(),
        commands: ClickCommands {
            right: Some(cmd([""])),
            ..ClickCommands::default()
        },
    });
    assert_only(
        config.clone(),
        "empty_command",
        "bar widget right[3] `right` command",
    );
    config.bar.right.pop();
    config.bar.right.push(WidgetConfig::Volume(VolumeOptions {
        commands: ClickCommands {
            scroll_up: Some(cmd([""])),
            ..ClickCommands::default()
        },
        ..VolumeOptions::default()
    }));
    assert_only(
        config,
        "empty_command",
        "bar widget right[3] `scroll_up` command",
    );
}

#[test]
fn duplicate_binding_names_both() {
    let first = line!() + 4;
    let config = Config::builder()
        .bind(Modifiers::SUPER, Key::q, Action::Close)
        .bind(Modifiers::SUPER, Key::a, Action::Close)
        .bind(Modifiers::SUPER | Modifiers::SHIFT, Key::a, Action::Close)
        .bind(Modifiers::SUPER | Modifiers::SHIFT, Key::A, Action::Quit)
        .build();
    let rendered = only(config);
    assert!(
        rendered
            .starts_with("error[duplicate_binding]: binding 3 `SUPER+SHIFT+A` repeats binding 2"),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("first bound at {}:{first}:", file!())),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("--> {}:{}:", file!(), first + 1)),
        "{rendered}"
    );
}

#[test]
fn duplicate_wheel_binding_names_both() {
    let first = line!() + 4;
    let config = Config::builder()
        .bind(Modifiers::SUPER, Key::q, Action::Close)
        .bind_wheel(Modifiers::SUPER, Wheel::Up, Action::FocusPrev)
        .bind_wheel(Modifiers::SUPER, Wheel::Down, Action::FocusNext)
        .bind_wheel(Modifiers::SUPER, Wheel::Down, Action::Close)
        .build();
    let rendered = only(config);
    assert!(
        rendered.starts_with(
            "error[duplicate_wheel_binding]: wheel binding 2 `SUPER+WheelDown` repeats wheel binding 1"
        ),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("first bound at {}:{first}:", file!())),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("--> {}:{}:", file!(), first + 1)),
        "{rendered}"
    );
}

#[test]
fn wheel_and_key_bindings_with_the_same_mods_do_not_clash() {
    let valid = Config::builder()
        .bind(Modifiers::SUPER, Key::l, Action::FocusNext)
        .bind_wheel(Modifiers::SUPER, Wheel::Down, Action::FocusNext)
        .bind_wheel(
            Modifiers::SUPER | Modifiers::SHIFT,
            Wheel::Down,
            Action::Close,
        )
        .bind_wheel(Modifiers::SUPER, Wheel::Right, Action::FocusNext)
        .build()
        .validate()
        .unwrap();
    assert_eq!(valid.wheel_bindings().len(), 3);
    let (_, _, shell) = valid.into_parts();
    assert_eq!(shell.wheel_bindings.len(), 3);
}

#[test]
fn wheel_binding_actions_are_checked() {
    let config = Config::builder()
        .workspaces(3)
        .bind_wheel(
            Modifiers::SUPER,
            Wheel::Down,
            Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(7).unwrap())),
        )
        .build();
    assert_only(
        config,
        "workspace_out_of_range",
        "wheel binding 0 `SUPER+WheelDown`",
    );
    let config = Config::builder()
        .bind_wheel(
            Modifiers::SUPER,
            Wheel::Up,
            Action::ToggleScratchpad(ScratchpadName::new("nope").unwrap()),
        )
        .build();
    assert_only(config, "undefined_scratchpad", "wheel binding 0");
}

#[test]
fn duplicate_scratchpad() {
    let config = Config::builder()
        .scratchpad(Scratchpad::new("term", cmd(["foot"])).app_id("t1"))
        .scratchpad(Scratchpad::new("term", cmd(["alacritty"])).app_id("t2"))
        .build();
    assert_eq!(config.rules.len(), 1, "no auto rule for the duplicate");
    assert_only(config, "duplicate_scratchpad", "`term`");
}

#[test]
fn undefined_scratchpad() {
    let config = Config::builder()
        .rule(
            RuleBuilder::app_id("x")
                .scratchpad("ghost")
                .example_match("x"),
        )
        .build();
    assert_only(
        config,
        "undefined_scratchpad",
        "rule `app_id=x` names scratchpad `ghost`",
    );

    let mut config = Config::default();
    config.bindings.push(Binding::new(
        Modifiers::SUPER,
        Key::grave,
        Action::ToggleScratchpad(pad_name("ghost")),
    ));
    assert_only(config, "undefined_scratchpad", "binding 0 `SUPER+grave`");
}

#[test]
fn unclaimed_scratchpad() {
    let config = Config::builder()
        .scratchpad(Scratchpad::new("term", cmd(["foot"])).key(Modifiers::SUPER, Key::grave))
        .build();
    assert_only(
        config,
        "unclaimed_scratchpad",
        "scratchpad `term` can never get a window",
    );

    let claimed_by_user_rule = Config::builder()
        .scratchpad(Scratchpad::new("term", cmd(["foot"])))
        .rule(
            RuleBuilder::app_id("foot")
                .scratchpad("term")
                .example_match("foot"),
        )
        .build();
    claimed_by_user_rule.validate().unwrap();
}

#[test]
fn workspace_out_of_range() {
    let cases: Vec<(Config, &str)> = vec![
        (
            Config::builder().workspaces(3).label(4, "four").build(),
            "workspace definition 0 names workspace 4, but only 3",
        ),
        (
            Config::builder()
                .rule(RuleBuilder::app_id("a").workspace(10).example_match("a"))
                .build(),
            "rule `app_id=a` names workspace 10, but only 9",
        ),
        (
            Config::builder()
                .bind(
                    Modifiers::SUPER,
                    Key::_0,
                    Action::FocusWorkspace(WorkspaceRef::Number(ws(10))),
                )
                .build(),
            "binding 0 `SUPER+0` names workspace 10",
        ),
        (
            Config::builder()
                .workspaces(2)
                .bind(
                    Modifiers::SUPER,
                    Key::_3,
                    Action::SendToWorkspace {
                        target: WorkspaceRef::Number(ws(3)),
                        follow: false,
                    },
                )
                .build(),
            "binding 0 `SUPER+3` names workspace 3, but only 2",
        ),
    ];
    for (config, needle) in cases {
        assert_only(config, "workspace_out_of_range", needle);
    }
}

#[test]
fn last_workspace_is_in_range() {
    Config::builder()
        .workspaces(3)
        .label(3, "three")
        .build()
        .validate()
        .unwrap();
}

#[test]
fn duplicate_workspace_def() {
    let mut config = Config::builder().label(2, "a").icon(2, "b").build();
    assert_eq!(
        config.workspaces,
        [WorkspaceDef {
            number: ws(2),
            label: Some("a".into()),
            icon: Some("b".into()),
        }]
    );
    config.validate().unwrap();
    config = Config::default();
    let def = WorkspaceDef {
        number: ws(2),
        label: None,
        icon: None,
    };
    config.workspaces = vec![def.clone(), def];
    assert_only(config, "duplicate_workspace_def", "workspace 2");
}

#[test]
fn wm_ranges() {
    let mut config = Config::default();
    config.wm.animation.duration = Duration::from_millis(1000);
    config.wm.scratchpad_timeout = Duration::from_secs(60);
    config.clone().validate().unwrap();

    config.wm.animation.duration = Duration::from_millis(1001);
    assert_only(config.clone(), "animation_duration", "1001 ms");
    config.wm.animation.duration = Duration::from_millis(150);

    for bad in [Duration::ZERO, Duration::from_millis(60_001)] {
        config.wm.scratchpad_timeout = bad;
        assert_only(
            config.clone(),
            "scratchpad_timeout",
            "between 1 and 60000 ms",
        );
    }
}

#[test]
fn invalid_appearance() {
    let mut config = Config::builder()
        .border(-1.0, "#000000", "#000000", "#ff0000")
        .build();
    assert_only(config.clone(), "invalid_appearance", "`border.width`");
    config.appearance.border.width = 0.0;
    config.appearance.corner_radius = f64::NAN;
    assert_only(
        config,
        "invalid_appearance",
        "`corner_radius` must be finite",
    );
}

#[test]
fn valid_config_carries_the_border_width_into_wm() {
    let valid = Config::builder()
        .border(3.0, "#000000", "#000000", "#ff0000")
        .build()
        .validate()
        .unwrap();
    assert_eq!(valid.wm().border_width, 3.0);
    let (wm, _, shell) = valid.into_parts();
    assert_eq!(wm.border_width, shell.appearance.border.width);
}

#[test]
fn bar_checks() {
    let mut config = Config::default();
    config.bar.height = 0;
    assert_only(config.clone(), "bar_height", "at least 1 px");
    config.bar.height = 20;
    config.bar.font.clear();
    assert_only(config.clone(), "empty_font_stack", "font stack");
    config.bar.enabled = false;
    config.validate().unwrap();
}

#[test]
fn bar_style_checks() {
    let mut config = Config::default();
    config.bar.style.padding = f32::NAN;
    assert_only(config, "bar_style", "`bar.style.padding` must be finite");

    let config = bar_with(WidgetConfig::Layout(LayoutOptions {
        style: WidgetStyle {
            decoration: Some(Decoration::Pill { radius: -2.0 }),
            ..WidgetStyle::default()
        },
        ..LayoutOptions::default()
    }));
    assert_only(
        config,
        "bar_style",
        "`bar.right[0].style.decoration.radius` must be finite and >= 0, got -2",
    );

    let mut config = Config::default();
    config.bar.style.margin = f32::INFINITY;
    config.bar.style.decoration = Decoration::Box { radius: -1.0 };
    assert_eq!(errors(config).codes(), ["bar_style", "bar_style"]);
}

#[test]
fn icon_sizes_are_positive_and_fit_the_bar() {
    let mut config = Config::default();
    config.bar.height = 28;
    config.bar.style.icon_size = Some(0.0);
    assert_only(
        config.clone(),
        "bar_style",
        "`bar.style.icon_size` must be finite, > 0 and at most the bar height, got 0",
    );
    config.bar.style.icon_size = Some(28.0);
    config.clone().validate().unwrap();

    let mut config = bar_with(WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
        style: WidgetStyle {
            icon_size: Some(29.0),
            ..WidgetStyle::default()
        },
        ..KeyboardLayoutOptions::default()
    }));
    config.bar.height = 28;
    assert_only(
        config,
        "bar_style",
        "`bar.right[0].style.icon_size` must be finite, > 0 and at most the bar height, got 29",
    );
}

fn assert_icon_size_rejected(widget: WidgetConfig, field: &str, value: &str) {
    let mut config = bar_with(widget);
    config.bar.height = 28;
    assert_only(
        config,
        "bar_style",
        &format!(
            "`bar.right[0].{field}` must be finite, > 0 and at most the bar height, got {value}"
        ),
    );
}

#[test]
fn volume_and_battery_state_icon_sizes_are_checked() {
    assert_icon_size_rejected(
        WidgetConfig::Volume(VolumeOptions {
            icon_size_muted: Some(0.0),
            ..VolumeOptions::default()
        }),
        "icon_size_muted",
        "0",
    );
    assert_icon_size_rejected(
        WidgetConfig::Microphone(VolumeOptions {
            icon_size_muted: Some(f32::NAN),
            ..VolumeOptions::microphone()
        }),
        "icon_size_muted",
        "NaN",
    );
    assert_icon_size_rejected(
        WidgetConfig::Battery(BatteryOptions {
            icon_size_charging: Some(-1.0),
            ..BatteryOptions::default()
        }),
        "icon_size_charging",
        "-1",
    );
    assert_icon_size_rejected(
        WidgetConfig::Battery(BatteryOptions {
            icon_size_full: Some(29.0),
            ..BatteryOptions::default()
        }),
        "icon_size_full",
        "29",
    );
    let mut config = bar_with(WidgetConfig::Volume(VolumeOptions {
        icon_size_muted: Some(28.0),
        ..VolumeOptions::default()
    }));
    config.bar.height = 28;
    config.validate().unwrap();
}

#[test]
fn network_and_bluetooth_state_icon_sizes_are_checked() {
    let network = |edit: fn(&mut NetworkOptions)| {
        let mut options = NetworkOptions::default();
        edit(&mut options);
        WidgetConfig::Network(options)
    };
    assert_icon_size_rejected(
        network(|o| o.icon_size_wifi = Some(0.0)),
        "icon_size_wifi",
        "0",
    );
    assert_icon_size_rejected(
        network(|o| o.icon_size_ethernet = Some(0.0)),
        "icon_size_ethernet",
        "0",
    );
    assert_icon_size_rejected(
        network(|o| o.icon_size_other = Some(0.0)),
        "icon_size_other",
        "0",
    );
    assert_icon_size_rejected(
        network(|o| o.icon_size_disconnected = Some(f32::INFINITY)),
        "icon_size_disconnected",
        "inf",
    );
    assert_icon_size_rejected(
        WidgetConfig::Bluetooth(BluetoothOptions {
            icon_size_none: Some(0.0),
            ..BluetoothOptions::default()
        }),
        "icon_size_none",
        "0",
    );
    assert_icon_size_rejected(
        WidgetConfig::Bluetooth(BluetoothOptions {
            icon_size_off: Some(0.0),
            ..BluetoothOptions::default()
        }),
        "icon_size_off",
        "0",
    );
}

#[test]
fn layout_icon_sizes_are_checked() {
    assert_icon_size_rejected(
        WidgetConfig::Layout(LayoutOptions {
            icon_sizes: LayoutIconSizes {
                stack: Some(0.0),
                ..LayoutIconSizes::default()
            },
            ..LayoutOptions::default()
        }),
        "icon_sizes.stack",
        "0",
    );
    assert_icon_size_rejected(
        WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
            icon_sizes: [("ua".to_owned(), 0.0)].into(),
            ..KeyboardLayoutOptions::default()
        }),
        "icon_sizes.ua",
        "0",
    );
}

#[test]
fn icon_gaps_are_lengths() {
    let mut config = Config::default();
    config.bar.style.icon_gap = -1.0;
    assert_only(
        config.clone(),
        "bar_style",
        "`bar.style.icon_gap` must be finite and >= 0, got -1",
    );
    config.bar.style.icon_gap = 3.0;
    config.validate().unwrap();

    let config = bar_with(WidgetConfig::Layout(LayoutOptions {
        style: WidgetStyle {
            icon_gap: Some(f32::NAN),
            ..WidgetStyle::default()
        },
        ..LayoutOptions::default()
    }));
    assert_only(
        config,
        "bar_style",
        "`bar.right[0].style.icon_gap` must be finite",
    );
}

#[test]
fn widget_paddings_are_lengths() {
    let padded = |padding: f32| {
        bar_with(WidgetConfig::Layout(LayoutOptions {
            style: WidgetStyle {
                padding: Some(padding),
                ..WidgetStyle::default()
            },
            ..LayoutOptions::default()
        }))
    };
    assert_only(
        padded(-1.0),
        "bar_style",
        "`bar.right[0].style.padding` must be finite and >= 0, got -1",
    );
    assert_only(
        padded(f32::INFINITY),
        "bar_style",
        "`bar.right[0].style.padding` must be finite",
    );
    padded(0.0).validate().unwrap();
}

#[test]
fn workspace_item_lengths_are_checked() {
    let workspaces = |padding: Option<f32>, underline: f32| {
        bar_with(WidgetConfig::Workspaces(WorkspacesOptions {
            item_padding: padding,
            underline_width: underline,
            ..WorkspacesOptions::default()
        }))
    };
    workspaces(Some(0.0), 0.5).validate().unwrap();
    for (padding, got) in [(-1.0, "-1"), (f32::NAN, "NaN")] {
        assert_only(
            workspaces(Some(padding), 2.0),
            "bar_style",
            &format!("`bar.right[0].item_padding` must be finite and >= 0, got {got}"),
        );
    }
    for (underline, got) in [(0.0, "0"), (-2.0, "-2"), (f32::NAN, "NaN")] {
        assert_only(
            workspaces(None, underline),
            "bar_style",
            &format!("`bar.right[0].underline_width` must be finite and > 0, got {got}"),
        );
    }
}

#[test]
fn minimap_lengths_are_checked() {
    let minimap = |style: MinimapStyle| {
        bar_with(WidgetConfig::Workspaces(WorkspacesOptions {
            minimap_style: style,
            ..WorkspacesOptions::default()
        }))
    };
    minimap(MinimapStyle {
        height: 0.5,
        bottom: 0.0,
        label_gap: Some(0.0),
        ..MinimapStyle::default()
    })
    .validate()
    .unwrap();
    for (height, got) in [(0.0, "0"), (f32::NAN, "NaN")] {
        assert_only(
            minimap(MinimapStyle {
                height,
                ..MinimapStyle::default()
            }),
            "bar_style",
            &format!("`bar.right[0].minimap_style.height` must be finite and > 0, got {got}"),
        );
    }
    assert_only(
        minimap(MinimapStyle {
            bottom: -1.0,
            ..MinimapStyle::default()
        }),
        "bar_style",
        "`bar.right[0].minimap_style.bottom` must be finite and >= 0, got -1",
    );
    assert_only(
        minimap(MinimapStyle {
            label_gap: Some(f32::INFINITY),
            ..MinimapStyle::default()
        }),
        "bar_style",
        "`bar.right[0].minimap_style.label_gap` must be finite and >= 0",
    );
}

#[test]
fn layout_formats_take_their_placeholders() {
    let config = bar_with(WidgetConfig::Layout(LayoutOptions {
        format: "{icon} {name}".into(),
        ..LayoutOptions::default()
    }));
    config.validate().unwrap();
    let config = bar_with(WidgetConfig::Layout(LayoutOptions {
        format: "{short}".into(),
        ..LayoutOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "unknown placeholder {short}; placeholders are {name} {icon}",
    );

    let config = bar_with(WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
        format: "{icon} {short} {name}".into(),
        ..KeyboardLayoutOptions::default()
    }));
    config.validate().unwrap();
    let config = bar_with(WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
        format: "{flag}".into(),
        ..KeyboardLayoutOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "unknown placeholder {flag}; placeholders are {short} {name} {icon}",
    );
}

/// A bar with `widget` alone, at `right[0]`.
fn bar_with(widget: WidgetConfig) -> Config {
    let mut config = Config::default();
    config.bar.left.clear();
    config.bar.center.clear();
    config.bar.right = vec![widget];
    config
}

#[test]
fn bar_widget_format_checks() {
    let config = bar_with(WidgetConfig::Battery(BatteryOptions {
        format: "{icon} {percent}% {watts}".into(),
        ..BatteryOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (battery): `format` is \"{icon} {percent}% {watts}\"; expected unknown placeholder {watts}; placeholders are {icon} {percent} {time} {status}",
    );

    let config = bar_with(WidgetConfig::Volume(VolumeOptions {
        format_muted: "{icon".into(),
        ..VolumeOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "`format_muted` is \"{icon\"; expected unbalanced brace at byte 0",
    );

    let config = bar_with(WidgetConfig::Network(NetworkOptions {
        format_wifi: "{{ssid}} }".into(),
        ..NetworkOptions::default()
    }));
    assert_only(config, "bar_widget", "unbalanced brace at byte 9");

    let config = bar_with(WidgetConfig::Mpris(MprisOptions {
        format: "{Title}".into(),
        ..MprisOptions::default()
    }));
    assert_only(config, "bar_widget", "malformed placeholder");

    let mut config = bar_with(WidgetConfig::Network(NetworkOptions {
        format_other: "{{name}} {name}".into(),
        ..NetworkOptions::default()
    }));
    config.bar.left.push(WidgetConfig::Mpris(MprisOptions {
        format: "{status} {player}: {artist} - {title}".into(),
        ..MprisOptions::default()
    }));
    config.validate().unwrap();
}

#[test]
fn bar_widget_errors_name_the_instance() {
    let mut config = bar_with(WidgetConfig::Cpu(CpuOptions::default()));
    config.bar.right.push(WidgetConfig::Cpu(CpuOptions {
        format: "{load}".into(),
        ..CpuOptions::default()
    }));
    assert_only(config, "bar_widget", "bar widget right[1] (cpu): `format`");

    for widget in [
        WidgetConfig::Tray(TrayOptions::default()),
        WidgetConfig::Mpris(MprisOptions::default()),
    ] {
        let mut config = bar_with(widget.clone());
        config.bar.left.push(widget.clone());
        let kind = widget.kind();
        assert_only(
            config,
            "bar_widget",
            &format!(
                "bar widget right[0] ({kind}): `{kind}` is listed twice; expected at most one {kind} widget per bar"
            ),
        );
    }
}

fn clock(edit: impl FnOnce(&mut ClockOptions)) -> Config {
    let mut options = ClockOptions::default();
    edit(&mut options);
    bar_with(WidgetConfig::Clock(options))
}

#[test]
fn bar_widget_clock_checks() {
    let config = clock(|c| c.format = "%H:%M %K".into());
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (clock): `format`",
    );

    let config = clock(|c| c.alt_format = Some("%".into()));
    assert_only(config, "bar_widget", "`alt_format`");

    let config = clock(|c| c.timezone = Some("+99:00".into()));
    assert_only(config, "bar_widget", "`timezone`");

    let config = clock(|c| c.timezone = Some(String::new()));
    assert_only(config, "bar_widget", "`timezone`");

    clock(|c| {
        c.format = "%Y-%m-%d %T %Z".into();
        c.alt_format = Some("%s".into());
        c.timezone = Some("+05:30".into());
    })
    .validate()
    .unwrap();
    clock(|c| c.timezone = Some("Europe/Kyiv".into()))
        .validate()
        .unwrap();
    bar_with(WidgetConfig::Clock(ClockOptions::date()))
        .validate()
        .unwrap();
}

#[test]
fn bar_widget_number_checks() {
    let config = bar_with(WidgetConfig::Battery(BatteryOptions {
        warning: 5,
        ..BatteryOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (battery): `warning` is 5; expected at least `critical` (10)",
    );

    let config = bar_with(WidgetConfig::Volume(VolumeOptions {
        step: 0,
        ..VolumeOptions::default()
    }));
    assert_only(config, "bar_widget", "`step` is 0; expected at least 1");

    let config = bar_with(WidgetConfig::Volume(VolumeOptions {
        step: 10,
        max: 5,
        ..VolumeOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "`max` is 5; expected at least `step` (10)",
    );

    bar_with(WidgetConfig::Battery(BatteryOptions {
        warning: 10,
        critical: 10,
        ..BatteryOptions::default()
    }))
    .validate()
    .unwrap();
    bar_with(WidgetConfig::Volume(VolumeOptions {
        step: 10,
        max: 10,
        ..VolumeOptions::default()
    }))
    .validate()
    .unwrap();
    bar_with(WidgetConfig::Temperature(TemperatureOptions {
        warning: 95,
        critical: 95,
        ..TemperatureOptions::default()
    }))
    .validate()
    .unwrap();

    let config = bar_with(WidgetConfig::Mpris(MprisOptions {
        max_chars: 0,
        ..MprisOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (mpris): `max_chars` is 0",
    );

    let config = bar_with(WidgetConfig::Title(TitleOptions {
        max_chars: 0,
        ..TitleOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (title): `max_chars` is 0; expected at least 1",
    );

    let mut config = Config::default();
    config
        .bar
        .left
        .push(WidgetConfig::script(cmd(["date"]), Some(0)));
    assert_only(
        config,
        "bar_widget",
        "bar widget left[2] (custom_script): `interval_ms` is 0",
    );
}

#[test]
fn bar_widget_native_checks() {
    let config = bar_with(WidgetConfig::Cpu(CpuOptions {
        format: "{icon} {load}".into(),
        ..CpuOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (cpu): `format` is \"{icon} {load}\"; expected unknown placeholder {load}; placeholders are {icon} {usage}",
    );

    let mut config = bar_with(WidgetConfig::Memory(MemoryOptions {
        format: "{used} {swap} {used_gib}/{total_gib} {icon}".into(),
        ..MemoryOptions::default()
    }));
    config.bar.right.extend([
        WidgetConfig::NetSpeed(NetSpeedOptions {
            format: "{down} {up}".into(),
            ..NetSpeedOptions::default()
        }),
        WidgetConfig::Bluetooth(BluetoothOptions {
            format: "{icon} {count}: {devices}".into(),
            ..BluetoothOptions::default()
        }),
        WidgetConfig::Temperature(TemperatureOptions {
            format: "{icon} {temp} ({temps})".into(),
            ..TemperatureOptions::default()
        }),
        WidgetConfig::Clock(ClockOptions {
            format: "%d.%m.%Y".into(),
            ..ClockOptions::default()
        }),
    ]);
    config.validate().unwrap();

    let config = bar_with(WidgetConfig::Bluetooth(BluetoothOptions {
        format_off: "{name}".into(),
        ..BluetoothOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (bluetooth): `format_off`",
    );

    let config = bar_with(WidgetConfig::Microphone(VolumeOptions {
        step: 0,
        ..VolumeOptions::microphone()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (microphone): `step` is 0; expected at least 1",
    );

    let config = bar_with(WidgetConfig::Temperature(TemperatureOptions {
        warning: 100,
        ..TemperatureOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (temperature): `warning` is 100; expected at most `critical` (95)",
    );

    let config = bar_with(WidgetConfig::NetSpeed(NetSpeedOptions {
        interface: Some("../lo".into()),
        ..NetSpeedOptions::default()
    }));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[0] (net_speed): `interface`",
    );
}

#[test]
fn bar_widget_native_minimums() {
    for widget in [
        WidgetConfig::NetSpeed(NetSpeedOptions {
            interval_ms: 0,
            ..NetSpeedOptions::default()
        }),
        WidgetConfig::Temperature(TemperatureOptions {
            interval_ms: 0,
            ..TemperatureOptions::default()
        }),
        WidgetConfig::Cpu(CpuOptions {
            interval_ms: 0,
            ..CpuOptions::default()
        }),
        WidgetConfig::Memory(MemoryOptions {
            interval_ms: 0,
            ..MemoryOptions::default()
        }),
    ] {
        let kind = widget.kind();
        assert_only(
            bar_with(widget),
            "bar_widget",
            &format!("bar widget right[0] ({kind}): `interval_ms` is 0; expected at least 1"),
        );
    }

    for widget in [
        WidgetConfig::Battery(BatteryOptions {
            icons: vec![],
            ..BatteryOptions::default()
        }),
        WidgetConfig::Volume(VolumeOptions {
            icons: vec![],
            ..VolumeOptions::default()
        }),
        WidgetConfig::Network(NetworkOptions {
            icons: vec![],
            ..NetworkOptions::default()
        }),
        WidgetConfig::Microphone(VolumeOptions {
            icons: vec![],
            ..VolumeOptions::microphone()
        }),
        WidgetConfig::Bluetooth(BluetoothOptions {
            icons: vec![],
            ..BluetoothOptions::default()
        }),
        WidgetConfig::Temperature(TemperatureOptions {
            icons: vec![],
            ..TemperatureOptions::default()
        }),
        WidgetConfig::Cpu(CpuOptions {
            icons: vec![],
            ..CpuOptions::default()
        }),
        WidgetConfig::Memory(MemoryOptions {
            icons: vec![],
            ..MemoryOptions::default()
        }),
    ] {
        let kind = widget.kind();
        assert_only(
            bar_with(widget),
            "bar_widget",
            &format!("bar widget right[0] ({kind}): `icons` is []; expected at least one icon"),
        );
    }
}

#[test]
fn bar_widget_ipc_text_names() {
    let mut config = Config::default();
    config.bar.left.push(WidgetConfig::ipc_text("Mode"));
    assert_only(
        config,
        "bar_widget",
        "bar widget left[2] (ipc_text): `name` is \"Mode\"; expected 1 to 64 of a-z, 0-9, `_` and `-`",
    );

    let mut config = Config::default();
    config.bar.left.push(WidgetConfig::ipc_text(""));
    assert_only(config, "bar_widget", "`name` is \"\"");

    let mut config = Config::default();
    config.bar.left.push(WidgetConfig::ipc_text("x".repeat(65)));
    assert_only(config, "bar_widget", "expected 1 to 64");

    let mut config = Config::default();
    config.bar.left.push(WidgetConfig::ipc_text("mode"));
    config.bar.right.push(WidgetConfig::ipc_text("mode"));
    assert_only(
        config,
        "bar_widget",
        "bar widget right[3] (ipc_text): `name` is \"mode\"; expected a name no other ipc_text widget of the bar uses",
    );

    let mut config = Config::default();
    config.bar.left.push(WidgetConfig::ipc_text("mode"));
    config.bar.right.push(WidgetConfig::ipc_text("vpn_2-a"));
    config.validate().unwrap();
}

#[test]
fn bar_widget_style_radii_are_checked() {
    let config = bar_with(WidgetConfig::Tray(TrayOptions {
        style: WidgetStyle {
            decoration: Some(Decoration::Box { radius: -1.0 }),
            ..WidgetStyle::default()
        },
        ..TrayOptions::default()
    }));
    assert_only(
        config,
        "bar_style",
        "`bar.right[0].style.decoration.radius`",
    );
    let mut config = Config::default();
    config.bar.center.push(WidgetConfig::IpcText {
        name: "m".into(),
        style: WidgetStyle {
            decoration: Some(Decoration::Pill { radius: f32::NAN }),
            ..WidgetStyle::default()
        },
        commands: ClickCommands::default(),
    });
    assert_only(
        config,
        "bar_style",
        "`bar.center[1].style.decoration.radius`",
    );
}

#[test]
fn rule_errors_are_located_per_rule() {
    let first = line!() + 3;
    let config = Config::builder()
        .scratchpad(Scratchpad::new("term", cmd(["foot"])).app_id("t"))
        .rule(RuleBuilder::app_id("a").focus(true).example_match("a"))
        .rule(RuleBuilder::app_id("a").focus(false))
        .build();
    let errors = errors(config);
    assert_eq!(errors.codes(), ["duplicate_name", "no_positive_example"]);
    for e in errors.errors() {
        assert_eq!(e.location().unwrap().line(), first + 1, "{e}");
    }
}

#[test]
fn not_errors() {
    Config::builder()
        .rule(
            RuleBuilder::app_id("a")
                .output("HDMI-A-9")
                .example_match("a"),
        )
        .keyboard(locus_config::KeyboardConfig {
            layout: "no-such-layout".into(),
            ..Default::default()
        })
        .build()
        .validate()
        .unwrap();
}

#[test]
fn every_check_runs_in_order() {
    let mut config = Config::builder()
        .label(0, "zero")
        .bind(Modifiers::SUPER, Key::a, Action::Close)
        .bind(Modifiers::SUPER, Key::a, Action::Quit)
        .rule(RuleBuilder::app_id("a").focus(true))
        .corner_radius(-2.0)
        .build();
    config.wm.animation.duration = Duration::from_secs(2);
    config.wm.workspaces = NonZeroU8::new(2).unwrap();
    config.workspaces.push(WorkspaceDef {
        number: ws(5),
        label: None,
        icon: None,
    });
    config.wm.scratchpads.push(pad_def("lost"));
    config.bar.height = 0;
    config.outputs.push(locus_config::OutputConfig::new(
        locus_core::OutputName::new("DP-1").unwrap(),
    ));
    config.outputs[0].scale = Some(0.0);
    config.input.mouse.accel_speed = 2.0;
    assert_eq!(
        errors(config).codes(),
        [
            "invalid_workspace_number",
            "animation_duration",
            "workspace_out_of_range",
            "duplicate_binding",
            "unclaimed_scratchpad",
            "no_positive_example",
            "invalid_appearance",
            "bar_height",
            "output",
            "input",
        ]
    );
}

#[test]
fn hand_edited_vectors_lose_locations_not_correctness() {
    let mut config = Config::builder()
        .bind(Modifiers::SUPER, Key::a, Action::Close)
        .build();
    config
        .bindings
        .push(Binding::new(Modifiers::SUPER, Key::a, Action::Quit));
    let errors = errors(config);
    assert_eq!(errors.codes(), ["duplicate_binding"]);
    assert!(errors.errors()[0].location().is_none());
}

#[test]
fn output_checks() {
    let cases: Vec<(Output, &str)> = vec![
        (
            Output::new("eDP-1").scale(0.0),
            "`scale` is 0; expected a number in 0.25..=8",
        ),
        (Output::new("eDP-1").scale(f64::NAN), "`scale` is NaN"),
        (Output::new("eDP-1").scale(9.0), "`scale` is 9"),
        (
            Output::new("eDP-1").scale(1.31),
            "`scale` is 1.31; expected a multiple of 1/120, such as 1.3083333333333333",
        ),
        (Output::new("eDP-1").mode(0, 1080), "`mode` is 0x1080"),
        (
            Output::new("eDP-1").mode_at(1920, 1080, 0),
            "`mode.refresh_mhz` is 0",
        ),
    ];
    for (output, needle) in cases {
        assert_only(
            Config::builder().output(output).build(),
            "output",
            &format!("output eDP-1: {needle}"),
        );
    }
    Config::builder()
        .output(Output::new("eDP-1").scale(1.5).mode_at(2880, 1800, 120_000))
        .output(
            Output::new("DP-1")
                .scale(1.0 + 1.0 / 120.0)
                .position(1920, 0),
        )
        .output(Output::new("HDMI-A-1").off())
        .build()
        .validate()
        .unwrap();
}

#[test]
fn scale_actions_in_bindings() {
    let scale = |change| Action::ScaleOutput {
        output: None,
        change,
    };
    for (change, needle) in [
        (
            ScaleChange::Set(0.0),
            "scale 0; expected a number in 0.25..=8",
        ),
        (
            ScaleChange::Set(9.0),
            "scale 9; expected a number in 0.25..=8",
        ),
        (ScaleChange::Set(f64::NAN), "scale NaN"),
        (
            ScaleChange::By(f64::NAN),
            "scale NaN; expected a finite step",
        ),
    ] {
        assert_only(
            Config::builder()
                .bind(Modifiers::SUPER, Key::a, scale(change))
                .build(),
            "invalid_scale",
            &format!("binding 0 `SUPER+a` has {needle}"),
        );
    }
    for change in [
        ScaleChange::Set(8.0),
        ScaleChange::Set(1.31),
        ScaleChange::By(-0.25),
        ScaleChange::Reset,
    ] {
        Config::builder()
            .bind(Modifiers::SUPER, Key::a, scale(change))
            .build()
            .validate()
            .unwrap();
    }
}

#[test]
fn output_names_and_positions_are_unique() {
    let line = line!() + 4;
    let errors = errors(
        Config::builder()
            .output(Output::new("DP-1").position(0, 0))
            .output(Output::new("DP-1"))
            .output(Output::new("DP-2").position(0, 0))
            .build(),
    );
    assert_eq!(errors.codes(), ["output", "output"]);
    let rendered = errors.to_string();
    assert!(
        rendered.contains("output DP-1: `name` is DP-1; expected each output configured once"),
        "{rendered}"
    );
    assert!(
        rendered
            .contains("output DP-2: `position` is (0, 0); expected a position DP-1 does not have"),
        "{rendered}"
    );
    assert_eq!(errors.errors()[0].location().unwrap().line(), line);
    assert_eq!(errors.errors()[1].location().unwrap().line(), line + 1);
}

#[test]
fn output_with_an_empty_name_points_at_the_call() {
    let line = line!() + 1;
    let errors = errors(Config::builder().output(Output::new("").scale(2.0)).build());
    assert_eq!(errors.codes(), ["empty_output_name"]);
    assert_eq!(errors.errors()[0].location().unwrap().line(), line);
}

#[test]
fn hand_written_output_modes_are_checked() {
    let mut config = Config::default();
    let mut output = locus_config::OutputConfig::new(locus_core::OutputName::new("DP-3").unwrap());
    output.mode = Some(ModeConfig {
        width: 1920,
        height: 0,
        refresh_mhz: Some(0),
    });
    config.outputs.push(output);
    let errors = errors(config);
    assert_eq!(errors.codes(), ["output", "output"]);
    assert!(errors.errors().iter().all(|e| e.location().is_none()));
}

#[test]
fn input_accel_speed_is_checked() {
    let mut config = Config::default();
    config.input.touchpad.accel_speed = 1.5;
    config.input.mouse.accel_speed = f64::INFINITY;
    let errors = errors(config);
    assert_eq!(errors.codes(), ["input", "input"]);
    let rendered = errors.to_string();
    assert!(
        rendered.contains(
            "error[input]: input: `touchpad.accel_speed` is 1.5; expected a number in -1..=1"
        ),
        "{rendered}"
    );
    assert!(
        rendered.contains("`mouse.accel_speed` is inf"),
        "{rendered}"
    );
    let mut config = Config::default();
    config.input.touchpad.accel_speed = -1.0;
    config.input.mouse.accel_speed = 1.0;
    config.validate().unwrap();
}

#[test]
fn wallpaper_paths_and_workspaces_are_checked_at_the_call() {
    let line = line!() + 4;
    let errors = errors(
        Config::builder()
            .workspaces(4)
            .wallpaper("")
            .workspace_wallpaper(2, "relative.jpg")
            .workspace_wallpaper(9, "/nine.jpg")
            .workspace_wallpaper(0, "/zero.jpg")
            .workspace_wallpaper_with(3, Wallpaper::new("/x.png").color("black"))
            .build(),
    );
    assert_eq!(
        errors.codes(),
        [
            "invalid_workspace_number",
            "invalid_color",
            "wallpaper",
            "wallpaper",
            "workspace_out_of_range",
        ]
    );
    let lines: Vec<u32> = errors
        .errors()
        .iter()
        .map(|e| e.location().unwrap().line())
        .collect();
    assert_eq!(lines, [line + 3, line + 4, line, line + 1, line + 2]);
    let rendered = errors.to_string();
    assert!(
        rendered.contains("error[wallpaper]: default wallpaper: path \"\" must be non-empty"),
        "{rendered}"
    );
    assert!(
        rendered.contains(
            "wallpaper of workspace 2: path \"relative.jpg\" must be absolute or start with `~/`"
        ),
        "{rendered}"
    );
    assert!(
        rendered.contains("error[workspace_out_of_range]: wallpaper names workspace 9, but only 4"),
        "{rendered}"
    );
}

#[test]
fn hand_written_wallpapers_are_checked_without_locations() {
    let mut config = Config::default();
    config.wallpaper.default = Some(WallpaperImage::new("a.jpg"));
    let errors = errors(config);
    assert_eq!(errors.codes(), ["wallpaper"]);
    assert!(errors.errors()[0].location().is_none());
    let mut config = Config::default();
    config.wallpaper.default = Some(WallpaperImage::new("~/a.jpg"));
    config
        .wallpaper
        .workspaces
        .insert(ws(1), WallpaperImage::new("/b.jpg"));
    config.validate().unwrap();
}

#[test]
fn polkit_dim_and_font_are_checked_at_the_call() {
    let line = line!() + 1;
    let found = errors(
        Config::builder()
            .polkit(
                Polkit::new()
                    .dim(1.5)
                    .font(Vec::<String>::new())
                    .accent("blue"),
            )
            .build(),
    );
    assert_eq!(found.codes(), ["invalid_color", "polkit", "polkit"]);
    let lines: Vec<u32> = found
        .errors()
        .iter()
        .map(|e| e.location().unwrap().line())
        .collect();
    assert_eq!(lines, [line + 6, line + 2, line + 2]);
    let rendered = found.to_string();
    assert!(
        rendered.contains("error[polkit]: polkit: `dim` is 1.5; expected a number in 0..=1"),
        "{rendered}"
    );
    let mut config = Config::default();
    config.polkit.dim = f32::NAN;
    let hand = errors(config);
    assert_eq!(hand.codes(), ["polkit"]);
    assert!(hand.errors()[0].location().is_none());
    for dim in [0.0, 1.0] {
        Config::builder()
            .polkit(Polkit::new().dim(dim))
            .build()
            .validate()
            .unwrap();
    }
}

#[test]
fn the_backdrop_key_must_not_be_one_of_the_password_field() {
    let with = |mods, key| {
        Config::builder()
            .backdrop(Backdrop::new().toggle(mods, key))
            .build()
    };
    let none = Modifiers::empty();
    let (ctrl, shift, alt) = (Modifiers::CTRL, Modifiers::SHIFT, Modifiers::ALT);
    for (mods, key) in [
        (none, Key::b),
        (shift, Key::B),
        (none, Key::space),
        (none, Key::Cyrillic_a),
        (none, Key::KP_1),
        (none, Key::Return),
        (ctrl, Key::Return),
        (alt, Key::Escape),
        (none, Key::KP_Enter),
        (none, Key::Tab),
        (shift, Key::ISO_Left_Tab),
        (none, Key::BackSpace),
        (ctrl, Key::u),
        (ctrl | shift, Key::U),
        (none, Key::Shift_L),
        (none, Key::NoSymbol),
    ] {
        let found = errors(with(mods, key));
        assert_eq!(found.codes(), ["backdrop_key"], "{mods:?} {key:?}");
    }
    for (mods, key) in [
        (none, Key::F2),
        (shift, Key::F2),
        (none, Key::Pause),
        (ctrl, Key::b),
        (alt, Key::b),
        (Modifiers::SUPER, Key::u),
        (ctrl | alt, Key::u),
    ] {
        with(mods, key).validate().unwrap();
    }

    let line = line!() + 2;
    let found = Config::builder()
        .backdrop(Backdrop::new().toggle(none, Key::b))
        .build();
    let found = errors(found);
    assert_eq!(found.errors()[0].location().unwrap().line(), line);
    let rendered = found.to_string();
    assert!(rendered.contains("`toggle` is b, which"), "{rendered}");
}
