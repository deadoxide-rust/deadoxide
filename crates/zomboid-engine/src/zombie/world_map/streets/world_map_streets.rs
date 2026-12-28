//! zombie.worldMap.streets.WorldMapStreets and WorldMapStreetsXML: the streets of one `streets.xml` (or the combined
//! ones of a map), their crossings and picking; and the street part of zombie.worldMap.WorldMap and
//! WorldMapStreetsV1 (`StreetData`).
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::{Rc, Weak};

use super::street_lookup::{StreetLookup, StreetSet};
use super::street_points::{ClosestPoint, StreetPoints};
use super::street_render_data::StreetRenderData;
use super::world_map_street::{StreetEnv, StreetRef, Translate, WorldMapStreet};
use crate::java;
use crate::se::krka::kahlua::vm::object::{Throwable, Userdata, R};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::map_files::MapFiles;
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_font::UIFont;
use crate::zombie::util::pz_xml_util::{self, XmlElement};
use crate::zombie::util::string_utils;
use crate::zombie::world_map::ui_world_map::UIWorldMap;
use crate::zombie::world_map::world_map_visited::WorldMapVisited;
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

pub type StreetsRef = Rc<RefCell<WorldMapStreets>>;

thread_local! {
    /// zombie.worldMap.streets.WorldMapStreets.s_fileNameToData: by absolute file name, for the whole process
    static FILE_NAME_TO_DATA: RefCell<HashMap<String, StreetsRef>> = RefCell::default();
}

/// zombie.worldMap.streets.WorldMapStreets
#[derive(Default)]
pub struct WorldMapStreets {
    relative_file_name: String,
    absolute_file_name: String,
    streets: Vec<StreetRef>,
    lookup: StreetLookup,
    obscured_cells: Rc<RefCell<Vec<i32>>>,
    /// The listeners: the only one, zombie.worldMap.WorldMap, sets its combined streets dirty
    listeners: Vec<Weak<Cell<bool>>>,
    change_count: i64,
    pub dirty: Rc<Cell<bool>>,
    /// The original's static `s_closestPoint`: a street of one point reads the last one's distance
    closest_point: ClosestPoint,
}

impl WorldMapStreets {
    /// zombie.worldMap.streets.WorldMapStreets.<init>
    pub fn new(relative_file_name: &str, absolute_file_name: &str) -> WorldMapStreets {
        WorldMapStreets {
            relative_file_name: relative_file_name.to_owned(),
            absolute_file_name: absolute_file_name.to_owned(),
            ..WorldMapStreets::default()
        }
    }

    /// zombie.worldMap.streets.WorldMapStreets.getOrCreateData: a file that does not parse is a RuntimeException, and
    /// the data stays cached with what was read of it
    pub fn get_or_create_data(
        relative_file_name: &str,
        absolute_file_name: &str,
        fs: &ZomboidFileSystem,
        map_files: &[MapFiles],
    ) -> R<StreetsRef> {
        if let Some(data) = FILE_NAME_TO_DATA.with(|m| m.borrow().get(absolute_file_name).cloned())
        {
            return Ok(data);
        }
        let mut data = WorldMapStreets::new(relative_file_name, absolute_file_name);
        data.init_obscured_cells(map_files);
        let data = Rc::new(RefCell::new(data));
        FILE_NAME_TO_DATA.with(|m| {
            m.borrow_mut()
                .insert(absolute_file_name.to_owned(), data.clone())
        });
        let path = fs.open_path(absolute_file_name);
        if crate::vfs::exists(&path) {
            data.borrow_mut().read_file(&path)?;
        }
        Ok(data)
    }

    /// The streets of one file, for `IsoWorld.registerNavZones` (not cached: nothing edits them)
    pub fn read(path: &Path) -> R<WorldMapStreets> {
        let mut data = WorldMapStreets::default();
        data.read_file(path)?;
        Ok(data)
    }

    /// zombie.worldMap.streets.WorldMapStreets.read with WorldMapStreetsXML.read and parseWorld
    fn read_file(&mut self, path: &Path) -> R<()> {
        let parse =
            |e: String| Throwable::runtime(format!("zombie.util.PZXmlParserException: {e}"));
        let root = pz_xml_util::parse_xml(path).map_err(parse)?;
        if root.name != "streets" {
            return Ok(());
        }
        if pz_math::try_parse_int(Some(root.attribute("version")), 0) != 1 {
            return Err(parse("missing or invalid version".into()));
        }
        for element in root.elements() {
            if element.name != "street" {
                return Err(parse(format!("unrecognised element \"{}\"", element.name)));
            }
            let street = self.parse_street(element).map_err(parse)?;
            self.add_street(street);
        }
        Ok(())
    }

    /// zombie.worldMap.streets.WorldMapStreetsXML.parseStreet, with parsePoints and parsePoint
    fn parse_street(&self, node: &XmlElement) -> Result<StreetRef, String> {
        let untranslated_text = node.attribute("name");
        let width = pz_math::try_parse_int(Some(node.attribute("width")), 5);
        let mut points = StreetPoints::default();
        for element in node.elements().filter(|e| e.name == "points") {
            for p in element.elements() {
                if java::equals_ignore_case("point", &p.name) {
                    points.add(
                        pz_math::try_parse_float(Some(p.attribute("x")), 0.0),
                        pz_math::try_parse_float(Some(p.attribute("y")), 0.0),
                    );
                }
            }
        }
        if string_utils::is_null_or_whitespace(Some(untranslated_text)) || points.data.is_empty() {
            return Err("invalid street name or points list".into());
        }
        Ok(WorldMapStreet::new(
            self.obscured_cells.clone(),
            untranslated_text.to_string(),
            points,
            width,
        ))
    }

    pub fn get_relative_file_name(&self) -> &str {
        &self.relative_file_name
    }
    pub fn get_absolute_file_name(&self) -> &str {
        &self.absolute_file_name
    }
    pub fn get_streets(&self) -> &[StreetRef] {
        &self.streets
    }
    pub fn get_lookup(&self) -> &StreetLookup {
        &self.lookup
    }
    pub fn get_street_count(&self) -> usize {
        self.streets.len()
    }
    pub fn get_street_by_index(&self, index: usize) -> Option<&StreetRef> {
        self.streets.get(index)
    }
    pub fn index_of(&self, street: &StreetRef) -> Option<usize> {
        self.streets.iter().position(|s| Rc::ptr_eq(s, street))
    }

    fn notify(&self) {
        for dirty in self.listeners.iter().filter_map(Weak::upgrade) {
            dirty.set(true);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreets.addStreet
    pub fn add_street(&mut self, street: StreetRef) {
        if self.index_of(&street).is_none() {
            self.lookup.add_street(&street);
            self.streets.push(street);
            self.change_count += 1;
            self.notify();
        }
    }

    /// zombie.worldMap.streets.WorldMapStreets.removeStreet
    pub fn remove_street(&mut self, street: &StreetRef) {
        self.notify();
        if let Some(at) = self.index_of(street) {
            self.streets.remove(at);
        }
        self.lookup.remove_street(street);
        self.change_count += 1;
        self.notify();
    }

    /// zombie.worldMap.streets.WorldMapStreets.onBeforeModifyStreet
    pub fn on_before_modify_street(&mut self, street: &StreetRef) {
        self.lookup.remove_street(street);
        self.change_count += 1;
        self.notify();
    }

    /// zombie.worldMap.streets.WorldMapStreets.onAfterModifyStreet
    pub fn on_after_modify_street(&mut self, street: &StreetRef) {
        self.lookup.add_street(street);
        self.change_count += 1;
        self.notify();
    }

    /// zombie.worldMap.streets.WorldMapStreets.splitStreet
    pub fn split_street(&mut self, street: &StreetRef, index: usize) -> Option<StreetRef> {
        let at = self.index_of(street)?;
        if index == 0 || index >= street.get_num_points() {
            return None;
        }
        let points = StreetPoints::from_data(street.points.borrow().data[index * 2..].to_vec());
        self.on_before_modify_street(street);
        while index + 1 < street.get_num_points() {
            street.remove_point(index + 1);
        }
        self.on_after_modify_street(street);
        let new = WorldMapStreet::new(
            self.obscured_cells.clone(),
            street.get_untranslated_text(),
            points,
            street.get_width(),
        );
        self.streets.insert(at + 1, new.clone());
        self.lookup.add_street(&new);
        self.notify();
        Some(new)
    }

    /// zombie.worldMap.streets.WorldMapStreets.initObscuredCells: the cells of this file's map folder that a map of
    /// higher priority covers
    fn init_obscured_cells(&mut self, map_files: &[MapFiles]) {
        let Some(own) = map_files.iter().find(|m| {
            self.absolute_file_name
                .starts_with(&*m.map_directory_absolute_path.to_string_lossy())
        }) else {
            return;
        };
        for cell_y in own.min_cell300_y..=own.max_cell300_y {
            for cell_x in own.min_cell300_x..=own.max_cell300_x {
                if own.has_cell300(cell_x, cell_y)
                    && map_files[..own.priority]
                        .iter()
                        .any(|m| m.has_cell300(cell_x, cell_y))
                {
                    self.obscured_cells.borrow_mut().extend([cell_x, cell_y]);
                }
            }
        }
    }

    /// zombie.worldMap.streets.WorldMapStreets.getStreetsOverlapping(UIWorldMap, ...): none below zoom 13
    pub fn get_streets_overlapping(
        &self,
        ui: &UIWorldMap,
        [ui_min_x, ui_min_y, ui_max_x, ui_max_y]: [f32; 4],
        result: &mut StreetSet,
    ) {
        if ui.api_get_zoom_f() < 13.0 {
            return;
        }
        let corners = [
            (ui_min_x, ui_min_y),
            (ui_max_x, ui_min_y),
            (ui_max_x, ui_max_y),
            (ui_min_x, ui_max_y),
        ];
        let xs = corners.map(|(x, y)| ui.api_ui_to_world_x(x, y));
        let ys = corners.map(|(x, y)| ui.api_ui_to_world_y(x, y));
        let min = |v: [f32; 4]| pz_math::min(v[0], pz_math::min(v[1], pz_math::min(v[2], v[3])));
        let max = |v: [f32; 4]| pz_math::max(v[0], pz_math::max(v[1], pz_math::max(v[2], v[3])));
        let b = &ui.bounds;
        let min_x = pz_math::max(min(xs), b.get_min_x_in_squares() as f32);
        let min_y = pz_math::max(min(ys), b.get_min_y_in_squares() as f32);
        let max_x = pz_math::min(max(xs), b.get_max_x_in_squares() as f32);
        let max_y = pz_math::min(max(ys), b.get_max_y_in_squares() as f32);
        self.lookup.get_streets_overlapping(
            pz_math::fastfloor(min_x),
            pz_math::fastfloor(min_y),
            pz_math::ceil(max_x) as i32,
            pz_math::ceil(max_y) as i32,
            result,
        );
    }

    /// zombie.worldMap.streets.WorldMapStreets.pickStreet: the closest within half its width or 10 pixels. `render`
    /// takes the picked street's crossings as lines (the map editor's)
    pub fn pick_street(
        &mut self,
        ui: &UIWorldMap,
        ui_x: f32,
        ui_y: f32,
        dist: f32,
        render: Option<&mut Vec<f32>>,
    ) -> Option<StreetRef> {
        let mut set = StreetSet::default();
        let area = [ui_x - dist, ui_y - dist, ui_x + dist, ui_y + dist];
        self.get_streets_overlapping(ui, area, &mut set);
        let mut closest = None;
        let mut closest_dist_sq = f32::MAX;
        for street in &set.list {
            let dist_sq = street.get_closest_point_on_ui(ui, ui_x, ui_y, &mut self.closest_point);
            let radius = pz_math::max(
                10.0,
                street.get_width() as f32 / 2.0 * ui.api_get_world_scale(),
            );
            if dist_sq < closest_dist_sq && dist_sq < radius * radius {
                closest_dist_sq = dist_sq;
                closest = Some(street.clone());
            }
        }
        if let (Some(lines), Some(street)) = (render, &closest) {
            street.render_intersections(ui, [1.0, 0.0, 0.0, 1.0], lines);
        }
        closest
    }

    /// zombie.worldMap.streets.WorldMapStreets.calculateIntersections
    fn calculate_intersections(&self, street: &StreetRef) {
        street.intersections.borrow_mut().clear();
        let mut done = HashSet::new();
        for chunk in self.lookup.chunks_containing(street) {
            for other in chunk {
                if !Rc::ptr_eq(street, other) && done.insert(Rc::as_ptr(other)) {
                    street.calculate_intersections(other);
                }
            }
        }
        street
            .intersections
            .borrow_mut()
            .sort_by(|a, b| a.distance_from_start.total_cmp(&b.distance_from_start));
    }

    /// zombie.worldMap.streets.WorldMapStreets.checkForEdits: the streets older than the last edit are clipped,
    /// crossed and connected again
    pub fn check_for_edits(&mut self, translate: Translate) -> bool {
        let mut edits = false;
        for i in 0..self.streets.len() {
            let street = self.streets[i].clone();
            if self.change_count != street.change_count.get() {
                street.change_count.set(self.change_count);
                street.clip_to_obscured_cells(translate);
                self.calculate_intersections(&street);
                self.init_connected_streets(&street);
                edits = true;
            }
        }
        edits
    }

    /// zombie.worldMap.streets.WorldMapStreets.render
    pub(super) fn render(&mut self, env: &StreetEnv, data: &mut StreetRenderData) {
        self.check_for_edits(env.translate);
        let ui = env.ui;
        let mut set = StreetSet::default();
        let screen = [
            0.0,
            0.0,
            ui.renderer.view.width as f32,
            ui.renderer.view.height as f32,
        ];
        self.get_streets_overlapping(ui, screen, &mut set);
        for i in 0..set.list.len() {
            let street = set.list[i].clone();
            for ixn in street.intersections.borrow().iter() {
                if let Some(other) = ixn.street.upgrade() {
                    set.add(&other);
                }
            }
        }
        let index: HashMap<*const WorldMapStreet, usize> = self
            .streets
            .iter()
            .enumerate()
            .map(|(i, s)| (Rc::as_ptr(s), i))
            .collect();
        set.list.sort_by_key(|s| index.get(&Rc::as_ptr(s)).copied());
        for street in &set.list {
            street.reset_intersection_render_flag();
        }
        for street in &set.list {
            street.render(env, data);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreets.initConnectedStreets(street)
    fn init_connected_streets(&mut self, street: &StreetRef) {
        let start = self.connected_at(street, 0);
        *street.connected_to_start.borrow_mut() = start;
        let end = self.connected_at(street, street.get_num_points() - 1);
        *street.connected_to_end.borrow_mut() = end;
    }

    /// zombie.worldMap.streets.WorldMapStreets.initConnectedStreets(street, pointIndex): a street of the same name
    /// within two squares of the point
    fn connected_at(&mut self, street: &StreetRef, point: usize) -> Weak<WorldMapStreet> {
        let (x, y) = (street.get_point_x(point), street.get_point_y(point));
        let mut set = StreetSet::default();
        self.lookup.get_streets_overlapping(
            pz_math::fastfloor(x - 1.0),
            pz_math::fastfloor(y - 1.0),
            pz_math::fastfloor(x + 1.0),
            pz_math::fastfloor(y + 1.0),
            &mut set,
        );
        for other in &set.list {
            if !Rc::ptr_eq(other, street)
                && other.get_untranslated_text() == street.get_untranslated_text()
            {
                other.get_closest_point_on(x, y, &mut self.closest_point);
                if self.closest_point.dist_sq < 4.0 {
                    return Rc::downgrade(other);
                }
            }
        }
        Weak::new()
    }

    /// zombie.worldMap.streets.WorldMapStreets.combine: copies of the other's clipped streets
    pub fn combine(&mut self, other: &mut WorldMapStreets, translate: Translate) {
        other.check_for_edits(translate);
        for street in &other.streets {
            for split in street.split_streets.borrow().iter() {
                // zombie.worldMap.streets.WorldMapStreet.createCopy
                let points = StreetPoints::from_data(split.points.borrow().data.clone());
                self.add_street(WorldMapStreet::new(
                    self.obscured_cells.clone(),
                    split.get_untranslated_text(),
                    points,
                    split.get_width(),
                ));
            }
        }
    }

    /// zombie.worldMap.streets.WorldMapStreets.clear
    pub fn clear(&mut self) {
        self.streets.clear();
        // the original keeps the released streets in its lookup; the combined map is its only clear()
        self.lookup = StreetLookup::default();
        self.dirty.set(false);
    }

    /// zombie.worldMap.streets.WorldMapStreets.registerNavZones
    pub fn register_nav_zones(&self, grid: &mut IsoMetaGrid, log: &mut Vec<String>) -> R<()> {
        self.streets
            .iter()
            .try_for_each(|s| s.register_nav_zones(grid, log))
    }
}

/// zombie.worldMap.streets.WorldMapStreets.getConnectedStreets: `street` and the streets of its name joined to it
pub fn get_connected_streets(street: &StreetRef, result: &mut StreetSet) {
    if !result.add(street) {
        return;
    }
    for next in [&street.connected_to_start, &street.connected_to_end] {
        if let Some(next) = next.borrow().upgrade() {
            get_connected_streets(&next, result);
        }
    }
    let last = street.get_num_points().wrapping_sub(2);
    for ixn in street.intersections.borrow().iter() {
        let Some(other) = ixn.street.upgrade() else {
            continue;
        };
        // the segment is this street's, as in the original
        if other.get_untranslated_text() == street.get_untranslated_text()
            && (ixn.segment == 0 || ixn.segment == last)
        {
            get_connected_streets(&other, result);
        }
    }
}

/// zombie.worldMap.streets.WorldMapStreets.canPickStreet, also WorldMapStreetsV1.canPickStreet: an unknown square of
/// a map that hides them cannot be picked. `visited` is WorldMapVisited.getInstance().
pub fn can_pick_street(
    ui: &UIWorldMap,
    visited: Option<&WorldMapVisited>,
    ui_x: f32,
    ui_y: f32,
) -> bool {
    let x = pz_math::fastfloor(ui.api_ui_to_world_x(ui_x, ui_y));
    let y = pz_math::fastfloor(ui.api_ui_to_world_y(ui_x, ui_y));
    match visited {
        Some(v) if ui.renderer.get_boolean("HideUnvisited") => is_known(v, x, y),
        _ => true,
    }
}

/// zombie.worldMap.WorldMapVisited.isKnown(x, y): hasFlags of the squares around for the "known" flag (2), any
fn is_known(v: &WorldMapVisited, x: i32, y: i32) -> bool {
    let width = (v.max_x - v.min_x + 1) * 256;
    let height = (v.max_y - v.min_y + 1) * 256;
    let clamp = |c: i32, origin: i32, size: i32| {
        pz_math::clamp_i32(c.wrapping_sub(origin * 256), 0, size - 1)
    };
    let (x0, x1) = (clamp(x - 1, v.min_x, width), clamp(x + 1, v.min_x, width));
    let (y0, y1) = (clamp(y - 1, v.min_y, height), clamp(y + 1, v.min_y, height));
    if x0 == x1 || y0 == y1 {
        return false;
    }
    let unit = |lo: i32, hi: i32| lo / 32..=hi / 32 - i32::from(hi % 32 == 0);
    let span = (v.max_x - v.min_x + 1) * 8 / 4;
    unit(y0, y1).any(|uy| {
        unit(x0, x1).any(|ux| {
            let b = i32::from(v.visited[(ux / 4 + uy * span) as usize] as i8);
            (b >> (ux % 4 * 2)) & 2 != 0
        })
    })
}

/// The street fields of zombie.worldMap.WorldMap (`streetData`, `combinedStreets`) and of its
/// zombie.worldMap.streets.WorldMapStreetsV1 (the street under the mouse).
pub struct StreetData {
    pub street_data: Vec<StreetsRef>,
    pub combined_streets: StreetsRef,
    pub mouse_over_street: Option<StreetRef>,
    pub mouse_over_street_world_x: f32,
    pub mouse_over_street_world_y: f32,
    /// The Lua object `getStreetsAPI` made (WorldMapStreetsV1)
    pub lua_api: Option<Rc<dyn Userdata>>,
}

impl Default for StreetData {
    fn default() -> Self {
        StreetData {
            street_data: Vec::new(),
            combined_streets: Rc::new(RefCell::new(WorldMapStreets::new("combined", "combined"))),
            mouse_over_street: None,
            mouse_over_street_world_x: 0.0,
            mouse_over_street_world_y: 0.0,
            lua_api: None,
        }
    }
}

/// What zombie.worldMap.UIWorldMap.renderStreetLabel draws: the box, its two arrow ends (each a quad) and the text
/// at (`x`, `y`) in `UIFont.SdfBold`, white. The box and the ends are (50, 130, 246) opaque. UI pixels of the map.
#[derive(Clone, Debug, PartialEq)]
pub struct StreetLabel {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub quads: [[[f32; 2]; 4]; 3],
}

impl StreetData {
    /// zombie.worldMap.WorldMap.addStreetData: a file the game does not know goes by its folder
    pub fn add_street_data(
        &mut self,
        relative_file_name: &str,
        fs: &ZomboidFileSystem,
        map_files: &[MapFiles],
        translate: Translate,
    ) -> R<()> {
        if string_utils::is_null_or_whitespace(Some(relative_file_name)) {
            return Ok(());
        }
        let absolute = if fs.is_known_file(relative_file_name) {
            fs.get_string_or(relative_file_name).to_owned()
        } else {
            let index = relative_file_name.rfind(['/', std::path::MAIN_SEPARATOR]);
            let (dir, file) = relative_file_name.split_at(index.map_or(0, |i| i + 1));
            if !fs.is_known_file(dir) {
                return Ok(());
            }
            let mut absolute = fs.get_string_or(dir).to_owned();
            if !absolute.ends_with(std::path::MAIN_SEPARATOR) && !absolute.ends_with('/') {
                absolute.push(std::path::MAIN_SEPARATOR);
            }
            absolute + file
        };
        let data =
            WorldMapStreets::get_or_create_data(relative_file_name, &absolute, fs, map_files)?;
        self.add_data(data, translate);
        Ok(())
    }

    /// The end of zombie.worldMap.WorldMap.addStreetData: data not there yet is combined and listened to
    pub fn add_data(&mut self, data: StreetsRef, translate: Translate) {
        if self.street_data.iter().any(|d| Rc::ptr_eq(d, &data)) {
            return;
        }
        let mut combined = self.combined_streets.borrow_mut();
        combined.combine(&mut data.borrow_mut(), translate);
        data.borrow_mut()
            .listeners
            .push(Rc::downgrade(&combined.dirty));
        self.street_data.push(data);
    }

    pub fn get_street_data_count(&self) -> usize {
        self.street_data.len()
    }
    pub fn get_street_data_by_index(&self, index: usize) -> Option<&StreetsRef> {
        self.street_data.get(index)
    }
    /// zombie.worldMap.WorldMap.getStreetDataByRelativeFileName
    pub fn get_street_data_by_relative_file_name(&self, name: &str) -> Option<&StreetsRef> {
        self.street_data
            .iter()
            .find(|s| java::equals_ignore_case(s.borrow().get_relative_file_name(), name))
    }

    /// zombie.worldMap.WorldMap.clearStreetData
    pub fn clear_street_data(&mut self) {
        let mut combined = self.combined_streets.borrow_mut();
        for data in &self.street_data {
            data.borrow_mut()
                .listeners
                .retain(|l| !std::ptr::eq(l.as_ptr(), Rc::as_ptr(&combined.dirty)));
        }
        self.street_data.clear();
        combined.clear();
    }

    /// zombie.worldMap.UIWorldMap.renderStreetLabel, when the `LargeStreetLabel` option is on (the caller's test)
    pub fn street_label(
        &self,
        ui: &UIWorldMap,
        text_manager: &TextManager,
        translate: Translate,
    ) -> Option<StreetLabel> {
        let street = self.mouse_over_street.as_ref()?;
        street.clip_to_obscured_cells(translate);
        let (wx, wy) = (
            self.mouse_over_street_world_x,
            self.mouse_over_street_world_y,
        );
        let mut x = ui.api_world_to_ui_x(wx, wy);
        let mut y = ui.api_world_to_ui_y(wx, wy);
        let font = Some(UIFont::SdfBold);
        let text = street.get_translated_text(translate);
        let units: Vec<u16> = text.encode_utf16().collect();
        let w = text_manager
            .measure_string_x(font, Some(&units))
            .unwrap_or(0) as f32;
        let h = text_manager.get_font_height(font).unwrap_or(0) as f32;
        x -= w / 2.0;
        y -= h * 1.5;
        x = java::math_round_f32(x) as f32;
        y = java::math_round_f32(y) as f32;
        let quads = [
            [
                [x, y],
                [x, y + h],
                [x - h / 3.0, y + h * 2.0 / 3.0],
                [x - h / 3.0, y + h * 1.0 / 3.0],
            ],
            [
                [x + w, y],
                [x + w, y + h],
                [x + w + h / 3.0, y + h * 2.0 / 3.0],
                [x + w + h / 3.0, y + h * 1.0 / 3.0],
            ],
            [[x, y], [x + w, y], [x + w, y + h], [x, y + h]],
        ];
        Some(StreetLabel {
            text,
            x,
            y,
            width: w,
            height: h,
            quads,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn streets(data: &[(&str, &[f32])]) -> StreetsRef {
        let mut s = WorldMapStreets::new("t", "t");
        for (name, points) in data {
            s.add_street(WorldMapStreet::new(
                s.obscured_cells.clone(),
                (*name).to_owned(),
                StreetPoints::from_data(points.to_vec()),
                4,
            ));
        }
        Rc::new(RefCell::new(s))
    }

    #[test]
    fn combining_copies_the_streets_connects_same_names_and_listens() {
        let same = |t: &str| t.to_owned();
        let file = streets(&[
            ("Main", &[0.0, 0.0, 100.0, 0.0]),
            ("Main", &[100.0, 0.0, 100.0, 50.0]),
            ("Oak", &[50.0, -10.0, 50.0, 10.0]),
        ]);
        let mut data = StreetData::default();
        data.add_data(file.clone(), &same);
        data.add_data(file.clone(), &same);
        let combined = data.combined_streets.clone();
        combined.borrow_mut().check_for_edits(&same);
        let c = combined.borrow();
        assert_eq!((data.street_data.len(), c.get_street_count()), (1, 3));
        let mut joined = StreetSet::default();
        get_connected_streets(&c.streets[0], &mut joined);
        assert_eq!(joined.list.len(), 2);
        // only Oak: the two Mains meet on the border of a StreetLookup.Chunk, which LiangBarsky gives to one of them
        assert_eq!(c.streets[0].intersections.borrow().len(), 1);
        assert!(!c.dirty.get());
        drop(c);
        let extra = file.borrow().streets[0].clone();
        file.borrow_mut().remove_street(&extra);
        assert!(combined.borrow().dirty.get());
    }
}
