//! Which image each output shows.

use std::collections::BTreeMap;

use locus_config::{WallpaperConfig, WallpaperImage};
use locus_core::{OutputName, StateSnapshot, WorkspaceNumber};

/// The image of each output, given its active workspace: the workspace's
/// own, else the default. Outputs without one are left out.
pub fn choose<'a, 'o>(
    config: &'a WallpaperConfig,
    outputs: impl IntoIterator<Item = (&'o OutputName, WorkspaceNumber)>,
) -> BTreeMap<OutputName, &'a WallpaperImage> {
    outputs
        .into_iter()
        .filter_map(|(name, workspace)| Some((name.clone(), config.for_workspace(workspace)?)))
        .collect()
}

/// [`choose`] for the outputs of a snapshot.
#[must_use]
pub fn for_snapshot<'a>(
    config: &'a WallpaperConfig,
    snapshot: &StateSnapshot,
) -> BTreeMap<OutputName, &'a WallpaperImage> {
    choose(
        config,
        snapshot
            .outputs
            .iter()
            .map(|o| (&o.name, o.active_workspace)),
    )
}
