use std::num::{NonZeroU32, NonZeroU64};

use clap::{CommandFactory, Parser};
use locus_core::{
    Action, ColumnWidth, Command, Direction, LayoutKind, OutputName, OutputRef, PresetName,
    Proportion, ScaleChange, ScratchpadName, TrackDirection, WidthDelta, WindowId, WorkspaceNumber,
    WorkspaceRef,
};

use super::{Cli, Cmd, DebugCmd};

fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once("locusctl").chain(args.iter().copied()))
}

fn action(args: &[&str]) -> Action {
    let mut full = vec!["action"];
    full.extend_from_slice(args);
    match parse(&full)
        .unwrap_or_else(|err| panic!("{args:?}: {err}"))
        .command
    {
        Cmd::Action { action } => Action::from(action),
        other => panic!("{other:?}"),
    }
}

/// A CLI spelling for `action`; exhaustive, so a new `Action` fails to
/// compile here until `locusctl` can send it.
fn spelling(action: &Action) -> Vec<String> {
    let words: Vec<String> = match action {
        Action::FocusNext => vec!["focus-next".into()],
        Action::FocusPrev => vec!["focus-prev".into()],
        Action::FocusWindow(id) => vec!["focus-window".into(), id.to_string()],
        Action::MoveColumn(direction) => vec![
            "move-column".into(),
            match direction {
                TrackDirection::Left => "left",
                TrackDirection::Right => "right",
            }
            .into(),
        ],
        Action::ResizeColumn(delta) => vec![
            "resize-column".into(),
            match delta {
                WidthDelta::Proportion(p) => format!("{:+}%", p * 100.0),
                WidthDelta::Pixels(px) => format!("{px:+}px"),
            },
        ],
        Action::SetColumnWidth(width) => vec![
            "set-column-width".into(),
            match width {
                ColumnWidth::Proportion(p) => format!("{}%", p.get() * 100.0),
                ColumnWidth::Fixed(px) => format!("{px}px"),
            },
        ],
        Action::SetLayout(layout) => vec![
            "set-layout".into(),
            match layout {
                LayoutKind::Scroll => "scroll",
                LayoutKind::Stack => "stack",
                LayoutKind::Grid => "grid",
            }
            .into(),
        ],
        Action::CycleLayout => vec!["cycle-layout".into()],
        Action::FocusWorkspace(target) => vec!["focus-workspace".into(), workspace(*target)],
        Action::SendToWorkspace { target, follow } => {
            let mut words = vec!["send-to-workspace".into(), workspace(*target)];
            if *follow {
                words.push("--follow".into());
            }
            words
        }
        Action::FocusOutput(target) => vec!["focus-output".into(), output(target)],
        Action::SendToOutput { target, follow } => {
            let mut words = vec!["send-to-output".into(), output(target)];
            if *follow {
                words.push("--follow".into());
            }
            words
        }
        Action::ToggleScratchpad(name) => vec!["toggle-scratchpad".into(), name.to_string()],
        Action::RunPreset(name) => vec!["run-preset".into(), name.to_string()],
        Action::Close => vec!["close".into()],
        Action::Spawn(command) => {
            let mut words = vec!["spawn".into(), "--".into(), command.program().into()];
            words.extend(command.args().iter().cloned());
            words
        }
        Action::PowerOutputs(on) => vec![
            "power-outputs".into(),
            if *on { "on" } else { "off" }.into(),
        ],
        Action::ScaleOutput { output, change } => {
            let mut words = vec![
                "scale-output".into(),
                match change {
                    ScaleChange::Set(scale) => scale.to_string(),
                    ScaleChange::By(step) => format!("{step:+}"),
                    ScaleChange::Reset => "reset".into(),
                },
            ];
            if let Some(output) = output {
                words.extend(["--output".into(), output.to_string()]);
            }
            words
        }
        Action::NextKeyboardLayout => vec!["next-keyboard-layout".into()],
        Action::PrevKeyboardLayout => vec!["prev-keyboard-layout".into()],
        Action::Lock => vec!["lock".into()],
        Action::Quit => vec!["quit".into()],
    };
    words
}

fn workspace(target: WorkspaceRef) -> String {
    match target {
        WorkspaceRef::Number(n) => n.to_string(),
        WorkspaceRef::Next => "next".into(),
        WorkspaceRef::Prev => "prev".into(),
        WorkspaceRef::Last => "last".into(),
    }
}

fn output(target: &OutputRef) -> String {
    match target {
        OutputRef::Name(name) => name.to_string(),
        OutputRef::Next => "next".into(),
        OutputRef::Prev => "prev".into(),
        OutputRef::Dir(Direction::Left) => "left".into(),
        OutputRef::Dir(Direction::Right) => "right".into(),
        OutputRef::Dir(Direction::Up) => "up".into(),
        OutputRef::Dir(Direction::Down) => "down".into(),
    }
}

fn scale(output: Option<&str>, change: ScaleChange) -> Action {
    Action::ScaleOutput {
        output: output.map(|name| OutputName::new(name).unwrap()),
        change,
    }
}

fn every_action() -> Vec<Action> {
    let n = |n| WorkspaceRef::Number(WorkspaceNumber::new(n).unwrap());
    vec![
        Action::FocusNext,
        Action::FocusPrev,
        Action::FocusWindow(WindowId::from_raw(NonZeroU64::new(3).unwrap())),
        Action::MoveColumn(TrackDirection::Left),
        Action::MoveColumn(TrackDirection::Right),
        Action::ResizeColumn(WidthDelta::Proportion(0.1)),
        Action::ResizeColumn(WidthDelta::Proportion(-0.05)),
        Action::ResizeColumn(WidthDelta::Pixels(50)),
        Action::ResizeColumn(WidthDelta::Pixels(-50)),
        Action::SetColumnWidth(ColumnWidth::Proportion(Proportion::new(0.5).unwrap())),
        Action::SetColumnWidth(ColumnWidth::Fixed(NonZeroU32::new(800).unwrap())),
        Action::SetLayout(LayoutKind::Scroll),
        Action::SetLayout(LayoutKind::Stack),
        Action::SetLayout(LayoutKind::Grid),
        Action::CycleLayout,
        Action::FocusWorkspace(n(3)),
        Action::FocusWorkspace(WorkspaceRef::Next),
        Action::FocusWorkspace(WorkspaceRef::Prev),
        Action::FocusWorkspace(WorkspaceRef::Last),
        Action::SendToWorkspace {
            target: n(2),
            follow: true,
        },
        Action::SendToWorkspace {
            target: WorkspaceRef::Next,
            follow: false,
        },
        Action::SendToWorkspace {
            target: WorkspaceRef::Last,
            follow: true,
        },
        Action::FocusOutput(OutputRef::Name(OutputName::new("DP-1").unwrap())),
        Action::FocusOutput(OutputRef::Next),
        Action::FocusOutput(OutputRef::Prev),
        Action::FocusOutput(OutputRef::Dir(Direction::Left)),
        Action::FocusOutput(OutputRef::Dir(Direction::Right)),
        Action::FocusOutput(OutputRef::Dir(Direction::Up)),
        Action::FocusOutput(OutputRef::Dir(Direction::Down)),
        Action::SendToOutput {
            target: OutputRef::Name(OutputName::new("HDMI-A-1").unwrap()),
            follow: true,
        },
        Action::SendToOutput {
            target: OutputRef::Dir(Direction::Right),
            follow: false,
        },
        Action::ToggleScratchpad(ScratchpadName::new("term").unwrap()),
        Action::RunPreset(PresetName::new("claude").unwrap()),
        Action::Close,
        Action::Spawn(Command::new(["foot", "-e", "htop"]).unwrap()),
        Action::Spawn(Command::new(["true"]).unwrap()),
        Action::PowerOutputs(false),
        Action::PowerOutputs(true),
        scale(None, ScaleChange::Set(1.5)),
        scale(None, ScaleChange::By(0.25)),
        scale(None, ScaleChange::By(-0.25)),
        scale(None, ScaleChange::Reset),
        scale(Some("DP-1"), ScaleChange::Set(2.0)),
        scale(Some("DP-1"), ScaleChange::By(-0.25)),
        scale(Some("DP-1"), ScaleChange::Reset),
        Action::NextKeyboardLayout,
        Action::PrevKeyboardLayout,
        Action::Lock,
        Action::Quit,
    ]
}

#[test]
fn cli_is_well_formed() {
    Cli::command().debug_assert();
}

#[test]
fn every_action_has_a_cli_spelling() {
    for expected in every_action() {
        let words = spelling(&expected);
        let args: Vec<&str> = words.iter().map(String::as_str).collect();
        assert_eq!(action(&args), expected, "{args:?}");
    }
}

#[test]
fn spawn_takes_arguments_with_or_without_separator() {
    let expected = Action::Spawn(Command::new(["foot", "-e", "htop"]).unwrap());
    assert_eq!(action(&["spawn", "foot", "-e", "htop"]), expected);
    assert_eq!(action(&["spawn", "--", "foot", "-e", "htop"]), expected);
    assert!(parse(&["action", "spawn"]).is_err());
}

#[test]
fn scale_output_takes_its_flag_before_a_negative_step() {
    assert_eq!(
        action(&["scale-output", "--output", "DP-1", "-0.25"]),
        scale(Some("DP-1"), ScaleChange::By(-0.25))
    );
}

#[test]
fn action_json_accepts_any_action() {
    assert_eq!(
        action(&["json", r#"{"type":"set_layout","args":"grid"}"#]),
        Action::SetLayout(LayoutKind::Grid)
    );
    let err = parse(&["action", "json", r#"{"type":"warp"}"#]).unwrap_err();
    assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
    let err = parse(&["action", "json", "not json"]).unwrap_err();
    assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
}

#[test]
fn bad_values_are_usage_errors() {
    for args in [
        &["action", "set-layout", "diagonal"][..],
        &["action", "focus-workspace", "0"],
        &["action", "focus-workspace", "256"],
        &["action", "resize-column", "10"],
        &["action", "set-column-width", "0%"],
        &["action", "set-column-width", "150%"],
        &["action", "set-column-width", "0px"],
        &["action", "toggle-scratchpad", "my term"],
        &["action", "run-preset", "my apps"],
        &["action", "scale-output"],
        &["action", "scale-output", "9"],
        &["action", "scale-output", "0"],
        &["action", "scale-output", "abc"],
        &["action", "scale-output", "inf"],
        &["action", "scale-output", "+nan"],
        &["action", "scale-output", "1.5", "--output", ""],
        &["action", "move-column", "up"],
        &["action", "focus-window", "0"],
        &["action", "focus-window", "w3"],
        &["action", "frobnicate"],
        &["subscribe"],
        &["subscribe", "everything"],
    ] {
        assert!(parse(args).is_err(), "{args:?} accepted");
    }
}

#[test]
fn global_flags_go_anywhere() {
    let cli = parse(&["windows", "--json", "--socket", "/tmp/s.sock"]).unwrap();
    assert!(cli.json);
    assert_eq!(
        cli.socket.as_deref(),
        Some(std::path::Path::new("/tmp/s.sock"))
    );
    let cli = parse(&["--json", "subscribe", "track", "focus"]).unwrap();
    assert!(matches!(
        cli.command,
        Cmd::Subscribe { topics } if topics == [locus_ipc::Topic::Track, locus_ipc::Topic::Focus]
    ));
}

#[test]
fn workspace_last_parses_and_is_listed_in_errors() {
    assert_eq!(
        action(&["focus-workspace", "last"]),
        Action::FocusWorkspace(WorkspaceRef::Last)
    );
    let err = parse(&["action", "focus-workspace", "first"]).unwrap_err();
    assert!(err.to_string().contains("next, prev, last"), "{err}");
}

#[test]
fn debug_log_takes_an_optional_filter() {
    assert!(matches!(
        parse(&["debug", "log"]).unwrap().command,
        Cmd::Debug {
            what: DebugCmd::Log { filter: None }
        }
    ));
    assert!(matches!(
        parse(&["debug", "log", "locus=debug"]).unwrap().command,
        Cmd::Debug {
            what: DebugCmd::Log { filter: Some(f) }
        } if f == "locus=debug"
    ));
}

#[test]
fn lock_gives_up_when_the_screen_does_not_lock() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let (server, stream) = UnixStream::pair().unwrap();
    let server = std::thread::spawn(move || {
        let mut reader = BufReader::new(&server);
        for (id, reply) in [
            (1, r#""type":"subscribed","topics":["lock"]"#),
            (2, r#""type":"ok""#),
        ] {
            reader.read_line(&mut String::new()).unwrap();
            writeln!(&server, r#"{{"v":1,"id":{id},{reply}}}"#).unwrap();
        }
        reader.read_line(&mut String::new()).unwrap();
    });
    let mut client = locus_ipc::Client::from_stream(stream);
    let err = super::lock(&mut client, Duration::from_millis(50)).unwrap_err();
    assert_eq!(err.code(), "not_locked", "{err}");
    drop(client);
    server.join().unwrap();
}
