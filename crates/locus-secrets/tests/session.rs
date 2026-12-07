#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::hex;
use locus_secrets::session::{self, DH, Output, PLAIN, SessionError, Transport};

const PEER: &str = "efeedfe6b21cae4d2fa21e68011ac68cba9076cc29573375c4d40d77cd513bcb6e6c116253e417aed8fa60f07cd10bbfc97461c8dd5af396bb2b202834ff8570c54e896481e790eff259b430ebd8621c233b9073d4d57ec27a13be3599cf4b41963c70ca43b0696a56efb1fd13bd8e71b60e9ef72bd890540228cb9f95e9f2b7";
const PUBLIC: &str = "52893c96a07492593d36d00328ba21101c0ab104717cf1928b3890e1ecbd76e827e7ba7d589a03ef64f8f5648cea2b077409319013d832c41a04a3793eb4b73ca2a36306241de180ec36f5cfbef207ba2e04a39f1384dce12b8ebe27b54dbf049be0abc80ebd4849976974b2be955c2c87ba11712576887f5b96427a1d8fb2fd";
const KEY: &str = "8b96c43907b7beebdfe2db5fe1f6df26";

fn private() -> [u8; 128] {
    std::array::from_fn(|i| u8::try_from(i + 1).unwrap())
}

#[test]
fn dh_against_a_fixed_peer_gives_the_checked_in_keys() {
    let (public, key) = session::exchange(&private(), &hex(PEER)).unwrap();
    assert_eq!(public, hex(PUBLIC));
    assert_eq!(key.to_vec(), hex(KEY));
}

#[test]
fn a_short_peer_key_is_left_padded() {
    let mut peer = hex(PEER);
    let full = session::exchange(&private(), &peer).unwrap().1;
    peer.insert(0, 0);
    assert!(session::exchange(&private(), &peer).is_err());
    peer.remove(0);
    assert_eq!(*session::exchange(&private(), &peer).unwrap().1, *full);
}

#[test]
fn degenerate_peer_keys_are_refused() {
    let prime_minus_one = {
        let mut p = hex(concat!(
            "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74",
            "020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437",
            "4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
            "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF"
        ));
        *p.last_mut().unwrap() -= 1;
        p
    };
    for peer in [vec![], vec![0], vec![1], prime_minus_one, vec![1; 129]] {
        assert!(matches!(
            session::exchange(&private(), &peer),
            Err(SessionError::BadPeerKey)
        ));
    }
}

#[test]
fn aes_cbc_matches_sp_800_38a() {
    let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
    let iv: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
    let sealed = session::encrypt_with(&key, &iv, &hex("6bc1bee22e409f96e93d7e117393172a"));
    assert_eq!(sealed.len(), 32);
    assert_eq!(sealed[..16], hex("7649abac8119b246cee98e9b12e9197d"));
}

#[test]
fn an_aes_session_round_trips_and_refuses_bad_input() {
    let (transport, output) = session::open(DH, &hex(PEER)).unwrap();
    let Output::PublicKey(public) = output else {
        panic!("no public key");
    };
    assert_eq!(public.len(), 128);
    let (iv, value) = transport.encrypt(b"hunter2").unwrap();
    assert_eq!(iv.len(), 16);
    assert_ne!(value, b"hunter2");
    assert_eq!(
        transport.decrypt(&iv, &value).unwrap().as_slice(),
        b"hunter2"
    );
    assert!(matches!(
        transport.decrypt(&iv[..8], &value),
        Err(SessionError::Decrypt)
    ));
    assert!(matches!(
        transport.decrypt(&iv, &value[..15]),
        Err(SessionError::Decrypt)
    ));
}

#[test]
fn a_plain_session_passes_secrets_through() {
    let (transport, output) = session::open(PLAIN, b"ignored").unwrap();
    assert_eq!(output, Output::Plain);
    assert!(matches!(transport, Transport::Plain));
    assert_eq!(transport.encrypt(b"x").unwrap(), (vec![], b"x".to_vec()));
    assert_eq!(transport.decrypt(&[], b"x").unwrap().as_slice(), b"x");
}

#[test]
fn other_algorithms_are_not_supported() {
    assert!(matches!(
        session::open("dh-ietf2048-sha256-aes128-cbc-pkcs7", &[]),
        Err(SessionError::NotSupported(_))
    ));
}
