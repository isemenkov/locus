//! The shm buffers of one surface: two that take turns, each brought up to
//! date only where the picture changed since it was last shown.

use smithay_client_toolkit::shm::Shm;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use tiny_skia::Pixmap;
use tracing::warn;
use wayland_client::protocol::{wl_shm, wl_surface};

use super::damage::{Px, Stale};

const BUFFERS: usize = 2;

pub(super) struct Buffers {
    pool: SlotPool,
    slots: Vec<(Buffer, Stale)>,
    size: (i32, i32),
    /// Changed since the last commit.
    damage: Vec<Px>,
}

impl Buffers {
    /// For pictures of `picture`'s size, all of which is still to show.
    pub(super) fn new(shm: &Shm, picture: &Pixmap) -> Option<Self> {
        let size = (
            i32::try_from(picture.width()).ok()?,
            i32::try_from(picture.height()).ok()?,
        );
        let pool = SlotPool::new(picture.data().len(), shm)
            .inspect_err(|err| warn!(%err, "prompt buffer pool"))
            .ok()?;
        Some(Self {
            pool,
            slots: Vec::new(),
            size,
            damage: vec![Px::whole(picture)],
        })
    }

    pub(super) fn changed(&mut self, picture: &Pixmap, areas: &[Px]) {
        for (_, stale) in &mut self.slots {
            stale.add(picture, areas);
        }
        self.damage.extend(areas.iter().filter(|a| !a.is_empty()));
    }

    /// Something changed that no commit has shown.
    pub(super) fn pending(&self) -> bool {
        !self.damage.is_empty()
    }

    /// Attaches the changes to `surface`; the caller commits. `false` while
    /// the compositor holds every buffer: its release wakes the loop.
    pub(super) fn attach(&mut self, picture: &Pixmap, surface: &wl_surface::WlSurface) -> bool {
        let free = self
            .slots
            .iter()
            .position(|(buffer, _)| buffer.canvas(&mut self.pool).is_some());
        let index = match free {
            Some(index) => index,
            None if self.slots.len() < BUFFERS => {
                let (w, h) = self.size;
                match self
                    .pool
                    .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
                {
                    Ok((buffer, _)) => self.slots.push((buffer, Stale::all(picture))),
                    Err(err) => {
                        warn!(%err, "prompt buffer");
                        return false;
                    }
                }
                self.slots.len() - 1
            }
            None => return false,
        };
        let (buffer, stale) = &mut self.slots[index];
        let Some(canvas) = buffer.canvas(&mut self.pool) else {
            return false;
        };
        stale.copy(picture, canvas);
        if let Err(err) = buffer.attach_to(surface) {
            warn!(%err, "prompt buffer attach");
            return false;
        }
        for area in self.damage.drain(..) {
            let edge = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
            surface.damage_buffer(
                edge(area.x0),
                edge(area.y0),
                edge(area.x1 - area.x0),
                edge(area.y1 - area.y0),
            );
        }
        true
    }
}
