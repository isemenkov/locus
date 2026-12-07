//! `org.freedesktop.secrets` on the session bus, on a thread of its own
//! running zbus's runtime.
//!
//! At start the thread decides whether to serve at all: an owner of the
//! name already runs (`secrets_service_exists`), or in `Auto` mode D-Bus
//! can start another provider (`secrets_service_activatable`); either way
//! it gives way. Otherwise it serves the objects and asks for the name
//! with `DoNotQueue`; `Exists` there means the same as an owner.
//!
//! Every object shares one [`State`] behind a mutex, never held across an
//! `await`. Cards go to the prompt UI as [`UiEvent`]s; the UI answers
//! with [`Answer`]s, which this thread handles in order. Deriving a key
//! (Argon2, about 0.3 s) runs on a short-lived thread of its own, so
//! method calls are served meanwhile. Sessions and prompts of a peer
//! that leaves the bus are closed and dismissed.

mod collection;
mod item;
pub mod paths;
mod prompt;
mod root;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_lite::{StreamExt, future};
use locus_config::SecretsMode;
use locus_prompt::secret::Secret;
use tracing::{debug, info, warn};
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, names::BusName};
use zbus::{OwnedObjectPath, Variant};

use crate::caller;
use crate::error::SecretsError;
use crate::prompts::{Caller, CardId, Kind, Verdict};
use crate::session::Transport;
use crate::store::{KdfParams, Keyring, KeyringError, NewItem, Store};

pub use collection::CollectionObject;
pub use item::ItemObject;
pub(crate) use prompt::new_prompt;
pub use prompt::{PromptObject, SessionObject};
pub use root::ServiceObject;

pub const NAME: &str = "org.freedesktop.secrets";
/// The alias whose object always exists, so a client can create into it.
pub const DEFAULT: &str = "default";
/// The collection `default` points to when the service creates it.
pub const LOGIN: &str = "login";

const METHOD_TIMEOUT: Duration = Duration::from_secs(25);
const START_LIMIT: Duration = Duration::from_secs(10);
const STOP_LIMIT: Duration = Duration::from_secs(2);

/// What the D-Bus thread asks of the prompt UI.
#[derive(Debug)]
pub enum UiEvent {
    Begin {
        id: CardId,
        kind: Kind,
        caller: Caller,
    },
    Verdict {
        id: CardId,
        verdict: Verdict,
    },
    /// The prompt was dismissed or its caller left: the card goes.
    End {
        id: CardId,
    },
}

/// What the prompt UI tells the D-Bus thread.
#[derive(Debug)]
pub enum Answer {
    Password {
        id: CardId,
        password: Secret,
    },
    /// The card is gone without a password.
    Dismissed {
        id: CardId,
    },
    /// A screen locker locked the session.
    SessionLocked,
}

pub type UiSink = Box<dyn Fn(UiEvent) + Send>;

#[derive(Clone, Debug)]
pub struct Options {
    pub mode: SecretsMode,
    /// Where the keyring files live.
    pub dir: PathBuf,
    /// Argon2 costs of keyrings created from now on.
    pub kdf: KdfParams,
}

/// A secret as the API passes it: `(oayays)`.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, zbus::zvariant::Type)]
pub struct WireSecret {
    pub session: OwnedObjectPath,
    pub parameters: Vec<u8>,
    pub value: Vec<u8>,
    pub content_type: String,
}

/// The errors the API defines, and the bus's own.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop")]
pub enum ServiceError {
    #[zbus(error)]
    ZBus(zbus::Error),
    #[zbus(name = "Secret.Error.IsLocked")]
    IsLocked(String),
    #[zbus(name = "Secret.Error.NoSession")]
    NoSession(String),
    #[zbus(name = "Secret.Error.NoSuchObject")]
    NoSuchObject(String),
    #[zbus(name = "DBus.Error.NotSupported")]
    NotSupported(String),
    #[zbus(name = "DBus.Error.AccessDenied")]
    AccessDenied(String),
    #[zbus(name = "DBus.Error.InvalidArgs")]
    InvalidArgs(String),
    #[zbus(name = "DBus.Error.Failed")]
    Failed(String),
}

impl ServiceError {
    fn failed(err: impl std::fmt::Display) -> Self {
        Self::Failed(err.to_string())
    }

    fn keyring(err: &KeyringError) -> Self {
        match err {
            KeyringError::Locked => Self::IsLocked("the collection is locked".into()),
            KeyringError::NoItem => Self::NoSuchObject("no such item".into()),
            other => Self::failed(other),
        }
    }
}

pub(crate) struct OpenSession {
    pub(crate) owner: String,
    pub(crate) transport: Transport,
}

/// What a prompt does once the user answers.
pub(crate) enum Action {
    /// Unlocks these collections in turn; reports `objects` unlocked.
    Unlock {
        pending: VecDeque<String>,
        objects: Vec<OwnedObjectPath>,
    },
    CreateCollection {
        label: String,
        alias: Option<String>,
    },
    /// Creates `login` as the default, then this item in it.
    CreateItem { item: NewItem, replace: bool },
}

pub(crate) struct Pending {
    pub(crate) owner: String,
    pub(crate) action: Action,
    pub(crate) card: Option<CardId>,
    /// Who asked, once `Prompt` was called.
    pub(crate) caller: Caller,
}

/// Work a method cannot do itself, such as removing its own object; the
/// serve loop runs it after the reply.
#[derive(Debug)]
pub(crate) enum Deferred {
    RemoveItem(String, u32),
    RemoveCollection {
        name: String,
        ids: Vec<u32>,
        aliases: Vec<String>,
    },
    RemoveSession(OwnedObjectPath),
    Dismissed(u64),
}

pub(crate) struct State {
    pub(crate) store: Store,
    pub(crate) sessions: HashMap<String, OpenSession>,
    pub(crate) prompts: HashMap<u64, Pending>,
    /// Shown or queued cards, to their prompt.
    pub(crate) cards: HashMap<CardId, u64>,
    next: u64,
    ui: UiSink,
    deferred: async_channel::Sender<Deferred>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("sessions", &self.sessions.len())
            .field("prompts", &self.prompts.len())
            .finish_non_exhaustive()
    }
}

impl State {
    pub(crate) fn defer(&self, work: Deferred) {
        if self.deferred.try_send(work).is_err() {
            debug!("the serve loop is gone; deferred work dropped");
        }
    }

    pub(crate) fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub(crate) fn ui(&self, event: UiEvent) {
        (self.ui)(event);
    }

    /// The transport of `session`, if `owner` opened it.
    pub(crate) fn transport(&self, session: &str, owner: &str) -> Result<&Transport, ServiceError> {
        self.sessions
            .get(session)
            .filter(|s| s.owner == owner)
            .map(|s| &s.transport)
            .ok_or_else(|| ServiceError::NoSession(format!("no session {session}")))
    }

    /// The collection `path` stands for, aliases resolved.
    pub(crate) fn resolve(&self, object: &paths::Object) -> Option<String> {
        match object {
            paths::Object::Collection(name) | paths::Object::Item(name, _) => {
                self.store.get(name).map(|_| name.clone())
            }
            paths::Object::Alias(alias) => self.store.alias(alias).map(str::to_owned),
        }
    }
}

pub(crate) type Shared = Arc<Mutex<State>>;

/// The calling connection's unique name.
pub(crate) fn sender(header: &zbus::message::Header<'_>) -> Result<String, ServiceError> {
    header
        .sender()
        .map(ToString::to_string)
        .ok_or_else(|| ServiceError::AccessDenied("a call without a sender".into()))
}

pub(crate) fn string(value: &zbus::OwnedVariant) -> Option<String> {
    String::try_from(value.try_clone().ok()?).ok()
}

pub(crate) fn string_map(
    value: &zbus::OwnedVariant,
) -> Option<std::collections::BTreeMap<String, String>> {
    HashMap::<String, String>::try_from(value.try_clone().ok()?)
        .ok()
        .map(|map| map.into_iter().collect())
}

pub(crate) fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Runs `work` on a thread of its own; `None` when it panicked.
pub(crate) async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = async_channel::bounded(1);
    let spawned = std::thread::Builder::new()
        .name("locus-secrets-kdf".into())
        .spawn(move || {
            let _ = tx.send_blocking(work());
        });
    if spawned.is_err() {
        return None;
    }
    rx.recv().await.ok()
}

/// The running service; dropping it stops the thread, waiting at most
/// 2 s.
#[derive(Debug)]
pub struct ServiceThread {
    stop: async_channel::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl ServiceThread {
    /// Connects to `address` (the session bus when `None`), decides
    /// whether to serve, and returns once the name is owned.
    ///
    /// # Errors
    ///
    /// [`SecretsError::ServiceExists`] or
    /// [`SecretsError::ServiceActivatable`] when it gives way,
    /// [`SecretsError::NoBus`] without a session bus, others for the
    /// store or the bus.
    pub fn start(
        address: Option<String>,
        options: Options,
        ui: UiSink,
        answers: async_channel::Receiver<Answer>,
    ) -> Result<Self, SecretsError> {
        let (ready, started) = mpsc::channel();
        let (stop, stopped) = async_channel::bounded(1);
        let thread = std::thread::Builder::new()
            .name("locus-secrets-dbus".into())
            .spawn(move || {
                zbus::block_on(serve(address, options, ui, answers, &ready, &stopped));
            })
            .map_err(|err| SecretsError::io("starting the D-Bus thread", err))?;
        let mut service = Self {
            stop,
            thread: Some(thread),
        };
        match started.recv_timeout(START_LIMIT) {
            Ok(Ok(())) => Ok(service),
            Ok(Err(err)) => {
                service.thread.take();
                Err(err)
            }
            Err(_) => Err(SecretsError::Dbus(
                "the session bus did not answer within 10 s".into(),
            )),
        }
    }
}

impl Drop for ServiceThread {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = Instant::now() + STOP_LIMIT;
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                warn!("the D-Bus thread did not stop within 2 s");
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = thread.join();
    }
}

async fn connect(address: Option<&str>) -> Result<Connection, SecretsError> {
    let builder = match address {
        Some(address) => zbus::connection::Builder::address(address),
        None => zbus::connection::Builder::session(),
    };
    builder
        .method_timeout(METHOD_TIMEOUT)
        .build()
        .await
        .map_err(|err| SecretsError::NoBus(err.to_string()))
}

/// Gives way to a running owner, and in `Auto` mode to an activatable
/// provider.
async fn decide(conn: &Connection, mode: SecretsMode) -> Result<(), SecretsError> {
    let dbus = DBusProxy::new(conn).await.map_err(SecretsError::dbus)?;
    let name = BusName::try_from(NAME).map_err(SecretsError::dbus)?;
    if dbus
        .name_has_owner(name.clone())
        .await
        .map_err(SecretsError::dbus)?
    {
        let pid = dbus.get_connection_unix_process_id(name).await.ok();
        return Err(exists(pid));
    }
    if mode == SecretsMode::Auto {
        let activatable = dbus
            .list_activatable_names()
            .await
            .map_err(SecretsError::dbus)?;
        if activatable.iter().any(|n| n.as_str() == NAME) {
            let file = activation_file(|name| std::env::var_os(name));
            warn!(
                code = "secrets_service_activatable",
                file = file
                    .as_deref()
                    .map_or_else(|| "unknown".to_owned(), |f| f.display().to_string()),
                "another Secret Service can be started by D-Bus; locus-secrets gives way to it"
            );
            return Err(SecretsError::ServiceActivatable);
        }
    }
    Ok(())
}

fn exists(pid: Option<u32>) -> SecretsError {
    let program = pid.and_then(|pid| caller::describe(pid, &caller::System).program);
    warn!(
        code = "secrets_service_exists",
        pid,
        program = program.as_deref().unwrap_or("unknown"),
        "another Secret Service already owns org.freedesktop.secrets; locus-secrets gives way to it"
    );
    SecretsError::ServiceExists
}

/// The D-Bus service file naming `org.freedesktop.secrets` in the
/// session bus's standard directories.
#[must_use]
pub fn activation_file(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let home = var("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let dirs = var("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(std::env::split_paths(&dirs))
        .map(|dir| dir.join("dbus-1/services"))
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten().map(|e| e.path()))
        .find(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| {
                text.lines()
                    .any(|line| line.trim() == format!("Name={NAME}"))
            })
        })
}

async fn serve(
    address: Option<String>,
    options: Options,
    ui: UiSink,
    answers: async_channel::Receiver<Answer>,
    ready: &mpsc::Sender<Result<(), SecretsError>>,
    stopped: &async_channel::Receiver<()>,
) {
    let (deferred_tx, deferred) = async_channel::unbounded();
    let started = async {
        let conn = connect(address.as_deref()).await?;
        decide(&conn, options.mode).await?;
        let store = Store::open(&options.dir, options.kdf).map_err(SecretsError::Store)?;
        let shared: Shared = Arc::new(Mutex::new(State {
            store,
            sessions: HashMap::new(),
            prompts: HashMap::new(),
            cards: HashMap::new(),
            next: 0,
            ui,
            deferred: deferred_tx,
        }));
        register(&conn, &shared).await.map_err(SecretsError::dbus)?;
        let reply = conn
            .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
            .await
            .map_err(SecretsError::dbus)?;
        if reply != RequestNameReply::PrimaryOwner {
            let dbus = DBusProxy::new(&conn).await.map_err(SecretsError::dbus)?;
            let pid = match BusName::try_from(NAME) {
                Ok(name) => dbus.get_connection_unix_process_id(name).await.ok(),
                Err(_) => None,
            };
            return Err(exists(pid));
        }
        Ok((conn, shared))
    };
    let (conn, shared) = match started.await {
        Ok(started) => started,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    info!(dir = %options.dir.display(), "Secret Service running");
    let departures = match departures(&conn).await {
        Ok(stream) => Some(stream),
        Err(err) => {
            warn!(%err, "following peers leaving the bus");
            None
        }
    };
    let mut departures = departures;
    loop {
        let next = future::or(
            async {
                stopped
                    .recv()
                    .await
                    .ok()
                    .map_or(Next::Stop, |()| Next::Stop)
            },
            future::or(
                async { answers.recv().await.map_or(Next::Stop, Next::Answer) },
                future::or(
                    async { deferred.recv().await.map_or(Next::Stop, Next::Deferred) },
                    async {
                        match &mut departures {
                            Some(stream) => stream.next().await.map_or(Next::Stop, Next::Left),
                            None => future::pending().await,
                        }
                    },
                ),
            ),
        )
        .await;
        match next {
            Next::Stop => break,
            Next::Answer(answer) => handle_answer(&conn, &shared, answer).await,
            Next::Deferred(work) => run_deferred(&conn, work).await,
            Next::Left(name) => peer_left(&conn, &shared, &name).await,
        }
    }
    let _ = conn.release_name(NAME).await;
}

enum Next {
    Stop,
    Answer(Answer),
    Deferred(Deferred),
    Left(String),
}

async fn run_deferred(conn: &Connection, work: Deferred) {
    let server = conn.object_server();
    match work {
        Deferred::RemoveItem(name, id) => {
            let path = paths::item(&name, id);
            let _ = server.remove::<ItemObject, _>(path.clone()).await;
            if let Ok(emitter) = SignalEmitter::new(conn, paths::collection(&name)) {
                let _ = CollectionObject::item_deleted(&emitter, path).await;
            }
            if let Ok(iface) = server
                .interface::<_, CollectionObject>(paths::collection(&name))
                .await
            {
                let _ = iface
                    .get()
                    .await
                    .items_changed(iface.signal_emitter())
                    .await;
            }
        }
        Deferred::RemoveCollection { name, ids, aliases } => {
            for id in ids {
                let _ = server.remove::<ItemObject, _>(paths::item(&name, id)).await;
            }
            let _ = server
                .remove::<CollectionObject, _>(paths::collection(&name))
                .await;
            for alias in aliases.into_iter().filter(|a| a != DEFAULT) {
                let _ = server
                    .remove::<CollectionObject, _>(paths::alias(&alias))
                    .await;
            }
            if let Ok(emitter) = SignalEmitter::new(conn, paths::SERVICE) {
                let _ = ServiceObject::collection_deleted(&emitter, paths::collection(&name)).await;
            }
            collections_changed(conn).await;
        }
        Deferred::RemoveSession(path) => {
            let _ = server.remove::<SessionObject, _>(path).await;
        }
        Deferred::Dismissed(prompt) => complete(conn, prompt, true, dismissed_result()).await,
    }
}

/// Unique names of peers leaving the bus.
async fn departures(
    conn: &Connection,
) -> zbus::Result<impl futures_lite::Stream<Item = String> + Unpin + use<>> {
    let dbus = DBusProxy::new(conn).await?;
    let changes = dbus.receive_name_owner_changed().await?;
    Ok(changes.filter_map(|signal| {
        let args = signal.args().ok()?;
        let name = args.name().to_string();
        (name.starts_with(':') && args.new_owner().is_none()).then_some(name)
    }))
}

async fn register(conn: &Connection, shared: &Shared) -> zbus::Result<()> {
    let server = conn.object_server();
    server
        .at(paths::SERVICE, ServiceObject::new(shared.clone()))
        .await?;
    let collections: Vec<(String, Vec<u32>)> = {
        let state = lock(shared);
        state
            .store
            .names()
            .map(|name| {
                let ids = state.store.get(name).map_or_else(Vec::new, Keyring::ids);
                (name.to_owned(), ids)
            })
            .collect()
    };
    for (name, ids) in collections {
        add_collection(conn, shared, &name, &ids).await?;
    }
    let aliases: Vec<String> = lock(shared)
        .store
        .aliases()
        .map(|(a, _)| a.to_owned())
        .collect();
    server
        .at(
            paths::alias(DEFAULT),
            CollectionObject::alias(shared.clone(), DEFAULT),
        )
        .await?;
    for alias in aliases.into_iter().filter(|a| a != DEFAULT) {
        add_alias(conn, shared, &alias).await?;
    }
    Ok(())
}

pub(crate) async fn add_collection(
    conn: &Connection,
    shared: &Shared,
    name: &str,
    ids: &[u32],
) -> zbus::Result<()> {
    let server = conn.object_server();
    server
        .at(
            paths::collection(name),
            CollectionObject::named(shared.clone(), name),
        )
        .await?;
    for &id in ids {
        server
            .at(
                paths::item(name, id),
                ItemObject::new(shared.clone(), name, id),
            )
            .await?;
    }
    Ok(())
}

pub(crate) async fn add_alias(conn: &Connection, shared: &Shared, alias: &str) -> zbus::Result<()> {
    conn.object_server()
        .at(
            paths::alias(alias),
            CollectionObject::alias(shared.clone(), alias),
        )
        .await
        .map(drop)
}

/// Tells clients a collection's and its items' properties changed, as
/// after an unlock or a lock.
pub(crate) async fn collection_changed(conn: &Connection, shared: &Shared, name: &str) {
    let ids = lock(shared)
        .store
        .get(name)
        .map_or_else(Vec::new, Keyring::ids);
    let server = conn.object_server();
    if let Ok(iface) = server
        .interface::<_, CollectionObject>(paths::collection(name))
        .await
    {
        let emitter = iface.signal_emitter();
        let object = iface.get().await;
        let _ = object.locked_changed(emitter).await;
        let _ = object.label_changed(emitter).await;
        let _ = object.items_changed(emitter).await;
        let _ = object.created_changed(emitter).await;
        let _ = object.modified_changed(emitter).await;
    }
    for id in ids {
        item_changed(conn, name, id).await;
    }
    if let Ok(emitter) = SignalEmitter::new(conn, paths::SERVICE) {
        let _ = ServiceObject::collection_changed(&emitter, paths::collection(name)).await;
    }
}

pub(crate) async fn item_changed(conn: &Connection, name: &str, id: u32) {
    let Ok(iface) = conn
        .object_server()
        .interface::<_, ItemObject>(paths::item(name, id))
        .await
    else {
        return;
    };
    let emitter = iface.signal_emitter();
    let object = iface.get().await;
    let _ = object.locked_changed(emitter).await;
    let _ = object.label_changed(emitter).await;
    let _ = object.attributes_changed(emitter).await;
    let _ = object.created_changed(emitter).await;
    let _ = object.modified_changed(emitter).await;
}

/// Ends a prompt: `Completed` on its path, then the object goes.
pub(crate) async fn complete(conn: &Connection, prompt: u64, dismissed: bool, result: Variant<'_>) {
    let path = paths::prompt(prompt);
    if let Ok(emitter) = SignalEmitter::new(conn, path.clone())
        && let Err(err) = PromptObject::completed(&emitter, dismissed, result).await
    {
        debug!(%err, "prompt completion not sent");
    }
    let _ = conn.object_server().remove::<PromptObject, _>(path).await;
}

fn dismissed_result() -> Variant<'static> {
    Variant::from("")
}

/// Starts the prompt's next card.
pub(crate) fn begin_card(state: &mut State, prompt: u64) {
    let kind = match state.prompts.get(&prompt).map(|p| &p.action) {
        Some(Action::Unlock { pending, .. }) => {
            let Some(name) = pending.front() else {
                return;
            };
            let label = state
                .store
                .get(name)
                .and_then(Keyring::label)
                .map_or_else(|| name.clone(), str::to_owned);
            Kind::Unlock { label }
        }
        Some(Action::CreateCollection { label, .. }) => Kind::Create {
            label: label.clone(),
        },
        Some(Action::CreateItem { .. }) => Kind::Create {
            label: LOGIN.to_owned(),
        },
        None => return,
    };
    let id = state.next_id();
    state.cards.insert(id, prompt);
    let Some(pending) = state.prompts.get_mut(&prompt) else {
        return;
    };
    pending.card = Some(id);
    let caller = pending.caller.clone();
    state.ui(UiEvent::Begin { id, kind, caller });
}

async fn handle_answer(conn: &Connection, shared: &Shared, answer: Answer) {
    match answer {
        Answer::Password { id, password } => password_given(conn, shared, id, password).await,
        Answer::Dismissed { id } => {
            let prompt = {
                let mut state = lock(shared);
                let Some(prompt) = state.cards.remove(&id) else {
                    return;
                };
                state.prompts.remove(&prompt);
                prompt
            };
            complete(conn, prompt, true, dismissed_result()).await;
        }
        Answer::SessionLocked => {
            let locked = lock(shared).store.lock_all();
            if !locked.is_empty() {
                info!(keyrings = locked.len(), "session locked; keyrings locked");
            }
            for name in locked {
                collection_changed(conn, shared, &name).await;
            }
        }
    }
}

enum Step {
    Unlock {
        name: String,
        header: crate::store::format::Header,
    },
    Create {
        label: String,
        params: KdfParams,
    },
}

async fn password_given(conn: &Connection, shared: &Shared, card: CardId, password: Secret) {
    let step = {
        let state = lock(shared);
        let Some(prompt) = state.cards.get(&card).and_then(|p| state.prompts.get(p)) else {
            return;
        };
        match &prompt.action {
            Action::Unlock { pending, .. } => {
                let Some(header) = pending
                    .front()
                    .and_then(|name| state.store.get(name).map(|k| (name, k.header().clone())))
                else {
                    return;
                };
                Step::Unlock {
                    name: header.0.clone(),
                    header: header.1,
                }
            }
            Action::CreateCollection { label, .. } => Step::Create {
                label: label.clone(),
                params: state.store.params(),
            },
            Action::CreateItem { .. } => Step::Create {
                label: "Login".to_owned(),
                params: state.store.params(),
            },
        }
    };
    match step {
        Step::Unlock { name, header } => {
            let key = off_thread(move || Keyring::derive(&header, password.expose())).await;
            let unlocked = {
                let mut state = lock(shared);
                let result = match key {
                    Some(Ok(key)) => state
                        .store
                        .get_mut(&name)
                        .map_or(Err(KeyringError::Locked), |k| k.unlock_with(key)),
                    Some(Err(err)) => Err(err),
                    None => Err(KeyringError::Locked),
                };
                let verdict = match &result {
                    Ok(()) => Verdict::Done,
                    Err(KeyringError::WrongPassword) => Verdict::Wrong,
                    Err(err) => {
                        warn!(keyring = name, %err, "unlocking");
                        Verdict::Failed(format!("The keyring could not be opened: {err}"))
                    }
                };
                state.ui(UiEvent::Verdict { id: card, verdict });
                result.is_ok()
            };
            if unlocked {
                info!(keyring = name, "keyring unlocked");
                collection_changed(conn, shared, &name).await;
                unlock_step_done(conn, shared, card, &name).await;
            }
        }
        Step::Create { label, params } => {
            let created =
                off_thread(move || Keyring::create(&label, password.expose(), params, now())).await;
            create_step_done(conn, shared, card, created).await;
        }
    }
}

/// After a collection of an unlock prompt opened: the next card, or the
/// prompt's end.
async fn unlock_step_done(conn: &Connection, shared: &Shared, card: CardId, name: &str) {
    let finished = {
        let mut guard = lock(shared);
        let state = &mut *guard;
        let Some(prompt) = state.cards.remove(&card) else {
            return;
        };
        let store = &state.store;
        let more = match state.prompts.get_mut(&prompt).map(|p| &mut p.action) {
            Some(Action::Unlock { pending, .. }) => {
                pending.retain(|n| n != name && store.get(n).is_some_and(Keyring::is_locked));
                !pending.is_empty()
            }
            _ => false,
        };
        if more {
            begin_card(state, prompt);
            None
        } else {
            match state.prompts.remove(&prompt).map(|p| p.action) {
                Some(Action::Unlock { objects, .. }) => Some((prompt, objects)),
                _ => None,
            }
        }
    };
    if let Some((prompt, objects)) = finished {
        complete(conn, prompt, false, Variant::from(objects)).await;
    }
}

/// The new keyring's name and alias: `login` for the default alias
/// while no keyring has that name.
fn new_name(store: &Store, action: &Action) -> Option<(String, Option<String>)> {
    match action {
        Action::CreateCollection { label, alias } => {
            let name = if alias.as_deref() == Some(DEFAULT) && store.get(LOGIN).is_none() {
                LOGIN.to_owned()
            } else {
                store.fresh_name(label)
            };
            Some((name, alias.clone()))
        }
        Action::CreateItem { .. } => {
            let name = if store.get(LOGIN).is_none() {
                LOGIN.to_owned()
            } else {
                store.fresh_name(LOGIN)
            };
            Some((name, Some(DEFAULT.to_owned())))
        }
        Action::Unlock { .. } => None,
    }
}

fn store_item(store: &mut Store, name: &str, item: NewItem, replace: bool) -> Option<u32> {
    let made = store
        .get_mut(name)
        .ok_or(KeyringError::Locked)
        .and_then(|k| k.create_item(item, replace, now()))
        .map_err(|err| err.to_string())
        .and_then(|(id, _)| store.save(name).map(|()| id).map_err(|err| err.to_string()));
    made.inspect_err(|err| warn!(keyring = name, %err, "storing the item"))
        .ok()
}

async fn create_step_done(
    conn: &Connection,
    shared: &Shared,
    card: CardId,
    created: Option<Result<Keyring, KeyringError>>,
) {
    let outcome = {
        let mut state = lock(shared);
        let Some(&prompt) = state.cards.get(&card) else {
            return;
        };
        let keyring = match created {
            Some(Ok(keyring)) => keyring,
            Some(Err(err)) => {
                warn!(%err, "creating a keyring");
                state.ui(UiEvent::Verdict {
                    id: card,
                    verdict: Verdict::Failed(format!("The keyring could not be created: {err}")),
                });
                return;
            }
            None => return,
        };
        let Some(pending) = state.prompts.get(&prompt) else {
            return;
        };
        let Some((name, alias)) = new_name(&state.store, &pending.action) else {
            return;
        };
        let added = state.store.add(&name, keyring).and_then(|()| match &alias {
            Some(alias) => state.store.set_alias(alias, Some(&name)),
            None => Ok(()),
        });
        if let Err(err) = added {
            warn!(keyring = name, %err, "creating a keyring");
            state.ui(UiEvent::Verdict {
                id: card,
                verdict: Verdict::Failed(format!("The keyring could not be saved: {err}")),
            });
            return;
        }
        info!(keyring = name, "keyring created");
        state.ui(UiEvent::Verdict {
            id: card,
            verdict: Verdict::Done,
        });
        state.cards.remove(&card);
        let pending = state.prompts.remove(&prompt);
        let item = match pending.map(|p| p.action) {
            Some(Action::CreateItem { item, replace }) => {
                store_item(&mut state.store, &name, item, replace)
            }
            _ => None,
        };
        (prompt, name, alias, item)
    };
    let (prompt, name, alias, item) = outcome;
    let ids: Vec<u32> = item.into_iter().collect();
    if let Err(err) = add_collection(conn, shared, &name, &ids).await {
        warn!(%err, "serving the new keyring");
    }
    if let Some(alias) = alias.filter(|a| a != DEFAULT) {
        let _ = add_alias(conn, shared, &alias).await;
    }
    if let Ok(emitter) = SignalEmitter::new(conn, paths::SERVICE) {
        let _ = ServiceObject::collection_created(&emitter, paths::collection(&name)).await;
    }
    collections_changed(conn).await;
    let result = match item {
        Some(id) => {
            if let Ok(emitter) = SignalEmitter::new(conn, paths::collection(&name)) {
                let _ = CollectionObject::item_created(&emitter, paths::item(&name, id)).await;
            }
            Variant::from(paths::item(&name, id))
        }
        None => Variant::from(paths::collection(&name)),
    };
    complete(conn, prompt, false, result).await;
}

/// The service's `Collections` property changed.
pub(crate) async fn collections_changed(conn: &Connection) {
    if let Ok(iface) = conn
        .object_server()
        .interface::<_, ServiceObject>(paths::SERVICE)
        .await
    {
        let _ = iface
            .get()
            .await
            .collections_changed(iface.signal_emitter())
            .await;
    }
}

/// Closes a departed peer's sessions and dismisses its prompts.
async fn peer_left(conn: &Connection, shared: &Shared, name: &str) {
    let (sessions, gone) = {
        let mut state = lock(shared);
        let sessions: Vec<String> = state
            .sessions
            .iter()
            .filter(|(_, s)| s.owner == name)
            .map(|(path, _)| path.clone())
            .collect();
        for path in &sessions {
            state.sessions.remove(path);
        }
        let prompts: Vec<u64> = state
            .prompts
            .iter()
            .filter(|(_, p)| p.owner == name)
            .map(|(&id, _)| id)
            .collect();
        let mut gone = Vec::new();
        for prompt in prompts {
            if let Some(card) = state.prompts.get(&prompt).and_then(|p| p.card) {
                state.ui(UiEvent::End { id: card });
            } else {
                state.prompts.remove(&prompt);
                gone.push(prompt);
            }
        }
        (sessions, gone)
    };
    for path in sessions {
        let _ = conn
            .object_server()
            .remove::<SessionObject, _>(path.as_str())
            .await;
    }
    for prompt in gone {
        let _ = conn
            .object_server()
            .remove::<PromptObject, _>(paths::prompt(prompt))
            .await;
    }
}
