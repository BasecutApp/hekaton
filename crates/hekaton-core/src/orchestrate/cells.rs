//! Which parts of a window changed between two pictures: the window cut into a grid of cells, shared
//! by everything that has to know where something moved and not only that it did.

use super::reflex::small_copy;
use crate::backend::{Image, Point, Rect};
use crate::imaging::CHANGE_THRESHOLD;

/// Columns and rows of the grid.
pub(crate) const COLS: usize = 48;
pub(crate) const ROWS: usize = 27;
/// Pixels of a small copy that must differ for a cell to count (one or two are noise).
const CELL_PIXELS: usize = 3;

/// A set of cells.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Cells([u64; ROWS]);

impl Cells {
    pub(crate) fn none() -> Self {
        Self([0; ROWS])
    }

    pub(crate) fn all() -> Self {
        Self([(1 << COLS) - 1; ROWS])
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(|r| *r == 0)
    }

    fn set(&mut self, col: usize, row: usize) {
        self.0[row.min(ROWS - 1)] |= 1 << col.min(COLS - 1);
    }

    pub(crate) fn add(&mut self, other: &Cells) {
        for (a, b) in self.0.iter_mut().zip(other.0) {
            *a |= b;
        }
    }

    /// The first and last column and row that hold a cell, and how many cells there are.
    pub(crate) fn span(&self) -> Option<(usize, usize, usize, usize, usize)> {
        let rows = || self.0.iter().enumerate().filter(|(_, r)| **r != 0);
        let (r0, r1) = (rows().next()?.0, rows().next_back()?.0);
        let all = self.0.iter().fold(0, |a, r| a | r);
        let count = self.0.iter().map(|r| r.count_ones() as usize).sum();
        Some((
            all.trailing_zeros() as usize,
            r0,
            63 - all.leading_zeros() as usize,
            r1,
            count,
        ))
    }

    /// The cells of `self` that are not in `other`.
    pub(crate) fn without(&self, other: &Cells) -> Cells {
        let mut out = self.clone();
        for (a, b) in out.0.iter_mut().zip(other.0) {
            *a &= !b;
        }
        out
    }

    /// The cells of `self` that are also in `other`.
    pub(crate) fn within(&self, other: &Cells) -> Cells {
        let mut out = self.clone();
        for (a, b) in out.0.iter_mut().zip(other.0) {
            *a &= b;
        }
        out
    }

    /// The cell under `p` and its neighbours, for a grid over `area`.
    pub(crate) fn around(p: Point, area: Rect) -> Cells {
        let mut out = Cells::none();
        let at = |v: i32, from: i32, size: i32, n: usize| {
            i64::from(v - from) * n as i64 / i64::from(size.max(1))
        };
        let (col, row) = (
            at(p.x, area.left, area.width(), COLS),
            at(p.y, area.top, area.height(), ROWS),
        );
        for r in row - 1..=row + 1 {
            for c in col - 1..=col + 1 {
                if (0..COLS as i64).contains(&c) && (0..ROWS as i64).contains(&r) {
                    out.set(c as usize, r as usize);
                }
            }
        }
        out
    }
}

/// A picture small enough to compare in well under a millisecond, in colour.
pub(crate) fn small(img: &Image) -> super::StepResult<Image> {
    small_copy(img)
}

/// The cells in which two small pictures of the same area differ; all of them when the sizes do.
pub(crate) fn changed(a: &Image, b: &Image) -> Cells {
    if (a.width(), a.height()) != (b.width(), b.height()) {
        return Cells::all();
    }
    let (w, h) = (a.width() as usize, a.height() as usize);
    let mut hits = [[0u16; COLS]; ROWS];
    let pairs = a
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0);
    for (i, (p, q)) in pairs.enumerate() {
        if (0..3).any(|c| (i16::from(p[c]) - i16::from(q[c])).abs() > CHANGE_THRESHOLD) {
            let (x, y) = (i % w, i / w);
            hits[y * ROWS / h][x * COLS / w] += 1;
        }
    }
    let mut out = Cells::none();
    for (r, row) in hits.iter().enumerate() {
        for (c, n) in row.iter().enumerate() {
            if usize::from(*n) >= CELL_PIXELS.min((w * h / (COLS * ROWS)).max(1)) {
                out.set(c, r);
            }
        }
    }
    out
}
