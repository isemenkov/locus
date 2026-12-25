use std::io;
use std::path::PathBuf;

/// Why the compositor could not start or keep running.
#[derive(Debug, thiserror::Error)]
pub enum CompositorError {
    #[error("cannot open the Wayland socket: {0}")]
    Socket(#[source] io::Error),
    #[error("the {backend} backend failed: {message}")]
    Backend {
        backend: &'static str,
        message: String,
    },
    #[error(
        "xkb cannot build a keymap from layout {layout:?}, variant {variant:?}, \
         options {options:?}, model {model:?}"
    )]
    Keymap {
        layout: String,
        variant: String,
        options: String,
        model: String,
    },
    #[error("shader {file} failed to compile: {log}")]
    Shader { file: &'static str, log: String },
    #[error("rendering output {output} failed: {message}")]
    Renderer { output: String, message: String },
    #[error(
        "cannot take over the seat: {0}; run Locus from a text console (TTY) with seatd or \
         systemd-logind running"
    )]
    Session(String),
    #[error("the event loop failed: {0}")]
    EventLoop(String),
    #[error("cannot listen for IPC on {}: {source}", path.display())]
    Ipc {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the login screen cannot run: {0}")]
    Greeter(String),
}

impl CompositorError {
    /// Stable identifier, printed as `error[code]`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Socket(_) => "socket",
            Self::Backend { .. } => "backend",
            Self::Keymap { .. } => "keymap",
            Self::Shader { .. } => "shader",
            Self::Renderer { .. } => "renderer",
            Self::EventLoop(_) => "event_loop",
            Self::Session(_) => "session",
            Self::Ipc { .. } => "ipc",
            Self::Greeter(_) => "greeter",
        }
    }
}

impl From<locus_render::RenderError> for CompositorError {
    fn from(err: locus_render::RenderError) -> Self {
        match err {
            locus_render::RenderError::Shader { file, log } => Self::Shader { file, log },
        }
    }
}
