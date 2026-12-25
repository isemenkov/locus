//! The maze behind the login and lock screens, without drawing or
//! Wayland: it grows, is searched and solved, rests, dissolves and starts
//! again. A phase is worked out when it begins and played back over its
//! length, so a big display takes as long as a small one.

mod grid;
mod grow;
mod rng;
mod solve;

use std::time::Duration;

pub use grid::{Area, Cell, Dir, Level, Shape};
pub use grow::Style;
pub use rng::random_seed;

use grid::{Recorder, Step};
use rng::Rng;

/// The shortest time between two updates.
pub const UPDATE: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Grow,
    Search,
    Trace,
    Rest,
    Dissolve,
}

impl Phase {
    #[must_use]
    pub fn length(self) -> Duration {
        Duration::from_secs(match self {
            Self::Grow => 40,
            Self::Search => 11,
            Self::Trace => 4,
            Self::Rest => 8,
            Self::Dissolve => 3,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Maze {
    shape: Shape,
    regions: Vec<Vec<usize>>,
    cells: Vec<Cell>,
    rng: Rng,
    style: Style,
    phase: Phase,
    /// Time spent in the phase.
    spent: Duration,
    steps: Vec<Step>,
    /// Steps already shown.
    done: usize,
    /// Each region's solution, from the search to its trace.
    paths: Vec<Vec<usize>>,
}

impl Maze {
    /// Nothing carved yet; `None` where no two cells join.
    #[must_use]
    pub fn new(shape: Shape, seed: u64) -> Option<Self> {
        let regions = shape.regions();
        if regions.is_empty() {
            return None;
        }
        let mut maze = Self {
            shape,
            regions,
            cells: vec![Cell::default(); shape.len()],
            rng: Rng::new(seed),
            style: Style::Branch,
            phase: Phase::Grow,
            spent: Duration::ZERO,
            steps: Vec::new(),
            done: 0,
            paths: Vec::new(),
        };
        maze.enter(Phase::Grow);
        Some(maze)
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        self.shape
    }

    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    #[must_use]
    pub fn style(&self) -> Style {
        self.style
    }

    /// How long until something changes; `None` when nothing will: the
    /// solved maze has rested and `keep` leaves it there.
    #[must_use]
    pub fn wait(&self, keep: bool) -> Option<Duration> {
        let length = self.phase.length();
        if self.phase == Phase::Rest {
            let left = length.saturating_sub(self.spent);
            return (!keep || !left.is_zero()).then_some(left);
        }
        let next = u32::try_from(self.done + 1).unwrap_or(u32::MAX);
        let all = u32::try_from(self.steps.len()).unwrap_or(u32::MAX).max(1);
        let at = length.mul_f64((f64::from(next) / f64::from(all)).min(1.0));
        Some(at.saturating_sub(self.spent))
    }

    /// `time` passes. Returns the cells that differ from before, in order.
    /// At most one phase ends in a call; `keep` leaves a solved maze
    /// standing.
    pub fn advance(&mut self, time: Duration, keep: bool) -> Vec<usize> {
        self.spent += time;
        let length = self.phase.length();
        let over = self.spent >= length;
        let target = if over {
            self.steps.len()
        } else {
            let part = self.spent.as_secs_f64() / length.as_secs_f64();
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a part of the number of steps"
            )]
            let target = (self.steps.len() as f64 * part + 1e-6) as usize;
            target.min(self.steps.len())
        };
        let mut before = std::collections::BTreeMap::new();
        for step in self.steps.get(self.done..target).unwrap_or_default() {
            let cell = &mut self.cells[step.cell];
            before.entry(step.cell).or_insert(*cell);
            *cell = step.to;
        }
        self.done = self.done.max(target);
        if over {
            match self.phase {
                Phase::Grow => self.enter(Phase::Search),
                Phase::Search => self.enter(Phase::Trace),
                Phase::Trace => self.enter(Phase::Rest),
                Phase::Rest if keep => self.spent = length,
                Phase::Rest => self.enter(Phase::Dissolve),
                Phase::Dissolve => self.enter(Phase::Grow),
            }
        }
        before
            .into_iter()
            .filter(|&(cell, was)| self.cells[cell] != was)
            .map(|(cell, _)| cell)
            .collect()
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.spent = Duration::ZERO;
        self.done = 0;
        let mut cells = self.cells.clone();
        let mut parts = Vec::new();
        if phase == Phase::Grow {
            self.style = Style::ALL[self.rng.below(Style::ALL.len())];
        }
        let paths = std::mem::take(&mut self.paths);
        for (i, region) in self.regions.iter().enumerate() {
            let mut out = Recorder::new(&mut cells);
            match phase {
                Phase::Grow => {
                    grow::grow(self.style, self.shape, region, &mut out, &mut self.rng);
                }
                Phase::Search => {
                    let (from, to) = solve::ends(self.shape, region);
                    self.paths
                        .push(solve::search(self.shape, from, to, &mut out));
                }
                Phase::Trace => {
                    for &cell in paths.get(i).into_iter().flatten() {
                        out.level(cell, Level::Solution);
                    }
                }
                Phase::Rest => {}
                Phase::Dissolve => {
                    let mut order = region.clone();
                    self.rng.shuffle(&mut order);
                    for cell in order {
                        out.clear(cell);
                    }
                }
            }
            parts.push(out.steps);
        }
        self.steps = side_by_side(parts);
    }
}

/// One list in which every part starts and ends together.
fn side_by_side(mut parts: Vec<Vec<Step>>) -> Vec<Step> {
    if parts.len() == 1 {
        return parts.pop().unwrap_or_default();
    }
    #[expect(clippy::cast_precision_loss, reason = "an order, not a position")]
    let mut keyed: Vec<(f64, Step)> = parts
        .into_iter()
        .flat_map(|part| {
            let len = part.len() as f64;
            part.into_iter()
                .enumerate()
                .map(move |(i, step)| ((i + 1) as f64 / len, step))
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|(_, step)| step).collect()
}
