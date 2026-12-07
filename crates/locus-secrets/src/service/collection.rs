//! `org.freedesktop.Secret.Collection` at each collection's path, and at
//! each alias's: an alias object stands for whatever the alias points to
//! when called, `NoSuchObject` while it points nowhere.

use std::collections::{BTreeMap, HashMap};

use zbus::Connection;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{OwnedObjectPath, OwnedVariant};

use super::{
    Action, Deferred, ItemObject, ServiceError, Shared, WireSecret, item_changed, lock, new_prompt,
    now, paths, sender, string, string_map,
};
use crate::store::NewItem;
use crate::store::format::SecretBytes;

#[derive(Debug)]
enum Target {
    Name(String),
    Alias(String),
}

#[derive(Debug)]
pub struct CollectionObject {
    shared: Shared,
    target: Target,
}

impl CollectionObject {
    pub(crate) fn named(shared: Shared, name: &str) -> Self {
        Self {
            shared,
            target: Target::Name(name.to_owned()),
        }
    }

    pub(crate) fn alias(shared: Shared, alias: &str) -> Self {
        Self {
            shared,
            target: Target::Alias(alias.to_owned()),
        }
    }

    fn name(&self) -> Result<String, ServiceError> {
        let state = lock(&self.shared);
        let name = match &self.target {
            Target::Name(name) => state.store.get(name).map(|_| name.clone()),
            Target::Alias(alias) => state.store.alias(alias).map(str::to_owned),
        };
        name.ok_or_else(|| ServiceError::NoSuchObject("no such collection".into()))
    }

    fn read<T>(
        &self,
        f: impl FnOnce(&crate::store::Keyring, &str) -> T,
    ) -> Result<T, ServiceError> {
        let name = self.name()?;
        let state = lock(&self.shared);
        let keyring = state
            .store
            .get(&name)
            .ok_or_else(|| ServiceError::NoSuchObject(name.clone()))?;
        Ok(f(keyring, &name))
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "zbus hands method arguments over by value"
)]
#[zbus::interface(name = "org.freedesktop.Secret.Collection")]
impl CollectionObject {
    fn delete(&self) -> Result<OwnedObjectPath, ServiceError> {
        let name = self.name()?;
        let (ids, aliases) = {
            let mut state = lock(&self.shared);
            let ids = state
                .store
                .get(&name)
                .map_or_else(Vec::new, crate::store::Keyring::ids);
            let aliases: Vec<String> = state
                .store
                .aliases()
                .filter(|(_, n)| *n == name)
                .map(|(a, _)| a.to_owned())
                .collect();
            state.store.delete(&name).map_err(ServiceError::failed)?;
            (ids, aliases)
        };
        lock(&self.shared).defer(Deferred::RemoveCollection { name, ids, aliases });
        Ok(paths::none())
    }

    fn search_items(
        &self,
        attributes: HashMap<String, String>,
    ) -> Result<Vec<OwnedObjectPath>, ServiceError> {
        let attributes: BTreeMap<String, String> = attributes.into_iter().collect();
        self.read(|keyring, name| {
            keyring
                .search(&attributes)
                .into_iter()
                .map(|id| paths::item(name, id))
                .collect()
        })
    }

    async fn create_item(
        &self,
        properties: HashMap<String, OwnedVariant>,
        secret: WireSecret,
        replace: bool,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath), ServiceError> {
        let owner = sender(&header)?;
        let mut secret = secret;
        let plain = {
            let state = lock(&self.shared);
            let transport = state.transport(secret.session.as_str(), &owner)?;
            transport
                .decrypt(&secret.parameters, &secret.value)
                .map_err(|err| ServiceError::InvalidArgs(err.to_string()))?
        };
        zeroize::Zeroize::zeroize(&mut secret.value);
        let item = NewItem {
            label: properties
                .get("org.freedesktop.Secret.Item.Label")
                .and_then(string)
                .unwrap_or_default(),
            attributes: properties
                .get("org.freedesktop.Secret.Item.Attributes")
                .and_then(string_map)
                .unwrap_or_default(),
            secret: SecretBytes::copy_of(&plain),
            content_type: if secret.content_type.is_empty() {
                "text/plain".to_owned()
            } else {
                secret.content_type.clone()
            },
        };
        drop(plain);
        let name = match self.name() {
            Ok(name) => name,
            Err(err) => {
                if matches!(&self.target, Target::Alias(a) if a == super::DEFAULT) {
                    let server = conn.object_server();
                    let prompt = new_prompt(
                        server,
                        &self.shared,
                        owner,
                        Action::CreateItem { item, replace },
                    )
                    .await?;
                    return Ok((paths::none(), prompt));
                }
                return Err(err);
            }
        };
        let (id, replaced) = {
            let mut state = lock(&self.shared);
            let keyring = state
                .store
                .get_mut(&name)
                .ok_or_else(|| ServiceError::NoSuchObject(name.clone()))?;
            let made = keyring
                .create_item(item, replace, now())
                .map_err(|err| ServiceError::keyring(&err))?;
            state.store.save(&name).map_err(ServiceError::failed)?;
            made
        };
        let path = paths::item(&name, id);
        let emitter = SignalEmitter::new(conn, paths::collection(&name))?;
        if replaced {
            item_changed(conn, &name, id).await;
            let _ = Self::item_changed(&emitter, path.clone()).await;
        } else {
            conn.object_server()
                .at(
                    path.clone(),
                    ItemObject::new(self.shared.clone(), &name, id),
                )
                .await?;
            let _ = Self::item_created(&emitter, path.clone()).await;
            if let Ok(iface) = conn
                .object_server()
                .interface::<_, Self>(paths::collection(&name))
                .await
            {
                let _ = iface
                    .get()
                    .await
                    .items_changed(iface.signal_emitter())
                    .await;
            }
        }
        Ok((path, paths::none()))
    }

    #[zbus(property)]
    fn items(&self) -> Result<Vec<OwnedObjectPath>, ServiceError> {
        self.read(|keyring, name| {
            keyring
                .ids()
                .into_iter()
                .map(|id| paths::item(name, id))
                .collect()
        })
    }

    /// While locked, the collection's name.
    #[zbus(property)]
    fn label(&self) -> Result<String, ServiceError> {
        self.read(|keyring, name| keyring.label().unwrap_or(name).to_owned())
    }

    #[zbus(property)]
    fn set_label(&mut self, label: String) -> Result<(), ServiceError> {
        let name = self.name()?;
        let mut state = lock(&self.shared);
        state
            .store
            .get_mut(&name)
            .ok_or_else(|| ServiceError::NoSuchObject(name.clone()))?
            .set_label(&label, now())
            .map_err(|err| ServiceError::keyring(&err))?;
        state.store.save(&name).map_err(ServiceError::failed)
    }

    #[zbus(property)]
    fn locked(&self) -> Result<bool, ServiceError> {
        self.read(|keyring, _| keyring.is_locked())
    }

    /// `0` while locked.
    #[zbus(property)]
    fn created(&self) -> Result<u64, ServiceError> {
        self.read(|keyring, _| keyring.times().map_or(0, |t| t.0))
    }

    /// `0` while locked.
    #[zbus(property)]
    fn modified(&self) -> Result<u64, ServiceError> {
        self.read(|keyring, _| keyring.times().map_or(0, |t| t.1))
    }

    #[zbus(signal)]
    pub(crate) async fn item_created(
        emitter: &SignalEmitter<'_>,
        item: OwnedObjectPath,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub(crate) async fn item_deleted(
        emitter: &SignalEmitter<'_>,
        item: OwnedObjectPath,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub(crate) async fn item_changed(
        emitter: &SignalEmitter<'_>,
        item: OwnedObjectPath,
    ) -> zbus::Result<()>;
}
