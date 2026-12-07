#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use argon2::{Algorithm, Argon2, AssociatedData, ParamsBuilder, Version};
use common::hex;
use locus_secrets::store::KdfParams;
use locus_secrets::store::crypto::{self, CryptoError, Key};
use zeroize::Zeroizing;

#[test]
fn argon2id_matches_rfc_9106() {
    let params = ParamsBuilder::new()
        .m_cost(32)
        .t_cost(3)
        .p_cost(4)
        .data(AssociatedData::new(&[0x04; 12]).unwrap())
        .output_len(32)
        .build()
        .unwrap();
    let argon =
        Argon2::new_with_secret(&[0x03; 8], Algorithm::Argon2id, Version::V0x13, params).unwrap();
    let mut tag = [0u8; 32];
    argon
        .hash_password_into(&[0x01; 32], &[0x02; 16], &mut tag)
        .unwrap();
    assert_eq!(
        tag.to_vec(),
        hex("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659")
    );
}

#[test]
fn the_key_for_fixed_costs_never_changes() {
    let params = KdfParams {
        memory_kib: 32,
        passes: 3,
        lanes: 4,
    };
    let key = crypto::derive(b"hunter2", &[0x02; 16], params).unwrap();
    let again = crypto::derive(b"hunter2", &[0x02; 16], params).unwrap();
    assert_eq!(*key, *again);
    assert_eq!(key.to_vec(), hex(PINNED_KEY));
    let other = crypto::derive(b"hunter3", &[0x02; 16], params).unwrap();
    assert_ne!(*key, *other);
}

const PINNED_KEY: &str = "2483d8616e0a38daebc4faa028bcd2a932d8554ddef509d80815529f8f4bf4fd";

#[test]
fn costs_argon2_refuses_are_an_error() {
    let params = KdfParams {
        memory_kib: 1,
        passes: 1,
        lanes: 1,
    };
    assert!(matches!(
        crypto::derive(b"x", &[0; 16], params),
        Err(CryptoError::Kdf(_))
    ));
}

#[test]
fn default_costs_are_bounded_and_huge_ones_are_not() {
    assert!(KdfParams::DEFAULT.bounded());
    assert!(
        !KdfParams {
            memory_kib: u32::MAX,
            ..KdfParams::DEFAULT
        }
        .bounded()
    );
    assert!(
        !KdfParams {
            passes: 0,
            ..KdfParams::DEFAULT
        }
        .bounded()
    );
}

fn key(byte: u8) -> Key {
    Zeroizing::new([byte; 32])
}

#[test]
fn sealed_data_opens_only_unchanged_under_its_key() {
    let nonce = [9u8; 24];
    let sealed = crypto::seal(&key(1), &nonce, b"header", b"secret body").unwrap();
    assert_eq!(
        crypto::open(&key(1), &nonce, b"header", &sealed)
            .unwrap()
            .as_slice(),
        b"secret body"
    );
    assert_eq!(
        crypto::open(&key(2), &nonce, b"header", &sealed),
        Err(CryptoError::Open)
    );
    assert_eq!(
        crypto::open(&key(1), &nonce, b"headex", &sealed),
        Err(CryptoError::Open)
    );
    for at in 0..sealed.len() {
        let mut tampered = sealed.clone();
        tampered[at] ^= 1;
        assert_eq!(
            crypto::open(&key(1), &nonce, b"header", &tampered),
            Err(CryptoError::Open),
            "byte {at}"
        );
    }
}

#[test]
fn attribute_hash_is_hmac_sha256_of_name_nul_value() {
    let salt: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
    assert_eq!(
        crypto::attribute_hash(&salt, "service", "gramdy").to_vec(),
        hex("2d4c2aff5738f66ba8f992a000ae3688adcb901bf6f0bcd6dc13b1341fb15444")
    );
    assert_ne!(
        crypto::attribute_hash(&salt, "servic", "egramdy"),
        crypto::attribute_hash(&salt, "service", "gramdy")
    );
}

#[test]
fn random_bytes_differ() {
    assert_ne!(
        crypto::random::<32>().unwrap(),
        crypto::random::<32>().unwrap()
    );
}
