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

const IDE: u8 = 1;
const FIREFOX: u8 = 2;
const SOCIAL: u8 = 12;
const SECURITY: u8 = 13;
const SPOTIFY: u8 = 14;

fn main() -> std::process::ExitCode {
    locus::run(config())
}

fn sh(script: &str) -> Command {
    cmd(["sh", "-c", script])
}

fn config() -> Config {
    let mut b = Config::builder()
        .workspaces(14)
        .label(IDE, "IDE")
        .icon(IDE, "\u{e3bf}")
        .label(FIREFOX, "Firefox")
        .icon(FIREFOX, "\u{e658}")
        .label(SOCIAL, "Social")
        .icon(SOCIAL, "\u{f0bd1}")
        .label(SECURITY, "Security")
        .icon(SECURITY, "\u{f0483}")
        .label(SPOTIFY, "Spotify")
        .icon(SPOTIFY, "\u{f02cb}")
        .layout(LayoutKind::Stack)
        .default_width(0.5)
        .gaps(10.0, 5.0)
        .border(2.0, WHITE1, GRAY3, RED)
        .corner_radius(0.0)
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
        let workspace = n + 2;
        b = b.label(workspace, roman);
        if let Some(number) = WorkspaceNumber::new(workspace) {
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
    for (key, workspace) in [
        (Key::_1, IDE),
        (Key::_2, FIREFOX),
        (Key::_4, SOCIAL),
        (Key::_8, SECURITY),
        (Key::_9, SPOTIFY),
    ] {
        if let Some(number) = WorkspaceNumber::new(workspace) {
            b = b.bind(
                SUPER | ALT,
                key,
                Action::FocusWorkspace(WorkspaceRef::Number(number)),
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

fn script(script: &str, interval_ms: Option<u32>, background: &str) -> WidgetConfig {
    WidgetConfig::CustomScript {
        command: sh(script),
        interval_ms,
        style: right(background),
        commands: ClickCommands::default(),
    }
}

const NET_SPEED: &str = r#"
f() { awk -v b="$1" 'BEGIN { if (b >= 1048576) printf "%.2f MB", b / 1048576; else printf "%.2f kB", b / 1024 }'; }
while :; do
    i=$(ip route show default | awk '{ print $5; exit }')
    r=$(cat "/sys/class/net/$i/statistics/rx_bytes" 2>/dev/null || echo 0)
    t=$(cat "/sys/class/net/$i/statistics/tx_bytes" 2>/dev/null || echo 0)
    [ -n "$pr" ] && echo "$(f $((r - pr))) ↓↑ $(f $((t - pt)))"
    pr=$r pt=$t
    sleep 1
done
"#;

const BLUETOOTH: &str = r#"
d=$(bluetoothctl devices Connected | cut -d' ' -f3- | paste -sd, -)
echo "󰂯 ${d:-None}"
"#;

const MICROPHONE: &str =
    r#"pactl get-source-volume @DEFAULT_SOURCE@ | awk 'NR == 1 { print " " $5 }'"#;

const TEMPERATURE: &str = r#"
sensors 2>/dev/null | awk '
    /^(Package id 0|Composite):/ && !seen[$1]++ && match($0, /\+[0-9.]+°C/) {
        t = t (t ? " / " : "") substr($0, RSTART + 1, RLENGTH - 1)
    }
    END { print "󰈸 " t }
'
"#;

const CPU: &str = r#"vmstat 1 2 | awk 'END { printf "󰻠 %4.1f %%\n", 100 - $15 }'"#;

const MEMORY: &str = r#"free | awk '
    /^Mem/ { m = $3 / $2 * 100 }
    /^Swap/ { s = $2 ? $3 / $2 * 100 : 0 }
    END { printf "󰍛 %.1f %% / %.1f %%\n", m, s }
'"#;

const DATE: &str = r#"date '+󰸘 %a, %d %b %y'"#;

fn bar() -> BarConfig {
    let mut bar = BarConfig {
        height: 24,
        font: vec![
            "Roboto".into(),
            "JetBrainsMono Nerd Font".into(),
            "monospace".into(),
        ],
        left: vec![
            WidgetConfig::Workspaces,
            WidgetConfig::Tray,
            WidgetConfig::Layout,
            WidgetConfig::Title,
        ],
        center: vec![],
        right: vec![
            WidgetConfig::Network,
            script(NET_SPEED, None, GRAY1),
            script(BLUETOOTH, Some(5000), GRAY4),
            WidgetConfig::Volume,
            script(MICROPHONE, Some(1000), GRAY2),
            script(TEMPERATURE, Some(2000), GRAY5),
            script(CPU, Some(2000), GRAY4),
            script(MEMORY, Some(2000), GRAY3),
            WidgetConfig::Battery,
            script(DATE, Some(60_000), GRAY4),
            WidgetConfig::Clock,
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
        },
        ..BarConfig::default()
    };
    let w = &mut bar.widgets;
    w.workspaces.show_empty = false;
    w.workspaces.minimap = false;
    w.workspaces.style = segment(GRAY1, PowerlineDirection::Right);
    w.tray.style = segment(GRAY5, PowerlineDirection::Right);
    w.layout.style = segment(GRAY2, PowerlineDirection::Right);
    w.network.style = right(GRAY1);
    w.network.icons = vec!["\u{f1eb}".into()];
    w.network.format_wifi = "{icon}".into();
    w.network.format_ethernet = "\u{f0200}".into();
    w.network.format_other = "\u{f099d}".into();
    w.network.format_disconnected = "\u{f0319}".into();
    w.volume.style = right(GRAY3);
    w.volume.icons = vec!["\u{f028}".into()];
    w.volume.format_muted = "\u{f075f}".into();
    w.battery.style = right(GRAY5);
    w.battery.icons = vec!["\u{f12a3}".into()];
    w.battery.format = "{icon} {percent}%".into();
    w.battery.format_charging = "{icon} {percent}%".into();
    w.clock.style = right(GRAY5);
    w.clock.format = "\u{f0150} %H:%M:%S".into();
    w.title.max_chars = 80;
    bar
}

#[test]
fn config_is_valid() {
    if let Err(errors) = config().validate() {
        panic!("{errors}");
    }
}
