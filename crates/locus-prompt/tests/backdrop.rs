#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use locus_prompt::backdrop::{Area, Cell, Dir, Level, Maze, Phase, Shape, Style, UPDATE};
use proptest::prelude::*;

fn shape(cols: usize, rows: usize, clear: Option<(usize, usize, usize, usize)>) -> Shape {
    Shape {
        cols,
        rows,
        clear: clear.map(|(x0, y0, x1, y1)| Area { x0, y0, x1, y1 }),
    }
}

/// Runs to the end of the phase.
fn finish(maze: &mut Maze) {
    let phase = maze.phase();
    maze.advance(phase.length(), false);
    assert_ne!(maze.phase(), phase);
}

fn open(maze: &Maze, cell: usize) -> Vec<usize> {
    Dir::ALL
        .into_iter()
        .filter(|&dir| maze.cells()[cell].open(dir))
        .map(|dir| {
            let next = maze.shape().neighbour(cell, dir);
            next.expect("no opening leads out of the maze")
        })
        .collect()
}

/// Everything reached from `cell` through `next`.
fn reach(cell: usize, next: impl Fn(usize) -> Vec<usize>) -> BTreeSet<usize> {
    let mut seen = BTreeSet::from([cell]);
    let mut queue = VecDeque::from([cell]);
    while let Some(cell) = queue.pop_front() {
        for next in next(cell) {
            if seen.insert(next) {
                queue.push_back(next);
            }
        }
    }
    seen
}

fn regions(shape: Shape) -> Vec<BTreeSet<usize>> {
    let mut left: BTreeSet<usize> = (0..shape.len()).filter(|&c| shape.exists(c)).collect();
    let mut regions = Vec::new();
    while let Some(&cell) = left.first() {
        let region = reach(cell, |cell| {
            let next = Dir::ALL.into_iter().map(|dir| shape.neighbour(cell, dir));
            next.flatten().collect()
        });
        left.retain(|cell| !region.contains(cell));
        if region.len() > 1 {
            regions.push(region);
        }
    }
    regions
}

fn shapes() -> impl Strategy<Value = Shape> {
    let clear = proptest::option::of((0..24usize, 0..16usize, 0..24usize, 0..16usize));
    (0..24usize, 0..16usize, clear).prop_map(|(cols, rows, clear)| {
        let clear = clear.map(|(x, y, w, h)| (x, y, x + w, y + h));
        shape(cols, rows, clear)
    })
}

proptest! {
    #[test]
    fn a_grown_maze_joins_every_cell_without_loops(shape in shapes(), seed: u64) {
        let expected = regions(shape);
        let Some(mut maze) = Maze::new(shape, seed) else {
            prop_assert!(expected.is_empty());
            return Ok(());
        };
        prop_assert!(maze.cells().iter().all(|&cell| cell == Cell::default()));
        finish(&mut maze);
        let mut carved: BTreeSet<usize> = BTreeSet::new();
        for region in &expected {
            let first = *region.first().unwrap();
            prop_assert_eq!(&reach(first, |cell| open(&maze, cell)), region);
            let ends: usize = region.iter().map(|&cell| open(&maze, cell).len()).sum();
            prop_assert_eq!(ends, 2 * (region.len() - 1), "one opening less than cells");
            carved.extend(region);
        }
        for (cell, state) in maze.cells().iter().enumerate() {
            let level = if carved.contains(&cell) { Level::Corridor } else { Level::Empty };
            prop_assert_eq!(state.level, level);
        }
    }

    #[test]
    fn the_solution_is_one_path_between_two_ends(shape in shapes(), seed: u64) {
        let Some(mut maze) = Maze::new(shape, seed) else {
            return Ok(());
        };
        for phase in [Phase::Grow, Phase::Search, Phase::Trace] {
            prop_assert_eq!(maze.phase(), phase);
            finish(&mut maze);
        }
        let solution = |cell: usize| maze.cells()[cell].level == Level::Solution;
        for region in regions(shape) {
            let path: Vec<usize> = region.iter().copied().filter(|&c| solution(c)).collect();
            let along = |cell: usize| -> Vec<usize> {
                open(&maze, cell).into_iter().filter(|&c| solution(c)).collect()
            };
            prop_assert!(path.len() > 1);
            prop_assert_eq!(reach(path[0], along).len(), path.len(), "in one piece");
            let ends = path.iter().filter(|&&cell| along(cell).len() == 1).count();
            prop_assert_eq!(ends, 2);
            prop_assert!(path.iter().all(|&cell| along(cell).len() <= 2), "no branch");
        }
    }

    #[test]
    fn a_step_reports_exactly_the_cells_that_differ(
        shape in shapes(),
        seed: u64,
        times in proptest::collection::vec(1..9000u64, 1..60),
    ) {
        let (Some(mut maze), Some(mut same)) = (Maze::new(shape, seed), Maze::new(shape, seed))
        else {
            return Ok(());
        };
        for time in times {
            let before = maze.cells().to_vec();
            let time = Duration::from_millis(time);
            let changed = maze.advance(time, false);
            let differ: Vec<usize> = (0..shape.len())
                .filter(|&cell| before[cell] != maze.cells()[cell])
                .collect();
            prop_assert_eq!(&changed, &differ);
            prop_assert!(changed.iter().all(|&cell| shape.exists(cell)));
            prop_assert_eq!(same.advance(time, false), changed, "the same seed");
        }
    }
}

#[test]
fn a_clear_area_across_the_grid_leaves_a_maze_on_each_side() {
    let mut maze = Maze::new(shape(20, 10, Some((8, 0, 12, 10))), 1).unwrap();
    finish(&mut maze);
    finish(&mut maze);
    finish(&mut maze);
    let solved = |columns: std::ops::Range<usize>| {
        maze.cells()
            .iter()
            .enumerate()
            .any(|(i, cell)| columns.contains(&(i % 20)) && cell.level == Level::Solution)
    };
    assert!(solved(0..8) && solved(12..20) && !solved(8..12));
}

#[test]
fn without_room_there_is_no_maze() {
    assert!(Maze::new(shape(0, 9, None), 1).is_none());
    assert!(Maze::new(shape(1, 1, None), 1).is_none());
    assert!(Maze::new(shape(5, 5, Some((0, 0, 9, 9))), 1).is_none());
    assert!(Maze::new(shape(2, 1, None), 1).is_some());
}

#[test]
fn every_style_comes_up() {
    let styles: Vec<Style> = (0..40)
        .map(|seed| Maze::new(shape(4, 4, None), seed).unwrap().style())
        .collect();
    assert!(Style::ALL.iter().all(|style| styles.contains(style)));
}

/// A run at the pace of the screen: the maze says when it moves next.
#[test]
fn a_round_takes_as_long_on_every_display_and_then_starts_again() {
    for (cols, rows) in [(8, 5), (80, 45), (160, 90)] {
        let mut maze = Maze::new(shape(cols, rows, None), 7).unwrap();
        let mut lengths = Vec::new();
        for phase in [
            Phase::Grow,
            Phase::Search,
            Phase::Trace,
            Phase::Rest,
            Phase::Dissolve,
        ] {
            let mut time = Duration::ZERO;
            while maze.phase() == phase {
                let wait = maze.wait(false).unwrap().max(UPDATE);
                maze.advance(wait, false);
                time += wait;
            }
            assert!(
                time.abs_diff(phase.length()) <= UPDATE,
                "{phase:?} took {time:?}"
            );
            lengths.push(time);
        }
        assert_eq!(maze.phase(), Phase::Grow);
        assert!(maze.cells().iter().all(|&cell| cell == Cell::default()));
    }
}

#[test]
fn left_alone_the_solved_maze_stays_until_somebody_is_back() {
    let mut maze = Maze::new(shape(20, 10, None), 3).unwrap();
    for _ in 0..3 {
        finish(&mut maze);
    }
    assert_eq!(maze.phase(), Phase::Rest);
    assert_eq!(maze.wait(true), Some(Phase::Rest.length()));
    let solved = maze.cells().to_vec();
    maze.advance(Phase::Rest.length(), true);
    assert_eq!(maze.wait(true), None, "nothing to wake up for");
    assert_eq!(maze.cells(), solved);

    assert_eq!(maze.wait(false), Some(Duration::ZERO));
    maze.advance(UPDATE, false);
    assert_eq!(maze.phase(), Phase::Dissolve);
}
