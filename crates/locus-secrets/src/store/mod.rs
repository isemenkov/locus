//! The keyrings on disk: one `<name>.keyring` file per collection and
//! `aliases.json` (`{"default": "login"}`) in one directory. A file that
//! does not decode is kept as broken: never overwritten, and any write to
//! its name is refused naming the file.

pub mod crypto;
pub mod format;
pub mod fs;
pub mod keyring;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

pub use crypto::KdfParams;
pub use keyring::{Keyring, KeyringError, NewItem};

const SUFFIX: &str = ".keyring";
const ALIASES: &str = "aliases.json";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
    #[error("{} could not be read ({reason}); it is left untouched", path.display())]
    Broken { path: PathBuf, reason: String },
    #[error("a keyring named {0:?} exists")]
    Exists(String),
    #[error("no keyring named {0:?}")]
    NoSuch(String),
    #[error(transparent)]
    Keyring(#[from] KeyringError),
}

impl StoreError {
    fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// Whether `name` can name a keyring: it becomes a file name and part of
/// a D-Bus object path.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    params: KdfParams,
    keyrings: BTreeMap<String, Keyring>,
    broken: BTreeMap<String, String>,
    aliases: BTreeMap<String, String>,
}

impl Store {
    /// Reads every keyring in `dir`, creating it when missing. New
    /// keyrings use `params`.
    ///
    /// # Errors
    ///
    /// When the directory cannot be created or listed.
    pub fn open(dir: &Path, params: KdfParams) -> Result<Self, StoreError> {
        fs::ensure_dir(dir)
            .map_err(|err| StoreError::io(format!("creating {}", dir.display()), err))?;
        let mut store = Self {
            dir: dir.to_owned(),
            params,
            keyrings: BTreeMap::new(),
            broken: BTreeMap::new(),
            aliases: BTreeMap::new(),
        };
        let entries = std::fs::read_dir(dir)
            .map_err(|err| StoreError::io(format!("listing {}", dir.display()), err))?;
        for entry in entries.flatten() {
            let file = entry.file_name();
            let Some(name) = file.to_str().and_then(|f| f.strip_suffix(SUFFIX)) else {
                continue;
            };
            if !valid_name(name) {
                warn!(file = %entry.path().display(), "keyring file name not usable; ignored");
                continue;
            }
            let read = std::fs::read(entry.path())
                .map_err(|err| err.to_string())
                .and_then(|bytes| Keyring::decode(&bytes).map_err(|err| err.to_string()));
            match read {
                Ok(keyring) => {
                    store.keyrings.insert(name.to_owned(), keyring);
                }
                Err(reason) => {
                    warn!(
                        code = "secrets_keyring_broken",
                        file = %entry.path().display(),
                        %reason,
                        "keyring file not readable; left untouched"
                    );
                    store.broken.insert(name.to_owned(), reason);
                }
            }
        }
        store.aliases = store.read_aliases();
        Ok(store)
    }

    fn read_aliases(&self) -> BTreeMap<String, String> {
        let path = self.dir.join(ALIASES);
        let Ok(bytes) = std::fs::read(&path) else {
            return BTreeMap::new();
        };
        match serde_json::from_slice::<BTreeMap<String, String>>(&bytes) {
            Ok(aliases) => aliases
                .into_iter()
                .filter(|(alias, name)| valid_name(alias) && self.keyrings.contains_key(name))
                .collect(),
            Err(err) => {
                warn!(file = %path.display(), %err, "keyring aliases not readable; none used");
                BTreeMap::new()
            }
        }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[must_use]
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}{SUFFIX}"))
    }

    #[must_use]
    pub fn params(&self) -> KdfParams {
        self.params
    }

    /// The keyrings that opened, by name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.keyrings.keys().map(String::as_str)
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Keyring> {
        self.keyrings.get(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Keyring> {
        self.keyrings.get_mut(name)
    }

    #[must_use]
    pub fn alias(&self, alias: &str) -> Option<&str> {
        self.aliases.get(alias).map(String::as_str)
    }

    pub fn aliases(&self) -> impl Iterator<Item = (&str, &str)> {
        self.aliases.iter().map(|(a, n)| (a.as_str(), n.as_str()))
    }

    /// Points `alias` at `name`, or removes it with `None`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NoSuch`] for an unknown keyring, or a failed write.
    pub fn set_alias(&mut self, alias: &str, name: Option<&str>) -> Result<(), StoreError> {
        match name {
            Some(name) if !self.keyrings.contains_key(name) => {
                return Err(StoreError::NoSuch(name.to_owned()));
            }
            Some(name) => {
                self.aliases.insert(alias.to_owned(), name.to_owned());
            }
            None => {
                self.aliases.remove(alias);
            }
        }
        self.write_aliases()
    }

    fn write_aliases(&self) -> Result<(), StoreError> {
        let path = self.dir.join(ALIASES);
        let bytes = serde_json::to_vec_pretty(&self.aliases)
            .map_err(|err| StoreError::io("encoding the aliases", io::Error::other(err)))?;
        fs::write_atomic(&path, &bytes)
            .map_err(|err| StoreError::io(format!("writing {}", path.display()), err))
    }

    /// An unused keyring name made from `label`.
    #[must_use]
    pub fn fresh_name(&self, label: &str) -> String {
        let base: String = label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .take(48)
            .collect();
        let base = base.trim_matches('_');
        let base = if base.is_empty() { "keyring" } else { base }.to_owned();
        let taken = |name: &str| self.keyrings.contains_key(name) || self.broken.contains_key(name);
        if !taken(&base) {
            return base;
        }
        (2..=self.keyrings.len() + self.broken.len() + 2)
            .map(|n| format!("{base}_{n}"))
            .find(|name| !taken(name))
            .unwrap_or(base)
    }

    /// Creates and writes an unlocked keyring.
    ///
    /// # Errors
    ///
    /// [`StoreError::Exists`] or [`StoreError::Broken`] when the name is
    /// taken, or a failed write.
    pub fn create(
        &mut self,
        name: &str,
        label: &str,
        password: &[u8],
        now: u64,
    ) -> Result<(), StoreError> {
        self.writable(name)?;
        let keyring = Keyring::create(label, password, self.params, now)?;
        self.add(name, keyring)
    }

    /// Adds a keyring made elsewhere (its key derived off the bus
    /// thread) and writes it.
    ///
    /// # Errors
    ///
    /// As [`Store::create`].
    pub fn add(&mut self, name: &str, keyring: Keyring) -> Result<(), StoreError> {
        self.writable(name)?;
        if self.keyrings.contains_key(name) || !valid_name(name) {
            return Err(StoreError::Exists(name.to_owned()));
        }
        self.keyrings.insert(name.to_owned(), keyring);
        if let Err(err) = self.save(name) {
            self.keyrings.remove(name);
            return Err(err);
        }
        Ok(())
    }

    fn writable(&self, name: &str) -> Result<(), StoreError> {
        match self.broken.get(name) {
            Some(reason) => Err(StoreError::Broken {
                path: self.path(name),
                reason: reason.clone(),
            }),
            None => Ok(()),
        }
    }

    /// Writes an unlocked keyring's file.
    ///
    /// # Errors
    ///
    /// [`StoreError::Broken`], [`StoreError::NoSuch`], a locked keyring,
    /// or a failed write.
    pub fn save(&mut self, name: &str) -> Result<(), StoreError> {
        self.writable(name)?;
        let path = self.path(name);
        let keyring = self
            .keyrings
            .get_mut(name)
            .ok_or_else(|| StoreError::NoSuch(name.to_owned()))?;
        let bytes = keyring.encode()?;
        fs::write_atomic(&path, &bytes)
            .map_err(|err| StoreError::io(format!("writing {}", path.display()), err))
    }

    /// Removes a keyring, its file and the aliases naming it.
    ///
    /// # Errors
    ///
    /// [`StoreError::NoSuch`], or a failed removal.
    pub fn delete(&mut self, name: &str) -> Result<(), StoreError> {
        if !self.keyrings.contains_key(name) {
            return Err(StoreError::NoSuch(name.to_owned()));
        }
        let path = self.path(name);
        std::fs::remove_file(&path)
            .map_err(|err| StoreError::io(format!("removing {}", path.display()), err))?;
        self.keyrings.remove(name);
        let before = self.aliases.len();
        self.aliases.retain(|_, n| n != name);
        if self.aliases.len() != before {
            self.write_aliases()?;
        }
        Ok(())
    }

    /// Locks every keyring; returns the names that were unlocked.
    pub fn lock_all(&mut self) -> Vec<String> {
        let mut locked = Vec::new();
        for (name, keyring) in &mut self.keyrings {
            if !keyring.is_locked() {
                keyring.lock();
                locked.push(name.clone());
            }
        }
        locked
    }
}
