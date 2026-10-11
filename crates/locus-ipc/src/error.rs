use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Stable, `snake_case` on the wire; scripts match on it, never on the
/// message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The line is not JSON, not UTF-8 or not an object.
    InvalidJson,
    /// A known `type` with missing or wrong fields, or no `v`.
    InvalidRequest,
    UnknownRequest,
    UnsupportedVersion,
    /// The line exceeds [`MAX_LINE`](crate::MAX_LINE); the server closes
    /// the connection after this reply.
    RequestTooLarge,
    /// The action needs an output and none is connected.
    NoOutput,
    /// The session is locked: actions are refused until it is unlocked.
    Locked,
    /// Reserved for server bugs.
    Internal,
}

impl ErrorCode {
    pub const ALL: [Self; 8] = [
        Self::InvalidJson,
        Self::InvalidRequest,
        Self::UnknownRequest,
        Self::UnsupportedVersion,
        Self::RequestTooLarge,
        Self::NoOutput,
        Self::Locked,
        Self::Internal,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidJson => "invalid_json",
            Self::InvalidRequest => "invalid_request",
            Self::UnknownRequest => "unknown_request",
            Self::UnsupportedVersion => "unsupported_version",
            Self::RequestTooLarge => "request_too_large",
            Self::NoOutput => "no_output",
            Self::Locked => "locked",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An error reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl IpcError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    LineTooLong(#[from] crate::LineTooLong),
}

/// What can go wrong on the client side of a connection.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(
        "no Locus socket: LOCUS_SOCKET is unset and XDG_RUNTIME_DIR or WAYLAND_DISPLAY is missing"
    )]
    SocketNotFound,
    #[error("cannot connect to {}: {source}", path.display())]
    Connect {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("cannot decode the server's reply: {0}")]
    Decode(#[from] CodecError),
    #[error("the server closed the connection")]
    Closed,
    #[error("{}", .0.message)]
    Remote(#[from] IpcError),
}

impl ClientError {
    /// Stable identifier, printed as `error[code]`; a remote error keeps
    /// the server's code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::SocketNotFound => "socket_not_found",
            Self::Connect { .. } => "connect",
            Self::Io(_) => "io",
            Self::Decode(_) => "decode",
            Self::Closed => "closed",
            Self::Remote(err) => err.code.as_str(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn codes_are_distinct_snake_case() {
        for code in ErrorCode::ALL {
            match code {
                ErrorCode::InvalidJson
                | ErrorCode::InvalidRequest
                | ErrorCode::UnknownRequest
                | ErrorCode::UnsupportedVersion
                | ErrorCode::RequestTooLarge
                | ErrorCode::NoOutput
                | ErrorCode::Locked
                | ErrorCode::Internal => {}
            }
        }
        let codes: HashSet<_> = ErrorCode::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(codes.len(), ErrorCode::ALL.len());
        for code in ErrorCode::ALL {
            let s = code.as_str();
            assert!(s.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{s}");
            let json = serde_json::to_string(&code).unwrap();
            assert_eq!(json, format!("\"{s}\""));
        }
    }

    #[test]
    fn client_codes_are_distinct_snake_case() {
        let all = [
            ClientError::SocketNotFound,
            ClientError::Connect {
                path: PathBuf::new(),
                source: std::io::ErrorKind::NotFound.into(),
            },
            ClientError::Io(std::io::ErrorKind::BrokenPipe.into()),
            ClientError::Decode(CodecError::Json(
                serde_json::from_str::<u8>("x").unwrap_err(),
            )),
            ClientError::Closed,
            ClientError::Remote(IpcError::new(ErrorCode::NoOutput, "none")),
        ];
        let codes: HashSet<_> = all.iter().map(ClientError::code).collect();
        assert_eq!(codes.len(), all.len());
        assert_eq!(all[5].code(), "no_output");
    }
}
