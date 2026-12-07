//! `org.freedesktop.Secret.Prompt` for each pending prompt and
//! `org.freedesktop.Secret.Session` for each open session. Only the
//! connection a prompt or session was made for may use it.

use zbus::Connection;
use zbus::message::Header;
use zbus::object_server::{ObjectServer, SignalEmitter};
use zbus::{OwnedObjectPath, Variant};

use super::{
    Action, Deferred, Pending, ServiceError, Shared, UiEvent, begin_card, lock, paths, sender,
};
use crate::caller;
use crate::prompts::Caller;

/// Registers a prompt for `owner`; it waits for `Prompt`.
pub(crate) async fn new_prompt(
    server: &ObjectServer,
    shared: &Shared,
    owner: String,
    action: Action,
) -> Result<OwnedObjectPath, ServiceError> {
    let id = {
        let mut state = lock(shared);
        let id = state.next_id();
        state.prompts.insert(
            id,
            Pending {
                owner,
                action,
                card: None,
                caller: Caller::default(),
            },
        );
        id
    };
    let path = paths::prompt(id);
    server
        .at(path.clone(), PromptObject::new(shared.clone(), id))
        .await?;
    Ok(path)
}

#[derive(Debug)]
pub struct PromptObject {
    shared: Shared,
    id: u64,
}

impl PromptObject {
    fn new(shared: Shared, id: u64) -> Self {
        Self { shared, id }
    }

    /// The prompt's card, after checking `owner` made it.
    fn owned_card(&self, owner: &str) -> Result<Option<u64>, ServiceError> {
        let state = lock(&self.shared);
        let pending = state
            .prompts
            .get(&self.id)
            .ok_or_else(|| ServiceError::NoSuchObject("the prompt is over".into()))?;
        if pending.owner != owner {
            return Err(ServiceError::AccessDenied(
                "only the connection that got the prompt may use it".into(),
            ));
        }
        Ok(pending.card)
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "zbus hands method arguments over by value"
)]
#[zbus::interface(name = "org.freedesktop.Secret.Prompt")]
impl PromptObject {
    /// `window_id` is ignored: the card goes on the focused output.
    async fn prompt(
        &self,
        window_id: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), ServiceError> {
        let _ = window_id;
        let owner = sender(&header)?;
        if self.owned_card(&owner)?.is_some() {
            return Ok(());
        }
        let who = caller::of(conn, &owner).await;
        let mut state = lock(&self.shared);
        let Some(pending) = state.prompts.get_mut(&self.id) else {
            return Err(ServiceError::NoSuchObject("the prompt is over".into()));
        };
        if pending.card.is_some() {
            return Ok(());
        }
        pending.caller = who;
        begin_card(&mut state, self.id);
        Ok(())
    }

    fn dismiss(&self, #[zbus(header)] header: Header<'_>) -> Result<(), ServiceError> {
        let owner = sender(&header)?;
        if let Some(card) = self.owned_card(&owner)? {
            lock(&self.shared).ui(UiEvent::End { id: card });
        } else {
            let mut state = lock(&self.shared);
            state.prompts.remove(&self.id);
            state.defer(Deferred::Dismissed(self.id));
        }
        Ok(())
    }

    #[zbus(signal)]
    pub(crate) async fn completed(
        emitter: &SignalEmitter<'_>,
        dismissed: bool,
        result: Variant<'_>,
    ) -> zbus::Result<()>;
}

#[derive(Debug)]
pub struct SessionObject {
    shared: Shared,
    path: OwnedObjectPath,
}

impl SessionObject {
    pub(crate) fn new(shared: Shared, path: OwnedObjectPath) -> Self {
        Self { shared, path }
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "zbus hands method arguments over by value"
)]
#[zbus::interface(name = "org.freedesktop.Secret.Session")]
impl SessionObject {
    fn close(&self, #[zbus(header)] header: Header<'_>) -> Result<(), ServiceError> {
        let owner = sender(&header)?;
        {
            let mut state = lock(&self.shared);
            if state
                .sessions
                .get(self.path.as_str())
                .is_some_and(|s| s.owner != owner)
            {
                return Err(ServiceError::AccessDenied(
                    "only the connection that opened the session may close it".into(),
                ));
            }
            state.sessions.remove(self.path.as_str());
            state.defer(Deferred::RemoveSession(self.path.clone()));
        }
        Ok(())
    }
}
