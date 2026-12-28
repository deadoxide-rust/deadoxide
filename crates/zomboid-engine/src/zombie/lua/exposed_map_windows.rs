//! What the map windows (ISWorldMap, ISMiniMap) use besides the UIWorldMap API: the saved settings
//! (zombie.worldMap.WorldMapSettings), the renderer's options as objects, the markers (zombie.worldMap.markers), and
//! what UIWorldMap.render draws: the renderer's content, the markers and the players.
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use super::exposed_map_symbols::with_symbol_context;
use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg_nn, this,
    translator_get_text, type_error, ud, want_args, with_this,
};
use super::exposed_ui::{draw_texture_scaled_col, gl_quad, with_tm};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::opengl::vbo_renderer::{Mode, Run, RunTexture, RunVertex, VBORenderer};
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::ui_element::{get_absolute_x, get_absolute_y};
use crate::zombie::ui::ui_font::UIFont;
use crate::zombie::world_map::map_features::{MapContent, MapTexture};
use crate::zombie::world_map::streets::street_render_data::StreetRenderData;
use crate::zombie::world_map::streets::world_map_street::StreetEnv;
use crate::zombie::world_map::ui_world_map::{UIWorldMap, UIWorldMapObject};
use crate::zombie::world_map::ui_world_map_draw::draw_text_sdf;
use crate::zombie::world_map::world_map_renderer::Drawer;
use crate::zombie::world_map::world_map_settings::WorldMapSettings;

const SETTINGS: &str = "zombie.worldMap.WorldMapSettings";
const MARKERS: &str = "zombie.worldMap.markers.WorldMapMarkersV1";
const MARKER: &str = "zombie.worldMap.markers.WorldMapMarkersV1$WorldMapGridSquareMarkerV1";
const OPTION: &str = "zombie.worldMap.WorldMapRenderer$WorldMapBooleanOption";

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}

/// One WorldMapSettings
pub struct SettingsObject(RefCell<WorldMapSettings>);
userdata!(SettingsObject, SETTINGS);

/// zombie.core.Core.blinkAlpha and blinkAlphaIncrease
pub struct Blink {
    pub alpha: f32,
    increase: bool,
}

impl Default for Blink {
    fn default() -> Self {
        Blink {
            alpha: 1.0,
            increase: false,
        }
    }
}

impl Blink {
    /// zombie.core.Core.EndFrameUI, its part of the blinking
    pub fn update(&mut self, thirty_fps_multiplier: f32) {
        if self.increase {
            self.alpha += 0.07 * thirty_fps_multiplier;
            if self.alpha > 1.0 {
                self.alpha = 1.0;
                self.increase = false;
            }
        } else {
            self.alpha -= 0.07 * thirty_fps_multiplier;
            if self.alpha < 0.15 {
                self.alpha = 0.15;
                self.increase = true;
            }
        }
    }
}

/// The save's `InGameMap.ini` (ZomboidFileSystem.getFileNameInCurrentSave), beside its map_visited.bin; `None` before
/// a world is loaded
fn settings_file(s: &JavaStatics) -> Option<PathBuf> {
    let visited = s.state.map_visited.borrow();
    let (_, file) = visited.world.as_ref()?;
    Some(file.with_file_name("InGameMap.ini"))
}

/// zombie.worldMap.WorldMapSettings.getInstance
fn settings(s: &JavaStatics) -> Rc<SettingsObject> {
    let mut instance = s.state.map_settings.borrow_mut();
    let made = instance.get_or_insert_with(|| {
        let mut v = WorldMapSettings::default();
        if let Some(file) = settings_file(s) {
            v.load(&file);
        }
        Rc::new(SettingsObject(RefCell::new(v)))
    });
    made.clone()
}

/// zombie.worldMap.WorldMap.Reset, without WorldMapVisited (`exposed_map_visited::reset`) and WorldMapImages. The
/// original keeps each WorldMapData and drops its triangles.
pub fn reset(s: &JavaStatics) {
    if let Some(o) = s.state.map_settings.borrow_mut().take() {
        o.0.borrow_mut().options.clear();
    }
    s.state.world_map_data.borrow_mut().reset();
    s.state.map_files.borrow_mut().clear();
}

/// zombie.worldMap.markers.WorldMapGridSquareMarker, also its V1 object
pub struct GridSquareMarker {
    textures: [Option<TextureRef>; 2],
    rgba: [f32; 4],
    world_x: i32,
    world_y: i32,
    radius: i32,
    min_screen_radius: Cell<i32>,
    blink: Cell<bool>,
}
userdata!(GridSquareMarker, MARKER);

/// zombie.worldMap.markers.WorldMapMarkers and its V1 API object (one of each per map)
#[derive(Default)]
pub struct Markers(RefCell<Vec<Rc<GridSquareMarker>>>);
userdata!(Markers, MARKERS);

/// zombie.worldMap.WorldMapRenderer.WorldMapBooleanOption: the option of that index of a map's renderer
struct OptionObject {
    ui: Weak<UIWorldMapObject>,
    index: usize,
}
userdata!(OptionObject, OPTION);

/// zombie.worldMap.UIWorldMapV1.getOptionByIndex
pub(super) fn option_by_index(ui: &Rc<UIWorldMapObject>, cf: &FrameRef, index: i32) -> Ret {
    let count = ui.map.borrow().renderer.options.len();
    match usize::try_from(index) {
        Ok(index) if index < count => {
            let ui = Rc::downgrade(ui);
            ret(cf, ud(Rc::new(OptionObject { ui, index })))
        }
        _ => Err(Fail::Java(
            crate::se::krka::kahlua::vm::object::Throwable::Java {
                class: "java.lang.IndexOutOfBoundsException",
                message: Some(format!("Index {index} out of bounds for length {count}")),
            },
        )),
    }
}

/// The option an OptionObject stands for
fn with_option<R>(
    cf: &FrameRef,
    f: impl FnOnce(&mut crate::zombie::world_map::ui_world_map::WorldMapBooleanOption) -> R,
) -> Result<R, Fail> {
    let u = this::<OptionObject>(cf)?;
    let o = u.as_any().downcast_ref::<OptionObject>().ok_or_else(npe)?;
    let ui = o.ui.upgrade().ok_or_else(npe)?;
    let mut map = ui.map.borrow_mut();
    Ok(f(map.renderer.options.get_mut(o.index).ok_or_else(npe)?))
}

fn double_arg(cf: &FrameRef, i: i32) -> Result<f64, Fail> {
    match cf.get(i) {
        Object::Number(d) => Ok(d),
        o => Err(type_error("double", &o)),
    }
}

/// The class's static methods
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (SETTINGS, "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(settings(s)))
        },
        // zombie.worldMap.WorldMapSettings.Reset
        (SETTINGS, "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            if let Some(o) = s.state.map_settings.borrow_mut().take() {
                o.0.borrow_mut().options.clear();
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// The instance methods this module owns
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (SETTINGS, "setBoolean") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (name, v) = (string_arg_nn(cf, 1)?, bool_arg(cf, 2)?);
            with_this!(
                cf,
                SettingsObject,
                o,
                o.0.borrow_mut().set_boolean(&name, v)
            );
            Ok(0)
        },
        (SETTINGS, "getBoolean") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let v = with_this!(cf, SettingsObject, o, o.0.borrow().get_boolean(&name));
            ret_bool(cf, v)
        },
        (SETTINGS, "setDouble") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (name, v) = (string_arg_nn(cf, 1)?, double_arg(cf, 2)?);
            with_this!(cf, SettingsObject, o, o.0.borrow_mut().set_double(&name, v));
            Ok(0)
        },
        (SETTINGS, "getDouble") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (name, d) = (string_arg_nn(cf, 1)?, double_arg(cf, 2)?);
            let v = with_this!(cf, SettingsObject, o, o.0.borrow().get_double(&name, d));
            ret(cf, Object::Number(v))
        },
        (SETTINGS, "getFileVersion") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, SettingsObject, o, o.0.borrow().get_file_version());
            ret_int(cf, v)
        },
        (SETTINGS, "getOptionCount") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, SettingsObject, o, o.0.borrow().options.len());
            ret_int(cf, i32::try_from(v).unwrap_or(i32::MAX))
        },
        // zombie.worldMap.WorldMapSettings.save: a failure is logged, as ConfigFile.write does
        (SETTINGS, "save") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            if let Some(file) = settings_file(s) {
                let r = with_this!(cf, SettingsObject, o, o.0.borrow_mut().save(&file));
                if let Err(e) = r {
                    eprintln!("{}: {e}", file.display());
                }
            }
            Ok(0)
        },
        (SETTINGS, "load") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            if let Some(file) = settings_file(s) {
                with_this!(cf, SettingsObject, o, o.0.borrow_mut().load(&file));
            }
            Ok(0)
        },

        (OPTION, "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let name = with_option(cf, |o| o.name)?;
            ret_str(cf, Some(name))
        },
        (OPTION, "getType") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some("boolean"))
        },
        (OPTION, "getValue") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_option(cf, |o| o.value)?;
            ret_bool(cf, v)
        },
        (OPTION, "getDefaultValue") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_option(cf, |o| o.default_value)?;
            ret_bool(cf, v)
        },
        (OPTION, "setValue") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with_option(cf, |o| o.value = v)?;
            Ok(0)
        },
        (OPTION, "getValueAsString" | "getTooltip") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_option(cf, |o| o.value)?;
            ret_str(cf, Some(if v { "true" } else { "false" }))
        },

        // zombie.worldMap.markers.WorldMapMarkersV1.addGridSquareMarker
        (MARKERS, "addGridSquareMarker") => |s, _, cf, n| {
            want_args(n, true, 7)?;
            let texture = |name: &str| super::instance_item::shared_texture(s, name);
            let marker = Rc::new(GridSquareMarker {
                textures: [
                    texture("media/textures/worldMap/circle_center.png")?,
                    texture("media/textures/worldMap/circle_only_highlight.png")?,
                ],
                world_x: int_arg(cf, 1)?,
                world_y: int_arg(cf, 2)?,
                radius: int_arg(cf, 3)?,
                rgba: [
                    float_arg(cf, 4)?,
                    float_arg(cf, 5)?,
                    float_arg(cf, 6)?,
                    float_arg(cf, 7)?,
                ],
                min_screen_radius: Cell::new(64),
                blink: Cell::new(true),
            });
            with_this!(cf, Markers, m, m.0.borrow_mut().push(marker.clone()));
            ret(cf, ud(marker))
        },
        // zombie.worldMap.markers.WorldMapMarkersV1.removeMarker
        (MARKERS, "removeMarker") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(marker) = cf.get(1) else {
                return Ok(0);
            };
            let marker = marker.as_any().downcast_ref::<GridSquareMarker>();
            let marker = marker.map(std::ptr::from_ref);
            with_this!(
                cf,
                Markers,
                m,
                m.0.borrow_mut().retain(|x| Some(Rc::as_ptr(x)) != marker)
            );
            Ok(0)
        },
        (MARKERS, "clear") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, Markers, m, m.0.borrow_mut().clear());
            Ok(0)
        },
        (MARKER, "setBlink") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with_this!(cf, GridSquareMarker, m, m.blink.set(v));
            Ok(0)
        },
        (MARKER, "setMinScreenRadius") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_this!(cf, GridSquareMarker, m, m.min_screen_radius.set(v));
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.worldMap.WorldMapRenderer.Drawer.renderInternal in the original's order, up to the world bounds. The debug
/// overlays and the player's 3D model (`renderPlayers`, zoom 20 and up) are not drawn here.
pub(super) fn draw_content(
    s: &Rc<JavaStatics>,
    m: &UIWorldMapObject,
    map: &UIWorldMap,
    drawer: &mut Drawer,
) -> Result<(), Fail> {
    let r = &map.renderer;
    let bounds = &map.bounds;
    // WorldMapVisited.getInstance: the game makes it on its first frame
    let visited = s.state.map_visited.borrow().instance.clone();
    let visited = visited.filter(|_| r.get_boolean("HideUnvisited"));
    let client = s.state.client.borrow().clone();
    let texture = |name: &str| -> Option<MapTexture> {
        let client = client.as_ref()?;
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let t = textures.get_shared_texture(&client.fs, Some(name))?;
        let mut t = t.borrow_mut();
        Some(MapTexture {
            width: t.get_width(&root, &mut textures.png_size),
            height: t.get_height(&root, &mut textures.png_size),
            path: t.data_path.clone(),
        })
    };
    let layers = m.style.layers.borrow().clone();
    // WorldMapRenderer.Drawer.init: symbolsRenderData.renderMain, then streetRenderData.init
    with_symbol_context(s, &m.style, |cx| m.symbols.borrow_mut().init(map, cx))?;
    let mut streets = StreetRenderData::default();
    let translate = |key: &str| translator_get_text(s, key, &[]).unwrap_or_else(|_| key.to_owned());
    with_tm(s, |tm| {
        let env = StreetEnv {
            ui: map,
            style: &m.style,
            text_manager: tm,
            translate: &translate,
        };
        streets.init(
            &env,
            &mut m.streets.borrow_mut(),
            &s.state.map_files.borrow(),
        );
    })?;
    // the VBORenderer's runs of one of the two symbol passes
    let symbols = |drawer: &mut Drawer, vbo: &mut VBORenderer, user: bool| {
        with_symbol_context(s, &m.style, |cx| {
            m.symbols.borrow().render(map, drawer, cx, vbo, user);
        })
    };
    let mut images = s.state.world_map_images.borrow_mut();
    images.check_loading_queue();
    images.start_frame();
    {
        let v = visited.as_ref().map(|v| v.0.borrow());
        let mut content = MapContent {
            layers: &layers,
            data: &mut s.state.world_map_data.borrow_mut(),
            data_names: &map.data,
            images: &mut images,
            image_names: &map.images,
            map_files: &s.state.map_files.borrow(),
            visited: v.as_deref(),
            texture: &texture,
        };
        drawer.render_content(r, bounds, &mut content);
    }
    images.end_frame();
    let mut vbo = std::mem::take(&mut drawer.vbo);
    streets.render(map, &mut vbo);
    symbols(drawer, &mut vbo, false)?;
    drawer.vbo = vbo;
    drawer.flush_runs(r);
    if let Some(v) = &visited {
        drawer.render_visited(r, bounds, &mut v.0.borrow_mut());
    }
    drawer.render_cell_grids(r, bounds);
    drawer.flush_runs(r);
    drawer.paint_areas_outside_bounds(r, bounds);
    if r.get_boolean("WorldBounds") {
        drawer.render_world_bounds(r, bounds);
    }
    let mut vbo = std::mem::take(&mut drawer.vbo);
    symbols(drawer, &mut vbo, true)?;
    drawer.vbo = vbo;
    drawer.flush_runs(r);
    Ok(())
}

/// zombie.worldMap.UIWorldMap.renderStreetLabel: its box is at the map's own pixels (no absolute offset), the text at
/// the element's place, as in the original
pub(super) fn draw_street_label(
    s: &Rc<JavaStatics>,
    m: &UIWorldMapObject,
    map: &UIWorldMap,
) -> Result<(), Fail> {
    if !map.renderer.get_boolean("LargeStreetLabel") {
        return Ok(());
    }
    let translate = |key: &str| translator_get_text(s, key, &[]).unwrap_or_else(|_| key.to_owned());
    let e = &m.element;
    let (xs, ys) = {
        let e = e.0.borrow();
        (e.x_scroll, e.y_scroll)
    };
    let origin = [get_absolute_x(e) + xs, get_absolute_y(e) + ys];
    let drawn = with_tm(s, |tm| {
        let label = m.streets.borrow().street_label(map, tm, &translate)?;
        let text: Vec<u16> = label.text.encode_utf16().collect();
        let at = [f64::from(label.x), f64::from(label.y)];
        let font = Some(UIFont::SdfBold);
        let runs = draw_text_sdf(tm, font, &text, origin, at, 1.0, [1.0; 4]);
        Some((label.quads, runs))
    })?;
    if let Some((quads, runs)) = drawn {
        let mut sprites = s.state.sprite_renderer.borrow_mut();
        let sr = sprites.populating.get_active_state();
        for [[x1, y1], [x2, y2], [x3, y3], [x4, y4]] in quads {
            let xy = gl_quad([x1, y1, x2, y2, x3, y3, x4, y4]);
            sr.render_poly(xy, 0.196_078_43, 0.509_803_95, 0.964_705_9, 1.0);
        }
        sr.draw_generic(runs);
    }
    Ok(())
}

/// A textured quad that is no upright rectangle, as a run in window pixels
pub(super) fn quad_run(
    texture: &str,
    xy: [[f32; 2]; 4],
    uv: [[f32; 2]; 4],
    rgba: [f32; 4],
    (min_filter, mag_filter): (i32, i32),
) -> Rc<Vec<Run>> {
    let vertices = xy.into_iter().zip(uv);
    let vertices = vertices.map(|(xy, uv)| RunVertex { xy, uv, rgba });
    Rc::new(vec![Run {
        mode: Mode::Quads,
        texture: Some(RunTexture::Path(texture.to_owned())),
        min_filter,
        mag_filter,
        vertices: vertices.collect(),
        ..Run::default()
    }])
}

/// zombie.worldMap.markers.WorldMapMarkers.render: every WorldMapGridSquareMarker.render
pub(super) fn draw_markers(
    s: &Rc<JavaStatics>,
    m: &UIWorldMapObject,
    map: &UIWorldMap,
    at: [f64; 2],
) {
    let mut sprites = s.state.sprite_renderer.borrow_mut();
    let sr = sprites.populating.get_active_state();
    for marker in m.markers.0.borrow().iter() {
        let radius = (marker.radius as f32)
            .max(marker.min_screen_radius.get() as f32 / map.api_get_world_scale());
        let (x, y) = (marker.world_x as f32, marker.world_y as f32);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let xy = corners.map(|(dx, dy)| {
            let (wx, wy) = (x + dx * radius, y + dy * radius);
            [
                (f64::from(map.api_world_to_ui_x(wx, wy)) + at[0]) as f32,
                (f64::from(map.api_world_to_ui_y(wx, wy)) + at[1]) as f32,
            ]
        });
        let mut rgba = marker.rgba;
        if marker.blink.get() {
            rgba[3] *= s.state.blink.borrow().alpha;
        }
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for t in marker.textures.iter().flatten() {
            let t = t.borrow();
            if t.ready {
                sr.draw_generic(quad_run(&t.data_path, xy, uv, rgba, (0, 0)));
            }
        }
    }
}

/// zombie.worldMap.UIWorldMap.renderLocalPlayers, then the same red squares as `render` draws them again.
/// PLACEHOLDER: a player in a vehicle is at their own place, not the vehicle's; from zoom 20 with PlayerModel the
/// square stays, as the 3D model the original draws there is not ported.
pub(super) fn draw_players(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    map: &UIWorldMap,
) -> Result<(), Fail> {
    let r = &map.renderer;
    if !r.get_boolean("Players") {
        return Ok(());
    }
    let v = &r.view;
    let zoom = v.display_zoom_f;
    let players = s.state.iso_players.borrow().clone();
    let mut squares = Vec::new();
    for p in players.iter().flatten() {
        let Object::Userdata(p) = p else { continue };
        let Some(p) = p
            .as_any()
            .downcast_ref::<super::exposed_player::IsoPlayerObject>()
        else {
            continue;
        };
        if super::ingame_time::is_dead(p) {
            continue;
        }
        let (x, y) = {
            let p = p.player.borrow();
            (p.character.moving.x, p.character.moving.y)
        };
        let (cx, cy) = (v.center_world_x, v.center_world_y);
        let mvp = &v.model_view_projection;
        let ui_x = r.world_to_ui_x(x, y, zoom, cx, cy, mvp).floor();
        let ui_y = r.world_to_ui_y(x, y, zoom, cx, cy, mvp).floor();
        squares.push([f64::from(ui_x) - 3.0, f64::from(ui_y) - 3.0, 6.0, 6.0]);
    }
    let twice = zoom < 20.0;
    for at in squares.iter().filter(|_| twice).chain(&squares) {
        draw_texture_scaled_col(s, u, None, *at, [1.0, 0.0, 0.0, 1.0])?;
    }
    Ok(())
}
