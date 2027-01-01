//! Storeys that the map view would look for on another floor of the plan. The
//! published ranges are mostly one set for a whole map. They do not fit a house
//! with lower storeys or on a hill.
use super::super::Xz;
use super::grid::Grid;
use super::levels::{Floors, EYES};
use serde_json::{json, Value};

/// An area with the same floors all over it, and at least one moved.
pub struct Moved {
    pub cells: Vec<usize>,
    /// The floors from the bottom up, and where each starts.
    pub floors: Vec<(usize, f32)>,
}

impl Moved {
    /// The map view gets the height of the feet from the log, and that of the
    /// camera from a screenshot. Both have to lead to the right floor.
    pub fn find(grid: &Grid, floors: &Floors, heights: &[Vec<f32>]) -> Vec<Self> {
        let moved = |cell: usize, y: f32| {
            let p = grid.center(cell);
            let shown = |up: f64| {
                let floor = floors.chosen(p, f64::from(y) + up).unwrap_or(0);
                heights[floor][cell] == y
            };
            floors.measured(p, y).is_none() && !(shown(0.0) && shown(EYES))
        };
        let known = |cell: usize| (0..heights.len()).filter(move |&n| !heights[n][cell].is_nan());
        // The floors over each cell as bits, or none where all are right.
        let bits = |cell: usize| {
            let any = known(cell).any(|n| moved(cell, heights[n][cell]));
            known(cell)
                .filter(|_| any)
                .fold(0u32, |bits, n| bits | (1 << n))
        };
        let bits: Vec<_> = (0..grid.len()).map(bits).collect();
        let mask: Vec<_> = bits.iter().map(|&b| b != 0).collect();
        let areas = grid.parts(&mask, |a, b| bits[a] == bits[b]);
        let area = |cells: Vec<usize>| {
            let lowest = |n: usize| {
                let all = cells.iter().map(|&cell| heights[n][cell]);
                all.fold(f32::INFINITY, f32::min)
            };
            let mut floors: Vec<_> = known(cells[0]).map(|n| (n, lowest(n))).collect();
            floors.sort_by(|a, b| a.1.total_cmp(&b.1));
            Self { cells, floors }
        };
        areas.into_iter().map(area).collect()
    }

    /// The same as a measured building of a map definition. The ground is -1
    /// there, and each floor starts a little below its surface.
    pub fn building(&self, outline: &[Xz]) -> Value {
        let cm = |v: f64| (v * 100.0).round() / 100.0;
        let area: Vec<_> = outline.iter().map(|p| [cm(p.x), cm(p.z)]).collect();
        let floors = self.floors.iter();
        let floors: Vec<_> = floors
            .map(|&(n, y)| json!([n as i64 - 1, cm(f64::from(y) - 0.1)]))
            .collect();
        json!({"area": area, "floors": floors})
    }
}
