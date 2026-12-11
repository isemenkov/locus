//! `org.freedesktop.Secret.Item` at each item's path. While its
//! collection is locked an item has no label, attributes or times, and
//! its secret is refused with `IsLocked`.

use std::collections::HashMap;

use zbus::Connection;
use zbus::OwnedObjectPath;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

use super::{
    CollectionObject, Deferred, ServiceError, Shared, WireSecret, lock, now, paths, sender,
};
use crate::store::KeyringError;
use crate::store::format::{ItemData, SecretBytes};

#[derive(Debug)]
pub struct ItemObject {
    shared: Shared,
    collection: String,
    id: u32,
}

impl ItemObject {
    pub(crate) fn new(shared: Shared, collection: &str, id: u32) -> Self {
        Self {
            shared,
            collection: collection.to_owned(),
            id,
        }
    }

    /// `f` on the unlocked item; `default` while locked.
    fn read<T>(&self, default: T, f: impl FnOnce(&ItemData) -> T) -> Result<T, ServiceError> {
        let state = lock(&self.shared);
        let keyring = state
            .store
            .get(&self.collection)
            .filter(|k| k.contains(self.id))
            .ok_or_else(|| ServiceError::NoSuchObject("no such item".into()))?;
        Ok(keyring.item(self.id).map_or(default, f))
    }

    fn update(&self, change: impl FnOnce(&mut ItemData)) -> Result<(), ServiceError> {
        let mut state = lock(&self.shared);
        state
            .store
            .get_mut(&self.collection)
            .ok_or_else(|| ServiceError::NoSuchObject("no such item".into()))?
            .update_item(self.id, now(), change)
            .map_err(|err| ServiceError::keyring(&err))?;
        state
            .store
            .save(&self.collection)
            .map_err(ServiceError::failed)
    }

    async fn announce(&self, conn: &Connection) {
        if let Ok(emitter) = SignalEmitter::new(conn, paths::collection(&self.collection)) {
            let _ =
                CollectionObject::item_changed(&emitter, paths::item(&self.collection, self.id))
                    .await;
        }
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "zbus hands method arguments over by value"
)]
#[zbus::interface(name = "org.freedesktop.Secret.Item")]
impl ItemObject {
    fn delete(&self) -> Result<OwnedObjectPath, ServiceError> {
        {
            let mut state = lock(&self.shared);
            state
                .store
                .get_mut(&self.collection)
                .ok_or_else(|| ServiceError::NoSuchObject("no such item".into()))?
                .delete_item(self.id, now())
                .map_err(|err| ServiceError::keyring(&err))?;
            state
                .store
                .save(&self.collection)
                .map_err(ServiceError::failed)?;
        }
        lock(&self.shared).defer(Deferred::RemoveItem(self.collection.clone(), self.id));
        Ok(paths::none())
    }

    fn get_secret(
        &self,
        session: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
        // A bare struct would become the whole body, `oayays`, not one argument.
    ) -> Result<(WireSecret,), ServiceError> {
        let owner = sender(&header)?;
        let state = lock(&self.shared);
        let transport = state.transport(session.as_str(), &owner)?;
        let keyring = state
            .store
            .get(&self.collection)
            .filter(|k| k.contains(self.id))
            .ok_or_else(|| ServiceError::NoSuchObject("no such item".into()))?;
        let item = keyring
            .item(self.id)
            .ok_or_else(|| ServiceError::keyring(&KeyringError::Locked))?;
        let (parameters, value) = transport
            .encrypt(&item.secret.0)
            .map_err(ServiceError::failed)?;
        Ok((WireSecret {
            session,
            parameters,
            value,
            content_type: item.content_type.clone(),
        },))
    }

    async fn set_secret(
        &self,
        secret: WireSecret,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), ServiceError> {
        let owner = sender(&header)?;
        let mut secret = secret;
        let plain = {
            let state = lock(&self.shared);
            state
                .transport(secret.session.as_str(), &owner)?
                .decrypt(&secret.parameters, &secret.value)
                .map_err(|err| ServiceError::InvalidArgs(err.to_string()))?
        };
        zeroize::Zeroize::zeroize(&mut secret.value);
        let content_type = secret.content_type.clone();
        self.update(|item| {
            item.secret = SecretBytes::copy_of(&plain);
            if !content_type.is_empty() {
                item.content_type = content_type;
            }
        })?;
        self.announce(conn).await;
        Ok(())
    }

    #[zbus(property)]
    fn locked(&self) -> Result<bool, ServiceError> {
        self.read(true, |_| false)
    }

    #[zbus(property)]
    fn attributes(&self) -> Result<HashMap<String, String>, ServiceError> {
        self.read(HashMap::new(), |item| {
            item.attributes
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
    }

    #[zbus(property)]
    fn set_attributes(&mut self, attributes: HashMap<String, String>) -> Result<(), ServiceError> {
        self.update(|item| item.attributes = attributes.into_iter().collect())
    }

    #[zbus(property)]
    fn label(&self) -> Result<String, ServiceError> {
        self.read(String::new(), |item| item.label.clone())
    }

    #[zbus(property)]
    fn set_label(&mut self, label: String) -> Result<(), ServiceError> {
        self.update(|item| item.label = label)
    }

    #[zbus(property)]
    fn created(&self) -> Result<u64, ServiceError> {
        self.read(0, |item| item.created)
    }

    #[zbus(property)]
    fn modified(&self) -> Result<u64, ServiceError> {
        self.read(0, |item| item.modified)
    }
}
