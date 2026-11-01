/// Reads and replaces the process's log filter for the `log_filter` IPC
/// request. The compositor sets up no logging itself; whoever installs the
/// subscriber hands one over with [`Compositor::set_log_control`].
///
/// [`Compositor::set_log_control`]: crate::Compositor::set_log_control
pub trait LogControl {
    /// The filter in effect, in `RUST_LOG` syntax.
    fn filter(&self) -> String;

    /// Replaces the filter.
    ///
    /// # Errors
    ///
    /// The parser's message for an invalid `filter`; the filter in effect
    /// stays.
    fn set_filter(&mut self, filter: &str) -> Result<(), String>;
}

/// Keeps the string without applying it: the stand-in until a subscriber's
/// control is handed over.
#[derive(Debug)]
pub(crate) struct StoredFilter(String);

impl Default for StoredFilter {
    fn default() -> Self {
        Self("locus=info".to_owned())
    }
}

impl LogControl for StoredFilter {
    fn filter(&self) -> String {
        self.0.clone()
    }

    fn set_filter(&mut self, filter: &str) -> Result<(), String> {
        filter.clone_into(&mut self.0);
        Ok(())
    }
}
