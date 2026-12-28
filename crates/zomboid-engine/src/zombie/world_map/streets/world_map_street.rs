//! zombie.worldMap.streets.WorldMapStreet, Intersection and CharLayout: a street's points, its crossings, the layout
//! of its name along it, and the "Nav" zones made from it.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::street_points::{
    closest_point_on_line_segment, distance_to, length, ClosestPoint, PointOn, StreetPoints,
};
use super::street_render_data::StreetRenderData;
use crate::java;
use crate::se::krka::kahlua::vm::object::R;
use crate::zombie::core::fonts::angel_code_font::AngelCodeFont;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::iso::zones::zone_geometry_type::ZoneGeometryType;
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_font::UIFont;
use crate::zombie::util::string_utils;
use crate::zombie::vehicles::clipper::Clipper;
use crate::zombie::vehicles::clipper_offset;
use crate::zombie::vispoly::visibility_polygon2::intersect_line_segments;
use crate::zombie::world_map::styles::{StyleLayer, WorldMapStyle};
use crate::zombie::world_map::ui_world_map::UIWorldMap;

/// zombie.worldMap.streets.WorldMapStreet.RAILROAD_STRINGS
const RAILROAD_STRINGS: [&str; 2] = ["Railroad", "Branch Line"];
/// zombie.worldMap.streets.WorldMapStreet.GAP
const GAP: f32 = 200.0;

/// A `WorldMapStreet` reference (the original compares them by identity)
pub type StreetRef = Rc<WorldMapStreet>;

/// `Translator.getText(key)`
pub type Translate<'a> = &'a dyn Fn(&str) -> String;

/// What the layout of a street name reads: the map, its style (`ui.getAPI().getStyle()`), `TextManager.instance` and
/// the translator.
pub struct StreetEnv<'a> {
    pub ui: &'a UIWorldMap,
    pub style: &'a WorldMapStyle,
    pub text_manager: &'a TextManager,
    pub translate: Translate<'a>,
}

impl StreetEnv<'_> {
    /// `style.getTextStyleLayerOrDefault("text-street")`
    fn text_layer(&self) -> Rc<StyleLayer> {
        self.style
            .get_text_style_layer_or_default(Some("text-street"))
    }

    /// zombie.worldMap.streets.WorldMapStreet.getFont
    pub fn font(&self) -> Option<UIFont> {
        let name = *self.text_layer().font.borrow();
        UIFont::values()
            .iter()
            .copied()
            .find(|f| Some(f.name()) == name)
    }

    /// zombie.worldMap.streets.WorldMapStreet.getFontScale
    pub fn font_scale(&self) -> f64 {
        let mut world_scale = pz_math::clamp(self.ui.api_get_world_scale(), 1.9805, 3.66);
        let height = self.text_manager.get_font_height(self.font()).unwrap_or(0);
        world_scale *= self.text_layer().calculate_scale(height);
        f64::from(world_scale) * 0.2
    }
}

/// zombie.worldMap.streets.CharLayout: one glyph of a street name on the map. `image` is its `CharDef.image` (none
/// without a renderer).
#[derive(Clone, Debug)]
pub struct CharLayout {
    pub id: i32,
    pub image: Option<TextureRef>,
    pub sdf_threshold: f32,
    pub sdf_shadow: f32,
    pub rgba: [f32; 4],
    pub outline_thickness: f32,
    pub outline: [f32; 4],
    pub left_top: [f64; 2],
    pub right_top: [f64; 2],
    pub right_bottom: [f64; 2],
    pub left_bottom: [f64; 2],
}

/// zombie.worldMap.streets.Intersection
pub struct Intersection {
    pub street: Weak<WorldMapStreet>,
    pub world_x: f32,
    pub world_y: f32,
    pub segment: usize,
    pub distance_from_start: f32,
    pub rendered_label_over: Cell<bool>,
}

impl Intersection {
    /// zombie.worldMap.streets.Intersection.getDistanceFromStart: in UI pixels along `owner`
    pub fn get_distance_from_start(&self, ui: &UIWorldMap, owner: &WorldMapStreet) -> f32 {
        let p = owner.points.borrow();
        let to_ui = |x, y| (ui.api_world_to_ui_x(x, y), ui.api_world_to_ui_y(x, y));
        let mut distance = 0.0f32;
        for i in 0..self.segment {
            let (x1, y1) = to_ui(p.get_x(i), p.get_y(i));
            let (x2, y2) = to_ui(p.get_x(i + 1), p.get_y(i + 1));
            distance += length(x2 - x1, y2 - y1);
        }
        let (x1, y1) = to_ui(p.get_x(self.segment), p.get_y(self.segment));
        let (x2, y2) = to_ui(self.world_x, self.world_y);
        distance + length(x2 - x1, y2 - y1)
    }
}

/// zombie.worldMap.streets.WorldMapStreet.LayoutCounts
#[derive(Clone, Copy, Default)]
struct LayoutCounts {
    total: i32,
    upside_down: i32,
    up: i32,
    down: i32,
}

/// zombie.worldMap.streets.WorldMapStreet
pub struct WorldMapStreet {
    untranslated_text: RefCell<String>,
    width: Cell<i32>,
    pub points: RefCell<StreetPoints>,
    pub intersections: RefCell<Vec<Intersection>>,
    pub connected_to_start: RefCell<Weak<WorldMapStreet>>,
    pub connected_to_end: RefCell<Weak<WorldMapStreet>>,
    pub split_streets: RefCell<Vec<StreetRef>>,
    pub(super) change_count: Cell<i64>,
    /// `owner.obscuredCells`
    obscured_cells: Rc<RefCell<Vec<i32>>>,
}

impl WorldMapStreet {
    /// zombie.worldMap.streets.WorldMapStreet.<init> / init
    pub(super) fn new(
        obscured_cells: Rc<RefCell<Vec<i32>>>,
        untranslated_text: String,
        points: StreetPoints,
        width: i32,
    ) -> StreetRef {
        points.calculate_bounds();
        Rc::new(WorldMapStreet {
            untranslated_text: RefCell::new(untranslated_text),
            width: Cell::new(width),
            points: RefCell::new(points),
            intersections: RefCell::default(),
            connected_to_start: RefCell::default(),
            connected_to_end: RefCell::default(),
            split_streets: RefCell::default(),
            change_count: Cell::new(0),
            obscured_cells,
        })
    }

    pub fn get_untranslated_text(&self) -> String {
        self.untranslated_text.borrow().clone()
    }
    /// zombie.worldMap.streets.WorldMapStreet.setUntranslatedText
    pub fn set_untranslated_text(&self, text: &str) {
        *self.untranslated_text.borrow_mut() = if string_utils::is_null_or_whitespace(Some(text)) {
            String::new()
        } else {
            text.to_owned()
        };
    }
    /// zombie.worldMap.streets.WorldMapStreet.getTranslatedText
    pub fn get_translated_text(&self, translate: Translate) -> String {
        translate(&self.untranslated_text.borrow())
    }
    pub fn get_width(&self) -> i32 {
        self.width.get()
    }
    pub fn set_width(&self, width: i32) {
        self.width.set(width);
    }
    pub fn get_num_points(&self) -> usize {
        self.points.borrow().num_points()
    }
    pub fn get_point_x(&self, index: usize) -> f32 {
        self.points.borrow().get_x(index)
    }
    pub fn get_point_y(&self, index: usize) -> f32 {
        self.points.borrow().get_y(index)
    }
    /// zombie.worldMap.streets.WorldMapStreet.getLength: in UI pixels
    pub fn get_length(&self, ui: &UIWorldMap) -> f32 {
        self.points.borrow().calculate_length_ui(ui)
    }

    /// zombie.worldMap.streets.WorldMapStreet.addPoint
    pub fn add_point(&self, x: f32, y: f32) {
        let mut p = self.points.borrow_mut();
        p.add(x, y);
        p.invalidate_bounds();
    }
    /// zombie.worldMap.streets.WorldMapStreet.insertPoint
    pub fn insert_point(&self, index: usize, x: f32, y: f32) {
        let mut p = self.points.borrow_mut();
        p.data.splice(index * 2..index * 2, [x, y]);
        p.invalidate_bounds();
    }
    /// zombie.worldMap.streets.WorldMapStreet.removePoint
    pub fn remove_point(&self, index: usize) {
        let mut p = self.points.borrow_mut();
        p.data.drain(index * 2..index * 2 + 2);
        p.invalidate_bounds();
    }
    /// zombie.worldMap.streets.WorldMapStreet.setPoint
    pub fn set_point(&self, index: usize, x: f32, y: f32) {
        let mut p = self.points.borrow_mut();
        p.data[index * 2] = x;
        p.data[index * 2 + 1] = y;
        p.invalidate_bounds();
    }
    /// zombie.worldMap.streets.WorldMapStreet.reverseDirection: `TFloatArrayList.reverse` reverses the floats, so x
    /// and y swap too, and the bounds stay, as in the original
    pub fn reverse_direction(&self) {
        self.points.borrow_mut().data.reverse();
    }

    /// zombie.worldMap.streets.WorldMapStreet.resetIntersectionRenderFlag
    pub fn reset_intersection_render_flag(&self) {
        for i in self.intersections.borrow().iter() {
            i.rendered_label_over.set(false);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.setIntersectionRenderFlag
    pub fn set_intersection_render_flag(&self, ui: &UIWorldMap, start: f32, end: f32) -> bool {
        let mut set = false;
        for i in self.intersections.borrow().iter() {
            if i.get_distance_from_start(ui, self) >= start - 10.0
                && i.get_distance_from_start(ui, self) <= end + 10.0
            {
                i.rendered_label_over.set(true);
                set = true;
            }
        }
        set
    }

    /// zombie.worldMap.streets.WorldMapStreet.getMatchingIntersection: its index
    pub(super) fn get_matching_intersection(
        &self,
        street: Option<&StreetRef>,
        world_x: f32,
        world_y: f32,
    ) -> Option<usize> {
        self.intersections.borrow().iter().position(|i| {
            street.is_none_or(|s| std::ptr::eq(i.street.as_ptr(), Rc::as_ptr(s)))
                && pz_math::equal(i.world_x, world_x, 0.01)
                && pz_math::equal_default(i.world_y, world_y)
        })
    }

    /// zombie.worldMap.streets.WorldMapStreet.overlapsAnotherLabel
    fn overlaps_another_label(&self, ui: &UIWorldMap, start: f32, end: f32) -> bool {
        self.intersections.borrow().iter().any(|i| {
            if !(i.get_distance_from_start(ui, self) >= start
                && i.get_distance_from_start(ui, self) <= end)
            {
                return false;
            }
            i.street.upgrade().is_some_and(|other| {
                other
                    .get_matching_intersection(None, i.world_x, i.world_y)
                    .is_some_and(|at| other.intersections.borrow()[at].rendered_label_over.get())
            })
        })
    }

    /// zombie.worldMap.streets.WorldMapStreet.getPointOn
    pub fn get_point_on(&self, ui: &UIWorldMap, t: f32, point_on: &mut PointOn) -> bool {
        point_on_points(&self.points.borrow(), ui, t, point_on)
    }

    /// zombie.worldMap.streets.WorldMapStreet.render
    pub(super) fn render(&self, env: &StreetEnv, data: &mut StreetRenderData) {
        let split = self.split_streets.borrow();
        if split.is_empty() {
            self.render2(env, None, data);
        } else {
            for street in split.iter() {
                street.render2(env, Some(self), data);
            }
        }
        if env.ui.renderer.get_boolean("OutlineStreets") {
            let mut polygon = std::mem::take(&mut data.polygon);
            self.create_polygon(&mut polygon);
            let n = polygon.len() / 2;
            for i in 0..n {
                let j = (i + 1) % n;
                render_line(
                    env.ui,
                    [polygon[i * 2], polygon[i * 2 + 1]],
                    [polygon[j * 2], polygon[j * 2 + 1]],
                    [0.0, 0.0, 1.0, 1.0],
                    1,
                    &mut data.lines,
                );
            }
            data.polygon = polygon;
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.getDistanceAlongOriginalStreet
    fn get_distance_along_original_street(
        &self,
        ui: &UIWorldMap,
        t: f32,
        original: &WorldMapStreet,
        data: &mut StreetRenderData,
    ) -> f32 {
        self.get_point_on(ui, t, &mut data.scratch.point_on);
        let (x, y) = (data.scratch.point_on.x, data.scratch.point_on.y);
        original.get_closest_point_on_ui(ui, x, y, &mut data.scratch.closest_point);
        data.scratch.closest_point.distance_from_start
    }

    /// zombie.worldMap.streets.WorldMapStreet.render2
    fn render2(
        &self,
        env: &StreetEnv,
        original: Option<&WorldMapStreet>,
        data: &mut StreetRenderData,
    ) {
        let ui_font = env.font();
        let Some(font) = env.text_manager.get_font_from_enum(ui_font) else {
            return;
        };
        let street_length = self.get_length(env.ui);
        data.scratch.font_scale = env.font_scale();
        let text: Vec<u16> = self
            .get_translated_text(env.translate)
            .encode_utf16()
            .collect();
        let text_width = f64::from(font.borrow().get_width(&text)) * data.scratch.font_scale;
        if text_width > f64::from(street_length) {
            return;
        }
        let radian = f64::from((-0.0f64).atan2(10.0) as f32);
        data.scratch.cos_a = radian.cos();
        data.scratch.sin_a = radian.sin();
        data.scratch.sdf_threshold = sdf_threshold(&data.scratch);
        data.scratch.shadow = 0.0;
        data.scratch.outline_thickness = 0.25;
        data.scratch.outline = [0.0, 0.0, 0.0, 1.0];
        if !env.text_manager.is_sdf(ui_font).unwrap_or(false) {
            data.scratch.outline_thickness = 0.0;
            data.scratch.outline[3] = 0.0;
        }
        let label = Label {
            env,
            original,
            text,
            font: &font.borrow(),
            text_width: text_width as f32,
            street_length,
        };
        self.render2b(&label, data, 0.0, 1.0);
    }

    /// zombie.worldMap.streets.WorldMapStreet.render2b
    fn render2b(
        &self,
        label: &Label,
        data: &mut StreetRenderData,
        start_fraction: f32,
        end_fraction: f32,
    ) {
        let (text_width, street_length) = (label.text_width, label.street_length);
        let ui = label.env.ui;
        let middle_fraction = start_fraction + (end_fraction - start_fraction) / 2.0;
        self.get_point_on(ui, middle_fraction, &mut data.scratch.point_on);
        let on = data.scratch.point_on;
        let x_along_street = f64::from(on.distance_from_start - text_width / 2.0);
        let min_x = on.x - text_width / 2.0;
        let min_y = on.y - text_width / 2.0;
        let max_x = on.x + text_width / 2.0;
        let max_y = on.y + text_width / 2.0;
        let mut rendered = false;
        let on_screen = min_x < ui.renderer.view.width as f32
            && max_x > 0.0
            && min_y < ui.renderer.view.height as f32
            && max_y > 0.0;
        if on_screen {
            let text_end = (x_along_street + f64::from(text_width)) as f32;
            let overlaps = match label.original {
                Some(original) => {
                    let start = self.get_distance_along_original_street(
                        ui,
                        x_along_street as f32 / street_length,
                        original,
                        data,
                    );
                    let end = self.get_distance_along_original_street(
                        ui,
                        text_end / street_length,
                        original,
                        data,
                    );
                    original.overlaps_another_label(ui, start, end)
                }
                None => self.overlaps_another_label(ui, x_along_street as f32, text_end),
            };
            if !overlaps {
                let x = x_along_street as f32;
                if self.should_render_forward(label, data, x) {
                    self.layout_forward(label, data, &self.points.borrow(), x);
                } else {
                    self.layout_backward(label, data, x);
                }
                data.characters.append(&mut data.scratch.layout);
                rendered = true;
            }
        }
        let middle_left = start_fraction + (middle_fraction - start_fraction) / 2.0;
        let room = middle_left * street_length + text_width / 2.0 + GAP;
        let split = if !rendered && on_screen {
            middle_fraction * street_length >= room
        } else {
            middle_fraction * street_length - text_width / 2.0 >= room
        };
        if split {
            self.render2b(label, data, start_fraction, middle_fraction);
            self.render2b(label, data, middle_fraction, end_fraction);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.renderLines
    pub fn render_lines(
        &self,
        ui: &UIWorldMap,
        rgba: [f32; 4],
        thickness: i32,
        lines: &mut Vec<f32>,
    ) {
        let p = self.points.borrow();
        for i in 0..p.num_points().saturating_sub(1) {
            render_line(
                ui,
                [p.get_x(i), p.get_y(i)],
                [p.get_x(i + 1), p.get_y(i + 1)],
                rgba,
                thickness,
                lines,
            );
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.renderIntersections; the original draws them at once (`ui.DrawLine`),
    /// here they are lines as `StreetRenderData.lines` holds them
    pub fn render_intersections(&self, ui: &UIWorldMap, rgba: [f32; 4], lines: &mut Vec<f32>) {
        for i in self.intersections.borrow().iter() {
            let (x1, y1) = (i.world_x - 1.0, i.world_y - 1.0);
            let (x2, y2) = (i.world_x + 1.0, i.world_y + 1.0);
            let t = if i.rendered_label_over.get() { 3 } else { 1 };
            render_line(ui, [x1, y1], [x2, y1], rgba, t, lines);
            render_line(ui, [x2, y1], [x2, y2], rgba, t, lines);
            render_line(ui, [x2, y2], [x1, y2], rgba, t, lines);
            render_line(ui, [x1, y2], [x1, y1], rgba, t, lines);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.shouldRenderForward
    fn should_render_forward(
        &self,
        label: &Label,
        data: &mut StreetRenderData,
        x_along_street: f32,
    ) -> bool {
        self.layout_forward(label, data, &self.points.borrow(), x_along_street);
        let forward = count_upside_down_characters(&data.scratch.layout);
        if forward.upside_down == 0 {
            return true;
        }
        let forward_ok = forward.total == forward.up || forward.upside_down == forward.up;
        self.layout_backward(label, data, x_along_street);
        let backward = count_upside_down_characters(&data.scratch.layout);
        if backward.upside_down == 0 {
            false
        } else if forward_ok {
            true
        } else if backward.upside_down == backward.up {
            false
        } else {
            forward.upside_down < backward.upside_down
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.clipToObscuredCells
    pub fn clip_to_obscured_cells(&self, translate: Translate) {
        let mut split = Vec::new();
        let mut clipper = Clipper::new();
        {
            let p = self.points.borrow();
            let mut path: Vec<(f32, f32)> = (0..p.num_points())
                .map(|i| (p.get_x(i), p.get_y(i)))
                .collect();
            if p.is_clockwise() {
                path.reverse();
            }
            clipper.add_path(&path, false, false);
        }
        for c in self.obscured_cells.borrow().as_chunks::<2>().0 {
            let (x, y) = (c[0], c[1]);
            clipper.clip_aabb(
                (x * 300) as f32,
                (y * 300) as f32,
                ((x + 1) * 300) as f32,
                ((y + 1) * 300) as f32,
            );
        }
        let count = clipper.generate_polygons(3, 0.0, 0).unwrap_or(0);
        for polygon in clipper.polygons().iter().take(count.max(0) as usize) {
            if polygon.outer.len() >= 2 {
                let data = polygon
                    .outer
                    .iter()
                    .flat_map(|p| [p.x as f32 / 1000.0, p.y as f32 / 1000.0])
                    .collect();
                // the split street's "untranslated" text is the translated one, as in the original
                split.push(WorldMapStreet::new(
                    self.obscured_cells.clone(),
                    self.get_translated_text(translate),
                    StreetPoints::from_data(data),
                    self.get_width(),
                ));
            }
        }
        *self.split_streets.borrow_mut() = split;
    }

    /// zombie.worldMap.streets.WorldMapStreet.layoutForward, over `points` (layoutBackward swaps in the reverse)
    fn layout_forward(
        &self,
        label: &Label,
        data: &mut StreetRenderData,
        points: &StreetPoints,
        mut x_along_street: f32,
    ) -> f64 {
        let ui = label.env.ui;
        data.scratch.layout.clear();
        let t = x_along_street / label.street_length;
        point_on_points(points, ui, t, &mut data.scratch.point_on);
        if data.scratch.point_on.segment == -1 {
            return f64::from(x_along_street);
        }
        let mut first_char = 0;
        data.scratch.x_along_line = f64::from(data.scratch.point_on.dist_from_segment_start);
        for i in data.scratch.point_on.segment as usize..points.num_points().saturating_sub(1) {
            let (x1, y1) = (points.get_x(i), points.get_y(i));
            let (x2, y2) = (points.get_x(i + 1), points.get_y(i + 1));
            let ui1 = [ui.api_world_to_ui_x(x1, y1), ui.api_world_to_ui_y(x1, y1)];
            let ui2 = [ui.api_world_to_ui_x(x2, y2), ui.api_world_to_ui_y(x2, y2)];
            let line_length = f64::from(distance_to(ui1[0], ui1[1], ui2[0], ui2[1]));
            while data.scratch.x_along_line < line_length {
                let before = data.scratch.x_along_line;
                let rendered = layout_text_along_line(label, data, first_char, ui1, ui2);
                if rendered < 1 {
                    break;
                }
                first_char += rendered;
                x_along_street += (data.scratch.x_along_line - before) as f32;
                if first_char >= label.text.len() {
                    return f64::from(x_along_street);
                }
            }
            data.scratch.x_along_line = (data.scratch.x_along_line - line_length).max(0.0);
        }
        f64::from(x_along_street)
    }

    /// zombie.worldMap.streets.WorldMapStreet.layoutBackward
    fn layout_backward(
        &self,
        label: &Label,
        data: &mut StreetRenderData,
        x_along_street: f32,
    ) -> f64 {
        let reverse = self.points.borrow().reversed();
        let end = f64::from(x_along_street) + f64::from(label.text_width);
        let start = (f64::from(label.street_length) - end) as f32;
        self.layout_forward(label, data, &reverse, start);
        end
    }

    /// zombie.worldMap.streets.WorldMapStreet.getClosestPointOn(UIWorldMap, ...): distances in UI pixels, the point in
    /// world squares. A street of one point leaves `closest_point` as it was.
    pub fn get_closest_point_on_ui(
        &self,
        ui: &UIWorldMap,
        ui_x: f32,
        ui_y: f32,
        closest_point: &mut ClosestPoint,
    ) -> f32 {
        let p = self.points.borrow();
        let mut closest_dist_sq = f64::MAX;
        let mut distance = 0.0f32;
        for i in 0..p.num_points().saturating_sub(1) {
            let (x1, y1) = (p.get_x(i), p.get_y(i));
            let (x2, y2) = (p.get_x(i + 1), p.get_y(i + 1));
            let a = [ui.api_world_to_ui_x(x1, y1), ui.api_world_to_ui_y(x1, y1)];
            let b = [ui.api_world_to_ui_x(x2, y2), ui.api_world_to_ui_y(x2, y2)];
            let (dist_sq, at) = closest_point_on_line_segment(a, b, [ui_x, ui_y], 0.0);
            if dist_sq < closest_dist_sq {
                closest_dist_sq = dist_sq;
                closest_point.x = ui.api_ui_to_world_x(at[0], at[1]);
                closest_point.y = ui.api_ui_to_world_y(at[0], at[1]);
                closest_point.dist_sq = dist_sq as f32;
                closest_point.distance_from_start = distance + length(at[0] - a[0], at[1] - a[1]);
                closest_point.index = i as i32;
            }
            distance += length(b[0] - a[0], b[1] - a[1]);
        }
        closest_point.dist_sq
    }

    /// zombie.worldMap.streets.WorldMapStreet.getClosestPointOn(worldX, worldY, ...)
    pub fn get_closest_point_on(
        &self,
        world_x: f32,
        world_y: f32,
        closest_point: &mut ClosestPoint,
    ) -> f32 {
        let p = self.points.borrow();
        let mut closest_dist_sq = f64::MAX;
        let mut distance = 0.0f32;
        for i in 0..p.num_points().saturating_sub(1) {
            let a = [p.get_x(i), p.get_y(i)];
            let b = [p.get_x(i + 1), p.get_y(i + 1)];
            let (dist_sq, at) = closest_point_on_line_segment(a, b, [world_x, world_y], 0.0);
            if dist_sq < closest_dist_sq {
                closest_dist_sq = dist_sq;
                closest_point.x = at[0];
                closest_point.y = at[1];
                closest_point.dist_sq = dist_sq as f32;
                closest_point.distance_from_start = distance + length(at[0] - a[0], at[1] - a[1]);
                closest_point.index = i as i32;
            }
            distance += length(b[0] - a[0], b[1] - a[1]);
        }
        closest_point.dist_sq
    }

    /// zombie.worldMap.streets.WorldMapStreet.pickPoint: the point within 10 pixels, or -1
    pub fn pick_point(&self, ui: &UIWorldMap, ui_x: f32, ui_y: f32) -> i32 {
        let p = self.points.borrow();
        let mut closest_dist_sq = f32::MAX;
        let mut closest = -1;
        for i in 0..p.num_points() {
            let x = ui.api_world_to_ui_x(p.get_x(i), p.get_y(i));
            let y = ui.api_world_to_ui_y(p.get_x(i), p.get_y(i));
            let (dx, dy) = (f64::from(x - ui_x), f64::from(y - ui_y));
            let dist_sq = (dx * dx + dy * dy) as f32;
            if dist_sq < closest_dist_sq && dist_sq < 100.0 {
                closest_dist_sq = dist_sq;
                closest = i as i32;
            }
        }
        closest
    }

    /// zombie.worldMap.streets.WorldMapStreet.getAddPointLocation: rounded to half squares
    pub fn get_add_point_location(
        &self,
        ui: &UIWorldMap,
        ui_x: f32,
        ui_y: f32,
        closest_point: &mut ClosestPoint,
    ) -> bool {
        if self.get_closest_point_on_ui(ui, ui_x, ui_y, closest_point) >= 100.0 {
            return false;
        }
        closest_point.x = java::math_round_f32(closest_point.x * 2.0) as f32 / 2.0;
        closest_point.y = java::math_round_f32(closest_point.y * 2.0) as f32 / 2.0;
        true
    }

    /// zombie.worldMap.streets.WorldMapStreet.calculateIntersections
    pub(super) fn calculate_intersections(&self, other: &StreetRef) {
        let mut distance = 0.0f32;
        let mut v = Vector2::default();
        let p = self.points.borrow();
        let o = other.points.borrow();
        for i in 0..p.num_points().saturating_sub(1) {
            let (x1, y1) = (p.get_x(i), p.get_y(i));
            let (x2, y2) = (p.get_x(i + 1), p.get_y(i + 1));
            for j in 0..o.num_points().saturating_sub(1) {
                if intersect_line_segments(
                    x1,
                    y1,
                    x2,
                    y2,
                    o.get_x(j),
                    o.get_y(j),
                    o.get_x(j + 1),
                    o.get_y(j + 1),
                    &mut v,
                ) && self
                    .get_matching_intersection(Some(other), v.x, v.y)
                    .is_none()
                {
                    self.intersections.borrow_mut().push(Intersection {
                        street: Rc::downgrade(other),
                        world_x: v.x,
                        world_y: v.y,
                        segment: i,
                        distance_from_start: distance + length(v.x - x1, v.y - y1),
                        rendered_label_over: Cell::new(false),
                    });
                }
            }
            distance += length(x2 - x1, y2 - y1);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.createHighlightPolygons
    pub fn create_highlight_polygons(
        &self,
        polygon: &mut Vec<f32>,
        triangles: &mut Vec<f32>,
        capacity: &mut usize,
    ) {
        for street in self.split_streets.borrow().iter() {
            street.create_polygon(polygon);
            triangles.extend(triangulate(polygon, capacity));
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.createPolygon: the outline, `width / 2` on each side
    pub fn create_polygon(&self, points: &mut Vec<f32>) {
        points.clear();
        let p = self.points.borrow();
        let path: Vec<(f32, f32)> = (0..p.num_points())
            .map(|j| (p.get_x(j) + 0.0, p.get_y(j) + 0.0))
            .collect();
        if let Some(outline) =
            clipper_offset::polyline_outline(&path, self.get_width() as f32 / 2.0)
        {
            points.extend(outline);
        }
    }

    /// zombie.worldMap.streets.WorldMapStreet.registerNavZones: nothing for a railroad; straight segments become
    /// rectangles, runs of diagonal ones polylines of at most 512 squares from their first point.
    pub fn register_nav_zones(&self, grid: &mut IsoMetaGrid, log: &mut Vec<String>) -> R<()> {
        let name = java::to_lower_case(&self.untranslated_text.borrow());
        if RAILROAD_STRINGS
            .iter()
            .any(|s| name.contains(&java::to_lower_case(s)))
        {
            return Ok(());
        }
        let mut line_points: Vec<i32> = Vec::new();
        let p = self.points.borrow();
        for i in 0..p.num_points().saturating_sub(1) {
            let (x1, y1) = (p.get_x(i) as i32, p.get_y(i) as i32);
            let (x2, y2) = (p.get_x(i + 1) as i32, p.get_y(i + 1) as i32);
            if x1 != x2 && y1 != y2 {
                if !line_points.is_empty()
                    && (x2.wrapping_sub(line_points[0]).wrapping_abs() > 512
                        || y2.wrapping_sub(line_points[1]).wrapping_abs() > 512)
                {
                    self.register_nav_zone_polyline(grid, &mut line_points, log)?;
                }
                line_points.extend([x1, y1, x2, y2]);
            } else {
                self.register_nav_zone_polyline(grid, &mut line_points, log)?;
                self.register_nav_zone(grid, (x1, y1), (x2, y2), log);
            }
        }
        self.register_nav_zone_polyline(grid, &mut line_points, log)
    }

    /// zombie.worldMap.streets.WorldMapStreet.registerNavZone
    fn register_nav_zone(
        &self,
        grid: &mut IsoMetaGrid,
        (x1, y1): (i32, i32),
        (x2, y2): (i32, i32),
        log: &mut Vec<String>,
    ) {
        let width = self.get_width();
        let x = if x1 == x2 { x1 - width / 2 } else { x1.min(x2) };
        let y = if y1 == y2 { y1 - width / 2 } else { y1.min(y2) };
        let zone_width = if y1 == y2 { (x2 - x1).abs() } else { width };
        let zone_height = if x1 == x2 { (y2 - y1).abs() } else { width };
        register_nav_zone2(grid, x, y, zone_width, zone_height, log);
    }

    /// zombie.worldMap.streets.WorldMapStreet.registerNavZonePolyline (registerGeometryZone empties the points).
    fn register_nav_zone_polyline(
        &self,
        grid: &mut IsoMetaGrid,
        line_points: &mut Vec<i32>,
        log: &mut Vec<String>,
    ) -> R<()> {
        if !line_points.is_empty() {
            grid.register_geometry_zone(
                Some(""),
                "Nav",
                0,
                ZoneGeometryType::Polyline,
                line_points,
                None,
                self.get_width(),
                log,
            )?;
        }
        Ok(())
    }
}

/// zombie.worldMap.streets.WorldMapStreet.registerNavZone2: pieces of at most 512 squares.
fn register_nav_zone2(
    grid: &mut IsoMetaGrid,
    x: i32,
    y: i32,
    zone_width: i32,
    zone_height: i32,
    log: &mut Vec<String>,
) {
    if zone_width > 512 {
        register_nav_zone2(grid, x, y, 512, zone_height, log);
        register_nav_zone2(grid, x + 512, y, zone_width - 512, zone_height, log);
    } else if zone_height > 512 {
        register_nav_zone2(grid, x, y, zone_width, 512, log);
        register_nav_zone2(grid, x, y + 512, zone_width, zone_height - 512, log);
    } else {
        grid.register_new_zone(Some(""), Some("Nav"), x, y, 0, zone_width, zone_height, log);
    }
}

/// zombie.worldMap.streets.WorldMapStreet.getPointOn over a list of points: the point `t` of the way along it, in
/// UI pixels. When none is found the distances stay as they were, as in the original.
fn point_on_points(points: &StreetPoints, ui: &UIWorldMap, t: f32, point_on: &mut PointOn) -> bool {
    let t = pz_math::clamp_01(t);
    (point_on.x, point_on.y) = (0.0, 0.0);
    (point_on.world_x, point_on.world_y) = (0.0, 0.0);
    point_on.segment = -1;
    let total = points.calculate_length_ui(ui);
    if total <= 0.0 {
        return false;
    }
    let distance = total * t;
    let mut segment_start = 0.0f32;
    for i in 0..points.num_points().saturating_sub(1) {
        let (wx1, wy1) = (points.get_x(i), points.get_y(i));
        let (wx2, wy2) = (points.get_x(i + 1), points.get_y(i + 1));
        let (x1, y1) = (
            ui.api_world_to_ui_x(wx1, wy1),
            ui.api_world_to_ui_y(wx1, wy1),
        );
        let (x2, y2) = (
            ui.api_world_to_ui_x(wx2, wy2),
            ui.api_world_to_ui_y(wx2, wy2),
        );
        let segment_length = length(x2 - x1, y2 - y1);
        if segment_start + segment_length >= distance {
            let f = (distance - segment_start) / segment_length;
            *point_on = PointOn {
                x: x1 + (x2 - x1) * f,
                y: y1 + (y2 - y1) * f,
                world_x: wx1 + (wx2 - wx1) * f,
                world_y: wy1 + (wy2 - wy1) * f,
                segment: i as i32,
                dist_from_segment_start: distance - segment_start,
                distance_from_start: distance,
            };
            return true;
        }
        segment_start += segment_length;
    }
    false
}

/// zombie.worldMap.streets.WorldMapStreet.renderLine with a StreetRenderData: nine floats, the thickness last
pub(super) fn render_line(
    ui: &UIWorldMap,
    [x1, y1]: [f32; 2],
    [x2, y2]: [f32; 2],
    [r, g, b, a]: [f32; 4],
    thickness: i32,
    lines: &mut Vec<f32>,
) {
    lines.extend([
        ui.api_world_to_ui_x(x1, y1),
        ui.api_world_to_ui_y(x1, y1),
        ui.api_world_to_ui_x(x2, y2),
        ui.api_world_to_ui_y(x2, y2),
        r,
        g,
        b,
        a,
        thickness as f32,
    ]);
}

/// The arguments of one street's render2b and of the layouts under it
struct Label<'a> {
    env: &'a StreetEnv<'a>,
    original: Option<&'a WorldMapStreet>,
    text: Vec<u16>,
    font: &'a AngelCodeFont,
    text_width: f32,
    street_length: f32,
}

/// The original's statics of the layout (`cosA`, `x`, `fontScale`, `s_layout`, `s_pointOn`, ...)
#[derive(Default)]
pub(super) struct Scratch {
    cos_a: f64,
    sin_a: f64,
    x: f64,
    y: f64,
    x_along_line: f64,
    font_scale: f64,
    sdf_threshold: f32,
    shadow: f32,
    outline_thickness: f32,
    outline: [f32; 4],
    layout: Vec<CharLayout>,
    point_on: PointOn,
    closest_point: ClosestPoint,
}

/// zombie.worldMap.streets.WorldMapStreet.getAbsolutePosition
fn absolute_position(s: &Scratch, local_x: f64, local_y: f64) -> [f64; 2] {
    let (x, y) = (local_x * s.font_scale, local_y * s.font_scale);
    [
        x * s.cos_a + y * s.sin_a + s.x,
        -x * s.sin_a + y * s.cos_a + s.y,
    ]
}

/// zombie.worldMap.streets.WorldMapStreet.getSdfThreshold
fn sdf_threshold(s: &Scratch) -> f32 {
    let p0 = absolute_position(s, -5.0, 0.0);
    let p1 = absolute_position(s, 5.0, 0.0);
    let distance = (p0[0] - p1[0]).hypot(p0[1] - p1[1]);
    (0.125 / (distance / 10.0)) as f32
}

/// zombie.worldMap.streets.WorldMapStreet.countUpsideDownCharacters
fn count_upside_down_characters(layout: &[CharLayout]) -> LayoutCounts {
    let mut counts = LayoutCounts::default();
    for c in layout {
        let dx = c.right_top[0] - c.left_top[0];
        let dy = c.right_top[1] - c.left_top[1];
        if dx != 0.0 || dy != 0.0 {
            counts.total += 1;
            let radians = f64::from((-dy).atan2(dx) as f32);
            // Math.round(double)
            let mut degrees =
                (radians * 180.0 / f64::from(std::f32::consts::PI) + 0.5).floor() as i64;
            if degrees < 0 {
                degrees += 360;
            }
            if degrees == 90 {
                counts.up += 1;
            }
            if degrees == 270 {
                counts.down += 1;
            }
            let upright = (0..90).contains(&degrees) || degrees >= 270;
            if !upright {
                counts.upside_down += 1;
            }
        }
    }
    counts
}

/// zombie.worldMap.streets.WorldMapStreet.layoutTextAlongLine: the characters from `first_char` that fit on the
/// segment, added to the layout; their number.
#[allow(clippy::needless_range_loop)]
fn layout_text_along_line(
    label: &Label,
    data: &mut StreetRenderData,
    first_char: usize,
    [lx1, ly1]: [f32; 2],
    [lx2, ly2]: [f32; 2],
) -> usize {
    let s = &mut data.scratch;
    let font = label.font;
    let mut rendered = 0;
    s.x = f64::from(lx1);
    s.y = f64::from(ly1);
    let line_length = f64::from(distance_to(lx1, ly1, lx2, ly2));
    let radian = f64::from(f64::from(-(ly2 - ly1)).atan2(f64::from(lx2 - lx1)) as f32);
    s.cos_a = radian.cos();
    s.sin_a = radian.sin();
    let rgba = label
        .env
        .text_layer()
        .eval_fill(label.env.ui.api_get_zoom_f());
    let mut last: Option<&crate::zombie::core::fonts::angel_code_font::CharDef> = None;
    let scale = s.font_scale;
    let mut x = s.x_along_line / scale;
    let marvin: Vec<u16> = "Marvin Place".encode_utf16().collect();
    let y = f64::from(-font.get_height_ext(&marvin, false, false)) / 2.0;
    let mut text_width = 0.0f64;
    for i in first_char..label.text.len() {
        let mut ch = label.text[i];
        if usize::from(ch) >= font.chars.len() {
            ch = u16::from(b'?');
        }
        let Some(Some(def)) = font.chars.get(usize::from(ch)) else {
            continue;
        };
        if let Some(last) = last {
            x += f64::from(last.get_kerning(i32::from(ch)));
        }
        if i > first_char && (x + f64::from(def.xadvance)) * scale >= line_length {
            break;
        }
        if def.width > 0 && def.height > 0 {
            let x0 = x + f64::from(def.xoffset) - 0.0;
            let y0 = y + f64::from(def.yoffset) - 0.0;
            let x1 = x0 + f64::from(def.width);
            let y1 = y0 + f64::from(def.height);
            let mut outline = s.outline;
            outline[3] *= rgba[3];
            let c = CharLayout {
                id: def.id,
                image: def.image.clone(),
                sdf_threshold: s.sdf_threshold,
                sdf_shadow: s.shadow,
                rgba,
                outline_thickness: s.outline_thickness,
                outline,
                left_top: absolute_position(s, x0, y0),
                right_top: absolute_position(s, x1, y0),
                right_bottom: absolute_position(s, x1, y1),
                left_bottom: absolute_position(s, x0, y1),
            };
            s.layout.push(c);
        }
        last = Some(def);
        x += f64::from(def.xadvance);
        text_width += f64::from(def.xadvance);
        rendered += 1;
    }
    s.x_along_line += text_width * scale;
    rendered
}

/// zombie.worldMap.streets.WorldMapStreet.isClockwise(TFloatArrayList): `j = i % numPoints` is `i`, so every term is
/// zero, as in the original
fn is_clockwise(polygon: &[f32]) -> bool {
    let mut sum = 0.0f32;
    let n = polygon.len() / 2;
    for i in 0..n {
        let j = i % n;
        sum += (polygon[j * 2] - polygon[i * 2]) * (polygon[j * 2 + 1] + polygon[i * 2 + 1]);
    }
    f64::from(sum) > 0.0
}

/// zombie.worldMap.streets.WorldMapStreet.triangulate: the corners of the polygon's triangles. `capacity` is the
/// shared `IsoMetaGrid.clipperBuffer`'s: a polygon that overflows it gives nothing and grows it.
pub fn triangulate(polygon: &[f32], capacity: &mut usize) -> Vec<f32> {
    if polygon.len() < 6 {
        return Vec::new();
    }
    let mut clipper = Clipper::new();
    let mut path: Vec<(f32, f32)> = polygon
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| (c[0], c[1]))
        .collect();
    if is_clockwise(polygon) {
        path.reverse();
    }
    clipper.add_path(&path, false, true);
    if clipper.generate_polygons(3, 0.0, 0).unwrap_or(0) < 1 {
        return Vec::new();
    }
    clipper.triangulate(0, *capacity).unwrap_or_else(|_| {
        *capacity += 1024;
        Vec::new()
    })
}

/// zombie.worldMap.streets.WorldMapStreet.isOnScreen
pub(super) fn is_on_screen(street: &WorldMapStreet, ui: &UIWorldMap) -> bool {
    let p = street.points.borrow();
    let (x0, y0, x1, y1) = (p.get_min_x(), p.get_min_y(), p.get_max_x(), p.get_max_y());
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let xs = corners.map(|(x, y)| ui.api_world_to_ui_x(x, y));
    let ys = corners.map(|(x, y)| ui.api_world_to_ui_y(x, y));
    let min = |v: [f32; 4]| pz_math::min(v[0], pz_math::min(v[1], pz_math::min(v[2], v[3])));
    let max = |v: [f32; 4]| pz_math::max(v[0], pz_math::max(v[1], pz_math::max(v[2], v[3])));
    min(xs) < ui.renderer.view.width as f32
        && max(xs) > 0.0
        && min(ys) < ui.renderer.view.height as f32
        && max(ys) > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn street(name: &str, data: Vec<f32>) -> StreetRef {
        WorldMapStreet::new(
            Rc::default(),
            name.to_owned(),
            StreetPoints::from_data(data),
            4,
        )
    }

    #[test]
    fn two_crossing_streets_meet_once_at_the_crossing() {
        let a = street("A", vec![0.0, 0.0, 10.0, 0.0]);
        let b = street("B", vec![3.0, -5.0, 3.0, 5.0]);
        a.calculate_intersections(&b);
        a.calculate_intersections(&b);
        let found = a.intersections.borrow();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (
                found[0].world_x,
                found[0].world_y,
                found[0].distance_from_start
            ),
            (3.0, 0.0, 3.0)
        );
    }

    #[test]
    fn a_square_is_two_triangles_and_reversing_swaps_x_and_y() {
        let mut capacity = 3072;
        let square = [0.0, 0.0, 2.0, 0.0, 2.0, 2.0, 0.0, 2.0];
        assert_eq!(triangulate(&square, &mut capacity).len(), 12);
        let a = street("A", vec![1.0, 2.0, 3.0, 4.0]);
        a.reverse_direction();
        assert_eq!(a.points.borrow().data, [4.0, 3.0, 2.0, 1.0]);
    }
}
