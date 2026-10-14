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
        .workspaces(9)
        .layout(LayoutKind::Stack)
        .default_width(0.5)
        .gaps(10.0, 5.0)
        .border(2.0, WHITE1, GRAY3, RED)
        .corner_radius(8.0)
        .background(BACKGROUND)
        .bind(SUPER, Key::h, Action::FocusPrev)
        .bind(SUPER, Key::l, Action::FocusNext)
        .bind(SUPER, Key::k, Action::FocusPrev)
        .bind(SUPER, Key::j, Action::FocusNext)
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
        .scratchpad(
            Scratchpad::new(
                "term",
                cmd([
                    TERMINAL,
                    "--gtk-single-instance=false",
                    "--class=com.locus.scratch-term",
                ]),
            )
            .app_id("com.locus.scratch-term")
            .key(SUPER, Key::grave),
        )
        .bind(SUPER, Key::Tab, Action::CycleLayout)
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
    b.keyboard(KeyboardConfig {
        layout: "us,ua".into(),
        model: "pc105".into(),
        options: "grp:lctrl_lshift_toggle".into(),
        ..KeyboardConfig::default()
    })
    .wallpaper(WALLPAPER)
    .autostart(cmd(["dunst"]))
    .autostart(cmd(["lxqt-policykit-agent"]))
    .autostart(cmd([
        "wl-paste", "-t", "text", "--watch", "clipman", "store",
    ]))
    .autostart(cmd([
        "wl-paste", "-p", "-t", "text", "--watch", "clipman", "store", "-P",
    ]))
    .bar(bar())
    .build()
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
        height: 24,
        font: vec![
            "Roboto".into(),
            "JetBrainsMono Nerd Font".into(),
            "monospace".into(),
        ],
        left: vec![
            WidgetConfig::Workspaces(WorkspacesOptions {
                show_empty: false,
                minimap: false,
                style: segment(GRAY1, PowerlineDirection::Right),
                ..Default::default()
            }),
            WidgetConfig::Tray(TrayOptions {
                style: segment(GRAY5, PowerlineDirection::Right),
                ..Default::default()
            }),
            WidgetConfig::Layout(LayoutOptions {
                format: "{icon}".into(),
                style: WidgetStyle {
                    icon_size: Some(18.0),
                    ..segment(GRAY2, PowerlineDirection::Right)
                },
                ..Default::default()
            }),
            WidgetConfig::KeyboardLayout(KeyboardLayoutOptions {
                style: WidgetStyle {
                    icon_size: Some(14.0),
                    ..segment(GRAY3, PowerlineDirection::Right)
                },
                format: "{icon}".into(),
                icons: [
                    ("us".into(), "\u{1f1fa}\u{1f1f8}".into()),
                    ("ua".into(), "\u{1f1fa}\u{1f1e6}".into()),
                ]
                .into(),
                ..Default::default()
            }),
        ],
        center: vec![WidgetConfig::Title(TitleOptions {
            max_chars: 80,
            ..Default::default()
        })],
        right: vec![
            WidgetConfig::Network(NetworkOptions {
                style: right(GRAY1),
                icons: vec!["\u{f1eb}".into()],
                format_wifi: "{icon}".into(),
                format_ethernet: "\u{f0200}".into(),
                format_other: "\u{f099d}".into(),
                format_disconnected: "\u{f0319}".into(),
                ..Default::default()
            }),
            WidgetConfig::NetSpeed(NetSpeedOptions {
                style: right(GRAY1),
                ..Default::default()
            }),
            WidgetConfig::Bluetooth(BluetoothOptions {
                style: right(GRAY4),
                format: "\u{f00af} {devices}".into(),
                hide_disconnected: true,
                hide_off: true,
                ..Default::default()
            }),
            WidgetConfig::Volume(VolumeOptions {
                style: WidgetStyle {
                    icon_size: Some(18.0),
                    ..right(GRAY3)
                },
                icons: vec!["\u{f028}".into()],
                format_muted: "\u{f075f}".into(),
                ..Default::default()
            }),
            WidgetConfig::Microphone(VolumeOptions {
                style: right(GRAY2),
                icons: vec!["\u{f036c}".into()],
                format_muted: "\u{f036d}".into(),
                ..VolumeOptions::microphone()
            }),
            WidgetConfig::Temperature(TemperatureOptions {
                style: right(GRAY5),
                sensors: vec!["Package id 0".into(), "Composite".into()],
                icons: vec!["\u{f0238}".into()],
                format: "{icon} {temps}".into(),
                ..Default::default()
            }),
            WidgetConfig::Cpu(CpuOptions {
                style: right(GRAY4),
                format: "\u{f0ee0} {usage} %".into(),
                ..Default::default()
            }),
            WidgetConfig::Memory(MemoryOptions {
                style: right(GRAY3),
                format: "\u{f035b} {used} % / {swap} %".into(),
                ..Default::default()
            }),
            WidgetConfig::Battery(BatteryOptions {
                style: right(GRAY5),
                icons: vec!["\u{f12a3}".into()],
                format: "{icon} {percent}%".into(),
                format_charging: "{icon} {percent}%".into(),
                ..Default::default()
            }),
            WidgetConfig::Clock(ClockOptions {
                style: right(GRAY4),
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
            background: color(BACKGROUND).unwrap_or(BarStyle::default().background),
            foreground: color(FOREGROUND).unwrap_or(BarStyle::default().foreground),
            dim: color(GRAY1).unwrap_or(BarStyle::default().dim),
            accent: color(GRAY2),
            urgent: color(RED),
            padding: 4.0,
            spacing: 0.0,
            margin: 0.0,
            decoration: Decoration::None,
            icon_size: Some(16.0),
        },
        ..BarConfig::default()
    }
}

#[test]
fn config_is_valid() {
    if let Err(errors) = config().validate() {
        panic!("{errors}");
    }
}
