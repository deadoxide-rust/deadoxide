//! zombie.worldMap.streets.StreetLookup: the streets by cells of 200 squares and chunks of 20.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::world_map_street::{StreetRef, WorldMapStreet};
use crate::zombie::core::math::pz_math;
use crate::zombie::pathfind::liang_barsky::line_rect_intersect;

/// The `THashSet<WorldMapStreet>` the original fills (identity). Its iteration order is by identity hash; here it is
/// the order of insertion.
#[derive(Default)]
pub struct StreetSet {
    pub list: Vec<StreetRef>,
    seen: HashSet<*const WorldMapStreet>,
}

impl StreetSet {
    /// `add`: whether it was not there yet
    pub fn add(&mut self, street: &StreetRef) -> bool {
        let new = self.seen.insert(Rc::as_ptr(street));
        if new {
            self.list.push(street.clone());
        }
        new
    }
}

/// zombie.worldMap.streets.StreetLookup.Cell
struct Cell {
    cell_x: i32,
    cell_y: i32,
    chunks: Vec<Vec<StreetRef>>,
}

/// zombie.worldMap.streets.StreetLookup
#[derive(Default)]
pub struct StreetLookup {
    cells: HashMap<i64, Cell>,
}

/// zombie.worldMap.streets.StreetLookup.getCellKey: a negative cellX sets the high half too, as in the original
fn cell_key(cell_x: i32, cell_y: i32) -> i64 {
    i64::from(cell_y) << 32 | i64::from(cell_x)
}

/// zombie.worldMap.streets.StreetLookup.streetIntersects
fn street_intersects(
    street: &WorldMapStreet,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> bool {
    let p = street.points.borrow();
    (0..p.num_points().saturating_sub(1)).any(|i| {
        let (x1, y1) = (p.get_x(i), p.get_y(i));
        let (x2, y2) = (p.get_x(i + 1), p.get_y(i + 1));
        line_rect_intersect(
            x1,
            y1,
            x2 - x1,
            y2 - y1,
            left as f32,
            top as f32,
            right as f32,
            bottom as f32,
        )
        .is_some()
    })
}

/// The cells of 200 squares under the street's bounds: x1, y1, x2, y2
fn cell_range(street: &WorldMapStreet) -> [i32; 4] {
    let p = street.points.borrow();
    [p.get_min_x(), p.get_min_y(), p.get_max_x(), p.get_max_y()]
        .map(|v| pz_math::fastfloor(v / 200.0))
}

impl StreetLookup {
    /// zombie.worldMap.streets.StreetLookup.addStreet
    pub fn add_street(&mut self, street: &StreetRef) {
        let [x1, y1, x2, y2] = cell_range(street);
        for cell_y in y1..=y2 {
            for cell_x in x1..=x2 {
                if street_intersects(
                    street,
                    cell_x * 200,
                    cell_y * 200,
                    (cell_x + 1) * 200,
                    (cell_y + 1) * 200,
                ) {
                    self.cells
                        .entry(cell_key(cell_x, cell_y))
                        .or_insert_with(|| Cell {
                            cell_x,
                            cell_y,
                            chunks: vec![Vec::new(); 100],
                        })
                        .add_street(street);
                }
            }
        }
    }

    /// zombie.worldMap.streets.StreetLookup.removeStreet
    pub fn remove_street(&mut self, street: &StreetRef) {
        let [x1, y1, x2, y2] = cell_range(street);
        for cell_y in y1..=y2 {
            for cell_x in x1..=x2 {
                if let Some(cell) = self.cells.get_mut(&cell_key(cell_x, cell_y)) {
                    for chunk in &mut cell.chunks {
                        if let Some(i) = chunk.iter().position(|s| Rc::ptr_eq(s, street)) {
                            chunk.remove(i);
                        }
                    }
                }
            }
        }
    }

    /// zombie.worldMap.streets.StreetLookup.getStreetsOverlapping
    pub fn get_streets_overlapping(
        &self,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        result: &mut StreetSet,
    ) {
        for cell_y in min_y / 200..=max_y / 200 {
            for cell_x in min_x / 200..=max_x / 200 {
                let Some(cell) = self.cells.get(&cell_key(cell_x, cell_y)) else {
                    continue;
                };
                let (x1, y1) = (min_x - cell_x * 200, min_y - cell_y * 200);
                let (x2, y2) = (max_x - cell_x * 200, max_y - cell_y * 200);
                for chunk_y in (y1 / 20).max(0)..=(y2 / 20).min(9) {
                    for chunk_x in (x1 / 20).max(0)..=(x2 / 20).min(9) {
                        for s in &cell.chunks[(chunk_x + chunk_y * 10) as usize] {
                            result.add(s);
                        }
                    }
                }
            }
        }
    }

    /// The chunks, in cell then chunk order, of the cells under the street's bounds that contain it: the loops of
    /// zombie.worldMap.streets.WorldMapStreets.calculateIntersections
    pub(super) fn chunks_containing<'a>(
        &'a self,
        street: &'a StreetRef,
    ) -> impl Iterator<Item = &'a [StreetRef]> {
        let [x1, y1, x2, y2] = cell_range(street);
        (y1..=y2)
            .flat_map(move |y| (x1..=x2).map(move |x| cell_key(x, y)))
            .filter_map(|key| self.cells.get(&key))
            .flat_map(|cell| cell.chunks.iter().map(Vec::as_slice))
            .filter(|chunk| chunk.iter().any(|s| Rc::ptr_eq(s, street)))
    }
}

impl Cell {
    /// zombie.worldMap.streets.StreetLookup.Cell.addStreet, with Chunk.addStreet
    fn add_street(&mut self, street: &StreetRef) {
        let p = street.points.borrow();
        let min_x = pz_math::fastfloor(p.get_min_x() - (self.cell_x * 200) as f32);
        let min_y = pz_math::fastfloor(p.get_min_y() - (self.cell_y * 200) as f32);
        let max_x = pz_math::fastfloor(p.get_max_x() - (self.cell_x * 200) as f32);
        let max_y = pz_math::fastfloor(p.get_max_y() - (self.cell_y * 200) as f32);
        drop(p);
        let (left, top) = (self.cell_x * 200, self.cell_y * 200);
        for chunk_y in (min_y / 20).max(0)..=(max_y / 20).min(9) {
            for chunk_x in (min_x / 20).max(0)..=(max_x / 20).min(9) {
                if street_intersects(
                    street,
                    left + chunk_x * 20,
                    top + chunk_y * 20,
                    left + (chunk_x + 1) * 20,
                    top + (chunk_y + 1) * 20,
                ) {
                    let chunk = &mut self.chunks[(chunk_x + chunk_y * 10) as usize];
                    if !chunk.iter().any(|s| Rc::ptr_eq(s, street)) {
                        chunk.push(street.clone());
                    }
                }
            }
        }
    }
}
