use std::collections::VecDeque;

use super::grid::{Level, Recorder, Shape};

/// The two ends of a region's solution: its cells nearest to the top left
/// and to the bottom right corner.
pub(super) fn ends(shape: Shape, region: &[usize]) -> (usize, usize) {
    let diagonal = |&cell: &usize| (cell % shape.cols + cell / shape.cols, cell);
    let first = region.iter().copied().min_by_key(diagonal);
    let last = region.iter().copied().max_by_key(diagonal);
    (first.unwrap_or(0), last.unwrap_or(0))
}

/// Marks the cells a breadth-first search from `from` visits until it
/// finds `to`. Returns the path between them, from `to` back.
pub(super) fn search(shape: Shape, from: usize, to: usize, out: &mut Recorder<'_>) -> Vec<usize> {
    let mut previous = vec![None; shape.len()];
    previous[from] = Some(from);
    let mut queue = VecDeque::from([from]);
    while let Some(cell) = queue.pop_front() {
        out.level(cell, Level::Trail);
        if cell == to {
            break;
        }
        for (dir, next) in shape.neighbours(cell) {
            if out.cells[cell].open(dir) && previous[next].is_none() {
                previous[next] = Some(cell);
                queue.push_back(next);
            }
        }
    }
    let mut path = vec![to];
    let mut cell = to;
    while let Some(before) = previous[cell].filter(|&before| before != cell) {
        path.push(before);
        cell = before;
    }
    path
}
