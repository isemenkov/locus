#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use locus_secrets::store::KdfParams;
use locus_secrets::store::format::{File, FormatError, Header, IndexEntry, MAGIC, VERSION};
use proptest::prelude::*;

fn file() -> File {
    File {
        header: Header {
            params: KdfParams::DEFAULT,
            salt: [1; 16],
            hash_salt: [2; 32],
        },
        nonce: [3; 24],
        index: vec![
            IndexEntry {
                id: 1,
                hashes: vec![[4; 32], [5; 32]],
            },
            IndexEntry {
                id: 7,
                hashes: vec![],
            },
        ],
        sealed: vec![6; 40],
    }
}

#[test]
fn a_file_round_trips() {
    let bytes = file().encode();
    assert_eq!(&bytes[..4], MAGIC);
    assert_eq!(bytes[4], VERSION);
    assert_eq!(File::decode(&bytes).unwrap(), file());
}

#[test]
fn the_associated_data_is_everything_before_the_body() {
    let file = file();
    let bytes = file.encode();
    let associated = file.associated();
    assert!(bytes.starts_with(&associated));
    assert!(bytes.len() > associated.len() + file.sealed.len() - 1);
}

#[test]
fn foreign_and_future_files_are_refused() {
    let mut bytes = file().encode();
    bytes[4] = VERSION + 1;
    assert_eq!(File::decode(&bytes), Err(FormatError::Version(VERSION + 1)));
    bytes[0] = b'X';
    assert_eq!(File::decode(&bytes), Err(FormatError::Magic));
    let bytes = file().encode();
    for cut in 0..bytes.len() {
        assert!(File::decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn unbounded_costs_are_corrupt() {
    let mut file = file();
    file.header.params.memory_kib = u32::MAX;
    assert!(matches!(
        File::decode(&file.encode()),
        Err(FormatError::Corrupt(_))
    ));
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = File::decode(&bytes);
    }

    #[test]
    fn a_damaged_file_never_panics(at in 0usize..400, byte in any::<u8>()) {
        let mut bytes = file().encode();
        let at = at % bytes.len();
        bytes[at] = byte;
        let _ = File::decode(&bytes);
    }
}
