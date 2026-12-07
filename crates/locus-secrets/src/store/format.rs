//! The keyring file, little-endian throughout:
//!
//! ```text
//! "LSK1" version:u8
//! argon2 memory_kib:u32 passes:u32 lanes:u32 salt:[16]
//! attribute_hash_salt:[32] nonce:[24]
//! items:u32 { id:u32 attributes:u16 { hmac:[32] } }
//! body_len:u32 body:[body_len]
//! ```
//!
//! Everything before `body_len` is the AEAD's associated data, so a
//! changed header or index fails to open. The body is the sealed JSON of
//! [`Body`]. Decoding checks every length against the bytes left before
//! allocating, so arbitrary bytes never panic or allocate without bound.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use super::crypto::{AttributeHash, HASH_LEN, HASH_SALT_LEN, KdfParams, NONCE_LEN, SALT_LEN};

pub const MAGIC: &[u8; 4] = b"LSK1";
pub const VERSION: u8 = 1;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FormatError {
    #[error("not a Locus keyring file")]
    Magic,
    #[error("keyring file version {0} is not supported")]
    Version(u8),
    #[error("the keyring file is cut short")]
    Truncated,
    #[error("the keyring file is damaged: {0}")]
    Corrupt(String),
}

/// The part of the header the key and the hashes come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub params: KdfParams,
    pub salt: [u8; SALT_LEN],
    pub hash_salt: [u8; HASH_SALT_LEN],
}

/// An item as the clear index has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexEntry {
    pub id: u32,
    pub hashes: Vec<AttributeHash>,
}

/// A decoded file, the body still sealed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub header: Header,
    pub nonce: [u8; NONCE_LEN],
    pub index: Vec<IndexEntry>,
    pub sealed: Vec<u8>,
}

impl File {
    /// The associated data: every byte before `body_len`.
    #[must_use]
    pub fn associated(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.extend_from_slice(&self.header.params.memory_kib.to_le_bytes());
        out.extend_from_slice(&self.header.params.passes.to_le_bytes());
        out.extend_from_slice(&self.header.params.lanes.to_le_bytes());
        out.extend_from_slice(&self.header.salt);
        out.extend_from_slice(&self.header.hash_salt);
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&len32(self.index.len()).to_le_bytes());
        for entry in &self.index {
            out.extend_from_slice(&entry.id.to_le_bytes());
            out.extend_from_slice(&len16(entry.hashes.len()).to_le_bytes());
            for hash in &entry.hashes {
                out.extend_from_slice(hash);
            }
        }
        out
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.associated();
        out.extend_from_slice(&len32(self.sealed.len()).to_le_bytes());
        out.extend_from_slice(&self.sealed);
        out
    }

    /// # Errors
    ///
    /// See [`FormatError`].
    pub fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut r = Reader(bytes);
        if r.take(4).map_err(|_| FormatError::Magic)? != MAGIC {
            return Err(FormatError::Magic);
        }
        let version = r.u8()?;
        if version != VERSION {
            return Err(FormatError::Version(version));
        }
        let params = KdfParams {
            memory_kib: r.u32()?,
            passes: r.u32()?,
            lanes: r.u32()?,
        };
        if !params.bounded() {
            return Err(FormatError::Corrupt(format!(
                "key derivation costs out of range: {params:?}"
            )));
        }
        let header = Header {
            params,
            salt: r.array()?,
            hash_salt: r.array()?,
        };
        let nonce = r.array()?;
        let items = r.u32()? as usize;
        if items > r.0.len() / 6 {
            return Err(FormatError::Truncated);
        }
        let mut index = Vec::with_capacity(items);
        for _ in 0..items {
            let id = r.u32()?;
            let count = usize::from(r.u16()?);
            if count > r.0.len() / HASH_LEN {
                return Err(FormatError::Truncated);
            }
            let mut hashes = Vec::with_capacity(count);
            for _ in 0..count {
                hashes.push(r.array()?);
            }
            if index.iter().any(|e: &IndexEntry| e.id == id) {
                return Err(FormatError::Corrupt(format!("item {id} listed twice")));
            }
            index.push(IndexEntry { id, hashes });
        }
        let body = r.u32()? as usize;
        let sealed = r.take(body)?.to_vec();
        if !r.0.is_empty() {
            return Err(FormatError::Corrupt("bytes after the body".into()));
        }
        Ok(Self {
            header,
            nonce,
            index,
            sealed,
        })
    }
}

fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn len16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        if self.0.len() < n {
            return Err(FormatError::Truncated);
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, FormatError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
}

/// A secret's bytes, wiped when dropped.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretBytes(pub Vec<u8>);

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl SecretBytes {
    /// A copy of `bytes` made without reallocating.
    #[must_use]
    pub fn copy_of(bytes: &[u8]) -> Self {
        let mut out = Vec::with_capacity(bytes.len());
        out.extend_from_slice(bytes);
        Self(out)
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretBytes({} bytes)", self.0.len())
    }
}

/// One stored secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemData {
    pub id: u32,
    pub label: String,
    pub attributes: BTreeMap<String, String>,
    pub secret: SecretBytes,
    pub content_type: String,
    /// Seconds since the Unix epoch.
    pub created: u64,
    pub modified: u64,
}

/// What the sealed body holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub label: String,
    pub created: u64,
    pub modified: u64,
    pub items: Vec<ItemData>,
}

impl Drop for Body {
    fn drop(&mut self) {
        for item in &mut self.items {
            item.label.zeroize();
            item.content_type.zeroize();
            for (name, value) in std::mem::take(&mut item.attributes) {
                let (mut name, mut value) = (name, value);
                name.zeroize();
                value.zeroize();
            }
        }
        self.label.zeroize();
    }
}
