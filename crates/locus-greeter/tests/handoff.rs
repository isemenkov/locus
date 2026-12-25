#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{Config, GreeterHandoff};
use locus_greeter::{GreeterError, read_handoff, run, session};

fn handoff(protocol: u32) -> GreeterHandoff {
    let valid = Config::builder().build().validate().unwrap().for_greeter();
    GreeterHandoff::new(&valid, protocol)
}

fn read(protocol: u32) -> Result<GreeterHandoff, GreeterError> {
    read_handoff(&serde_json::to_vec(&handoff(protocol)).unwrap()[..])
}

#[test]
fn only_a_matching_handoff_reads() {
    let protocol = locus_ipc::PROTOCOL_VERSION;
    assert_eq!(read(protocol).unwrap(), handoff(protocol));
    let err = read(protocol + 1).unwrap_err();
    assert_eq!((err.code(), err.exit_code()), ("greeter_incompatible", 3));
    let err = read_handoff(&b"{}"[..]).unwrap_err();
    assert_eq!((err.code(), err.exit_code()), ("greeter_config", 1));
}

#[test]
fn without_greetd_it_gives_up() {
    let err = run(&handoff(locus_ipc::PROTOCOL_VERSION), |_| None).unwrap_err();
    assert!(matches!(err, GreeterError::NoGreetd), "{err}");
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn the_session_is_the_launcher_beside_the_greeter() {
    let dir = tempfile::tempdir().unwrap();
    let bin = std::fs::canonicalize(dir.path()).unwrap().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let exe = bin.join("locus-greeter");
    assert_eq!(session(None).unwrap().cmd, ["locus-session"]);
    assert_eq!(session(Some(&exe)).unwrap().cmd, ["locus-session"]);
    let launcher = bin.join("locus-session");
    std::fs::write(&launcher, "").unwrap();
    let found = session(Some(&exe)).unwrap();
    assert_eq!(found.cmd, [launcher.to_str().unwrap()]);
    assert!(found.env.contains(&"XDG_SESSION_TYPE=wayland".to_owned()));
}

#[test]
fn a_path_the_shell_could_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a b", "a;b", "$HOME", "\u{443}"] {
        let bin = dir.path().join(name);
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(bin.join("locus-session"), "").unwrap();
        let err = session(Some(&bin.join("locus-greeter"))).unwrap_err();
        assert!(matches!(err, GreeterError::SessionPath(_)), "{name}: {err}");
        assert_eq!(err.exit_code(), 3);
    }
}
