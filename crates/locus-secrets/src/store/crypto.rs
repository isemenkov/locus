//! The keyring file's cryptography: Argon2id turns the password into a
//! key, XChaCha20-Poly1305 seals the body with the header as associated
//! data, HMAC-SHA256 hashes attributes for search while locked. All key
//! material sits in `Zeroizing` buffers.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::Zeroizing;

pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
pub const HASH_SALT_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
pub const HASH_LEN: usize = 32;

/// Largest Argon2 memory a file may ask for, KiB: a changed header must
/// not make an unlock allocate without bound.
pub const MAX_MEMORY_KIB: u32 = 1 << 20;
pub const MAX_PASSES: u32 = 16;
pub const MAX_LANES: u32 = 16;

pub type Key = Zeroizing<[u8; KEY_LEN]>;
pub type AttributeHash = [u8; HASH_LEN];

/// Argon2id costs, stored in each file's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl KdfParams {
    /// RFC 9106's second recommended setting: 64 MiB, 3 passes, 1 lane.
    pub const DEFAULT: Self = Self {
        memory_kib: 64 * 1024,
        passes: 3,
        lanes: 1,
    };

    /// Whether a file may ask for these costs.
    #[must_use]
    pub fn bounded(self) -> bool {
        (8..=MAX_MEMORY_KIB).contains(&self.memory_kib)
            && (1..=MAX_PASSES).contains(&self.passes)
            && (1..=MAX_LANES).contains(&self.lanes)
            && self.memory_kib >= 8 * self.lanes
    }
}

impl Default for KdfParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("the key derivation failed: {0}")]
    Kdf(String),
    /// The key is wrong or the data was changed.
    #[error("the data does not open with this key")]
    Open,
    #[error("the system's random source failed: {0}")]
    Random(String),
}

/// # Errors
///
/// [`CryptoError::Kdf`] for costs Argon2 refuses.
pub fn derive(
    password: &[u8],
    salt: &[u8; SALT_LEN],
    params: KdfParams,
) -> Result<Key, CryptoError> {
    let costs = Params::new(
        params.memory_kib,
        params.passes,
        params.lanes,
        Some(KEY_LEN),
    )
    .map_err(|err| CryptoError::Kdf(err.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, costs);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password, salt, key.as_mut_slice())
        .map_err(|err| CryptoError::Kdf(err.to_string()))?;
    Ok(key)
}

fn cipher(key: &Key) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(&(**key).into())
}

/// # Errors
///
/// [`CryptoError::Open`] only if the cipher refuses the input's size.
pub fn seal(
    key: &Key,
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plain: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    cipher(key)
        .encrypt(&(*nonce).into(), Payload { msg: plain, aad })
        .map_err(|_| CryptoError::Open)
}

/// # Errors
///
/// [`CryptoError::Open`] for a wrong key or changed `aad` or `sealed`.
pub fn open(
    key: &Key,
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    cipher(key)
        .decrypt(&(*nonce).into(), Payload { msg: sealed, aad })
        .map(Zeroizing::new)
        .map_err(|_| CryptoError::Open)
}

/// HMAC-SHA256 of `name\0value` keyed with the file's attribute-hash salt.
#[must_use]
pub fn attribute_hash(salt: &[u8; HASH_SALT_LEN], name: &str, value: &str) -> AttributeHash {
    let Ok(mut mac) = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(salt) else {
        return [0; HASH_LEN];
    };
    mac.update(name.as_bytes());
    mac.update(&[0]);
    mac.update(value.as_bytes());
    mac.finalize().into_bytes().into()
}

/// # Errors
///
/// [`CryptoError::Random`] when the system's source fails.
pub fn random<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|err| CryptoError::Random(err.to_string()))?;
    Ok(bytes)
}
