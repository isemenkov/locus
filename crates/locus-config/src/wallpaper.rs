use std::collections::BTreeMap;
use std::panic::Location;

use locus_core::WorkspaceNumber;
use serde::{Deserialize, Serialize};

use crate::builder::BuildError;
use crate::config::Loc;
use crate::{Color, ValidConfig};

/// The images `locus-wallpaper` draws on the `background` layer. Each
/// output shows the image of its active workspace, else `default`, else
/// nothing (the compositor's `appearance.background`). Workspace numbers
/// are per output, so an image set for workspace 3 shows on every output
/// whose active workspace is 3.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperConfig {
    pub default: Option<WallpaperImage>,
    pub workspaces: BTreeMap<WorkspaceNumber, WallpaperImage>,
}

impl WallpaperConfig {
    /// No image anywhere: the wallpaper client is not started.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.default.is_none() && self.workspaces.is_empty()
    }

    /// The image an output showing `workspace` draws.
    #[must_use]
    pub fn for_workspace(&self, workspace: WorkspaceNumber) -> Option<&WallpaperImage> {
        self.workspaces.get(&workspace).or(self.default.as_ref())
    }
}

/// One image and how it covers the output.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WallpaperImage {
    /// Absolute, or starting with `~/` for the home directory. JPEG, PNG
    /// or WebP.
    pub path: String,
    #[serde(default)]
    pub mode: WallpaperMode,
    /// Fills what the image leaves uncovered (`Fit`, `Center`), and the
    /// whole output when the image cannot be read; `None` takes
    /// `appearance.background`.
    #[serde(default)]
    pub color: Option<Color>,
}

impl WallpaperImage {
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            mode: WallpaperMode::default(),
            color: None,
        }
    }
}

/// How an image is scaled to its output; swaybg's `-m` modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperMode {
    /// Covers the output keeping the aspect ratio, cropped centred.
    #[default]
    Fill,
    /// Fits inside the output keeping the aspect ratio, letterboxed.
    Fit,
    /// Covers the output exactly, distorting the aspect ratio.
    Stretch,
    /// One image pixel per physical pixel, centred, cropped or padded.
    Center,
    /// Repeated at one image pixel per physical pixel from the top-left.
    Tile,
}

/// Builder input for
/// [`ConfigBuilder::wallpaper_with`](crate::ConfigBuilder::wallpaper_with)
/// and
/// [`ConfigBuilder::workspace_wallpaper_with`](crate::ConfigBuilder::workspace_wallpaper_with).
#[derive(Debug)]
#[must_use]
pub struct Wallpaper {
    pub(crate) image: WallpaperImage,
    pub(crate) pending: Vec<(BuildError, Loc)>,
}

impl Wallpaper {
    /// Scaled with [`WallpaperMode::Fill`].
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            image: WallpaperImage::new(path),
            pending: Vec::new(),
        }
    }

    pub fn mode(mut self, mode: WallpaperMode) -> Self {
        self.image.mode = mode;
        self
    }

    /// The `#rrggbb[aa]` colour around and instead of the image.
    #[track_caller]
    pub fn color(mut self, colour: &str) -> Self {
        match Color::hex(colour) {
            Ok(c) => self.image.color = Some(c),
            Err(e) => self
                .pending
                .push((BuildError::Color(e), Location::caller())),
        }
        self
    }
}

/// What the compositor writes to `locus-wallpaper`'s stdin: one JSON
/// object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallpaperHandoff {
    /// The compositor's crate version.
    pub locus: String,
    /// The IPC protocol version the compositor speaks.
    pub protocol: u32,
    pub wallpaper: WallpaperConfig,
    /// `appearance.background`: the colour of an image without its own.
    pub background: Color,
}

impl WallpaperHandoff {
    /// `protocol` is `locus_ipc::PROTOCOL_VERSION`, which this crate does
    /// not depend on.
    #[must_use]
    pub fn new(config: &ValidConfig, protocol: u32) -> Self {
        Self {
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            protocol,
            wallpaper: config.wallpaper().clone(),
            background: config.appearance().background,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(n: u8) -> WorkspaceNumber {
        WorkspaceNumber::new(n).unwrap()
    }

    #[test]
    fn workspace_image_then_default_then_none() {
        let mut config = WallpaperConfig::default();
        assert!(config.is_empty());
        assert_eq!(config.for_workspace(ws(1)), None);
        config
            .workspaces
            .insert(ws(2), WallpaperImage::new("/b.png"));
        assert!(!config.is_empty());
        assert_eq!(config.for_workspace(ws(1)), None);
        config.default = Some(WallpaperImage::new("/a.jpg"));
        assert_eq!(config.for_workspace(ws(1)).unwrap().path, "/a.jpg");
        assert_eq!(config.for_workspace(ws(2)).unwrap().path, "/b.png");
    }
}
