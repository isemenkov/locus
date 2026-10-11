/// Why the renderer could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("shader {file} failed to compile: {log}")]
    Shader { file: &'static str, log: String },
}

impl RenderError {
    /// Stable identifier, printed as `error[code]`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Shader { .. } => "shader",
        }
    }
}
