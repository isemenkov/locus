use serde::{Deserialize, Serialize};

use crate::PROTOCOL_VERSION;

/// One line on the wire: the protocol version, the request id a reply
/// echoes (`None` for events), and the body's fields beside them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub v: u32,
    pub id: Option<u64>,
    #[serde(flatten)]
    pub body: T,
}

impl<T> Envelope<T> {
    /// At [`PROTOCOL_VERSION`].
    #[must_use]
    pub const fn new(id: Option<u64>, body: T) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            body,
        }
    }
}
