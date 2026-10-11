use locus::prelude::*;

fn main() -> std::process::ExitCode {
    locus::run(config())
}

fn config() -> Config {
    Config::builder()
        .workspaces(9)
        .label(1, "web")
        .label(2, "code")
        .gaps(8.0, 8.0)
        .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
        .bind(SUPER, Key::q, Action::Close)
        .bind(SUPER | SHIFT, Key::e, Action::Quit)
        .bind(SUPER, Key::h, Action::FocusPrev)
        .bind(SUPER, Key::l, Action::FocusNext)
        .bind(SUPER, Key::space, Action::CycleLayout)
        .bind(
            SUPER,
            Key::r,
            Action::Spawn(cmd(["locusctl", "bar-text", "mode", "resize"])),
        )
        .bind(
            SUPER | SHIFT,
            Key::r,
            Action::Spawn(cmd(["locusctl", "bar-text", "mode"])),
        )
        .scratchpad(
            Scratchpad::new("term", cmd(["foot", "--app-id", "scratch-term"]))
                .app_id("scratch-term")
                .key(SUPER, Key::grave),
        )
        .rule(
            Rule::app_id("firefox")
                .workspace(1)
                .example_match("firefox"),
        )
        .output(Output::new("eDP-1").scale(1.5).position(0, 0))
        .output(Output::new("DP-1").mode(2560, 1440).position(1920, 0))
        .input(InputConfig {
            touchpad: TouchpadConfig {
                tap: true,
                natural_scroll: true,
                ..TouchpadConfig::default()
            },
            mouse: MouseConfig {
                accel_profile: AccelProfile::Flat,
                ..MouseConfig::default()
            },
        })
        .bar(bar())
        .build()
}

fn bar() -> BarConfig {
    let memory = WidgetConfig::script(
        cmd(["sh", "-c", "free -h | awk '/^Mem/ {print \"MEM \" $3}'"]),
        Some(5000),
    );
    let mut bar = BarConfig {
        font: vec![
            "JetBrainsMono Nerd Font".into(),
            "JetBrains Mono".into(),
            "monospace".into(),
        ],
        left: vec![WidgetConfig::Workspaces, WidgetConfig::Title],
        center: vec![WidgetConfig::Clock],
        right: vec![
            WidgetConfig::ipc_text("mode"),
            WidgetConfig::Mpris,
            WidgetConfig::Tray,
            memory,
            WidgetConfig::Network,
            WidgetConfig::Volume,
            WidgetConfig::Battery,
            WidgetConfig::Layout,
        ],
        style: BarStyle {
            decoration: Decoration::Pill { radius: 8.0 },
            ..BarStyle::default()
        },
        ..BarConfig::default()
    };
    let w = &mut bar.widgets;
    w.title.max_chars = 60;
    w.clock.alt_format = Some("%Y-%m-%d %H:%M:%S".into());
    w.battery.icons = icons(&[
        '\u{f008e}',
        '\u{f007c}',
        '\u{f007e}',
        '\u{f0080}',
        '\u{f0079}',
    ]);
    w.battery.format_charging = "\u{f0084} {percent}%".into();
    w.volume.icons = icons(&['\u{f057f}', '\u{f0580}', '\u{f057e}']);
    w.volume.format_muted = "\u{f075f}".into();
    w.volume.commands.right = Some(cmd(["pavucontrol"]));
    w.network.icons = icons(&[
        '\u{f092f}',
        '\u{f091f}',
        '\u{f0922}',
        '\u{f0925}',
        '\u{f0928}',
    ]);
    w.network.format_ethernet = "\u{f0200}".into();
    w.network.format_disconnected = "\u{f092e}".into();
    w.network.commands.left = Some(cmd(["nm-connection-editor"]));
    w.mpris.max_chars = 40;
    bar
}

fn icons(glyphs: &[char]) -> Vec<String> {
    glyphs.iter().map(char::to_string).collect()
}

#[test]
fn config_is_valid() {
    if let Err(errors) = config().validate() {
        panic!("{errors}");
    }
}
