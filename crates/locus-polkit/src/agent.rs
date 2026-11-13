//! The polkit authentication agent on the system bus, on a thread of its
//! own running zbus's runtime.
//!
//! At start the thread finds the login session (logind's session of this
//! process, else `XDG_SESSION_ID`), serves
//! `org.freedesktop.PolicyKit1.AuthenticationAgent` at [`AGENT_PATH`] and
//! registers it for that session. Only the current owner of
//! `org.freedesktop.PolicyKit1` may call it. `BeginAuthentication` resolves
//! the offered identities to users, hands the request to the UI loop as an
//! [`AgentEvent`] and answers once the UI reports its [`Outcome`]:
//! nothing on success, `org.freedesktop.PolicyKit1.Error.Cancelled`
//! otherwise. When polkit's bus name changes owner the UI loop gets
//! [`AgentEvent::Gone`]; the process then exits to register afresh.

use std::collections::HashMap;
use std::ffi::OsString;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use futures_lite::{StreamExt, future};
use tracing::{debug, info, warn};
use zbus::message::Header;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

use crate::PolkitError;
use crate::identity::{self, Getent, Identity};
use crate::session::{Outcome, Request};

pub const AGENT_PATH: &str = "/org/locus/PolkitAgent";
pub const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
pub const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
pub const AUTHORITY_INTERFACE: &str = "org.freedesktop.PolicyKit1.Authority";
const SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";

/// How long a call on the agent's connection waits for its reply.
const METHOD_TIMEOUT: Duration = Duration::from_secs(25);
/// How long the start waits for the registration.
const REGISTER_LIMIT: Duration = Duration::from_secs(30);
/// How long dropping an [`AgentThread`] waits for the thread.
const STOP_LIMIT: Duration = Duration::from_secs(2);

/// What the D-Bus thread hands to the UI loop.
#[derive(Debug)]
pub enum AgentEvent {
    Begin {
        request: Request,
        reply: Reply,
    },
    Cancel {
        cookie: String,
    },
    /// polkit went away or restarted.
    Gone,
}

/// Answers one `BeginAuthentication`.
#[derive(Debug)]
pub struct Reply(async_channel::Sender<Outcome>);

impl Reply {
    #[must_use]
    pub fn new() -> (Self, async_channel::Receiver<Outcome>) {
        let (tx, rx) = async_channel::bounded(1);
        (Self(tx), rx)
    }

    pub fn send(self, outcome: Outcome) {
        if self.0.try_send(outcome).is_err() {
            debug!("the authentication request was already answered");
        }
    }
}

/// `DBUS_SYSTEM_BUS_ADDRESS`, else the standard system bus socket.
#[must_use]
pub fn system_bus(var: impl Fn(&str) -> Option<OsString>) -> String {
    var("DBUS_SYSTEM_BUS_ADDRESS")
        .and_then(|v| v.into_string().ok())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| SYSTEM_BUS.to_owned())
}

/// The registered agent; dropping it unregisters and stops the thread,
/// waiting at most 2 s.
#[derive(Debug)]
pub struct AgentThread {
    stop: async_channel::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl AgentThread {
    /// Connects to `address` and registers; returns once polkit accepted
    /// the agent.
    ///
    /// # Errors
    ///
    /// [`PolkitError::AgentExists`] when another agent serves the
    /// session, [`PolkitError::NoSession`] without a login session,
    /// [`PolkitError::Dbus`] for any other bus failure.
    pub fn start(
        address: String,
        events: calloop::channel::Sender<AgentEvent>,
    ) -> Result<Self, PolkitError> {
        let (ready, registered) = mpsc::channel();
        let (stop, stopped) = async_channel::bounded(1);
        let thread = std::thread::Builder::new()
            .name("locus-polkit-dbus".into())
            .spawn(move || run(&address, &events, &ready, &stopped))
            .map_err(|err| PolkitError::io("starting the D-Bus thread", err))?;
        let mut agent = Self {
            stop,
            thread: Some(thread),
        };
        match registered.recv_timeout(REGISTER_LIMIT) {
            Ok(Ok(())) => Ok(agent),
            Ok(Err(err)) => {
                agent.thread.take();
                Err(err)
            }
            Err(_) => Err(PolkitError::Dbus(
                "polkit did not answer the registration within 30 s".into(),
            )),
        }
    }
}

impl Drop for AgentThread {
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

fn run(
    address: &str,
    events: &calloop::channel::Sender<AgentEvent>,
    ready: &mpsc::Sender<Result<(), PolkitError>>,
    stopped: &async_channel::Receiver<()>,
) {
    zbus::block_on(async {
        let object = AgentObject {
            events: events.clone(),
            uid: rustix::process::getuid().as_raw(),
        };
        let started = async {
            let conn = zbus::connection::Builder::address(address)
                .method_timeout(METHOD_TIMEOUT)
                .serve_at(AGENT_PATH, object)
                .build()
                .await
                .map_err(PolkitError::dbus)?;
            let session = session_id(&conn).await?;
            register(&conn, &session).await?;
            Ok((conn, session))
        };
        let (conn, session) = match started.await {
            Ok(started) => started,
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };
        let _ = ready.send(Ok(()));
        info!(session, "polkit agent registered");
        let gone = future::or(
            async {
                let _ = stopped.recv().await;
                false
            },
            async {
                if let Err(err) = authority_changes(&conn).await {
                    warn!(%err, "following polkit's bus name");
                    future::pending::<()>().await;
                }
                true
            },
        )
        .await;
        if gone {
            let _ = events.send(AgentEvent::Gone);
        } else if let Err(err) = unregister(&conn, &session).await {
            debug!(%err, "unregistering the polkit agent");
        }
    });
}

/// Returns at the first owner change of polkit's bus name.
async fn authority_changes(conn: &Connection) -> zbus::Result<()> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await?;
    let mut changes = dbus
        .receive_name_owner_changed_with_args(&[(0, AUTHORITY)])
        .await?;
    changes.next().await;
    Ok(())
}

/// The login session of this process.
async fn session_id(conn: &Connection) -> Result<String, PolkitError> {
    match logind_session(conn).await {
        Ok(id) => Ok(id),
        Err(err) => match std::env::var("XDG_SESSION_ID")
            .ok()
            .filter(|id| !id.is_empty())
        {
            Some(id) => {
                debug!(%err, id, "no logind session for this process; XDG_SESSION_ID");
                Ok(id)
            }
            None => Err(PolkitError::NoSession(err.to_string())),
        },
    }
}

async fn logind_session(conn: &Connection) -> zbus::Result<String> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "GetSessionByPID",
            &(std::process::id(),),
        )
        .await?;
    let path: OwnedObjectPath = reply.body().deserialize()?;
    let reply = conn
        .call_method(
            Some("org.freedesktop.login1"),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.login1.Session", "Id"),
        )
        .await?;
    let id: OwnedVariant = reply.body().deserialize()?;
    String::try_from(id)
}

fn subject(session: &str) -> (&'static str, HashMap<&'static str, Variant<'_>>) {
    let mut details = HashMap::new();
    details.insert("session-id", Variant::from(session));
    ("unix-session", details)
}

/// The message locale polkit translates into.
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "C".to_owned())
}

async fn register(conn: &Connection, session: &str) -> Result<(), PolkitError> {
    let called = conn
        .call_method(
            Some(AUTHORITY),
            AUTHORITY_PATH,
            Some(AUTHORITY_INTERFACE),
            "RegisterAuthenticationAgent",
            &(subject(session), locale(), AGENT_PATH),
        )
        .await;
    match called {
        Ok(_) => Ok(()),
        Err(err) if err.to_string().contains("already exists") => Err(PolkitError::AgentExists),
        Err(err) => Err(PolkitError::dbus(err)),
    }
}

async fn unregister(conn: &Connection, session: &str) -> zbus::Result<()> {
    conn.call_method(
        Some(AUTHORITY),
        AUTHORITY_PATH,
        Some(AUTHORITY_INTERFACE),
        "UnregisterAuthenticationAgent",
        &(subject(session), AGENT_PATH),
    )
    .await
    .map(drop)
}

/// The identities polkit offers; other kinds are left out.
#[must_use]
pub fn identities<S: std::hash::BuildHasher>(
    raw: Vec<(String, HashMap<String, OwnedVariant, S>)>,
) -> Vec<Identity> {
    raw.into_iter()
        .filter_map(|(kind, mut details)| match kind.as_str() {
            "unix-user" => u32::try_from(details.remove("uid")?)
                .ok()
                .map(Identity::User),
            "unix-group" => u32::try_from(details.remove("gid")?)
                .ok()
                .map(Identity::Group),
            other => {
                debug!(kind = other, "identity kind not supported");
                None
            }
        })
        .collect()
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
    NotAuthorized(String),
}

struct AgentObject {
    events: calloop::channel::Sender<AgentEvent>,
    uid: u32,
}

impl AgentObject {
    /// Only polkit may ask for authentication.
    async fn check_caller(conn: &Connection, header: &Header<'_>) -> Result<(), AgentError> {
        let sender = header
            .sender()
            .ok_or_else(|| AgentError::NotAuthorized("no sender".into()))?;
        let dbus = zbus::fdo::DBusProxy::new(conn).await?;
        let owner = dbus
            .get_name_owner(AUTHORITY.try_into()?)
            .await
            .map_err(|err| AgentError::NotAuthorized(err.to_string()))?;
        if owner.as_str() == sender.as_str() {
            Ok(())
        } else {
            Err(AgentError::NotAuthorized(
                "only polkit may call the agent".into(),
            ))
        }
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl AgentObject {
    #[expect(clippy::too_many_arguments, reason = "the D-Bus method's arguments")]
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedVariant>)>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        Self::check_caller(conn, &header).await?;
        let users = identity::users(&self::identities(identities), self.uid, &Getent);
        let request = Request {
            action_id,
            message,
            icon_name,
            details: details.into_iter().collect(),
            cookie,
            users,
        };
        let (reply, outcome) = Reply::new();
        self.events
            .send(AgentEvent::Begin { request, reply })
            .map_err(|_| AgentError::Failed("the agent is stopping".into()))?;
        match outcome.recv().await {
            Ok(Outcome::Authorized) => Ok(()),
            Ok(Outcome::Failed) => Err(AgentError::Failed(
                "no offered identity has a known user".into(),
            )),
            Ok(Outcome::Cancelled) | Err(_) => Err(AgentError::Cancelled(
                "the authentication was cancelled".into(),
            )),
        }
    }

    async fn cancel_authentication(
        &self,
        cookie: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        Self::check_caller(conn, &header).await?;
        self.events
            .send(AgentEvent::Cancel { cookie })
            .map_err(|_| AgentError::Failed("the agent is stopping".into()))
    }
}
