//! One surface's picture, kept between redraws: the base colour, the maze
//! and the content over it. Each change returns the areas it touched.

use std::time::Duration;

use locus_config::Color;
use tiny_skia::{Pixmap, PremultipliedColorU8};

use super::damage::{Px, fill};
use super::paint::{self, Content, Drawn, Theme, mix, solid};
use super::text::Text;
use crate::backdrop::{Area, Cell, Dir, Level, Maze, Shape};

/// Logical pixels from one cell to the next.
const CELL: f32 = 24.0;
/// Logical pixels between a corridor and the edge of its cell.
const WALL: f32 = 2.0;
/// Logical pixels between the maze and the content.
const MARGIN: f32 = 20.0;

const CORRIDOR: f32 = 0.15;
const TRAIL: f32 = 0.35;
const SOLUTION: f32 = 0.6;

#[derive(Debug)]
pub struct Scene {
    picture: Pixmap,
    scale: f32,
    base: PremultipliedColorU8,
    drawn: Drawn,
    backdrop: Option<Backdrop>,
    /// The maze ran under the content, which has to be drawn again.
    covered: bool,
}

#[derive(Debug)]
struct Backdrop {
    maze: Option<Maze>,
    tiles: Tiles,
}

impl Scene {
    /// `width` by `height` physical pixels without a maze. `None` for an
    /// empty or a too large picture.
    #[must_use]
    pub fn new(
        width: u32,
        height: u32,
        scale: f32,
        theme: &Theme,
        content: Content<'_>,
        text: &mut Text,
    ) -> Option<Self> {
        let mut picture = Pixmap::new(width, height)?;
        picture.fill(paint::base(theme, content));
        let base = picture.pixel(0, 0)?;
        let drawn = paint::draw(&mut picture, scale, theme, content, text);
        Some(Self {
            picture,
            scale,
            base,
            drawn,
            backdrop: None,
            covered: false,
        })
    }

    #[must_use]
    pub fn picture(&self) -> &Pixmap {
        &self.picture
    }

    /// Whether [`Scene::start`] ran, also when the maze had no room.
    #[must_use]
    pub fn started(&self) -> bool {
        self.backdrop.is_some()
    }

    #[must_use]
    pub fn maze(&self) -> Option<&Maze> {
        self.backdrop.as_ref()?.maze.as_ref()
    }

    /// Whether the content has to be drawn again after an
    /// [`advance`](Scene::advance).
    #[must_use]
    pub fn covered(&self) -> bool {
        self.covered
    }

    /// Lays out a maze around the content. Nothing of it shows before
    /// [`Scene::advance`].
    pub fn start(&mut self, theme: &Theme, seed: u64) {
        let tiles = Tiles::new(&self.picture, self.scale, self.drawn.reserved, theme);
        self.backdrop = Some(Backdrop {
            maze: Maze::new(tiles.shape, seed),
            tiles,
        });
    }

    /// Takes the maze away. The content has to be drawn again.
    pub fn stop(&mut self) -> Px {
        self.backdrop = None;
        self.covered = true;
        let whole = Px::whole(&self.picture);
        fill(&mut self.picture, whole, self.base);
        whole
    }

    /// `time` passes for the maze ([`Maze::advance`]).
    pub fn advance(&mut self, time: Duration, keep: bool) -> Vec<Px> {
        let Some(Backdrop {
            maze: Some(maze),
            tiles,
        }) = &mut self.backdrop
        else {
            return Vec::new();
        };
        let changed = maze.advance(time, keep);
        let mut areas: Vec<Px> = Vec::new();
        for cell in changed {
            let area = tiles.paint(&mut self.picture, self.base, cell, maze.cells()[cell]);
            self.covered |= area.meets(self.drawn.painted);
            match areas.last_mut() {
                Some(last) if (last.y0, last.x1) == (area.y0, area.x0) => last.x1 = area.x1,
                _ => areas.push(area),
            }
        }
        areas
    }

    /// Draws `content` in place of what was there.
    pub fn redraw(&mut self, theme: &Theme, content: Content<'_>, text: &mut Text) -> Px {
        let old = self.drawn.painted;
        fill(&mut self.picture, old, self.base);
        if let Some(Backdrop {
            maze: Some(maze),
            tiles,
        }) = &self.backdrop
        {
            for (cell, &state) in maze.cells().iter().enumerate() {
                if tiles.shape.exists(cell) && tiles.area(cell).meets(old) {
                    tiles.paint(&mut self.picture, self.base, cell, state);
                }
            }
        }
        self.drawn = paint::draw(&mut self.picture, self.scale, theme, content, text);
        self.covered = false;
        old.union(self.drawn.painted)
    }

    /// The picture painted at once instead of change by change. Both are
    /// always the same, which the tests check.
    #[must_use]
    pub fn from_scratch(
        &self,
        theme: &Theme,
        content: Content<'_>,
        text: &mut Text,
    ) -> Option<Pixmap> {
        let mut picture = Pixmap::new(self.picture.width(), self.picture.height())?;
        picture.fill(paint::base(theme, content));
        if let Some(Backdrop {
            maze: Some(maze),
            tiles,
        }) = &self.backdrop
        {
            for (cell, &state) in maze.cells().iter().enumerate() {
                if tiles.shape.exists(cell) {
                    tiles.paint(&mut picture, self.base, cell, state);
                }
            }
        }
        paint::draw(&mut picture, self.scale, theme, content, text);
        Some(picture)
    }
}

/// Where the cells are on the picture, and their colours.
#[derive(Debug)]
struct Tiles {
    shape: Shape,
    columns: Vec<u32>,
    rows: Vec<u32>,
    wall: u32,
    corridor: PremultipliedColorU8,
    trail: PremultipliedColorU8,
    solution: PremultipliedColorU8,
}

impl Tiles {
    fn new(picture: &Pixmap, scale: f32, reserved: Px, theme: &Theme) -> Self {
        let columns = edges(picture.width(), scale);
        let rows = edges(picture.height(), scale);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few pixels"
        )]
        let (margin, wall) = (
            (MARGIN * scale).ceil() as u32,
            (WALL * scale).round().max(1.0) as u32,
        );
        let clear = (!reserved.is_empty()).then(|| {
            let span = |edges: &[u32], from: u32, to: u32| {
                let (from, to) = (from.saturating_sub(margin), to.saturating_add(margin));
                let first = edges.iter().skip(1).filter(|&&edge| edge <= from).count();
                let end = edges
                    .iter()
                    .take(edges.len().saturating_sub(1))
                    .filter(|&&edge| edge < to)
                    .count();
                (first, end)
            };
            let (x0, x1) = span(&columns, reserved.x0, reserved.x1);
            let (y0, y1) = span(&rows, reserved.y0, reserved.y1);
            Area { x0, y0, x1, y1 }
        });
        let color = |part: f32| {
            let opaque = |color: Color| Color { a: 0xff, ..color };
            solid(mix(opaque(theme.background), opaque(theme.accent), part))
        };
        Self {
            shape: Shape {
                cols: columns.len().saturating_sub(1),
                rows: rows.len().saturating_sub(1),
                clear,
            },
            columns,
            rows,
            wall,
            corridor: color(CORRIDOR),
            trail: color(TRAIL),
            solution: color(SOLUTION),
        }
    }

    fn area(&self, cell: usize) -> Px {
        let (x, y) = (cell % self.shape.cols, cell / self.shape.cols);
        Px::new(
            self.columns[x],
            self.rows[y],
            self.columns[x + 1],
            self.rows[y + 1],
        )
    }

    /// The whole cell; what it looks like depends on nothing else.
    fn paint(
        &self,
        picture: &mut Pixmap,
        base: PremultipliedColorU8,
        cell: usize,
        state: Cell,
    ) -> Px {
        let area = self.area(cell);
        fill(picture, area, base);
        let color = match state.level {
            Level::Empty => return area,
            Level::Corridor => self.corridor,
            Level::Trail => self.trail,
            Level::Solution => self.solution,
        };
        let room = Px::new(
            area.x0 + self.wall,
            area.y0 + self.wall,
            area.x1.saturating_sub(self.wall),
            area.y1.saturating_sub(self.wall),
        );
        fill(picture, room, color);
        for dir in Dir::ALL.into_iter().filter(|&dir| state.open(dir)) {
            let gap = match dir {
                Dir::Right => Px::new(room.x1, room.y0, area.x1, room.y1),
                Dir::Down => Px::new(room.x0, room.y1, room.x1, area.y1),
                Dir::Left => Px::new(area.x0, room.y0, room.x0, room.y1),
                Dir::Up => Px::new(room.x0, area.y0, room.x1, room.y0),
            };
            fill(picture, gap, color);
        }
        area
    }
}

/// The edges of as many cells as fit in `length` pixels, in its middle.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixel positions"
)]
fn edges(length: u32, scale: f32) -> Vec<u32> {
    let (length, cell) = (f64::from(length), f64::from(CELL * scale));
    let count = (length / cell).floor();
    let start = (length - count * cell) / 2.0;
    (0..=count as u32)
        .map(|i| (start + f64::from(i) * cell).round() as u32)
        .collect()
}
