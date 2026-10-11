use serde::{Deserialize, Serialize};

use crate::{Logical, Size, WindowId};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowProps {
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub role: WindowRole,
    pub parent: Option<WindowId>,
    pub min_size: Option<Size<Logical>>,
    pub max_size: Option<Size<Logical>>,
}

impl WindowProps {
    #[must_use]
    pub fn toplevel(app_id: impl Into<String>) -> Self {
        Self {
            app_id: Some(app_id.into()),
            title: None,
            role: WindowRole::Toplevel,
            parent: None,
            min_size: None,
            max_size: None,
        }
    }

    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_parent(mut self, parent: WindowId) -> Self {
        self.parent = Some(parent);
        self
    }

    /// Sets min and max size to the same value, the client's way of asking
    /// not to be resized.
    #[must_use]
    pub fn with_fixed_size(mut self, size: Size<Logical>) -> Self {
        self.min_size = Some(size);
        self.max_size = Some(size);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowRole {
    Toplevel,
    Dialog,
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use super::*;

    #[test]
    fn builders_fill_fields() {
        let parent = WindowId::from_raw(NonZeroU64::MIN);
        let size = Size::new(400.0, 300.0);
        let props = WindowProps::toplevel("foot")
            .with_title("shell")
            .with_parent(parent)
            .with_fixed_size(size);
        assert_eq!(props.app_id.as_deref(), Some("foot"));
        assert_eq!(props.title.as_deref(), Some("shell"));
        assert_eq!(props.role, WindowRole::Toplevel);
        assert_eq!(props.parent, Some(parent));
        assert_eq!(props.min_size, Some(size));
        assert_eq!(props.max_size, Some(size));
    }
}
