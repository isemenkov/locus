use locus::prelude::*;

const TERMINAL: &str = "ghostty";
const WALLPAPER: &str = "~/.config/wallpaper/wallpaper.jpg";

const BACKGROUND: &str = "#242933";
const FOREGROUND: &str = "#C0C8D8";
const GRAY1: &str = "#2E3440";
const GRAY2: &str = "#3B4252";
const GRAY3: &str = "#434C5E";
const GRAY4: &str = "#4C566A";
const GRAY5: &str = "#60728A";
const WHITE1: &str = "#BBC3D4";
const RED: &str = "#BF616A";

fn main() -> std::process::ExitCode {
    locus::run(config())
}

fn config() -> Config {
    let mut b = Config::builder()
        // Workspaces per output, numbered from 1.
        .workspaces(9)
        // Starting layout of every workspace: Scroll, Stack or Grid.
        .layout(LayoutKind::Scroll)
        // Width of a new column, as a share of the output (0, 1].
        .default_width(1.0)
        // Inner gap between tiles, outer gap to the output edge (logical px).
        .gaps(5.0, 5.0)
        // Border width, then focused, unfocused and urgent colours.
        .border(2.0, WHITE1, GRAY3, RED)
        // Window corner radius (logical px).
        .corner_radius(8.0)
        // Colour where no window covers the output.
        .background(BACKGROUND)
        // Key binding: modifiers, key, action.
        .bind(SUPER, Key::h, Action::FocusPrev)
        .bind(SUPER, Key::l, Action::FocusNext)
        .bind(SUPER, Key::k, Action::FocusPrev)
        .bind(SUPER, Key::j, Action::FocusNext)
        // Wheel binding: modifiers, wheel direction, action once per step.
        .bind_wheel(SUPER, Wheel::Up, Action::FocusPrev)
        .bind_wheel(SUPER, Wheel::Down, Action::FocusNext)
        .bind(
            SUPER | SHIFT,
            Key::h,
            Action::MoveColumn(TrackDirection::Left),
        )
        .bind(
            SUPER | SHIFT,
            Key::l,
            Action::MoveColumn(TrackDirection::Right),
        )
        .bind(
            SUPER | SHIFT,
            Key::k,
            Action::MoveColumn(TrackDirection::Left),
        )
        .bind(
            SUPER | SHIFT,
            Key::j,
            Action::MoveColumn(TrackDirection::Right),
        )
        .bind(
            SUPER | CTRL,
            Key::h,
            Action::ResizeColumn(WidthDelta::Proportion(-0.05)),
        )
        .bind(
            SUPER | CTRL,
            Key::l,
            Action::ResizeColumn(WidthDelta::Proportion(0.05)),
        )
        .bind(
            SUPER,
            Key::n,
            Action::Spawn(cmd(["locusctl", "action", "set-column-width", "50%"])),
        )
        .bind(
            SUPER,
            Key::Return,
            Action::Spawn(cmd([TERMINAL, "--gtk-single-instance=false"])),
        )
        // Toggled terminal: name, command, app id claiming its window, toggle key,
        // bar icon (nf-md console).
        .scratchpad(
            Scratchpad::new(
                "term",
                cmd([
                    "wezterm",
                    "start",
                    "--always-new-process",
                    "--class",
                    "com.locus.scratch-term",
                ]),
            )
            .app_id("com.locus.scratch-term")
            .key(SUPER, Key::grave)
            .icon("\u{f018d}"),
        )
        // Flameshot's capture overlay: drawn above an open scratchpad and
        // takes the keyboard while it has the focus.
        .rule(
            Rule::any([
                Matcher::app_id("org.flameshot.Flameshot"),
                Matcher::app_id("flameshot"),
            ])
            .name("flameshot")
            .above_scratchpad(true)
            .example_match("org.flameshot.Flameshot")
            .example_match("flameshot")
            .example_reject("com.locus.scratch-term"),
        )
        .bind(SUPER, Key::e, Action::CycleLayout)
        .bind(SUPER, Key::Tab, Action::FocusWorkspace(WorkspaceRef::Last))
        .bind(SUPER, Key::q, Action::Close)
        .bind(SUPER | CTRL, Key::q, Action::Quit)
        .bind(
            SUPER,
            Key::r,
            Action::Spawn(cmd(["fuzzel", "--list-executables-in-path"])),
        )
        .bind(SUPER, Key::space, Action::Spawn(cmd(["fuzzel"])))
        .bind(
            SUPER,
            Key::w,
            Action::Spawn(cmd(["fuzzel", "--show=window"])),
        )
        .bind(
            SUPER,
            Key::less,
            Action::Spawn(cmd(["clipman", "pick", "--tool=fuzzel"])),
        )
        .bind(
            SUPER,
            Key::b,
            Action::Spawn(cmd(["bzmenu", "-l", "fuzzel"])),
        )
        .bind(SUPER, Key::slash, Action::Spawn(cmd(["gtklock"])));
    for (mods, key, step) in [
        (SUPER, Key::KP_Add, "+5%"),
        (SUPER, Key::KP_Subtract, "-5%"),
        (SUPER | SHIFT, Key::KP_Add, "+1%"),
        (SUPER | SHIFT, Key::KP_Subtract, "-1%"),
    ] {
        b = b.bind(
            mods,
            key,
            Action::Spawn(cmd(["pactl", "set-sink-volume", "@DEFAULT_SINK@", step])),
        );
    }
    for (mods, key, step) in [
        (SUPER, Key::KP_Multiply, "+5%"),
        (SUPER, Key::KP_Divide, "-5%"),
        (SUPER | SHIFT, Key::KP_Multiply, "+1%"),
        (SUPER | SHIFT, Key::KP_Divide, "-1%"),
    ] {
        b = b.bind(
            mods,
            key,
            Action::Spawn(cmd([
                "pactl",
                "set-source-volume",
                "@DEFAULT_SOURCE@",
                step,
            ])),
        );
    }
    for n in 1..=9u8 {
        let key = Key::from_char(char::from(b'0' + n));
        let roman = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"][usize::from(n - 1)];
        // Name shown for workspace `n` in the bar.
        b = b.label(n, roman);
        if let Some(number) = WorkspaceNumber::new(n) {
            b = b
                .bind(
                    SUPER,
                    key,
                    Action::FocusWorkspace(WorkspaceRef::Number(number)),
                )
                .bind(
                    SUPER | SHIFT,
                    key,
                    Action::SendToWorkspace {
                        target: WorkspaceRef::Number(number),
                        follow: true,
                    },
                );
        }
    }
    // XKB settings: layouts, keyboard model, options (here the layout switch keys).
    b.keyboard(KeyboardConfig {
        layout: "us,ua".into(),
        model: "pc105".into(),
        options: "grp:lctrl_lshift_toggle".into(),
        ..KeyboardConfig::default()
    })
    // Hide the cursor after 5 s without pointer input; 0 never hides it.
    // Moving the pointer onto a window focuses it.
    .input(InputConfig {
        touchpad: TouchpadConfig {
            tap: true,
            natural_scroll: false,
            disable_while_typing: true,
            accel_speed: 0.15,
            accel_profile: AccelProfile::Adaptive,
            middle_emulation: true,
            ..TouchpadConfig::default()
        },
        mouse: MouseConfig {
            natural_scroll: false,
            accel_speed: 0.0,
            accel_profile: AccelProfile::Adaptive,
        },
        cursor: CursorConfig {
            hide_after_ms: 5000,
        },
        focus_follows_mouse: true,
        // Input methods such as fcitx5 (`fcitx5 -d` in autostart). Off by
        // default: the input method sees every text field.
        // input_method: true,
        ..InputConfig::default()
    })
    // Image of every workspace, absolute or `~/` path.
    .wallpaper(WALLPAPER)
    // Polkit agent's password prompt: overlay opacity, card, text, field
    // outline and failure colours; unset ones follow the appearance and the
    // bar. `.enabled(false)` keeps another agent instead.
    .polkit(
        locus::config::Polkit::new()
            .dim(0.6)
            .background(GRAY1)
            .text(FOREGROUND)
            .accent(WHITE1)
            .error(RED),
    )
    // Spawned once at startup, in this order.
    .autostart(cmd([
        "systemctl",
        "--user",
        "import-environment",
        "QT_QPA_PLATFORM",
        "QT_QPA_PLATFORMTHEME",
        "QT_WAYLAND_DISABLE_WINDOWDECORATION",
        "OZONE_PLATFORM",
        "ELECTRON_OZONE_PLATFORM_HINT",
        "MOZ_ENABLE_WAYLAND",
        "WEBKIT_DISABLE_DMABUF_RENDERER",
        "_JAVA_AWT_WM_NONREPARENTING",
    ]))
    .autostart(cmd(["dunst"]))
    .autostart(cmd([
        "wl-paste", "-t", "text", "--watch", "clipman", "store",
    ]))
    .autostart(cmd([
        "wl-paste", "-p", "-t", "text", "--watch", "clipman", "store", "-P",
    ]))
    // Apps opened one at a time: `work` on Super+F1, `light` on Super+F2,
    // both with `locusctl action run-preset NAME`. Each app claims the
    // first matching window it opens and is opened again only once that
    // window closed.
    .preset(work())
    .preset(light())
    .bar(bar())
    .build()
}

fn app(command: Command, app_id: &str, workspace: u8) -> App {
    App::new(command).app_id(app_id).workspace(workspace)
}

fn terminal(workspace: u8) -> App {
    app(
        cmd([TERMINAL, "--gtk-single-instance=false"]),
        "com.mitchellh.ghostty",
        workspace,
    )
}

fn claude(window: &str, slot: u8) -> App {
    app(
        cmd(["firefox", window, "https://claude.ai/new"]),
        "firefox",
        6,
    )
    .slot(slot)
    .width(0.5_f32)
}

// Workspace by workspace: Glyph; an empty Firefox window; three terminals;
// Telegram and Ferdium; Claude in a normal and a private Firefox window at
// half width; a terminal; KeePassXC; Spotify.
fn work() -> Preset {
    Preset::new("work")
        .key(SUPER, Key::F1)
        .app(app(cmd(["glyph"]), "glyph", 1))
        .app(app(cmd(["firefox", "--new-window"]), "firefox", 2))
        .app(terminal(3).slot(1))
        .app(terminal(3).slot(2))
        .app(terminal(3).slot(3))
        .app(app(cmd(["Telegram"]), "org.telegram.desktop", 4).slot(1))
        .app(app(cmd(["ferdium"]), "ferdium", 4).slot(2))
        .app(claude("--new-window", 1))
        .app(claude("--private-window", 2))
        .app(terminal(7))
        .app(app(cmd(["keepassxc"]), "org.keepassxc.KeePassXC", 8))
        .app(app(cmd(["spotify"]), "spotify", 9))
}

// `work` without the chat apps, KeePassXC and Spotify, and one terminal on
// workspace 3.
fn light() -> Preset {
    Preset::new("light")
        .key(SUPER, Key::F2)
        .app(app(cmd(["glyph"]), "glyph", 1))
        .app(app(cmd(["firefox", "--new-window"]), "firefox", 2))
        .app(terminal(3))
        .app(claude("--new-window", 1))
        .app(claude("--private-window", 2))
        .app(terminal(7))
}

fn color(hex: &str) -> Option<Color> {
    Color::hex(hex).ok()
}

fn segment(background: &str, direction: PowerlineDirection) -> WidgetStyle {
    WidgetStyle {
        foreground: color(FOREGROUND),
        background: color(background),
        decoration: Some(Decoration::Powerline { direction }),
        ..WidgetStyle::default()
    }
}

fn right(background: &str) -> WidgetStyle {
    segment(background, PowerlineDirection::Left)
}

fn bar() -> BarConfig {
    BarConfig {
        // Bar height (logical px).
        height: 24,
        // Font families in fallback order.
        font: vec![
            "Roboto".into(),
            "JetBrainsMono Nerd Font".into(),
            "monospace".into(),
        ],
        // Widgets of the left, center and right groups, in order.
        left: vec![
            WidgetConfig::Workspaces(WorkspacesOptions {
                // Also show empty inactive workspaces.
                show_empty: false,
                // Active workspace's columns drawn under its number.
                minimap: true,
                // Space left and right inside each workspace and scratchpad item (logical px).
                item_padding: Some(12.0),
                // Active workspace: occupied-workspace text, a background and a bottom line.
                workspace: WorkspaceStates {
                    active: ItemStyle {
                        foreground: color(FOREGROUND),
                        background: color(GRAY3),
                        underline: color(WHITE1),
                    },
                    // Urgent workspace: a red background; the text keeps the normal
                    // colour, which would otherwise turn red.
                    urgent: ItemStyle {
                        foreground: color(FOREGROUND),
                        background: color(RED),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                // Closed scratchpad text; an open one looks like the active workspace.
                scratchpad: ScratchpadStates {
                    closed: ItemStyle {
                        foreground: color(GRAY5),
                        ..Default::default()
                    },
                    open: ItemStyle {
                        foreground: color(FOREGROUND),
                        background: color(GRAY3),
                        underline: color(WHITE1),
                    },
                    ..Default::default()
                },
                // Minimap: strip, column, focused column and viewport outline colours;
                // strip thickness, gap above the bottom line and gap between the
                // active label and the strip (logical px).
                minimap_style: MinimapStyle {
                    background: color(GRAY1),
                    column: color(GRAY5),
                    focused: color(WHITE1),
                    viewport: color(FOREGROUND),
                    height: 2.0,
                    bottom: 1.0,
                    label_gap: Some(2.0),
                },
                // Colours, font, decoration and icon size over the bar's; no padding
                // at the widget's outer edges (logical px).
                style: WidgetStyle {
                    ..segment(GRAY1, PowerlineDirection::Right)
                },
                // Every other option at its default.
                ..Default::default()
            }),
            WidgetConfig::Tray(TrayOptions {
                style: segment(GRAY5, PowerlineDirection::Right),
                ..Default::default()
            }),
            WidgetConfig::Layout(LayoutOptions {
                // Text with placeholders; here `{name}` or `{icon}`.
                format: "{icon}".into(),
                style: WidgetStyle {
                    // Icon size (logical px) instead of the bar's.
                    icon_size: Some(21.0),
                    ..segment(GRAY2, PowerlineDirection::Right)
                },
                ..Default::default()
            }),
            WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
                style: WidgetStyle {
                    icon_size: Some(17.0),
                    ..segment(GRAY3, PowerlineDirection::Right)
                },
                format: "{icon}".into(),
                // Icon per layout short name.
                icons: [
                    ("us".into(), "\u{1f1fa}\u{1f1f8}".into()),
                    ("ua".into(), "\u{1f1fa}\u{1f1e6}".into()),
                ]
                .into(),
                ..Default::default()
            }),
        ],
        center: vec![WidgetConfig::Title(TitleOptions {
            // Longer titles end in `…`.
            max_chars: 80,
            ..Default::default()
        })],
        right: vec![
            WidgetConfig::Network(NetworkOptions {
                style: right(GRAY1),
                // `{icon}` values, picked by level (here wifi strength), lowest first.
                icons: vec![
                    "\u{f092f}".into(),
                    "\u{f091f}".into(),
                    "\u{f0922}".into(),
                    "\u{f0925}".into(),
                    "\u{f0928}".into(),
                ],
                // Format per connection kind.
                format_wifi: "{icon}".into(),
                format_ethernet: "\u{f0200}".into(),
                format_other: "\u{f0582}".into(),
                format_disconnected: "\u{f0c9c}".into(),
                ..Default::default()
            }),
            WidgetConfig::NetSpeed(NetSpeedOptions {
                style: right(GRAY1),
                format: "\u{f01da} {down} \u{f0552} {up}".into(),
                ..Default::default()
            }),
            WidgetConfig::Bluetooth(BluetoothOptions {
                style: WidgetStyle {
                    icon_size: Some(16.0),
                    ..right(GRAY4)
                },
                format: "\u{f00b1} {devices}".into(),
                // Hide while nothing is connected / the adapter is off.
                hide_disconnected: true,
                hide_off: true,
                ..Default::default()
            }),
            WidgetConfig::Volume(VolumeOptions {
                style: WidgetStyle {
                    icon_size: Some(17.0),
                    ..right(GRAY3)
                },
                icons: vec!["\u{f057f}".into(), "\u{f0580}".into(), "\u{f057e}".into()],
                // Shown instead of `format` while muted, `{icon}` from `icons_muted`.
                format_muted: "{icon}".into(),
                icons_muted: vec!["\u{f0581}".into()],
                // Icon size while muted, instead of `style.icon_size`.
                icon_size_muted: Some(18.0),
                ..Default::default()
            }),
            WidgetConfig::Microphone(VolumeOptions {
                style: WidgetStyle {
                    icon_size: Some(17.0),
                    ..right(GRAY2)
                },
                icons: vec!["\u{f036c}".into()],
                format_muted: "{icon}".into(),
                icons_muted: vec!["\u{f036d}".into()],
                icon_size_muted: Some(18.0),
                // Microphone defaults instead of the speaker's.
                ..VolumeOptions::microphone()
            }),
            WidgetConfig::Temperature(TemperatureOptions {
                style: WidgetStyle {
                    icon_size: Some(14.0),
                    ..right(GRAY5)
                },
                // Sensor labels or hwmon chip names, in display order.
                sensors: vec!["Package id 0".into(), "Composite".into()],
                icons: vec!["\u{f10c3}".into(), "\u{f050f}".into(), "\u{f10c2}".into()],
                format: "{icon} {temps}".into(),
                ..Default::default()
            }),
            WidgetConfig::Cpu(CpuOptions {
                style: WidgetStyle {
                    icon_size: Some(20.0),
                    ..right(GRAY4)
                },
                format: "\u{f0ee0} {usage} %".into(),
                ..Default::default()
            }),
            WidgetConfig::Memory(MemoryOptions {
                style: right(GRAY3),
                format: "\u{f035b} {used} % / {swap} %".into(),
                ..Default::default()
            }),
            WidgetConfig::Battery(BatteryOptions {
                style: WidgetStyle {
                    icon_size: Some(16.0),
                    ..right(GRAY5)
                },
                icons: vec![
                    "\u{f008e}".into(),
                    "\u{f007a}".into(),
                    "\u{f007b}".into(),
                    "\u{f007c}".into(),
                    "\u{f007d}".into(),
                    "\u{f007e}".into(),
                    "\u{f007f}".into(),
                    "\u{f0080}".into(),
                    "\u{f0081}".into(),
                    "\u{f0082}".into(),
                    "\u{f0079}".into(),
                ],
                format: "{icon} {percent}%".into(),
                // Shown instead of `format` while charging.
                format_charging: "\u{f0084} {percent}%".into(),
                ..Default::default()
            }),
            WidgetConfig::Clock(ClockOptions {
                style: right(GRAY4),
                // strftime format.
                format: "\u{f0e18} %a, %d %b %y".into(),
                ..Default::default()
            }),
            WidgetConfig::Clock(ClockOptions {
                style: right(GRAY5),
                format: "\u{f0150} %H:%M:%S".into(),
                ..Default::default()
            }),
        ],
        style: BarStyle {
            // Bar background and default text colour.
            background: color(BACKGROUND).unwrap_or(BarStyle::default().background),
            foreground: color(FOREGROUND).unwrap_or(BarStyle::default().foreground),
            // Empty workspaces and closed scratchpads.
            dim: color(GRAY1).unwrap_or(BarStyle::default().dim),
            // Active workspace and warnings.
            accent: color(GRAY2),
            // Urgent workspaces and critical values.
            urgent: color(RED),
            // Room inside each widget, left and right (logical px).
            padding: 8.0,
            // Gap between widgets of a group; 0 joins powerline segments.
            spacing: 0.0,
            // Gap between the groups and the bar's edges.
            margin: 0.0,
            // Default widget shape: None, Pill, Box or Powerline.
            decoration: Decoration::None,
            // Icon size of every widget; None uses the text size.
            icon_size: Some(18.0),
            // Extra room between an icon and its text (logical px).
            icon_gap: 3.0,
        },
        // Enabled, at the top.
        ..BarConfig::default()
    }
}

#[test]
fn config_is_valid() {
    if let Err(errors) = config().validate() {
        panic!("{errors}");
    }
}
