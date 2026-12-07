//! One collection in memory. Locked, only the clear index is known: item
//! ids and attribute hashes, enough to tell which items a search matches.
//! Unlocked, it also holds the derived key and the opened body; locking
//! drops both, and their buffers are wiped.

use std::collections::BTreeMap;

use zeroize::Zeroizing;

use super::crypto::{self, AttributeHash, CryptoError, KdfParams, Key};
use super::format::{Body, File, FormatError, Header, IndexEntry, ItemData, SecretBytes};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyringError {
    #[error("wrong password")]
    WrongPassword,
    #[error("the keyring is locked")]
    Locked,
    #[error("no such item")]
    NoItem,
    #[error(transparent)]
    Format(#[from] FormatError),
    #[error(transparent)]
    Crypto(CryptoError),
}

impl From<CryptoError> for KeyringError {
    fn from(err: CryptoError) -> Self {
        Self::Crypto(err)
    }
}

/// What a new item is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewItem {
    pub label: String,
    pub attributes: BTreeMap<String, String>,
    pub secret: SecretBytes,
    pub content_type: String,
}

struct Unlocked {
    key: Key,
    body: Body,
}

impl std::fmt::Debug for Unlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unlocked")
            .field("items", &self.body.items.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Keyring {
    header: Header,
    index: Vec<IndexEntry>,
    /// The file as last read or written: what a locked keyring is.
    file: Option<File>,
    unlocked: Option<Unlocked>,
}

impl Keyring {
    /// A new, unlocked keyring with fresh salts.
    ///
    /// # Errors
    ///
    /// When the key cannot be derived or the random source fails.
    pub fn create(
        label: &str,
        password: &[u8],
        params: KdfParams,
        now: u64,
    ) -> Result<Self, KeyringError> {
        let header = Header {
            params,
            salt: crypto::random()?,
            hash_salt: crypto::random()?,
        };
        let key = crypto::derive(password, &header.salt, params)?;
        Ok(Self {
            header,
            index: Vec::new(),
            file: None,
            unlocked: Some(Unlocked {
                key,
                body: Body {
                    label: label.to_owned(),
                    created: now,
                    modified: now,
                    items: Vec::new(),
                },
            }),
        })
    }

    /// A locked keyring from its file.
    ///
    /// # Errors
    ///
    /// [`KeyringError::Format`] when the bytes are not a keyring file.
    pub fn decode(bytes: &[u8]) -> Result<Self, KeyringError> {
        let file = File::decode(bytes)?;
        Ok(Self {
            header: file.header.clone(),
            index: file.index.clone(),
            file: Some(file),
            unlocked: None,
        })
    }

    #[must_use]
    pub fn params(&self) -> KdfParams {
        self.header.params
    }

    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.unlocked.is_none()
    }

    /// Derives the key from `password` and opens the body. The derivation
    /// is the slow part; [`Keyring::derive`] and [`Keyring::unlock_with`]
    /// split it off so it can run on another thread.
    ///
    /// # Errors
    ///
    /// [`KeyringError::WrongPassword`] when the body does not open.
    pub fn unlock(&mut self, password: &[u8]) -> Result<(), KeyringError> {
        let key = Self::derive(&self.header, password)?;
        self.unlock_with(key)
    }

    /// # Errors
    ///
    /// When Argon2 refuses the header's costs.
    pub fn derive(header: &Header, password: &[u8]) -> Result<Key, KeyringError> {
        Ok(crypto::derive(password, &header.salt, header.params)?)
    }

    #[must_use]
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// # Errors
    ///
    /// [`KeyringError::WrongPassword`] when the body does not open with
    /// `key`, [`KeyringError::Format`] when it opens but is not a body or
    /// disagrees with the index.
    pub fn unlock_with(&mut self, key: Key) -> Result<(), KeyringError> {
        if self.unlocked.is_some() {
            return Ok(());
        }
        let Some(file) = &self.file else {
            return Err(KeyringError::Locked);
        };
        let plain = crypto::open(&key, &file.nonce, &file.associated(), &file.sealed)
            .map_err(|_| KeyringError::WrongPassword)?;
        let body: Body = serde_json::from_slice(&plain)
            .map_err(|err| FormatError::Corrupt(format!("the body: {err}")))?;
        let mut ids: Vec<u32> = body.items.iter().map(|i| i.id).collect();
        let mut listed: Vec<u32> = self.index.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        listed.sort_unstable();
        if ids != listed {
            return Err(FormatError::Corrupt("the index and the body disagree".into()).into());
        }
        self.unlocked = Some(Unlocked { key, body });
        Ok(())
    }

    /// Seals the opened body, then drops it and the key.
    pub fn lock(&mut self) {
        if self.unlocked.is_some()
            && let Err(err) = self.encode()
        {
            tracing::warn!(%err, "sealing the keyring before locking it");
        }
        self.unlocked = None;
    }

    /// The file bytes: sealed with a fresh nonce while unlocked, the last
    /// sealed file while locked.
    ///
    /// # Errors
    ///
    /// [`KeyringError::Locked`] for a locked keyring never sealed.
    pub fn encode(&mut self) -> Result<Vec<u8>, KeyringError> {
        let Some(unlocked) = &self.unlocked else {
            return self
                .file
                .as_ref()
                .map(File::encode)
                .ok_or(KeyringError::Locked);
        };
        let plain = to_json(&unlocked.body)?;
        let mut file = File {
            header: self.header.clone(),
            nonce: crypto::random()?,
            index: self.index.clone(),
            sealed: Vec::new(),
        };
        file.sealed = crypto::seal(&unlocked.key, &file.nonce, &file.associated(), &plain)?;
        let bytes = file.encode();
        self.file = Some(file);
        Ok(bytes)
    }

    /// The collection's label; `None` while locked.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        self.unlocked.as_ref().map(|u| u.body.label.as_str())
    }

    /// `(created, modified)`; `None` while locked.
    #[must_use]
    pub fn times(&self) -> Option<(u64, u64)> {
        self.unlocked
            .as_ref()
            .map(|u| (u.body.created, u.body.modified))
    }

    /// # Errors
    ///
    /// [`KeyringError::Locked`] while locked.
    pub fn set_label(&mut self, label: &str, now: u64) -> Result<(), KeyringError> {
        let body = self.body_mut()?;
        label.clone_into(&mut body.label);
        body.modified = now;
        Ok(())
    }

    /// Every item's id, locked or not.
    #[must_use]
    pub fn ids(&self) -> Vec<u32> {
        self.index.iter().map(|e| e.id).collect()
    }

    /// The items whose attributes include every one of `attributes`;
    /// while locked, by their hashes.
    #[must_use]
    pub fn search(&self, attributes: &BTreeMap<String, String>) -> Vec<u32> {
        if let Some(unlocked) = &self.unlocked {
            return unlocked
                .body
                .items
                .iter()
                .filter(|item| {
                    attributes
                        .iter()
                        .all(|(name, value)| item.attributes.get(name) == Some(value))
                })
                .map(|item| item.id)
                .collect();
        }
        let wanted: Vec<AttributeHash> = attributes
            .iter()
            .map(|(name, value)| crypto::attribute_hash(&self.header.hash_salt, name, value))
            .collect();
        self.index
            .iter()
            .filter(|entry| wanted.iter().all(|hash| entry.hashes.contains(hash)))
            .map(|entry| entry.id)
            .collect()
    }

    /// An unlocked item.
    #[must_use]
    pub fn item(&self, id: u32) -> Option<&ItemData> {
        self.unlocked
            .as_ref()?
            .body
            .items
            .iter()
            .find(|item| item.id == id)
    }

    #[must_use]
    pub fn contains(&self, id: u32) -> bool {
        self.index.iter().any(|e| e.id == id)
    }

    /// Adds `item`, or with `replace` overwrites the item with exactly
    /// the same attributes. Returns its id and whether it replaced one.
    ///
    /// # Errors
    ///
    /// [`KeyringError::Locked`] while locked.
    pub fn create_item(
        &mut self,
        item: NewItem,
        replace: bool,
        now: u64,
    ) -> Result<(u32, bool), KeyringError> {
        let hash_salt = self.header.hash_salt;
        let next = self.index.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        let body = self.body_mut()?;
        let existing = replace
            .then(|| {
                body.items
                    .iter_mut()
                    .find(|i| i.attributes == item.attributes)
            })
            .flatten();
        let (id, replaced) = if let Some(existing) = existing {
            existing.label = item.label;
            existing.secret = item.secret;
            existing.content_type = item.content_type;
            existing.modified = now;
            (existing.id, true)
        } else {
            body.items.push(ItemData {
                id: next,
                label: item.label,
                attributes: item.attributes.clone(),
                secret: item.secret,
                content_type: item.content_type,
                created: now,
                modified: now,
            });
            (next, false)
        };
        body.modified = now;
        if !replaced {
            self.index.push(IndexEntry {
                id,
                hashes: hashes(&hash_salt, &item.attributes),
            });
        }
        Ok((id, replaced))
    }

    /// # Errors
    ///
    /// [`KeyringError::Locked`] while locked, [`KeyringError::NoItem`].
    pub fn delete_item(&mut self, id: u32, now: u64) -> Result<(), KeyringError> {
        let body = self.body_mut()?;
        let at = body
            .items
            .iter()
            .position(|i| i.id == id)
            .ok_or(KeyringError::NoItem)?;
        body.items.remove(at);
        body.modified = now;
        self.index.retain(|e| e.id != id);
        Ok(())
    }

    /// # Errors
    ///
    /// [`KeyringError::Locked`] while locked, [`KeyringError::NoItem`].
    pub fn update_item(
        &mut self,
        id: u32,
        now: u64,
        change: impl FnOnce(&mut ItemData),
    ) -> Result<(), KeyringError> {
        let hash_salt = self.header.hash_salt;
        let body = self.body_mut()?;
        let item = body
            .items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or(KeyringError::NoItem)?;
        change(item);
        item.modified = now;
        let fresh = hashes(&hash_salt, &item.attributes);
        body.modified = now;
        if let Some(entry) = self.index.iter_mut().find(|e| e.id == id) {
            entry.hashes = fresh;
        }
        Ok(())
    }

    fn body_mut(&mut self) -> Result<&mut Body, KeyringError> {
        self.unlocked
            .as_mut()
            .map(|u| &mut u.body)
            .ok_or(KeyringError::Locked)
    }
}

fn hashes(
    salt: &[u8; crypto::HASH_SALT_LEN],
    attributes: &BTreeMap<String, String>,
) -> Vec<AttributeHash> {
    attributes
        .iter()
        .map(|(name, value)| crypto::attribute_hash(salt, name, value))
        .collect()
}

/// The body's JSON in a buffer sized up front, so no reallocation leaves
/// a copy of a secret behind.
fn to_json(body: &Body) -> Result<Zeroizing<Vec<u8>>, KeyringError> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, body).map_err(|err| FormatError::Corrupt(err.to_string()))?;
    let mut out = Zeroizing::new(Vec::with_capacity(count.0));
    serde_json::to_writer(&mut *out, body).map_err(|err| FormatError::Corrupt(err.to_string()))?;
    Ok(out)
}
