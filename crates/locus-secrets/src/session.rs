//! How secrets travel between a client and the service, per the Secret
//! Service API's session algorithms:
//!
//! - `plain`: as they are; the parameters are empty.
//! - `dh-ietf1024-sha256-aes128-cbc-pkcs7`: a Diffie-Hellman exchange in
//!   RFC 2409's 1024-bit group 2 (generator 2). The shared value, padded
//!   to the prime's 128 bytes as libsecret does, goes through HKDF-SHA256
//!   with no salt and empty info to a 16-byte AES key. Each secret is
//!   AES-128-CBC with PKCS#7 padding under a fresh random IV, sent as the
//!   parameters.

use aes::Aes128;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use crypto_bigint::modular::{FixedMontyForm, FixedMontyParams};
use crypto_bigint::{Odd, U1024};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::store::crypto::{self, CryptoError};

pub const PLAIN: &str = "plain";
pub const DH: &str = "dh-ietf1024-sha256-aes128-cbc-pkcs7";

/// RFC 2409 section 6.2, the second Oakley group.
const PRIME: &str = "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1\
                     29024E088A67CC74020BBEA63B139B22514A08798E3404DD\
                     EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245\
                     E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
                     EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381\
                     FFFFFFFFFFFFFFFF";
const PRIME_LEN: usize = 128;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SessionError {
    #[error("the session algorithm {0:?} is not supported")]
    NotSupported(String),
    #[error("the client's public key is not valid")]
    BadPeerKey,
    #[error("the secret could not be decrypted")]
    Decrypt,
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// An open session's way of moving secrets.
pub enum Transport {
    Plain,
    Aes(Zeroizing<[u8; 16]>),
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Plain => "Transport::Plain",
            Self::Aes(_) => "Transport::Aes(..)",
        })
    }
}

/// What `OpenSession` answers besides the session path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// The empty string, for `plain`.
    Plain,
    /// Our public key, 128 bytes big-endian.
    PublicKey(Vec<u8>),
}

const MODULUS: Odd<U1024> = Odd::<U1024>::from_be_hex(PRIME);

fn params() -> FixedMontyParams<{ U1024::LIMBS }> {
    FixedMontyParams::new_vartime(MODULUS)
}

fn modpow(base: &U1024, exponent: &U1024) -> U1024 {
    FixedMontyForm::new(base, &params())
        .pow(exponent)
        .retrieve()
}

/// `value` as 128 big-endian bytes.
fn bytes(value: &U1024) -> Vec<u8> {
    value.to_be_bytes().as_ref().to_vec()
}

/// Opens a session. `input` is the client's argument: ignored for
/// `plain`, its public key for DH.
///
/// # Errors
///
/// [`SessionError::NotSupported`] for another algorithm,
/// [`SessionError::BadPeerKey`] for a public key outside `2..p-1`.
pub fn open(algorithm: &str, input: &[u8]) -> Result<(Transport, Output), SessionError> {
    match algorithm {
        PLAIN => Ok((Transport::Plain, Output::Plain)),
        DH => {
            let private = Zeroizing::new(crypto::random::<PRIME_LEN>()?);
            let (public, key) = exchange(&private, input)?;
            Ok((Transport::Aes(key), Output::PublicKey(public)))
        }
        other => Err(SessionError::NotSupported(other.to_owned())),
    }
}

/// Our public key and the AES key from our private exponent and the
/// peer's public key.
///
/// # Errors
///
/// [`SessionError::BadPeerKey`].
pub fn exchange(
    private: &[u8; PRIME_LEN],
    peer: &[u8],
) -> Result<(Vec<u8>, Zeroizing<[u8; 16]>), SessionError> {
    if peer.is_empty() || peer.len() > PRIME_LEN {
        return Err(SessionError::BadPeerKey);
    }
    let mut padded = [0u8; PRIME_LEN];
    padded[PRIME_LEN - peer.len()..].copy_from_slice(peer);
    let peer = U1024::from_be_slice(&padded);
    let prime = U1024::from_be_hex(PRIME);
    let top = prime.wrapping_sub(&U1024::ONE);
    if peer <= U1024::ONE || peer >= top {
        return Err(SessionError::BadPeerKey);
    }
    let exponent = U1024::from_be_slice(private);
    let public = modpow(&U1024::from_u8(2), &exponent);
    let shared = Zeroizing::new(bytes(&modpow(&peer, &exponent)));
    let mut key = Zeroizing::new([0u8; 16]);
    Hkdf::<Sha256>::new(None, &shared)
        .expand(&[], key.as_mut_slice())
        .map_err(|_| SessionError::BadPeerKey)?;
    Ok((bytes(&public), key))
}

impl Transport {
    /// `(parameters, value)` for a secret sent to the client.
    ///
    /// # Errors
    ///
    /// When the random source fails.
    pub fn encrypt(&self, secret: &[u8]) -> Result<(Vec<u8>, Vec<u8>), SessionError> {
        match self {
            Self::Plain => Ok((Vec::new(), secret.to_vec())),
            Self::Aes(key) => {
                let iv = crypto::random::<16>()?;
                Ok((iv.to_vec(), encrypt_with(key, &iv, secret)))
            }
        }
    }

    /// The secret a client sent.
    ///
    /// # Errors
    ///
    /// [`SessionError::Decrypt`] for a bad IV, length or padding.
    pub fn decrypt(
        &self,
        parameters: &[u8],
        value: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SessionError> {
        match self {
            Self::Plain => Ok(Zeroizing::new(value.to_vec())),
            Self::Aes(key) => {
                let iv: [u8; 16] = parameters.try_into().map_err(|_| SessionError::Decrypt)?;
                cbc::Decryptor::<Aes128>::new(&(**key).into(), &iv.into())
                    .decrypt_padded_vec::<Pkcs7>(value)
                    .map(Zeroizing::new)
                    .map_err(|_| SessionError::Decrypt)
            }
        }
    }
}

/// AES-128-CBC with PKCS#7 under `iv`.
#[must_use]
pub fn encrypt_with(key: &[u8; 16], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    cbc::Encryptor::<Aes128>::new(&(*key).into(), &(*iv).into()).encrypt_padded_vec::<Pkcs7>(plain)
}
