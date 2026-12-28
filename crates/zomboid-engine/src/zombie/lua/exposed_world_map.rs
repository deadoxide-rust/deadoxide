//! zombie.worldMap.UIWorldMap and its UIWorldMapV1, V2 and V3 API objects as Lua values (zombie::world_map::ui_world_map): the
//! constructor, UIWorldMap's own methods the menu calls and the API's renderer options. UIElement's methods on a
//! UIWorldMap are `exposed_ui`'s. Same conventions as `exposed_methods`.
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, float_arg, int_arg, ret, ret_bool, ret_float, ret_int, string_arg, type_error, ud,
    want_args, with_this,
};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable};
use crate::zombie::util::string_utils;
use crate::zombie::world_map::ui_world_map::{UIWorldMapApi, UIWorldMapObject, UiRect};
use crate::zombie::world_map::world_map_renderer::WorldMapBounds;

const UI_WORLD_MAP: &str = "zombie.worldMap.UIWorldMap";
const UI_WORLD_MAP_V3: &str = "zombie.worldMap.UIWorldMapV3";

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.worldMap.UIWorldMap(KahluaTable), its only constructor
        (UI_WORLD_MAP, "new") => |_, _, cf, n| {
            let table = match (n, cf.get(0)) {
                (1, Object::Nil) => None,
                (1, Object::Table(t)) => Some(t),
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: UIWorldMap.new with these arguments",
                    )))
                }
            };
            ret(cf, ud(UIWorldMapObject::new(table)))
        },
        _ => return None,
    })
}

/// The UIWorldMap the API object is over (it lives as long as the map: the map holds it).
fn api_ui(cf: &FrameRef) -> Result<Rc<UIWorldMapObject>, Fail> {
    with_this!(
        cf,
        UIWorldMapApi,
        a,
        a.ui.upgrade().ok_or_else(super::exposed_methods::npe)
    )
}

/// The map's place for the API's setMap: `getAbsoluteX/Y()` and `getWidth/Height()`.
fn ui_rect(ui: &UIWorldMapObject) -> UiRect {
    let e = ui.element.0.borrow();
    let (width, height) = (f64::from(e.width), f64::from(e.height));
    drop(e);
    UiRect {
        abs_x: crate::zombie::ui::ui_element::get_absolute_x(&ui.element),
        abs_y: crate::zombie::ui::ui_element::get_absolute_y(&ui.element),
        width,
        height,
    }
}

/// `ZomboidFileSystem.instance.getString(name)` (the absolute path, else `name` itself) and whether
/// `Files.exists(Paths.get(that))` holds, as WorldMapData.getOrCreateData and WorldMapImages.getOrCreateWithFileName
/// test it. Without a client startup nothing exists.
fn world_map_file(s: &Rc<JavaStatics>, name: &str) -> (String, bool) {
    let Some(client) = s.state.client.borrow().clone() else {
        return (name.to_owned(), false);
    };
    let abs = client.fs.get_string_or(name).to_owned();
    let exists = crate::vfs::exists(&client.fs.open_path(&abs));
    (abs, exists)
}

/// zombie.worldMap.UIWorldMap's API object of that version
fn api(cf: &FrameRef, n: i32, version: usize) -> Ret {
    want_args(n, true, 0)?;
    let api = with_this!(cf, UIWorldMapObject, m, m.apis[version - 1].clone());
    ret(cf, ud(api))
}

/// One of the map's bounds
fn bound(cf: &FrameRef, n: i32, f: fn(&WorldMapBounds) -> i32) -> Ret {
    want_args(n, true, 0)?;
    let v = f(&api_ui(cf)?.map.borrow().bounds);
    ret_int(cf, v)
}

/// A double parameter
fn double_arg(cf: &FrameRef, i: i32) -> Result<f64, Fail> {
    match cf.get(i) {
        Object::Number(d) => Ok(d),
        o => Err(type_error("double", &o)),
    }
}

fn rgba_args(cf: &FrameRef, n: i32) -> Result<[f32; 4], Fail> {
    want_args(n, true, 4)?;
    Ok([
        float_arg(cf, 1)?,
        float_arg(cf, 2)?,
        float_arg(cf, 3)?,
        float_arg(cf, 4)?,
    ])
}

/// The instance methods this module owns. V1 and V2 answer with V3's: what V3 adds is not in their tables.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    let class = match class {
        "zombie.worldMap.UIWorldMapV1" | "zombie.worldMap.UIWorldMapV2" => UI_WORLD_MAP_V3,
        c => c,
    };
    Some(match (class, name) {
        (UI_WORLD_MAP_V3, "getStyleAPI") => {
            |_, _, cf, n| super::exposed_map_style::style_api(cf, n)
        }
        (UI_WORLD_MAP_V3, "getStreetsAPI") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let api = super::exposed_map_streets::streets_api(&api_ui(cf)?);
            ret(cf, api)
        },
        // zombie.worldMap.UIWorldMapV1.setMapItem and getSymbolsAPI, UIWorldMapV2.getSymbolsAPI and getSymbolsAPIv2
        (UI_WORLD_MAP_V3, "setMapItem") => {
            |s, _, cf, n| super::exposed_map_symbols::set_map_item(s, cf, n)
        }
        (UI_WORLD_MAP_V3, "getSymbolsAPI") => {
            |_, _, cf, n| super::exposed_map_symbols::symbols_api(cf, n, false)
        }
        (UI_WORLD_MAP_V3, "getSymbolsAPIv2") => {
            |_, _, cf, n| super::exposed_map_symbols::symbols_api(cf, n, true)
        }
        (UI_WORLD_MAP, "scaleWidthToHeight") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, UIWorldMapObject, m, {
                let height = ui_rect(m).height;
                let width = m.map.borrow().width_for_height(height);
                m.element.0.borrow_mut().set_width(width);
                let table = m.element.0.borrow().table.clone();
                if let Some(t) = table {
                    let w = Object::Number(ui_rect(m).width);
                    crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::rawset(
                        &t,
                        Object::str("width"),
                        w,
                    );
                }
                m.map.borrow_mut().show_whole_map(ui_rect(m));
            });
            Ok(0)
        },
        (UI_WORLD_MAP, "DrawSymbol") => {
            |s, _, cf, n| super::exposed_map_symbols::draw_symbol(s, cf, n)
        }
        (UI_WORLD_MAP, "DrawTextSdf") => {
            |s, _, cf, n| super::exposed_map_symbols::draw_text_sdf(s, cf, n)
        }
        (UI_WORLD_MAP, "DrawTextSdfRotated") => {
            |s, _, cf, n| super::exposed_map_symbols::draw_text_sdf_rotated(s, cf, n)
        }
        // zombie.worldMap.UIWorldMapV1.setBackgroundRGBA / setDropShadowWidth
        (UI_WORLD_MAP_V3, "setBackgroundRGBA") => |_, _, cf, n| {
            let c = rgba_args(cf, n)?;
            api_ui(cf)?.map.borrow_mut().color = c;
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "setDropShadowWidth") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let w = int_arg(cf, 1)?;
            let ui = api_ui(cf)?;
            ui.map.borrow_mut().renderer.view.drop_shadow_width = w;
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.setUnvisitedRGBA / setUnvisitedGridRGBA: WorldMapVisited.getInstance()'s
        (UI_WORLD_MAP_V3, "setUnvisitedRGBA") => |s, t, cf, n| {
            let c = rgba_args(cf, n)?;
            let v = super::exposed_map_visited::get_instance(s, t)?;
            v.0.borrow_mut().color = c;
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "setUnvisitedGridRGBA") => |s, t, cf, n| {
            let c = rgba_args(cf, n)?;
            let v = super::exposed_map_visited::get_instance(s, t)?;
            v.0.borrow_mut().grid_color = c;
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.setDouble / getDouble: WorldMapRenderer makes no double option, so the name is
        // never one
        (UI_WORLD_MAP_V3, "setDouble") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            string_arg(cf, 1)?;
            double_arg(cf, 2)?;
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "getDouble") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            string_arg(cf, 1)?;
            let v = double_arg(cf, 2)?;
            ret(cf, Object::Number(v))
        },
        // zombie.worldMap.UIWorldMapV1's bounds
        (UI_WORLD_MAP_V3, "setBoundsInCells") => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let (x1, y1) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let (x2, y2) = (int_arg(cf, 3)?, int_arg(cf, 4)?);
            let ui = api_ui(cf)?;
            ui.map.borrow_mut().api_set_bounds_in_cells(x1, y1, x2, y2);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "getMinXInCells") => |_, _, cf, n| bound(cf, n, |b| b.min_x / 256),
        (UI_WORLD_MAP_V3, "getMinYInCells") => |_, _, cf, n| bound(cf, n, |b| b.min_y / 256),
        (UI_WORLD_MAP_V3, "getMaxXInCells") => |_, _, cf, n| bound(cf, n, |b| b.max_x / 256),
        (UI_WORLD_MAP_V3, "getMaxYInCells") => |_, _, cf, n| bound(cf, n, |b| b.max_y / 256),
        (UI_WORLD_MAP_V3, "getWidthInCells") => {
            |_, _, cf, n| bound(cf, n, |b| b.max_x / 256 - b.min_x / 256 + 1)
        }
        (UI_WORLD_MAP_V3, "getHeightInCells") => {
            |_, _, cf, n| bound(cf, n, |b| b.max_y / 256 - b.min_y / 256 + 1)
        }
        (UI_WORLD_MAP_V3, "getMinXInSquares") => |_, _, cf, n| bound(cf, n, |b| b.min_x),
        (UI_WORLD_MAP_V3, "getMinYInSquares") => |_, _, cf, n| bound(cf, n, |b| b.min_y),
        (UI_WORLD_MAP_V3, "getMaxXInSquares") => |_, _, cf, n| bound(cf, n, |b| b.max_x),
        (UI_WORLD_MAP_V3, "getMaxYInSquares") => |_, _, cf, n| bound(cf, n, |b| b.max_y),
        (UI_WORLD_MAP_V3, "getWidthInSquares") => {
            |_, _, cf, n| bound(cf, n, |b| b.max_x.wrapping_sub(b.min_x).wrapping_add(1))
        }
        (UI_WORLD_MAP_V3, "getHeightInSquares") => {
            |_, _, cf, n| bound(cf, n, |b| b.max_y.wrapping_sub(b.min_y).wrapping_add(1))
        }
        // zombie.worldMap.UIWorldMapV2.isDimUnsharedSymbols
        (UI_WORLD_MAP_V3, "isDimUnsharedSymbols") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let ui = api_ui(cf)?;
            let v = ui
                .map
                .borrow_mut()
                .renderer
                .get_boolean("DimUnsharedSymbols");
            ret_bool(cf, v)
        },
        // zombie.worldMap.UIWorldMap.getAPI / getAPIv3: the `apiV3` field; getAPIv1 and getAPIv2: theirs
        (UI_WORLD_MAP, "getAPI" | "getAPIv3") => |_, _, cf, n| api(cf, n, 3),
        (UI_WORLD_MAP, "getAPIv1") => |_, _, cf, n| api(cf, n, 1),
        (UI_WORLD_MAP, "getAPIv2") => |_, _, cf, n| api(cf, n, 2),
        // zombie.worldMap.UIWorldMap.isMapEditor / setMapEditor
        (UI_WORLD_MAP, "isMapEditor") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_this!(cf, UIWorldMapObject, m, m.map.borrow().map_editor);
            ret_bool(cf, b)
        },
        (UI_WORLD_MAP, "setMapEditor") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_this!(cf, UIWorldMapObject, m, m.map.borrow_mut().map_editor = b);
            Ok(0)
        },
        // zombie.worldMap.UIWorldMap.setDoStencil
        (UI_WORLD_MAP, "setDoStencil") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_this!(cf, UIWorldMapObject, m, m.map.borrow_mut().do_stencil = b);
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.setBoolean: `renderer.setBoolean(name, value)`
        (UI_WORLD_MAP_V3, "setBoolean") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let name = string_arg(cf, 1)?;
            let value = bool_arg(cf, 2)?;
            let ui = api_ui(cf)?;
            if let Some(name) = name {
                ui.map.borrow_mut().renderer.set_boolean(&name, value);
            }
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.getBoolean: `renderer.getBoolean(name)`
        (UI_WORLD_MAP_V3, "getBoolean") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let ui = api_ui(cf)?;
            let b = match name {
                Some(name) => ui.map.borrow_mut().renderer.get_boolean(&name),
                None => false,
            };
            ret_bool(cf, b)
        },
        // zombie.worldMap.UIWorldMapV1.clearData / endDirectoryData / clearImages: WorldMap's lists.
        // PLACEHOLDER: the data files and the image pyramids are only listed (no parse, no render); the view
        // (`resetView`) is not ported.
        (UI_WORLD_MAP_V3, "clearData") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            api_ui(cf)?.map.borrow_mut().clear_data();
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "endDirectoryData") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            api_ui(cf)?.map.borrow_mut().end_directory_data();
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "clearImages") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            api_ui(cf)?.map.borrow_mut().clear_images();
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.resetView
        (UI_WORLD_MAP_V3, "resetView") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            api_ui(cf)?.map.borrow_mut().api_reset_view();
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.centerOn / moveView / zoomAt / setZoom / setMaxZoom (V3)
        (UI_WORLD_MAP_V3, "centerOn") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            api_ui(cf)?.map.borrow_mut().api_center_on(x, y);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "moveView") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            api_ui(cf)?.map.borrow_mut().api_move_view(x, y);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "zoomAt") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, d) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
            api_ui(cf)?.map.borrow_mut().api_zoom_at(x, y, d);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "setZoom") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let z = float_arg(cf, 1)?;
            let ui = api_ui(cf)?;
            // WorldMapRenderer.getBaseZoom reads `worldMap`, null before setMap
            if !ui.map.borrow().renderer.view.has_map {
                return Err(super::exposed_methods::npe());
            }
            ui.map.borrow_mut().api_set_zoom(z);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "setMaxZoom") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let z = float_arg(cf, 1)?;
            api_ui(cf)?.map.borrow_mut().renderer.set_max_zoom(z);
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV3.transitionTo (its start is System.currentTimeMillis)
        (UI_WORLD_MAP_V3, "transitionTo") => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
            let now = s.platform.current_time_millis.get();
            api_ui(cf)?.map.borrow_mut().api_transition_to(x, y, z, now);
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1's view getters
        (UI_WORLD_MAP_V3, "getZoomF") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = api_ui(cf)?.map.borrow().api_get_zoom_f();
            ret_float(cf, v)
        },
        (UI_WORLD_MAP_V3, "getWorldScale") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = api_ui(cf)?.map.borrow().api_get_world_scale();
            ret_float(cf, v)
        },
        (UI_WORLD_MAP_V3, "getBaseZoom") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let ui = api_ui(cf)?;
            if !ui.map.borrow().renderer.view.has_map {
                return Err(super::exposed_methods::npe());
            }
            let v = ui.map.borrow().api_get_base_zoom();
            ret_float(cf, v)
        },
        (UI_WORLD_MAP_V3, "getCenterWorldX") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = api_ui(cf)?.map.borrow().renderer.view.center_world_x;
            ret_float(cf, v)
        },
        (UI_WORLD_MAP_V3, "getCenterWorldY") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = api_ui(cf)?.map.borrow().renderer.view.center_world_y;
            ret_float(cf, v)
        },
        // zombie.worldMap.UIWorldMapV1.uiToWorldX/Y(uiX, uiY) and (uiX, uiY, zoomF, centerWorldX, centerWorldY)
        (UI_WORLD_MAP_V3, "uiToWorldX") => |_, _, cf, n| {
            let ui = api_ui(cf)?;
            let map = ui.map.borrow();
            let v = if n == 3 {
                let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
                map.api_ui_to_world_x(x, y)
            } else {
                want_args(n, true, 5)?;
                let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
                let c = float_arg(cf, 4)?;
                map.api_ui_to_world_x5(x, y, z, c)
            };
            ret_float(cf, v)
        },
        (UI_WORLD_MAP_V3, "uiToWorldY") => |_, _, cf, n| {
            let ui = api_ui(cf)?;
            let map = ui.map.borrow();
            let v = if n == 3 {
                let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
                map.api_ui_to_world_y(x, y)
            } else {
                want_args(n, true, 5)?;
                let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
                let c = float_arg(cf, 5)?;
                map.api_ui_to_world_y5(x, y, z, c)
            };
            ret_float(cf, v)
        },
        // zombie.worldMap.UIWorldMapV1.worldToUIX/Y(worldX, worldY)
        (UI_WORLD_MAP_V3, "worldToUIX") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let v = api_ui(cf)?.map.borrow().api_world_to_ui_x(x, y);
            ret_float(cf, v)
        },
        (UI_WORLD_MAP_V3, "worldToUIY") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let v = api_ui(cf)?.map.borrow().api_world_to_ui_y(x, y);
            ret_float(cf, v)
        },
        // zombie.worldMap.UIWorldMapV1.addData(fileName): WorldMap.addData with
        // `ZomboidFileSystem.getString(fileName)` as the absolute name.
        (UI_WORLD_MAP_V3, "addData") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(name) = string_arg(cf, 1)? {
                let (abs, exists) = world_map_file(s, &name);
                let ui = api_ui(cf)?;
                let rect = ui_rect(&ui);
                let mut map = ui.map.borrow_mut();
                let had = !map.data.is_empty();
                if map.add_data(&abs, exists) {
                    let client = s.state.client.borrow().clone();
                    let client = client.ok_or_else(super::exposed_methods::npe)?;
                    let mut cache = s.state.world_map_data.borrow_mut();
                    if let Some(data) = cache.get_or_create(&abs, &client.fs.open_path(&abs)) {
                        data.relative_file_name = name;
                    }
                    map.update_data_bounds(&cache);
                }
                map.api_first_added(had, rect);
            }
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.addImages(directory): WorldMap.addImages, the directory's pyramid.zip then
        // its forest.pyramid.zip.
        (UI_WORLD_MAP_V3, "addImages") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(dir) = string_arg(cf, 1)? {
                if !string_utils::is_null_or_whitespace(Some(&dir)) {
                    let ui = api_ui(cf)?;
                    let rect = ui_rect(&ui);
                    let had = !ui.map.borrow().images.is_empty();
                    for zip in ["/pyramid.zip", "/forest.pyramid.zip"] {
                        let (abs, exists) = world_map_file(s, &format!("{dir}{zip}"));
                        let made = s
                            .state
                            .world_map_images
                            .borrow_mut()
                            .get_or_create_with_file_name(&abs, exists)
                            .is_some();
                        ui.map.borrow_mut().add_images_file(&abs, made);
                    }
                    ui.map.borrow_mut().api_first_added(had, rect);
                }
            }
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV3.addImagePyramid(fileName): a `media/` name through
        // ZomboidFileSystem.getString, WorldMap.addImagePyramid, and the first images of a map with bounds set the
        // renderer's map and reset the view
        (UI_WORLD_MAP_V3, "addImagePyramid") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let Some(path) = string_arg(cf, 1)? else {
                return Err(super::exposed_methods::npe());
            };
            let (abs, exists) = if path.starts_with("media/") {
                world_map_file(s, &path)
            } else {
                let exists = std::path::Path::new(&path).exists();
                (path, exists)
            };
            let ui = api_ui(cf)?;
            let rect = ui_rect(&ui);
            let mut cache = s.state.world_map_images.borrow_mut();
            ui.map
                .borrow_mut()
                .api_add_image_pyramid(&abs, &mut cache, exists, rect);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "getDataCount") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let count = api_ui(cf)?.map.borrow().data.len();
            ret_int(cf, i32::try_from(count).unwrap_or(i32::MAX))
        },
        (UI_WORLD_MAP_V3, "getImagesCount") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let count = api_ui(cf)?.map.borrow().images.len();
            ret_int(cf, i32::try_from(count).unwrap_or(i32::MAX))
        },
        // zombie.worldMap.UIWorldMapV1.setBoundsInSquares
        (UI_WORLD_MAP_V3, "setBoundsInSquares") => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let v = [
                int_arg(cf, 1)?,
                int_arg(cf, 2)?,
                int_arg(cf, 3)?,
                int_arg(cf, 4)?,
            ];
            let ui = api_ui(cf)?;
            let rect = ui_rect(&ui);
            ui.map
                .borrow_mut()
                .api_set_bounds_in_squares(v[0], v[1], v[2], v[3], rect);
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV3.getImagePyramidWidthInSquares / HeightInSquares: -1 for a name not added
        (UI_WORLD_MAP_V3, "getImagePyramidWidthInSquares") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let ui = api_ui(cf)?;
            let map = ui.map.borrow();
            let cache = s.state.world_map_images.borrow();
            let v = name
                .as_deref()
                .and_then(|n| map.get_world_map_images_by_file_name(n))
                .and_then(|p| cache.get(p))
                .map_or(-1, |i| i.get_width_in_squares());
            ret_int(cf, v)
        },
        (UI_WORLD_MAP_V3, "getImagePyramidHeightInSquares") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let ui = api_ui(cf)?;
            let map = ui.map.borrow();
            let cache = s.state.world_map_images.borrow();
            let v = name
                .as_deref()
                .and_then(|n| map.get_world_map_images_by_file_name(n))
                .and_then(|p| cache.get(p))
                .map_or(-1, |i| i.get_height_in_squares());
            ret_int(cf, v)
        },
        (UI_WORLD_MAP_V3, "isDataLoaded") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, true)
        },
        // zombie.worldMap.UIWorldMapV1.setBoundsFromData, setBoundsFromWorld: the meta grid of the loaded world
        (UI_WORLD_MAP_V3, "setBoundsFromData") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let ui = api_ui(cf)?;
            let mut map = ui.map.borrow_mut();
            let bounds = map.data_bounds;
            map.set_bounds_in_cells(bounds);
            Ok(0)
        },
        (UI_WORLD_MAP_V3, "setBoundsFromWorld") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let world = s.state.map_visited.borrow().world.as_ref().map(|w| w.0);
            let g = world.ok_or_else(super::exposed_methods::npe)?;
            let ui = api_ui(cf)?;
            ui.map
                .borrow_mut()
                .set_bounds_in_cells([g.min_x, g.min_y, g.max_x, g.max_y]);
            Ok(0)
        },
        // zombie.worldMap.UIWorldMapV1.getOptionCount, getOptionByIndex, getMarkersAPI
        (UI_WORLD_MAP_V3, "getOptionCount") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let count = api_ui(cf)?.map.borrow().renderer.options.len();
            ret_int(cf, i32::try_from(count).unwrap_or(i32::MAX))
        },
        (UI_WORLD_MAP_V3, "getOptionByIndex") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let index = int_arg(cf, 1)?;
            super::exposed_map_windows::option_by_index(&api_ui(cf)?, cf, index)
        },
        (UI_WORLD_MAP_V3, "getMarkersAPI") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(api_ui(cf)?.markers.clone()))
        },
        _ => return None,
    })
}
