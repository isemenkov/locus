use std::num::NonZeroU32;

use locus_core::{
    ColumnWidth, LayoutKind, Logical, Proportion, Rect, TrackDirection, WidthDelta, WindowId,
};
use locus_layout::{LayoutStyle, resolve_width};

use crate::State;
use crate::model::{Location, Owner, PadState};

const MIN_PROPORTION: f32 = 0.1;
const MIN_FIXED: f64 = 64.0;

impl State {
    pub(crate) fn focus_step(&mut self, direction: TrackDirection) {
        let workspace = self.pools[self.focused].active_mut();
        let Some(i) = workspace.focus_index() else {
            return;
        };
        if let Some(j) = neighbour(i, direction, workspace.columns.len()) {
            workspace.focus = Some(workspace.columns[j].window);
        }
    }

    pub(crate) fn move_column(&mut self, direction: TrackDirection) {
        let workspace = self.pools[self.focused].active_mut();
        let Some(i) = workspace.focus_index() else {
            return;
        };
        if let Some(j) = neighbour(i, direction, workspace.columns.len()) {
            workspace.columns.swap(i, j);
        }
    }

    pub(crate) fn resize_column(&mut self, delta: WidthDelta) {
        let area = self.pools[self.focused].area();
        let style = self.config.style;
        let workspace = self.pools[self.focused].active_mut();
        if workspace.layout != LayoutKind::Scroll {
            return;
        }
        let Some(i) = workspace.focus_index() else {
            return;
        };
        if let Some(width) = resized(workspace.columns[i].width, delta, area, &style) {
            workspace.columns[i].width = width;
        }
    }

    pub(crate) fn set_column_width(&mut self, width: ColumnWidth) {
        let workspace = self.pools[self.focused].active_mut();
        if workspace.layout != LayoutKind::Scroll {
            return;
        }
        if let Some(i) = workspace.focus_index() {
            workspace.columns[i].width = width;
        }
    }

    /// Removes the window; its dialogs pass to its own owner, else to
    /// the workspace or scratchpad it lived on.
    pub(crate) fn unmap_window(&mut self, id: WindowId) {
        let Some(entry) = self.windows.remove(&id) else {
            return;
        };
        let heir = match entry.location {
            Location::Track { pool, workspace } => {
                self.pools[pool].workspaces[workspace].remove(id);
                Owner::Workspace { pool, workspace }
            }
            Location::Overlay { owner, .. } => {
                self.dialogs.retain(|&d| d != id);
                owner
            }
            Location::Scratchpad { pad } => {
                self.pads[pad].state = PadState::Empty;
                Owner::Scratchpad(pad)
            }
        };
        self.urgent.remove(&id);
        for entry in self.windows.values_mut() {
            if let Location::Overlay { owner, parent, .. } = &mut entry.location {
                if *owner == Owner::Window(id) {
                    *owner = heir;
                }
                if *parent == Some(id) {
                    *parent = None;
                }
            }
        }
    }
}

fn neighbour(i: usize, direction: TrackDirection, len: usize) -> Option<usize> {
    match direction {
        TrackDirection::Left => i.checked_sub(1),
        TrackDirection::Right => (i + 1 < len).then_some(i + 1),
    }
}

/// `width` changed by `delta`. A delta in the width's own unit is added
/// directly; a mismatched one goes through the resolved pixel width, so it
/// needs an output. Proportions are clamped to `[0.1, 1]`, fixed widths to
/// `[64, usable]` px.
fn resized(
    width: ColumnWidth,
    delta: WidthDelta,
    area: Option<Rect<Logical>>,
    style: &LayoutStyle,
) -> Option<ColumnWidth> {
    let usable = area.map(|area| (area.size.width - 2.0 * style.outer_gap()).max(0.0));
    match (width, delta) {
        (ColumnWidth::Proportion(p), WidthDelta::Proportion(d)) => proportion(p.get() + d),
        (ColumnWidth::Fixed(px), WidthDelta::Pixels(d)) => {
            fixed(f64::from(px.get()) + f64::from(d), usable)
        }
        (ColumnWidth::Proportion(_), WidthDelta::Pixels(d)) => {
            let px = resolve_width(width, area?, style);
            fixed(px + f64::from(d), usable)
        }
        (ColumnWidth::Fixed(_), WidthDelta::Proportion(d)) => {
            let px = resolve_width(width, area?, style);
            let gap = style.inner_gap();
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a proportion in [0, 1]; f32 precision is what Proportion stores"
            )]
            let current = ((px + gap) / (usable? + gap)) as f32;
            proportion(current + d)
        }
    }
}

fn proportion(value: f32) -> Option<ColumnWidth> {
    Proportion::new(value.clamp(MIN_PROPORTION, 1.0))
        .ok()
        .map(ColumnWidth::Proportion)
}

fn fixed(px: f64, usable: Option<f64>) -> Option<ColumnWidth> {
    let max = usable.map_or(f64::from(u32::MAX), |usable| usable.max(MIN_FIXED));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to [64, u32::MAX] first"
    )]
    let px = px.round().clamp(MIN_FIXED, max) as u32;
    NonZeroU32::new(px).map(ColumnWidth::Fixed)
}
