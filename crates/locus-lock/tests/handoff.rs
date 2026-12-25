#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{Config, LockHandoff};
use locus_lock::{LockError, check_command, read_handoff};

fn handoff(protocol: u32) -> LockHandoff {
    LockHandoff::new(&Config::builder().build().validate().unwrap(), protocol)
}

fn read(protocol: u32) -> Result<LockHandoff, LockError> {
    read_handoff(&serde_json::to_vec(&handoff(protocol)).unwrap()[..])
}

#[test]
fn only_a_matching_handoff_reads() {
    let protocol = locus_ipc::PROTOCOL_VERSION;
    assert_eq!(read(protocol).unwrap(), handoff(protocol));
    let err = read(protocol + 1).unwrap_err();
    assert_eq!((err.code(), err.exit_code()), ("lock_incompatible", 3));
    let err = read_handoff(&b"{}"[..]).unwrap_err();
    assert_eq!((err.code(), err.exit_code()), ("lock_config", 1));
}

#[test]
fn the_check_is_this_program_unless_named() {
    let own = check_command(|_| None);
    assert_eq!(own.get_program(), "/proc/self/exe");
    assert_eq!(own.get_args().collect::<Vec<_>>(), ["--check"]);
    let other = check_command(|name| (name == "LOCUS_LOCK_CHECK").then(|| "/bin/x".into()));
    assert_eq!(other.get_program(), "/bin/x");
    assert_eq!(other.get_args().count(), 0);
}
