use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::{CodecError, Envelope, ErrorCode, IpcError, PROTOCOL_VERSION, Request};

/// Longest line either side accepts, newline excluded: 1 MiB.
pub const MAX_LINE: usize = 1 << 20;

/// How values become one line on the wire and back. The line excludes its
/// `\n`; framing is [`LineBuffer`]'s job.
pub trait Codec {
    /// Appends `value` and a `\n` to `out`.
    ///
    /// # Errors
    ///
    /// When `value` cannot be represented.
    fn encode<T: Serialize>(&self, value: &T, out: &mut Vec<u8>) -> Result<(), CodecError>;

    /// # Errors
    ///
    /// When `line` is not a valid `T`.
    fn decode<T: DeserializeOwned>(&self, line: &[u8]) -> Result<T, CodecError>;
}

/// One compact JSON object per line.
#[derive(Clone, Copy, Debug, Default)]
pub struct JsonLines;

impl Codec for JsonLines {
    fn encode<T: Serialize>(&self, value: &T, out: &mut Vec<u8>) -> Result<(), CodecError> {
        serde_json::to_writer(&mut *out, value)?;
        out.push(b'\n');
        Ok(())
    }

    fn decode<T: DeserializeOwned>(&self, line: &[u8]) -> Result<T, CodecError> {
        Ok(serde_json::from_slice(line)?)
    }
}

/// A request line the server cannot run: the error to reply with, and the
/// request's id when it could be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedRequest {
    pub id: Option<u64>,
    pub error: IpcError,
}

/// Decodes one request line, classifying failures by [`ErrorCode`]:
/// `invalid_json`, `unsupported_version`, `unknown_request` or
/// `invalid_request`, in that order of precedence.
///
/// # Errors
///
/// The error reply for a line that is not a valid request.
pub fn decode_request(line: &[u8]) -> Result<Envelope<Request>, RejectedRequest> {
    let reject = |id, code, message: String| RejectedRequest {
        id,
        error: IpcError::new(code, message),
    };
    let object: Map<String, Value> = match serde_json::from_slice(line) {
        Ok(Value::Object(object)) => object,
        Ok(_) => {
            return Err(reject(
                None,
                ErrorCode::InvalidJson,
                "a request must be a JSON object".into(),
            ));
        }
        Err(err) => return Err(reject(None, ErrorCode::InvalidJson, err.to_string())),
    };
    let id = object.get("id").and_then(Value::as_u64);
    match object.get("v").map(Value::as_u64) {
        Some(Some(v)) if v == u64::from(PROTOCOL_VERSION) => {}
        Some(Some(v)) => {
            return Err(reject(
                id,
                ErrorCode::UnsupportedVersion,
                format!(
                    "protocol version {v} is not supported; this server speaks {PROTOCOL_VERSION}"
                ),
            ));
        }
        _ => {
            return Err(reject(
                id,
                ErrorCode::InvalidRequest,
                format!("`v` must be the protocol version ({PROTOCOL_VERSION})"),
            ));
        }
    }
    match object.get("type").map(Value::as_str) {
        Some(Some(kind)) if Request::TYPES.contains(&kind) => {}
        Some(Some(kind)) => {
            return Err(reject(
                id,
                ErrorCode::UnknownRequest,
                format!("unknown request type {kind:?}"),
            ));
        }
        _ => {
            return Err(reject(
                id,
                ErrorCode::InvalidRequest,
                "`type` must be a string".into(),
            ));
        }
    }
    if object
        .get("id")
        .is_some_and(|raw| !raw.is_null() && id.is_none())
    {
        return Err(reject(
            None,
            ErrorCode::InvalidRequest,
            "`id` must be a non-negative integer or null".into(),
        ));
    }
    serde_json::from_value(Value::Object(object))
        .map_err(|err| reject(id, ErrorCode::InvalidRequest, err.to_string()))
}

/// The line exceeds the buffer's maximum; the stream cannot resynchronize.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("line longer than {max} bytes")]
pub struct LineTooLong {
    pub max: usize,
}

/// Splits a byte stream into `\n`-terminated lines, however reads cut it.
#[derive(Clone, Debug)]
pub struct LineBuffer {
    buf: Vec<u8>,
    /// Bytes of `buf` already searched for a newline.
    scanned: usize,
    max_line: usize,
}

impl Default for LineBuffer {
    fn default() -> Self {
        Self::new(MAX_LINE)
    }
}

impl LineBuffer {
    #[must_use]
    pub const fn new(max_line: usize) -> Self {
        Self {
            buf: Vec::new(),
            scanned: 0,
            max_line,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next complete line without its `\n`.
    ///
    /// # Errors
    ///
    /// [`LineTooLong`] once the next line, complete or not, exceeds the
    /// maximum; every later call fails too.
    pub fn pop(&mut self) -> Result<Option<Vec<u8>>, LineTooLong> {
        let too_long = LineTooLong { max: self.max_line };
        let Some(offset) = self.buf[self.scanned..].iter().position(|&b| b == b'\n') else {
            self.scanned = self.buf.len();
            return if self.buf.len() > self.max_line {
                Err(too_long)
            } else {
                Ok(None)
            };
        };
        let end = self.scanned + offset;
        if end > self.max_line {
            self.scanned = end;
            return Err(too_long);
        }
        let mut line: Vec<u8> = self.buf.drain(..=end).collect();
        line.pop();
        self.scanned = 0;
        Ok(Some(line))
    }

    /// Bytes received but not yet returned as a line.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}
