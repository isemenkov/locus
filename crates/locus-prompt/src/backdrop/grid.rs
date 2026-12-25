/// How a cell is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// Nothing carved yet, or dissolved.
    #[default]
    Empty,
    Corridor,
    /// Visited by the search, or part of a path that still wanders.
    Trail,
    Solution,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Right,
    Down,
    Left,
    Up,
}

impl Dir {
    pub const ALL: [Self; 4] = [Self::Right, Self::Down, Self::Left, Self::Up];

    fn bit(self) -> u8 {
        1 << self as u8
    }

    fn opposite(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::Up => Self::Down,
        }
    }
}

/// One cell: its level and the sides open to a neighbour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub level: Level,
    links: u8,
}

impl Cell {
    #[must_use]
    pub fn open(self, dir: Dir) -> bool {
        self.links & dir.bit() != 0
    }
}

/// Cells `x0..x1` by `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    fn contains(self, x: usize, y: usize) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }
}

/// Where cells are: a rectangle without its clear area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub cols: usize,
    pub rows: usize,
    pub clear: Option<Area>,
}

impl Shape {
    #[must_use]
    pub fn len(self) -> usize {
        self.cols * self.rows
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn exists(self, cell: usize) -> bool {
        cell < self.len()
            && self
                .clear
                .is_none_or(|area| !area.contains(cell % self.cols, cell / self.cols))
    }

    #[must_use]
    pub fn neighbour(self, cell: usize, dir: Dir) -> Option<usize> {
        let (x, y) = (cell % self.cols, cell / self.cols);
        let next = match dir {
            Dir::Right => (x + 1 < self.cols).then(|| cell + 1),
            Dir::Down => (y + 1 < self.rows).then(|| cell + self.cols),
            Dir::Left => (x > 0).then(|| cell - 1),
            Dir::Up => (y > 0).then(|| cell - self.cols),
        }?;
        self.exists(next).then_some(next)
    }

    pub(super) fn neighbours(self, cell: usize) -> impl Iterator<Item = (Dir, usize)> {
        Dir::ALL
            .into_iter()
            .filter_map(move |dir| Some((dir, self.neighbour(cell, dir)?)))
    }

    /// The cells in groups that reach each other, without the lone ones:
    /// the clear area may cut the rectangle apart.
    pub(super) fn regions(self) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.len()];
        let mut regions = Vec::new();
        for first in (0..self.len()).filter(|&cell| self.exists(cell)) {
            if seen[first] {
                continue;
            }
            seen[first] = true;
            let mut region = vec![first];
            let mut at = 0;
            while let Some(&cell) = region.get(at) {
                at += 1;
                for (_, next) in self.neighbours(cell) {
                    if !seen[next] {
                        seen[next] = true;
                        region.push(next);
                    }
                }
            }
            if region.len() > 1 {
                regions.push(region);
            }
        }
        regions
    }
}

/// `cell` becomes `to`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    pub(super) cell: usize,
    pub(super) to: Cell,
}

/// Cells that note each change made to them, to be played back in time.
pub(super) struct Recorder<'a> {
    pub(super) cells: &'a mut [Cell],
    pub(super) steps: Vec<Step>,
}

impl<'a> Recorder<'a> {
    pub(super) fn new(cells: &'a mut [Cell]) -> Self {
        Self {
            cells,
            steps: Vec::new(),
        }
    }

    fn set(&mut self, cell: usize, to: Cell) {
        if self.cells[cell] != to {
            self.cells[cell] = to;
            self.steps.push(Step { cell, to });
        }
    }

    pub(super) fn level(&mut self, cell: usize, level: Level) {
        let links = self.cells[cell].links;
        self.set(cell, Cell { level, links });
    }

    pub(super) fn link(&mut self, from: usize, dir: Dir, to: usize) {
        for (cell, dir) in [(from, dir), (to, dir.opposite())] {
            let Cell { level, links } = self.cells[cell];
            let links = links | dir.bit();
            self.set(cell, Cell { level, links });
        }
    }

    pub(super) fn unlink(&mut self, from: usize, dir: Dir, to: usize) {
        for (cell, dir) in [(from, dir), (to, dir.opposite())] {
            let Cell { level, links } = self.cells[cell];
            let links = links & !dir.bit();
            self.set(cell, Cell { level, links });
        }
    }

    pub(super) fn clear(&mut self, cell: usize) {
        self.set(cell, Cell::default());
    }
}
