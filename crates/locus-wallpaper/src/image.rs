//! Image paths and decoding, each path decoded once.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use image::{ImageReader, RgbaImage};
use tracing::{debug, warn};

/// `path` as a file: a leading `~/` is the home directory, any other path
/// is taken as it is. `None` for `~/` without a home, or a relative path.
#[must_use]
pub fn expand(path: &str, home: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(rest) = path.strip_prefix("~/") {
        let home = home.filter(|h| !h.is_empty())?;
        return Some(Path::new(home).join(rest));
    }
    let path = Path::new(path);
    path.is_absolute().then(|| path.to_path_buf())
}

/// Decodes a JPEG, PNG or WebP file, telling the format from its content.
///
/// # Errors
///
/// A description of why the file could not be read or decoded.
pub fn decode(path: &Path) -> Result<RgbaImage, String> {
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|err| err.to_string())?;
    let image = reader.decode().map_err(|err| err.to_string())?;
    Ok(image.into_rgba8())
}

/// Decoded images by configured path. A path that failed is remembered
/// and warned about once.
#[derive(Debug, Default)]
pub struct Sources {
    home: Option<OsString>,
    decoded: HashMap<String, Option<Rc<RgbaImage>>>,
}

impl Sources {
    /// `home` expands `~/`.
    #[must_use]
    pub fn new(home: Option<OsString>) -> Self {
        Self {
            home,
            decoded: HashMap::new(),
        }
    }

    /// The image at `path`, decoded on first use; `None` when it cannot be
    /// read.
    pub fn get(&mut self, path: &str) -> Option<Rc<RgbaImage>> {
        if let Some(found) = self.decoded.get(path) {
            return found.clone();
        }
        let image = self.load(path).map(Rc::new);
        self.decoded.insert(path.to_owned(), image.clone());
        image
    }

    fn load(&self, path: &str) -> Option<RgbaImage> {
        let Some(file) = expand(path, self.home.as_deref()) else {
            warn!(
                path,
                "wallpaper path needs HOME, which is unset; showing the colour"
            );
            return None;
        };
        let started = std::time::Instant::now();
        match decode(&file) {
            Ok(image) => {
                debug!(
                    path,
                    width = image.width(),
                    height = image.height(),
                    elapsed = ?started.elapsed(),
                    "wallpaper decoded"
                );
                Some(image)
            }
            Err(error) => {
                warn!(path, error, "wallpaper not shown; showing the colour");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilde_needs_a_home() {
        let home = OsStr::new("/home/me");
        assert_eq!(
            expand("~/w/a.jpg", Some(home)),
            Some(PathBuf::from("/home/me/w/a.jpg"))
        );
        assert_eq!(expand("~/a.jpg", None), None);
        assert_eq!(expand("~/a.jpg", Some(OsStr::new(""))), None);
        assert_eq!(
            expand("/srv/a.png", None),
            Some(PathBuf::from("/srv/a.png"))
        );
        assert_eq!(expand("a.png", Some(home)), None);
        assert_eq!(expand("~user/a.png", Some(home)), None);
        assert_eq!(
            expand("/$HOME/a.png", Some(home)),
            Some(PathBuf::from("/$HOME/a.png"))
        );
    }

    #[test]
    fn a_missing_file_is_tried_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("late.png");
        let path = path.to_str().unwrap();
        let mut sources = Sources::new(None);
        assert!(sources.get(path).is_none());
        RgbaImage::new(2, 2).save(path).unwrap();
        assert!(sources.get(path).is_none(), "the failure is remembered");
        assert!(Sources::new(None).get(path).is_some());
    }
}
