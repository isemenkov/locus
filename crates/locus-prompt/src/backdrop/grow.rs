use super::grid::{Dir, Level, Recorder, Shape};
use super::rng::Rng;

/// Fronts a [`Style::Fronts`] region starts from, at most.
const SEEDS: usize = 8;
/// Cells there are for each front.
const CELLS_PER_SEED: usize = 60;

/// How a maze grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// One winding branch: recursive backtracker.
    Branch,
    /// Many fronts at once that merge: Prim with several seeds.
    Fronts,
    /// Paths that wander and erase their loops: Wilson.
    Wander,
}

impl Style {
    pub const ALL: [Self; 3] = [Self::Branch, Self::Fronts, Self::Wander];
}

/// Joins every cell of `region` without a loop.
pub(super) fn grow(
    style: Style,
    shape: Shape,
    region: &[usize],
    out: &mut Recorder<'_>,
    rng: &mut Rng,
) {
    match style {
        Style::Branch => branch(shape, region, out, rng),
        Style::Fronts => fronts(shape, region, out, rng),
        Style::Wander => wander(shape, region, out, rng),
    }
}

fn branch(shape: Shape, region: &[usize], out: &mut Recorder<'_>, rng: &mut Rng) {
    let mut stack = vec![region[rng.below(region.len())]];
    out.level(stack[0], Level::Corridor);
    while let Some(&cell) = stack.last() {
        let free: Vec<_> = shape
            .neighbours(cell)
            .filter(|&(_, next)| out.cells[next].level == Level::Empty)
            .collect();
        if free.is_empty() {
            stack.pop();
            continue;
        }
        let (dir, next) = free[rng.below(free.len())];
        out.level(next, Level::Corridor);
        out.link(cell, dir, next);
        stack.push(next);
    }
}

fn fronts(shape: Shape, region: &[usize], out: &mut Recorder<'_>, rng: &mut Rng) {
    let mut trees: Vec<usize> = (0..shape.len()).collect();
    let mut edges = Vec::new();
    let start = |cell: usize, out: &mut Recorder<'_>, edges: &mut Vec<_>| {
        out.level(cell, Level::Corridor);
        edges.extend(shape.neighbours(cell).map(|(dir, next)| (cell, dir, next)));
    };
    for _ in 0..(region.len() / CELLS_PER_SEED).clamp(1, SEEDS) {
        let cell = region[rng.below(region.len())];
        if out.cells[cell].level == Level::Empty {
            start(cell, out, &mut edges);
        }
    }
    while !edges.is_empty() {
        let (cell, dir, next) = edges.swap_remove(rng.below(edges.len()));
        let (from, to) = (root(&mut trees, cell), root(&mut trees, next));
        if from == to {
            continue;
        }
        if out.cells[next].level == Level::Empty {
            start(next, out, &mut edges);
        }
        out.link(cell, dir, next);
        trees[to] = from;
    }
}

fn root(trees: &mut [usize], mut cell: usize) -> usize {
    while trees[cell] != cell {
        trees[cell] = trees[trees[cell]];
        cell = trees[cell];
    }
    cell
}

fn wander(shape: Shape, region: &[usize], out: &mut Recorder<'_>, rng: &mut Rng) {
    let mut order = region.to_vec();
    rng.shuffle(&mut order);
    out.level(order[0], Level::Corridor);
    for &first in &order[1..] {
        if out.cells[first].level != Level::Empty {
            continue;
        }
        let mut path: Vec<(usize, Dir)> = Vec::new();
        let mut cell = first;
        out.level(cell, Level::Trail);
        loop {
            let around: Vec<_> = shape.neighbours(cell).collect();
            let (dir, next) = around[rng.below(around.len())];
            match out.cells[next].level {
                Level::Empty => {
                    path.push((cell, dir));
                    out.level(next, Level::Trail);
                    out.link(cell, dir, next);
                    cell = next;
                }
                Level::Trail => {
                    while cell != next {
                        let Some((before, dir)) = path.pop() else {
                            break;
                        };
                        out.unlink(before, dir, cell);
                        out.clear(cell);
                        cell = before;
                    }
                }
                Level::Corridor | Level::Solution => {
                    out.link(cell, dir, next);
                    out.level(cell, Level::Corridor);
                    for &(cell, _) in path.iter().rev() {
                        out.level(cell, Level::Corridor);
                    }
                    break;
                }
            }
        }
    }
}
