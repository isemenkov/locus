#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{Config, PolkitHandoff};
use locus_polkit::{PolkitError, parse_handoff, read_handoff};

fn handoff(protocol: u32) -> Vec<u8> {
    let valid = Config::builder().build().validate().unwrap();
    serde_json::to_vec(&PolkitHandoff::new(&valid, protocol)).unwrap()
}

#[test]
fn a_matching_handoff_reads() {
    let data = handoff(locus_ipc::PROTOCOL_VERSION);
    let read = read_handoff(&data[..]).unwrap();
    assert!(read.enabled);
}

#[test]
fn another_protocol_is_incompatible_and_not_restarted() {
    let err = parse_handoff(&handoff(locus_ipc::PROTOCOL_VERSION + 1)).unwrap_err();
    assert!(matches!(err, PolkitError::Incompatible { .. }), "{err}");
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn garbage_is_a_config_error() {
    let err = parse_handoff(b"{}").unwrap_err();
    assert_eq!(err.code(), "polkit_config");
    assert_eq!(err.exit_code(), 1);
}
