#![allow(dead_code)]

use locus_secrets::store::KdfParams;

/// The smallest costs Argon2 takes, so tests stay fast.
pub(crate) const FAST: KdfParams = KdfParams {
    memory_kib: 8,
    passes: 1,
    lanes: 1,
};

pub(crate) fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}
