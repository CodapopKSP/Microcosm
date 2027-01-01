//! Scalar fields on regular grids (minerals, detritus, temperature).

use glam::Vec2;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Row-major grid of `f32`, cell `(x, y)` covers `[x·cell, (x+1)·cell) × [y·cell, (y+1)·cell)`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Field {
    pub nx: usize,
    pub ny: usize,
    pub cell: f32,
    pub data: Vec<f32>,
    /// Cells that are solid rock (no content, no flux). Same layout as `data`.
    pub solid: Vec<bool>,
    #[serde(skip)]
    scratch: Vec<f32>,
    /// Where the water is, found from `solid` when first needed (see [`Field::find_water`]).
    #[serde(skip)]
    pub(crate) water: Runs,
    /// The same, and the rock right beside it (which shows when a picture of it is smoothed).
    #[serde(skip)]
    near_water: Runs,
}

/// The runs of cells in each row that matter, as `(first, past the last)`: often half of a grid is
/// inside rock, and nothing there is worked out.
#[derive(Clone, Debug, Default)]
pub(crate) struct Runs {
    /// Where each row's runs start in `runs`, and where the last one's end. Empty = not found yet.
    rows: Vec<usize>,
    runs: Vec<(usize, usize)>,
}

impl Runs {
    fn find(nx: usize, ny: usize, wanted: impl Fn(usize, usize) -> bool) -> Runs {
        let mut found = Runs {
            rows: vec![0],
            runs: Vec::new(),
        };
        for y in 0..ny {
            let mut x = 0;
            while x < nx {
                let start = x;
                while x < nx && wanted(x, y) {
                    x += 1;
                }
                if x > start {
                    found.runs.push((start, x));
                }
                x += 1;
            }
            found.rows.push(found.runs.len());
        }
        found
    }

    #[inline]
    pub fn row(&self, y: usize) -> &[(usize, usize)] {
        &self.runs[self.rows[y]..self.rows[y + 1]]
    }

    /// Go through every cell in the runs of a grid `nx` wide, by index in ascending order.
    #[inline]
    pub fn each(&self, nx: usize, mut f: impl FnMut(usize)) {
        for y in 0..self.rows.len().saturating_sub(1) {
            for &(a, b) in self.row(y) {
                (y * nx + a..y * nx + b).for_each(&mut f);
            }
        }
    }
}

impl Field {
    pub fn new(width: f32, height: f32, cell: f32, value: f32) -> Self {
        let nx = (width / cell).ceil().max(1.0) as usize;
        let ny = (height / cell).ceil().max(1.0) as usize;
        Self {
            nx,
            ny,
            cell,
            data: vec![value; nx * ny],
            solid: vec![false; nx * ny],
            scratch: Vec::new(),
            water: Runs::default(),
            near_water: Runs::default(),
        }
    }

    /// To be called when `solid` has changed: where the water is has to be found anew.
    pub(crate) fn rock_changed(&mut self) {
        self.water = Runs::default();
        self.near_water = Runs::default();
    }

    /// Find where the water is, unless that's known. What was left inside rock is cleared, as from
    /// here on it's skipped.
    pub(crate) fn find_water(&mut self) {
        if !self.water.rows.is_empty() {
            return;
        }
        let (nx, ny) = (self.nx, self.ny);
        self.scratch.clear();
        self.scratch.resize(self.data.len(), 0.0);
        for (v, _) in self.data.iter_mut().zip(&self.solid).filter(|(_, rock)| **rock) {
            *v = 0.0;
        }
        let solid = &self.solid;
        self.water = Runs::find(nx, ny, |x, y| !solid[y * nx + x]);
        self.near_water = Runs::find(nx, ny, |x, y| {
            let (x1, y1) = ((x + 1).min(nx - 1), (y + 1).min(ny - 1));
            (y.saturating_sub(1)..=y1)
                .any(|y| solid[y * nx + x.saturating_sub(1)..=y * nx + x1].contains(&false))
        });
    }

    /// The cells of row `y` in the water or right beside it, for drawing.
    pub fn near_water(&self, y: usize) -> impl Iterator<Item = usize> {
        let known = !self.near_water.rows.is_empty();
        let runs = if known { self.near_water.row(y) } else { &[] };
        let all = if known { 0..0 } else { 0..self.nx };
        runs.iter().flat_map(|&(a, b)| a..b).chain(all)
    }

    /// Go through the water in parallel, row by row: `f` gets the row and each run of cells.
    pub(crate) fn each_water_row(&mut self, f: impl Fn(usize, &mut [f32]) + Sync) {
        self.find_water();
        let water = &self.water;
        self.data
            .par_chunks_mut(self.nx)
            .enumerate()
            .for_each(|(y, row)| {
                for &(a, b) in water.row(y) {
                    f(y, &mut row[a..b]);
                }
            });
    }

    #[inline]
    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.nx + x
    }

    #[inline]
    pub fn coords(&self, pos: Vec2) -> (usize, usize) {
        let x = ((pos.x / self.cell) as isize).clamp(0, self.nx as isize - 1) as usize;
        let y = ((pos.y / self.cell) as isize).clamp(0, self.ny as isize - 1) as usize;
        (x, y)
    }

    #[inline]
    pub fn index_at(&self, pos: Vec2) -> usize {
        let (x, y) = self.coords(pos);
        self.index(x, y)
    }

    /// Index of the cell at `pos`, or of a neighboring water cell if that one is rock
    /// (bodies resting on rock sit partly inside rock cells). Prefers the cell above.
    pub fn water_index_at(&self, pos: Vec2) -> usize {
        let (x, y) = self.coords(pos);
        let i = self.index(x, y);
        if !self.solid[i] {
            return i;
        }
        for (dx, dy) in [
            (0, 1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (1, 1),
            (0, -1),
            (-1, -1),
            (1, -1),
        ] {
            let (nx, ny) = (x as isize + dx, y as isize + dy);
            if nx >= 0 && ny >= 0 && (nx as usize) < self.nx && (ny as usize) < self.ny {
                let j = self.index(nx as usize, ny as usize);
                if !self.solid[j] {
                    return j;
                }
            }
        }
        i
    }

    /// Nearest-cell value.
    #[inline]
    pub fn get(&self, pos: Vec2) -> f32 {
        self.data[self.index_at(pos)]
    }

    /// Bilinear sample between cell centers.
    pub fn sample(&self, pos: Vec2) -> f32 {
        let fx = (pos.x / self.cell - 0.5).clamp(0.0, (self.nx - 1) as f32);
        let fy = (pos.y / self.cell - 0.5).clamp(0.0, (self.ny - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.nx - 1);
        let y1 = (y0 + 1).min(self.ny - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let a = self.data[self.index(x0, y0)];
        let b = self.data[self.index(x1, y0)];
        let c = self.data[self.index(x0, y1)];
        let d = self.data[self.index(x1, y1)];
        let top = a + (b - a) * tx;
        let bottom = c + (d - c) * tx;
        top + (bottom - top) * ty
    }

    /// Central-difference gradient over `distance` (per unit length).
    pub fn gradient(&self, pos: Vec2, distance: f32) -> Vec2 {
        let d = distance.max(self.cell * 0.5);
        let gx = self.sample(pos + Vec2::new(d, 0.0)) - self.sample(pos - Vec2::new(d, 0.0));
        let gy = self.sample(pos + Vec2::new(0.0, d)) - self.sample(pos - Vec2::new(0.0, d));
        Vec2::new(gx, gy) / (2.0 * d)
    }

    /// Add to the water cell at (or next to) `pos`; content put in rock would be lost.
    #[inline]
    pub fn add(&mut self, pos: Vec2, amount: f32) {
        let i = self.water_index_at(pos);
        self.data[i] += amount;
    }

    pub fn total(&self) -> f64 {
        self.data.iter().map(|&v| v as f64).sum()
    }

    pub fn cell_area(&self) -> f32 {
        self.cell * self.cell
    }

    /// Explicit diffusion with no flux into solid cells. `rate = D·dt/cell²`, must be ≤ 0.25.
    pub fn diffuse(&mut self, rate: f32) {
        let rate = rate.clamp(0.0, 0.24);
        if rate <= 0.0 {
            return;
        }
        self.find_water();
        let (nx, ny) = (self.nx, self.ny);
        let (data, solid, water) = (&self.data, &self.solid, &self.water);
        self.scratch
            .par_chunks_mut(nx)
            .enumerate()
            .for_each(|(y, row)| {
                let at = |y: usize| (&data[y * nx..][..nx], &solid[y * nx..][..nx]);
                let (here, rock) = at(y);
                // (At the grid's edges, the cell itself: no difference, so nothing flows.)
                let (below, rock_below) = at(y.saturating_sub(1));
                let (above, rock_above) = at((y + 1).min(ny - 1));
                let flow = |from: f32, to: f32, rock: bool| if rock { 0.0 } else { from - to };
                for &(a, b) in water.row(y) {
                    // Along the row, only the ends of a run can be next to rock.
                    let ends = |x: usize| {
                        let (l, r) = (x.saturating_sub(1), (x + 1).min(nx - 1));
                        flow(here[l], here[x], rock[l]) + flow(here[r], here[x], rock[r])
                    };
                    let up_down = |x: usize, v: f32, flux: f32| {
                        let flux = flux + flow(below[x], v, rock_below[x]);
                        v + rate * (flux + flow(above[x], v, rock_above[x]))
                    };
                    row[a] = up_down(a, here[a], ends(a));
                    row[b - 1] = up_down(b - 1, here[b - 1], ends(b - 1));
                    if b - a > 2 {
                        let n = b - a - 2;
                        let (l, m, r) = (&here[a..][..n], &here[a + 1..][..n], &here[a + 2..][..n]);
                        let (d, u) = (&below[a + 1..][..n], &above[a + 1..][..n]);
                        let (rd, ru) = (&rock_below[a + 1..][..n], &rock_above[a + 1..][..n]);
                        let out = &mut row[a + 1..][..n];
                        for x in 0..n {
                            let v = m[x];
                            let flux = (l[x] - v) + (r[x] - v) + flow(d[x], v, rd[x]);
                            out[x] = v + rate * (flux + flow(u[x], v, ru[x]));
                        }
                    }
                }
            });
        std::mem::swap(&mut self.data, &mut self.scratch);
    }

    /// Move a fraction of each cell's content one cell vertically (`up` or down),
    /// stopping at solid cells and the grid edge. Mass-conserving.
    pub fn advect_vertical(&mut self, fraction: f32, up: bool, column_mask: Option<&[bool]>) {
        let fraction = fraction.clamp(0.0, 1.0);
        if fraction <= 0.0 {
            return;
        }
        self.shift_rows(up, |x| match column_mask {
            Some(mask) if !mask[x] => 0.0,
            _ => fraction,
        });
    }

    /// Move content up each column by that column's own fraction of a cell (0 = still).
    pub fn rise_columns(&mut self, fractions: &[f32]) {
        if fractions.iter().all(|&f| f <= 0.0) {
            return;
        }
        self.shift_rows(true, |x| {
            fractions.get(x).map_or(0.0, |f| f.clamp(0.0, 1.0))
        });
    }

    /// Move `fraction(x)` of each cell's content one cell up or down, all at once: what a cell
    /// gives and gets depends only on the contents before, so the rows can go in parallel.
    fn shift_rows(&mut self, up: bool, fraction: impl Fn(usize) -> f32 + Sync) {
        self.find_water();
        let (nx, ny) = (self.nx, self.ny);
        let (data, solid, water) = (&self.data, &self.solid, &self.water);
        self.scratch
            .par_chunks_mut(nx)
            .enumerate()
            .for_each(|(y, out)| {
                let row = |y: usize| (&data[y * nx..][..nx], &solid[y * nx..][..nx]);
                let here = row(y).0;
                let (above, below) = ((y + 1 < ny).then(|| y + 1), y.checked_sub(1));
                let (to, from) = if up { (above, below) } else { (below, above) };
                for &(a, b) in water.row(y) {
                    out[a..b].copy_from_slice(&here[a..b]);
                    if let Some(to) = to {
                        let (_, rock_to) = row(to);
                        for x in a..b {
                            if !rock_to[x] {
                                out[x] -= here[x] * fraction(x);
                            }
                        }
                    }
                    if let Some(from) = from {
                        let (content, rock_from) = row(from);
                        for x in a..b {
                            if !rock_from[x] {
                                out[x] += content[x] * fraction(x);
                            }
                        }
                    }
                }
            });
        std::mem::swap(&mut self.data, &mut self.scratch);
    }

    /// Multiply every cell by `factor`.
    pub fn decay(&mut self, factor: f32) {
        let keep = factor.clamp(0.0, 1.0);
        self.each_water_row(|_, cells| {
            for v in cells {
                *v -= *v * (1.0 - keep);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffusion_conserves_mass_and_spreads() {
        let mut f = Field::new(320.0, 320.0, 32.0, 0.0);
        f.add(Vec2::new(160.0, 160.0), 100.0);
        f.solid[0] = true;
        let before = f.total();
        for _ in 0..50 {
            f.diffuse(0.2);
        }
        assert!((f.total() - before).abs() < 1e-3);
        assert!(f.get(Vec2::new(100.0, 160.0)) > 0.0);
        assert_eq!(f.data[0], 0.0);
    }

    #[test]
    fn advection_moves_content_down_and_stops_at_rock() {
        let mut f = Field::new(32.0, 320.0, 32.0, 0.0);
        f.add(Vec2::new(16.0, 300.0), 10.0);
        f.solid[0] = true;
        for _ in 0..200 {
            f.advect_vertical(0.5, false, None);
        }
        assert!((f.total() - 10.0).abs() < 1e-4);
        assert!(
            f.data[f.index(0, 1)] > 9.9,
            "should settle on top of the rock"
        );
    }

    #[test]
    fn rock_that_comes_and_goes_leaves_nothing_behind() {
        let mut f = Field::new(320.0, 320.0, 32.0, 1.0);
        f.diffuse(0.2);
        let (rock, water) = (f.index(5, 5), f.index(6, 5));
        // Rock rises over a cell: what it held is gone, and nothing flows in.
        f.solid[rock] = true;
        f.rock_changed();
        for _ in 0..3 {
            f.diffuse(0.2);
            f.advect_vertical(0.5, false, None);
            assert_eq!(f.data[rock], 0.0);
        }
        assert!(f.near_water(5).any(|x| x == 5), "it's beside water");
        // And the water comes back into it from around.
        f.solid[rock] = false;
        f.rock_changed();
        let before = f.total();
        f.diffuse(0.2);
        assert!(f.data[rock] > 0.0 && f.data[water] > 0.0);
        assert!((f.total() - before).abs() < 1e-3);
    }

    #[test]
    fn bilinear_sampling_is_smooth() {
        let mut f = Field::new(64.0, 32.0, 32.0, 0.0);
        f.data[1] = 1.0;
        let mid = f.sample(Vec2::new(32.0, 16.0));
        assert!((mid - 0.5).abs() < 1e-5);
        let g = f.gradient(Vec2::new(32.0, 16.0), 16.0);
        assert!(g.x > 0.0);
    }
}
