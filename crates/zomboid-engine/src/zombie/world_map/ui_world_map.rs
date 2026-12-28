//! zombie.worldMap.UIWorldMap: the UIElement that shows the world map (the spawn selection screen's map), with its
//! WorldMap (data and image names, bounds), the WorldMapRenderer's boolean options and view (world_map_renderer.rs),
//! and the UIWorldMapV1/V3 view API. Not ported: the map data's contents, the style, markers and symbols.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::se::krka::kahlua::vm::object::{JavaClass, TableRef, Userdata};
use crate::zombie::lua::exposer::class_named;
use crate::zombie::ui::ui_element::{UIElement, UIElementObject};
use crate::zombie::util::string_utils;

/// zombie.worldMap.WorldMapRenderer.WorldMapBooleanOption (a BooleanConfigOption): name, default and value.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapBooleanOption {
    pub name: &'static str,
    pub default_value: bool,
    pub value: bool,
}

/// zombie.worldMap.WorldMapRenderer's boolean options in declaration order (each constructor adds itself to
/// `options` and `optionByName`): name and default value.
const BOOLEAN_OPTIONS: [(&str, bool); 49] = [
    ("AllPrintMedia", false),
    ("AllStashMaps", false),
    ("Animals", false),
    ("AnimalTracks", false),
    ("Basements", false),
    ("BlurUnvisited", true),
    ("BuildingsWithoutFeatures", false),
    ("CellGrid", false),
    ("CellGrid300", false),
    ("ClampBaseZoomToPoint5", true),
    ("ColorblindPatterns", false),
    ("DebugInfo", false),
    ("PlaceNames", true),
    ("TileGrid", false),
    ("UnvisitedGrid", true),
    ("Features", true),
    ("OtherZones", false),
    ("ForagingZones", false),
    ("ZombieIntensity", false),
    ("ZombieVoronoi", false),
    ("ZombieCutoff", false),
    ("BiomeOverlay", false),
    ("HideUnvisited", false),
    ("HitTest", false),
    ("HighlightStreet", true),
    ("LargeStreetLabel", true),
    ("OutlineStreets", false),
    ("ShowStreetNames", true),
    ("ImagePyramid", true),
    ("TerrainImage", false),
    ("Isometric", true),
    ("LineString", true),
    ("Players", false),
    ("PlayerModel", false),
    ("RemotePlayers", false),
    ("PlayerNames", false),
    ("Symbols", true),
    ("RemoteSymbols", true),
    ("Wireframe", false),
    ("WorldBounds", true),
    ("MiniMapSymbols", false),
    ("VisibleCells", false),
    ("VisibleTiles", false),
    ("DimUnsharedSymbols", false),
    ("StoryZones", false),
    ("WGRoads", false),
    ("InfiniteZoom", false),
    ("VirtualVehicles", false),
    ("WaterFlow", false),
];

/// zombie.worldMap.WorldMapRenderer, the ported part: its options.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapRenderer {
    pub options: Vec<WorldMapBooleanOption>,
    /// The view (world_map_renderer.rs)
    pub view: super::world_map_renderer::WorldMapView,
}

impl Default for WorldMapRenderer {
    /// zombie.worldMap.WorldMapRenderer.<init>: the option fields' initialisers (BooleanConfigOption starts at its
    /// default).
    fn default() -> Self {
        WorldMapRenderer {
            options: BOOLEAN_OPTIONS
                .iter()
                .map(|&(name, d)| WorldMapBooleanOption {
                    name,
                    default_value: d,
                    value: d,
                })
                .collect(),
            view: super::world_map_renderer::WorldMapView::default(),
        }
    }
}

impl WorldMapRenderer {
    /// zombie.worldMap.WorldMapRenderer.getOptionByName: `optionByName.getOrDefault(name, null)`
    fn get_option_by_name(&mut self, name: &str) -> Option<&mut WorldMapBooleanOption> {
        self.options.iter_mut().find(|o| o.name == name)
    }

    /// zombie.worldMap.WorldMapRenderer.setBoolean: a boolean option of that name takes the value; any other
    /// name does nothing.
    pub fn set_boolean(&mut self, name: &str, value: bool) {
        if let Some(o) = self.get_option_by_name(name) {
            o.value = value;
        }
    }

    /// zombie.worldMap.WorldMapRenderer.getBoolean: the option's value, false for any other name.
    pub fn get_boolean(&self, name: &str) -> bool {
        self.options.iter().any(|o| o.name == name && o.value)
    }
}

/// zombie.worldMap.UIWorldMap's own fields, the ported part.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct UIWorldMap {
    pub renderer: WorldMapRenderer,
    pub map_editor: bool,
    pub do_stencil: bool,
    /// zombie.worldMap.UIWorldMap.color, what is drawn behind the map
    pub color: [f32; 4],
    /// zombie.worldMap.WorldMap.data: the absolute file name of each WorldMapData added, in order (the data
    /// itself is in the state's `world_map_data`).
    pub data: Vec<String>,
    /// zombie.worldMap.WorldMap.lastDataInDirectory
    pub last_data_in_directory: Vec<String>,
    /// zombie.worldMap.WorldMap's minDataX, minDataY, maxDataX, maxDataY
    pub data_bounds: [i32; 4],
    /// zombie.worldMap.WorldMap.images: the absolute path of each WorldMapImages added, in order.
    pub images: Vec<String>,
    /// zombie.worldMap.WorldMap's minX, minY, maxX, maxY
    pub bounds: super::world_map_renderer::WorldMapBounds,
}

impl UIWorldMap {
    /// zombie.worldMap.WorldMap.addData: a blank name does nothing; `WorldMapData.getOrCreateData(abs)` is null when
    /// the file does not exist (`exists`); a data already in the list is not added twice.
    pub fn add_data(&mut self, abs: &str, exists: bool) -> bool {
        if string_utils::is_null_or_whitespace(Some(abs))
            || !exists
            || self.data.iter().any(|d| d == abs)
        {
            return false;
        }
        self.data.push(abs.to_owned());
        true
    }

    /// zombie.worldMap.WorldMap.updateDataBounds (a data that could not be read is not ready)
    pub fn update_data_bounds(&mut self, cache: &super::world_map_data::WorldMapDataCache) {
        let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for d in self.data.iter().filter_map(|d| cache.get(d)) {
            b = [
                b[0].min(d.min_x),
                b[1].min(d.min_y),
                b[2].max(d.max_x),
                b[3].max(d.max_y),
            ];
        }
        if b[0] > b[2] {
            b = [0; 4];
        }
        self.data_bounds = b;
    }

    /// zombie.worldMap.WorldMap.setBoundsInCells, which setBoundsFromData and setBoundsFromWorld call
    pub fn set_bounds_in_cells(&mut self, [min_x, min_y, max_x, max_y]: [i32; 4]) {
        self.bounds = super::world_map_renderer::WorldMapBounds {
            min_x: min_x.wrapping_mul(256),
            min_y: min_y.wrapping_mul(256),
            max_x: max_x.wrapping_mul(256).wrapping_add(255),
            max_y: max_y.wrapping_mul(256).wrapping_add(255),
        };
    }

    /// zombie.worldMap.WorldMap.clearData
    pub fn clear_data(&mut self) {
        self.data.clear();
        self.last_data_in_directory.clear();
        self.data_bounds = [0; 4];
    }

    /// zombie.worldMap.WorldMap.endDirectoryData: the last data added closes its directory.
    pub fn end_directory_data(&mut self) {
        if let Some(last) = self.data.last() {
            if !self.last_data_in_directory.contains(last) {
                let last = last.clone();
                self.last_data_in_directory.push(last);
            }
        }
    }

    /// zombie.worldMap.WorldMap.addImagePyramid and the two zip lookups of addImages:
    /// `WorldMapImages.getOrCreateWithFileName(abs)` is null when the file does not exist.
    pub fn add_images_file(&mut self, abs: &str, exists: bool) {
        if string_utils::is_null_or_whitespace(Some(abs))
            || !exists
            || self.images.iter().any(|i| i == abs)
        {
            return;
        }
        self.images.push(abs.to_owned());
    }

    /// zombie.worldMap.WorldMap.clearImages
    pub fn clear_images(&mut self) {
        self.images.clear();
    }

    /// zombie.worldMap.UIWorldMap(KahluaTable): `super(table)` and the field initialisers (`doStencil = true`).
    pub fn new(table: Option<TableRef>) -> (UIElement, UIWorldMap) {
        (
            UIElement::new(table),
            UIWorldMap {
                renderer: WorldMapRenderer::default(),
                map_editor: false,
                do_stencil: true,
                color: [0.858_823_54, 0.843_137_26, 0.752_941_2, 1.0],
                data: Vec::new(),
                last_data_in_directory: Vec::new(),
                data_bounds: [0; 4],
                images: Vec::new(),
                bounds: Default::default(),
            },
        )
    }
}

/// The UI element's place: `getAbsoluteX/Y().intValue()` and `getWidth/Height()` (the API's setMap arguments).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiRect {
    pub abs_x: f64,
    pub abs_y: f64,
    pub width: f64,
    pub height: f64,
}

/// zombie.worldMap.UIWorldMapV1 / V3: the view part of the API object (`this.worldMap`, `this.renderer` are the
/// map's). `isDataLoaded` always holds: a data is read when it is added, where the original
/// reads it on another thread.
impl UIWorldMap {
    fn has_data(&self) -> bool {
        !self.data.is_empty()
    }
    fn has_images(&self) -> bool {
        !self.images.is_empty()
    }
    fn set_map_from(&mut self, ui: UiRect) {
        self.renderer.set_map(
            ui.abs_x as i32,
            ui.abs_y as i32,
            ui.width as i32,
            ui.height as i32,
        );
    }

    /// zombie.worldMap.UIWorldMapV1.setBoundsInSquares
    pub fn api_set_bounds_in_squares(
        &mut self,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        ui: UiRect,
    ) {
        let b = &self.bounds;
        let changed = min_x != b.min_x || min_y != b.min_y || max_x != b.max_x || max_y != b.max_y;
        self.bounds = super::world_map_renderer::WorldMapBounds {
            min_x,
            min_y,
            max_x,
            max_y,
        };
        if !self.renderer.view.has_map && ui.width > 0.0 {
            self.set_map_from(ui);
        }
        if changed && (self.has_data() || self.has_images()) {
            self.api_reset_view();
        }
    }

    /// zombie.worldMap.UIWorldMapV1.setBoundsInCells; its test of `maxY` adds 256 where the bounds multiply by it
    pub fn api_set_bounds_in_cells(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        let b = &self.bounds;
        let changed = min_x.wrapping_mul(256) != b.min_x
            || min_y.wrapping_mul(256) != b.min_y
            || max_x.wrapping_mul(256).wrapping_add(255) != b.max_x
            || max_y.wrapping_add(256 + 255) != b.max_y;
        self.bounds = super::world_map_renderer::WorldMapBounds {
            min_x: min_x.wrapping_mul(256),
            min_y: min_y.wrapping_mul(256),
            max_x: max_x.wrapping_mul(256).wrapping_add(255),
            max_y: max_y.wrapping_mul(256).wrapping_add(255),
        };
        if changed && self.has_data() {
            self.api_reset_view();
        }
    }

    /// The end of zombie.worldMap.UIWorldMapV1.addData and addImages: the first data, or the first images, of a map
    /// with a size give the renderer its map (even when nothing was added) and reset the view.
    pub fn api_first_added(&mut self, had: bool, ui: UiRect) {
        if !had && ui.width > 0.0 && ui.height > 0.0 {
            self.set_map_from(ui);
            self.api_reset_view();
        }
    }

    /// zombie.worldMap.UIWorldMapV1.resetView
    pub fn api_reset_view(&mut self) {
        if (self.has_data() || self.has_images()) && self.renderer.view.has_map {
            let b = self.bounds;
            self.renderer.reset_view(&b);
        }
    }

    /// zombie.worldMap.UIWorldMap.scaleWidthToHeight: the width at which the whole map fills the height
    pub fn width_for_height(&self, height: f64) -> f64 {
        let zoom = super::map_projection::zoom_at_meters_per_pixel(
            f64::from(self.bounds.get_height_in_squares()) / height,
            height,
        );
        let scale = self.renderer.get_world_scale(zoom as f32);
        f64::from(self.bounds.get_width_in_squares() as f32 * scale)
    }

    /// The rest of scaleWidthToHeight: setMap at the new size, resetView
    pub fn show_whole_map(&mut self, ui: UiRect) {
        self.set_map_from(ui);
        let b = self.bounds;
        self.renderer.reset_view(&b);
    }

    /// zombie.worldMap.UIWorldMapV1.centerOn
    pub fn api_center_on(&mut self, world_x: f32, world_y: f32) {
        if self.has_data() || self.has_images() {
            self.renderer.center_on(world_x, world_y);
        }
    }

    /// zombie.worldMap.UIWorldMapV1.moveView
    pub fn api_move_view(&mut self, dx: f32, dy: f32) {
        if self.has_data() || self.has_images() {
            self.renderer.move_view(dx as i32, dy as i32);
        }
    }

    /// zombie.worldMap.UIWorldMapV1.zoomAt: `renderer.zoomAt((int) uiX, (int) uiY, -((int) delta))`
    pub fn api_zoom_at(&mut self, ui_x: f32, ui_y: f32, delta: f32) {
        if self.has_data() || self.has_images() {
            let b = self.bounds;
            self.renderer
                .zoom_at(&b, ui_x as i32, ui_y as i32, (delta as i32).wrapping_neg());
        }
    }

    /// zombie.worldMap.UIWorldMapV1.setZoom
    pub fn api_set_zoom(&mut self, zoom: f32) {
        let b = self.bounds;
        self.renderer.set_zoom(&b, zoom);
    }

    /// zombie.worldMap.UIWorldMapV1.getBaseZoom
    pub fn api_get_base_zoom(&self) -> f32 {
        self.renderer.get_base_zoom(&self.bounds)
    }

    /// zombie.worldMap.UIWorldMapV3.transitionTo (`now_ms`: System.currentTimeMillis)
    pub fn api_transition_to(&mut self, world_x: f32, world_y: f32, zoom_f: f32, now_ms: i64) {
        if (self.has_data() || self.has_images()) && self.renderer.view.has_map {
            let b = self.bounds;
            self.renderer
                .transition_to(&b, world_x, world_y, zoom_f, now_ms);
        }
    }

    /// zombie.worldMap.UIWorldMapV1.getZoomF: the displayed zoom
    pub fn api_get_zoom_f(&self) -> f32 {
        self.renderer.view.display_zoom_f
    }

    /// zombie.worldMap.UIWorldMapV1.getWorldScale
    pub fn api_get_world_scale(&self) -> f32 {
        self.renderer
            .get_world_scale(self.renderer.view.display_zoom_f)
    }

    /// zombie.worldMap.UIWorldMapV1.uiToWorldX(uiX, uiY)
    pub fn api_ui_to_world_x(&self, ui_x: f32, ui_y: f32) -> f32 {
        if !self.has_data() && !self.has_images() {
            return 0.0;
        }
        let v = &self.renderer.view;
        self.renderer.ui_to_world_x(
            ui_x,
            ui_y,
            v.display_zoom_f,
            v.center_world_x,
            &v.model_view_projection,
        )
    }

    /// zombie.worldMap.UIWorldMapV1.uiToWorldY(uiX, uiY) (it passes centerWorldY for both centres; only Y is read)
    pub fn api_ui_to_world_y(&self, ui_x: f32, ui_y: f32) -> f32 {
        if !self.has_data() && !self.has_images() {
            return 0.0;
        }
        let v = &self.renderer.view;
        self.renderer.ui_to_world_y(
            ui_x,
            ui_y,
            v.display_zoom_f,
            v.center_world_y,
            &v.model_view_projection,
        )
    }

    /// zombie.worldMap.UIWorldMapV1.uiToWorldX(uiX, uiY, zoomF, centerWorldX, centerWorldY)
    pub fn api_ui_to_world_x5(&self, ui_x: f32, ui_y: f32, zoom_f: f32, cx: f32) -> f32 {
        let v = &self.renderer.view;
        self.renderer
            .ui_to_world_x(ui_x, ui_y, zoom_f, cx, &v.model_view_projection)
    }

    /// zombie.worldMap.UIWorldMapV1.uiToWorldY(uiX, uiY, zoomF, centerWorldX, centerWorldY)
    pub fn api_ui_to_world_y5(&self, ui_x: f32, ui_y: f32, zoom_f: f32, cy: f32) -> f32 {
        let v = &self.renderer.view;
        self.renderer
            .ui_to_world_y(ui_x, ui_y, zoom_f, cy, &v.model_view_projection)
    }

    /// zombie.worldMap.UIWorldMapV1.worldToUIX(worldX, worldY)
    pub fn api_world_to_ui_x(&self, world_x: f32, world_y: f32) -> f32 {
        if !self.has_data() && !self.has_images() {
            return 0.0;
        }
        let v = &self.renderer.view;
        self.renderer.world_to_ui_x(
            world_x,
            world_y,
            v.display_zoom_f,
            v.center_world_x,
            v.center_world_y,
            &v.model_view_projection,
        )
    }

    /// zombie.worldMap.UIWorldMapV1.worldToUIY(worldX, worldY)
    pub fn api_world_to_ui_y(&self, world_x: f32, world_y: f32) -> f32 {
        if !self.has_data() && !self.has_images() {
            return 0.0;
        }
        let v = &self.renderer.view;
        self.renderer.world_to_ui_y(
            world_x,
            world_y,
            v.display_zoom_f,
            v.center_world_x,
            v.center_world_y,
            &v.model_view_projection,
        )
    }

    /// zombie.worldMap.WorldMap.getWorldMapImagesByFileName: the first added images whose path equals the name,
    /// case ignored.
    pub fn get_world_map_images_by_file_name(&self, absolute_path: &str) -> Option<&str> {
        if string_utils::is_null_or_whitespace(Some(absolute_path)) {
            return None;
        }
        self.images
            .iter()
            .find(|i| crate::java::equals_ignore_case(absolute_path, i))
            .map(String::as_str)
    }

    /// zombie.worldMap.UIWorldMapV3.addImagePyramid (after the `media/` lookup): the images are added; the first
    /// images of a map with bounds give the renderer its map and reset the view.
    pub fn api_add_image_pyramid(
        &mut self,
        abs: &str,
        cache: &mut super::world_map_images::WorldMapImagesCache,
        exists: bool,
        ui: UiRect,
    ) {
        let had_images = self.has_images();
        if !string_utils::is_null_or_whitespace(Some(abs))
            && cache.get_or_create_with_file_name(abs, exists).is_some()
        {
            self.add_images_file(abs, exists);
        }
        if !had_images && self.bounds.get_width_in_squares() > 1 && ui.width > 0.0 {
            self.set_map_from(ui);
            self.api_reset_view();
        }
    }
}

/// A UIWorldMap as a Lua value: its UIElement part, its own fields and its three API objects (one of each per map).
pub struct UIWorldMapObject {
    pub element: UIElementObject,
    pub map: RefCell<UIWorldMap>,
    /// `apiV1`, `apiV2` and `apiV3`
    pub apis: [Rc<UIWorldMapApi>; 3],
    /// zombie.worldMap.UIWorldMap.style
    pub style: Rc<super::styles::WorldMapStyle>,
    /// zombie.worldMap.UIWorldMap.markers
    pub markers: Rc<crate::zombie::lua::exposed_map_windows::Markers>,
    /// zombie.worldMap.WorldMap's streets and the streets API's mouse-over street
    pub streets: RefCell<super::streets::world_map_streets::StreetData>,
    /// zombie.worldMap.UIWorldMap.symbols, symbolsLayoutData and the Drawer's symbol state
    pub symbols: RefCell<super::symbols::symbols_state::SymbolsState>,
}

impl UIWorldMapObject {
    /// `new UIWorldMap(table)` with its `apiV1`, `apiV2` and `apiV3` over itself
    pub fn new(table: Option<TableRef>) -> Rc<UIWorldMapObject> {
        let (element, map) = UIWorldMap::new(table);
        Rc::new_cyclic(|me| UIWorldMapObject {
            element: UIElementObject(RefCell::new(element)),
            map: RefCell::new(map),
            apis: [1, 2, 3].map(|version| {
                Rc::new(UIWorldMapApi {
                    ui: me.clone(),
                    version,
                    style: Default::default(),
                })
            }),
            style: Default::default(),
            markers: Default::default(),
            streets: Default::default(),
            symbols: Default::default(),
        })
    }
}

impl Userdata for UIWorldMapObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.worldMap.UIWorldMap")
    }
    /// Object.toString, as for UIElementObject.
    fn java_to_string(&self) -> String {
        format!(
            "zombie.worldMap.UIWorldMap@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.worldMap.UIWorldMapV1, UIWorldMapV2 or UIWorldMapV3 (each extends the one before): the API object over a
/// UIWorldMap (`ui`; its `renderer` is the map's).
pub struct UIWorldMapApi {
    pub ui: Weak<UIWorldMapObject>,
    /// 1, 2 or 3
    pub version: u8,
    /// `styleV1` of V1 and V2, `styleV2` of V3: made by the first getStyleAPI
    pub style: std::cell::OnceCell<Rc<crate::zombie::lua::exposed_map_style::StyleObject>>,
}

impl UIWorldMapApi {
    fn class_name(&self) -> &'static str {
        match self.version {
            1 => "zombie.worldMap.UIWorldMapV1",
            2 => "zombie.worldMap.UIWorldMapV2",
            _ => "zombie.worldMap.UIWorldMapV3",
        }
    }
}

impl Userdata for UIWorldMapApi {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class_name())
    }
    fn java_to_string(&self) -> String {
        format!(
            "{}@{:x}",
            self.class_name(),
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
