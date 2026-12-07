//! `org.freedesktop.Secret.Service` at `/org/freedesktop/secrets`.

use std::collections::{BTreeMap, HashMap};

use zbus::Connection;
use zbus::message::Header;
use zbus::object_server::{ObjectServer, SignalEmitter};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

use super::{
    Action, CollectionObject, OpenSession, ServiceError, SessionObject, Shared, WireSecret,
    collection_changed, lock, new_prompt, paths, sender, string,
};
use crate::session::{self, Output, SessionError};
use crate::store::Keyring;

#[derive(Debug)]
pub struct ServiceObject {
    shared: Shared,
}

impl ServiceObject {
    pub(crate) fn new(shared: Shared) -> Self {
        Self { shared }
    }

    /// The collections `objects` name, aliases resolved, in order, each
    /// once.
    fn collections_of(&self, objects: &[OwnedObjectPath]) -> Vec<String> {
        let state = lock(&self.shared);
        let mut names: Vec<String> = Vec::new();
        for object in objects {
            if let Some(name) = paths::parse(object.as_str()).and_then(|o| state.resolve(&o))
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        names
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "zbus hands method arguments over by value"
)]
#[zbus::interface(name = "org.freedesktop.Secret.Service")]
impl ServiceObject {
    async fn open_session(
        &self,
        algorithm: String,
        input: OwnedVariant,
        #[zbus(header)] header: Header<'_>,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<(OwnedVariant, OwnedObjectPath), ServiceError> {
        let owner = sender(&header)?;
        let peer: Vec<u8> = if algorithm == session::DH {
            Vec::<u8>::try_from(input)
                .map_err(|_| ServiceError::InvalidArgs("the input is not a public key".into()))?
        } else {
            Vec::new()
        };
        let (transport, output) = session::open(&algorithm, &peer).map_err(|err| match err {
            SessionError::NotSupported(_) => ServiceError::NotSupported(err.to_string()),
            other => ServiceError::InvalidArgs(other.to_string()),
        })?;
        let path = {
            let mut state = lock(&self.shared);
            let n = state.next_id();
            let path = paths::session(n);
            state
                .sessions
                .insert(path.to_string(), OpenSession { owner, transport });
            path
        };
        server
            .at(
                path.clone(),
                SessionObject::new(self.shared.clone(), path.clone()),
            )
            .await?;
        let output = match output {
            Output::Plain => Variant::from(""),
            Output::PublicKey(key) => Variant::from(key),
        };
        let output = OwnedVariant::try_from(output).map_err(ServiceError::failed)?;
        Ok((output, path))
    }

    async fn create_collection(
        &self,
        properties: HashMap<String, OwnedVariant>,
        alias: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath), ServiceError> {
        let owner = sender(&header)?;
        let label = properties
            .get("org.freedesktop.Secret.Collection.Label")
            .and_then(string)
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| "Keyring".to_owned());
        let alias = if alias.is_empty() {
            None
        } else if crate::store::valid_name(&alias) {
            Some(alias)
        } else {
            return Err(ServiceError::InvalidArgs(format!(
                "alias {alias:?} is not usable"
            )));
        };
        if let Some(name) = alias
            .as_deref()
            .and_then(|a| lock(&self.shared).store.alias(a).map(str::to_owned))
        {
            return Ok((paths::collection(&name), paths::none()));
        }
        let prompt = new_prompt(
            server,
            &self.shared,
            owner,
            Action::CreateCollection { label, alias },
        )
        .await?;
        Ok((paths::none(), prompt))
    }

    fn search_items(
        &self,
        attributes: HashMap<String, String>,
    ) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        let attributes: BTreeMap<String, String> = attributes.into_iter().collect();
        let state = lock(&self.shared);
        let (mut unlocked, mut locked) = (Vec::new(), Vec::new());
        for name in state.store.names() {
            let Some(keyring) = state.store.get(name) else {
                continue;
            };
            let found = keyring
                .search(&attributes)
                .into_iter()
                .map(|id| paths::item(name, id));
            if keyring.is_locked() {
                locked.extend(found);
            } else {
                unlocked.extend(found);
            }
        }
        (unlocked, locked)
    }

    async fn unlock(
        &self,
        objects: Vec<OwnedObjectPath>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<(Vec<OwnedObjectPath>, OwnedObjectPath), ServiceError> {
        let owner = sender(&header)?;
        let (unlocked, waiting, pending) = {
            let state = lock(&self.shared);
            let (mut unlocked, mut waiting, mut pending) = (Vec::new(), Vec::new(), Vec::new());
            for object in objects {
                let Some(name) = paths::parse(object.as_str()).and_then(|o| state.resolve(&o))
                else {
                    continue;
                };
                if state.store.get(&name).is_some_and(Keyring::is_locked) {
                    if !pending.contains(&name) {
                        pending.push(name);
                    }
                    waiting.push(object);
                } else {
                    unlocked.push(object);
                }
            }
            (unlocked, waiting, pending)
        };
        if pending.is_empty() {
            return Ok((unlocked, paths::none()));
        }
        let action = Action::Unlock {
            pending: pending.into(),
            objects: waiting,
        };
        let prompt = new_prompt(server, &self.shared, owner, action).await?;
        Ok((unlocked, prompt))
    }

    async fn lock(
        &self,
        objects: Vec<OwnedObjectPath>,
        #[zbus(connection)] conn: &Connection,
    ) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        let names = self.collections_of(&objects);
        let mut changed = Vec::new();
        {
            let mut state = lock(&self.shared);
            for name in &names {
                if let Some(keyring) = state.store.get_mut(name)
                    && !keyring.is_locked()
                {
                    keyring.lock();
                    changed.push(name.clone());
                }
            }
        }
        for name in &changed {
            collection_changed(conn, &self.shared, name).await;
        }
        let state = lock(&self.shared);
        let locked = objects
            .into_iter()
            .filter(|o| {
                paths::parse(o.as_str())
                    .and_then(|o| state.resolve(&o))
                    .is_some_and(|name| names.contains(&name))
            })
            .collect();
        (locked, paths::none())
    }

    fn get_secrets(
        &self,
        items: Vec<OwnedObjectPath>,
        session: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<HashMap<OwnedObjectPath, WireSecret>, ServiceError> {
        let owner = sender(&header)?;
        let state = lock(&self.shared);
        let transport = state.transport(session.as_str(), &owner)?;
        let mut secrets = HashMap::new();
        for path in items {
            let Some(paths::Object::Item(name, id)) = paths::parse(path.as_str()) else {
                continue;
            };
            let Some(item) = state.store.get(&name).and_then(|k| k.item(id)) else {
                continue;
            };
            let (parameters, value) = transport
                .encrypt(&item.secret.0)
                .map_err(ServiceError::failed)?;
            secrets.insert(
                path,
                WireSecret {
                    session: session.clone(),
                    parameters,
                    value,
                    content_type: item.content_type.clone(),
                },
            );
        }
        Ok(secrets)
    }

    fn read_alias(&self, name: String) -> OwnedObjectPath {
        lock(&self.shared)
            .store
            .alias(&name)
            .map_or_else(paths::none, paths::collection)
    }

    async fn set_alias(
        &self,
        name: String,
        collection: OwnedObjectPath,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), ServiceError> {
        if !crate::store::valid_name(&name) {
            return Err(ServiceError::InvalidArgs(format!(
                "alias {name:?} is not usable"
            )));
        }
        let target = if collection.as_str() == "/" {
            None
        } else {
            match paths::parse(collection.as_str()) {
                Some(paths::Object::Collection(target)) => Some(target),
                _ => return Err(ServiceError::NoSuchObject(collection.to_string())),
            }
        };
        let had = {
            let mut state = lock(&self.shared);
            let had = state.store.alias(&name).is_some();
            state
                .store
                .set_alias(&name, target.as_deref())
                .map_err(|err| match err {
                    crate::store::StoreError::NoSuch(n) => ServiceError::NoSuchObject(n),
                    other => ServiceError::failed(other),
                })?;
            had
        };
        if name != super::DEFAULT {
            let server = conn.object_server();
            if target.is_some() && !had {
                server
                    .at(
                        paths::alias(&name),
                        CollectionObject::alias(self.shared.clone(), &name),
                    )
                    .await?;
            } else if target.is_none() {
                server
                    .remove::<CollectionObject, _>(paths::alias(&name))
                    .await?;
            }
        }
        Ok(())
    }

    #[zbus(property)]
    fn collections(&self) -> Vec<OwnedObjectPath> {
        lock(&self.shared)
            .store
            .names()
            .map(paths::collection)
            .collect()
    }

    #[zbus(signal)]
    pub(crate) async fn collection_created(
        emitter: &SignalEmitter<'_>,
        collection: OwnedObjectPath,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub(crate) async fn collection_deleted(
        emitter: &SignalEmitter<'_>,
        collection: OwnedObjectPath,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub(crate) async fn collection_changed(
        emitter: &SignalEmitter<'_>,
        collection: OwnedObjectPath,
    ) -> zbus::Result<()>;
}
