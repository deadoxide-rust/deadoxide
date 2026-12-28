//! zombie.worldMap.symbols.WorldMapSymbolsV1 and V2 (UIWorldMapV1.getSymbolsAPI, UIWorldMapV2.getSymbolsAPIv2) and
//! their symbol objects as Lua values, zombie.inventory.types.MapItem as far as the world map's Lua uses it, and the
//! UIWorldMap drawing methods (world_map::ui_world_map_draw).
//!
//! The pools and listeners are not kept: a symbol object names its symbol by id and each API object keeps one per id.
//! NOT PORTED: the multiplayer branches (no symbol is ever shared: the share, modify and remove sends do nothing, as
//! outside a client, and `setAuthorHidden` / `isAuthorHidden` need a client).
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::exposed_map_zones::lot_directories;
use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, string_arg_nn, this, translator_get_text, type_error, ud, want_args, with_this,
};
use super::exposed_player::{has_trait, IsoPlayerObject};
use super::exposed_ui::with_tm;
use super::exposed_world::enum_arg;
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::item_place::{not_ported, read_item};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::textures::texture::Texture;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::ui::ui_element::{get_absolute_x, get_absolute_y};
use crate::zombie::ui::ui_font::UIFont;
use crate::zombie::util::string_utils;
use crate::zombie::world_map::styles::WorldMapStyle;
use crate::zombie::world_map::symbols::symbols_state::SymbolsState;
use crate::zombie::world_map::symbols::text_layout::{font_height, font_of, TextLayout};
use crate::zombie::world_map::symbols::world_map_base_symbol::{
    is_visible, style_layer, translated_text, ui_display_scale, untranslated_text, world_origin,
    SymbolContext,
};
use crate::zombie::world_map::symbols::world_map_symbols::{
    NewSymbol, SavedSymbols, SymbolTexture, SymbolsRef, WorldMapSymbol, WorldMapSymbols,
    DEFAULT_TEXT_LAYER_ID,
};
use crate::zombie::world_map::ui_world_map::{UIWorldMap, UIWorldMapApi, UIWorldMapObject};
use crate::zombie::world_map::ui_world_map_draw;

const MAP_ITEM: &str = "zombie.inventory.types.MapItem";
const V1: &str = "zombie.worldMap.symbols.WorldMapSymbolsV1";
const V2: &str = "zombie.worldMap.symbols.WorldMapSymbolsV2";

/// zombie.inventory.types.MapItem, the singleton's own fields (the InventoryItem it extends is not kept)
#[derive(Default)]
pub struct MapItemObject {
    pub symbols: SymbolsRef,
    map_id: RefCell<Option<String>>,
    default_annotations_loaded: Cell<bool>,
}

/// The symbols of a map item some view has shown. The item itself keeps their saved form, which `follow_symbols` updates.
struct ShownSymbols {
    item: Rc<dyn Userdata>,
    id: i32,
    symbols: SymbolsRef,
    saved: SavedSymbols,
}

/// MapItem.worldMapInstance, and the symbols of map items made by instanceItem (which keep no MapItem data here)
#[derive(Default)]
pub struct MapItems {
    singleton: Option<Rc<MapItemObject>>,
    instanced: Vec<(Weak<dyn Userdata>, SymbolsRef)>,
    shown: Vec<ShownSymbols>,
}

/// zombie.inventory.types.MapItem.getSingleton. The original gives null when the script item Base.Map is unknown.
pub fn get_singleton(s: &Rc<JavaStatics>) -> Rc<MapItemObject> {
    let mut items = s.state.map_items.borrow_mut();
    items.singleton.get_or_insert_with(Default::default).clone()
}

/// WorldMapSymbolsV1 or V2 over one UIWorldMap and the symbols it had when the API was made. A clone is the same
/// object (its symbol objects hold one).
#[derive(Clone)]
pub struct SymbolsApiObject {
    class: &'static str,
    v2: bool,
    ui: Weak<UIWorldMapObject>,
    symbols: SymbolsRef,
    objects: Rc<RefCell<HashMap<u64, Weak<SymbolObject>>>>,
}

/// WorldMapTextSymbolV1/V2 or WorldMapTextureSymbolV1/V2
pub struct SymbolObject {
    class: &'static str,
    api: SymbolsApiObject,
    id: u64,
}

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                let f: fn(&$t) -> &'static str = $class;
                class_named(f(self))
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", self.class().name, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(MapItemObject, |_| MAP_ITEM);
userdata!(SymbolsApiObject, |a| a.class);
userdata!(SymbolObject, |o| o.class);

/// Runs `f` with what the symbols read from the game's singletons, for a map whose style is `style`. The host calls
/// this around `SymbolsState::init` and `render`.
pub fn with_symbol_context<T>(
    s: &Rc<JavaStatics>,
    style: &WorldMapStyle,
    f: impl FnOnce(&SymbolContext) -> T,
) -> Result<T, Fail> {
    // LuaManager.GlobalObject.getPlayer
    let player = s.state.iso_player_instance.borrow().clone();
    let illiterate = match &player {
        Some(Object::Userdata(u)) => u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .is_some_and(|p| has_trait(p, &["base:illiterate"])),
        _ => false,
    };
    let translate =
        |key: &str| translator_get_text(s, key, &[]).unwrap_or_else(|_| key.to_string());
    let symbol_texture = |id: &str| symbol_texture(s, id);
    with_tm(s, |tm| {
        f(&SymbolContext {
            tm,
            style,
            translate: &translate,
            illiterate,
            symbol_texture: &symbol_texture,
        })
    })
}

/// MapSymbolDefinitions.getSymbolById, `Texture.getSharedTexture` of its path, else `Texture.getErrorTexture`
/// (PLACEHOLDER: the error texture's pixels are not made, so it draws nothing)
fn symbol_texture(s: &Rc<JavaStatics>, id: &str) -> SymbolTexture {
    let def = s
        .state
        .map_symbol_definitions
        .borrow()
        .as_ref()
        .and_then(|d| d.symbol_by_id.borrow().get(id).cloned());
    let client = s.state.client.borrow().clone();
    let texture = def.as_ref().and_then(|d| {
        let client = client.as_ref()?;
        let mut textures = client.textures.borrow_mut();
        textures.get_shared_texture(&client.fs, Some(&d.texture_path))
    });
    let texture = texture.or_else(|| {
        Some(Rc::new(RefCell::new(Texture::from_texture_id(
            "EngineErrorTexture",
            32,
            32,
        ))))
    });
    SymbolTexture {
        texture,
        width: def.as_ref().map_or(18.0, |d| d.width as f32),
        height: def.as_ref().map_or(18.0, |d| d.height as f32),
    }
}

/// zombie.worldMap.UIWorldMap.setMapItem: `symbols = mapItem.getSymbols()`
pub(super) fn set_map_item(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let symbols = map_item_symbols(s, cf, 1)?;
    api_ui(cf)?.symbols.borrow_mut().symbols = Some(symbols);
    Ok(0)
}

fn shown_symbols(s: &Rc<JavaStatics>, u: Rc<dyn Userdata>) -> Result<SymbolsRef, Fail> {
    let (id, saved) = read_item(&u, |i| match &i.kind {
        ItemKind::Map(m) => Ok((i.id, m.symbols.clone())),
        _ => Err(npe()),
    })?;
    let shown = &mut s.state.map_items.borrow_mut().shown;
    // an id another save used holds other symbols
    if let Some(v) = shown.iter_mut().find(|v| v.id == id && v.saved == saved) {
        v.item = u;
        return Ok(v.symbols.clone());
    }
    let symbols = saved.symbols().map_err(|e| not_ported(&e))?;
    let symbols: SymbolsRef = Rc::new(RefCell::new(symbols));
    shown.retain(|v| v.id != id);
    shown.push(ShownSymbols {
        item: u,
        id,
        symbols: symbols.clone(),
        saved,
    });
    Ok(symbols)
}

/// What was drawn on a map since the last frame, into the item that is saved
pub(super) fn follow_symbols(s: &JavaStatics) {
    let shown = &mut s.state.map_items.borrow_mut().shown;
    shown.retain_mut(|v| {
        let now = SavedSymbols::of(&v.symbols.borrow());
        if now == v.saved {
            return true;
        }
        let written = super::crafting::item_ops::write(&v.item, |i| {
            if let ItemKind::Map(m) = &mut i.kind {
                m.symbols = now.clone();
            }
        });
        v.saved = now;
        written.is_ok()
    });
}

fn map_item_symbols(s: &Rc<JavaStatics>, cf: &FrameRef, i: i32) -> Result<SymbolsRef, Fail> {
    let u = match cf.get(i) {
        Object::Userdata(u) => u,
        Object::Nil => return Err(npe()),
        o => return Err(type_error(MAP_ITEM, &o)),
    };
    if let Some(item) = u.as_any().downcast_ref::<MapItemObject>() {
        return Ok(item.symbols.clone());
    }
    if u.class().name != MAP_ITEM {
        return Err(type_error(MAP_ITEM, &Object::Userdata(u.clone())));
    }
    if u.as_any()
        .is::<super::exposed_inventory_item::LoadedItemObject>()
    {
        return shown_symbols(s, u);
    }
    // an item of instanceItem: its symbols live as long as it does
    let mut items = s.state.map_items.borrow_mut();
    items.instanced.retain(|(w, _)| w.strong_count() > 0);
    let weak = Rc::downgrade(&u);
    if let Some((_, symbols)) = items.instanced.iter().find(|(w, _)| w.ptr_eq(&weak)) {
        return Ok(symbols.clone());
    }
    let symbols = SymbolsRef::default();
    items.instanced.push((weak, symbols.clone()));
    Ok(symbols)
}

fn api_ui(cf: &FrameRef) -> Result<Rc<UIWorldMapObject>, Fail> {
    with_this!(cf, UIWorldMapApi, a, a.ui.upgrade().ok_or_else(npe))
}

/// zombie.worldMap.UIWorldMapV1.getSymbolsAPI (`v2` false), UIWorldMapV2.getSymbolsAPI and getSymbolsAPIv2
pub(super) fn symbols_api(cf: &FrameRef, n: i32, v2: bool) -> Ret {
    want_args(n, true, 0)?;
    let version = with_this!(cf, UIWorldMapApi, a, a.version);
    // UIWorldMapV2 overrides getSymbolsAPI
    let v2 = v2 || version >= 2;
    let ui = api_ui(cf)?;
    let mut state = ui.symbols.borrow_mut();
    let key = (version, !v2);
    if let Some((_, api)) = state.apis.iter().find(|(k, _)| *k == key) {
        let api = api.clone();
        drop(state);
        return ret(cf, Object::Userdata(api));
    }
    let api: Rc<dyn Userdata> = Rc::new(SymbolsApiObject {
        class: if v2 { V2 } else { V1 },
        v2,
        ui: Rc::downgrade(&ui),
        symbols: state.symbols.clone().ok_or_else(npe)?,
        objects: Rc::default(),
    });
    state.apis.push((key, api.clone()));
    drop(state);
    ret(cf, Object::Userdata(api))
}

/// zombie.core.stash.Stash.applyAnnotations(UIWorldMap): what the stash's map has drawn on it
pub(super) fn apply_annotations(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    all: &[crate::zombie::core::stash::stash::StashAnnotation],
) -> Ret {
    let Object::Userdata(u) = cf.get(1) else {
        return if all.is_empty() { Ok(0) } else { Err(npe()) };
    };
    let ui = u
        .as_any()
        .downcast_ref::<UIWorldMapObject>()
        .ok_or_else(npe)?;
    let Some(symbols) = ui.symbols.borrow().symbols.clone() else {
        return Ok(0);
    };
    for a in all {
        let mut at = NewSymbol::at(a.x, a.y, [a.r, a.g, a.b, 1.0]);
        let index = if let Some(symbol) = &a.symbol {
            let or_half = |v: f32| if v.is_nan() { 0.5 } else { v };
            (at.anchor_x, at.anchor_y) = (or_half(a.anchor_x), or_half(a.anchor_y));
            let t = symbol_texture(s, symbol);
            symbols.borrow_mut().add_texture(symbol, at, t)
        } else if let Some(text) = &a.text {
            // a key with no text is the one added as translated, as in the original
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let known = client
                .translator
                .borrow_mut()
                .get_text_or_null(text, &[])
                .map_err(|e| Fail::Lua(Throwable::runtime(&e)))?;
            if !a.anchor_x.is_nan() && !a.anchor_y.is_nan() {
                (at.anchor_x, at.anchor_y) = (a.anchor_x, a.anchor_y);
            }
            let mut list = symbols.borrow_mut();
            list.add_text(text, known.is_none(), Some("note"), at)
        } else {
            continue;
        };
        if !a.rotation.is_nan() {
            symbols.borrow_mut().symbols[index]
                .base_mut()
                .set_rotation(a.rotation);
        }
    }
    Ok(0)
}

/// The wrapper of the symbol at `index` of the API's symbols
fn symbol_object(api: &SymbolsApiObject, index: i32) -> Result<Object, Fail> {
    let (id, text) = {
        let symbols = api.symbols.borrow();
        let symbol = usize::try_from(index)
            .ok()
            .and_then(|i| symbols.symbols.get(i))
            .ok_or_else(|| out_of_bounds(index))?;
        (symbol.id(), matches!(symbol, WorldMapSymbol::Text { .. }))
    };
    let mut objects = api.objects.borrow_mut();
    if let Some(o) = objects.get(&id).and_then(Weak::upgrade) {
        return Ok(Object::Userdata(o));
    }
    objects.retain(|_, w| w.strong_count() > 0);
    let class = match (api.v2, text) {
        (true, true) => "zombie.worldMap.symbols.WorldMapSymbolsV2$WorldMapTextSymbolV2",
        (true, false) => "zombie.worldMap.symbols.WorldMapSymbolsV2$WorldMapTextureSymbolV2",
        (false, true) => "zombie.worldMap.symbols.WorldMapSymbolsV1$WorldMapTextSymbolV1",
        (false, false) => "zombie.worldMap.symbols.WorldMapSymbolsV1$WorldMapTextureSymbolV1",
    };
    let o = Rc::new(SymbolObject {
        class,
        api: api.clone(),
        id,
    });
    objects.insert(id, Rc::downgrade(&o));
    Ok(Object::Userdata(o))
}

fn out_of_bounds(index: i32) -> Fail {
    Fail::Java(Throwable::Java {
        class: "java.lang.IndexOutOfBoundsException",
        message: Some(format!("Index {index} out of bounds")),
    })
}

fn api_of(cf: &FrameRef) -> Result<SymbolsApiObject, Fail> {
    with_this!(cf, SymbolsApiObject, a, Ok(a.clone()))
}

/// Runs `f` on the API's symbols
fn with_list<R>(cf: &FrameRef, f: impl FnOnce(&mut WorldMapSymbols) -> R) -> Result<R, Fail> {
    with_this!(cf, SymbolsApiObject, a, Ok(f(&mut a.symbols.borrow_mut())))
}

/// Runs `f` on the receiver's symbol (a removed one: NullPointerException)
fn with_symbol<R>(cf: &FrameRef, f: impl FnOnce(&mut WorldMapSymbol) -> R) -> Result<R, Fail> {
    with_this!(cf, SymbolObject, o, {
        let mut symbols = o.api.symbols.borrow_mut();
        let i = symbols.index_of(o.id).ok_or_else(npe)?;
        Ok(f(&mut symbols.symbols[i]))
    })
}

/// The same, then `uiSymbols.invalidateLayout()`
fn change_symbol(cf: &FrameRef, f: impl FnOnce(&mut WorldMapSymbol)) -> Ret {
    with_this!(cf, SymbolObject, o, {
        let mut symbols = o.api.symbols.borrow_mut();
        let i = symbols.index_of(o.id).ok_or_else(npe)?;
        f(&mut symbols.symbols[i]);
        symbols.invalidate_layout();
        Ok(0)
    })
}

/// `checkLayout()`, then `f` with the view, its symbol state, the receiver's symbol and the context
fn with_view<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&UIWorldMap, &mut SymbolsState, &mut WorldMapSymbol, &SymbolContext) -> R,
) -> Result<R, Fail> {
    let (api, id) = with_this!(
        cf,
        SymbolObject,
        o,
        Ok::<_, Fail>((o.api.symbols.clone(), o.id))
    )?;
    let ui = with_this!(cf, SymbolObject, o, o.api.ui.upgrade().ok_or_else(npe))?;
    let map = ui.map.borrow();
    with_symbol_context(s, &ui.style, |cx| {
        let mut state = ui.symbols.borrow_mut();
        state.check_layout(&map, cx);
        let mut symbols = api.borrow_mut();
        let i = symbols.index_of(id).ok_or_else(npe)?;
        Ok(f(&map, &mut state, &mut symbols.symbols[i], cx))
    })?
}

/// A MapItem: `getSingleton` and `Reset`
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (MAP_ITEM, "getSingleton") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(get_singleton(s)))
        },
        // zombie.inventory.types.MapItem.Reset
        (MAP_ITEM, "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            if let Some(item) = s.state.map_items.borrow_mut().singleton.take() {
                item.symbols.borrow_mut().clear();
            }
            Ok(0)
        },
        _ => return None,
    })
}

fn map_item_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getMapID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<MapItemObject>(cf);
            let id = match u {
                Ok(u) => u
                    .as_any()
                    .downcast_ref::<MapItemObject>()
                    .and_then(|m| m.map_id.borrow().clone()),
                Err(_) => super::exposed_inventory_item::with_item_arg(cf, 0, |item, _| {
                    Ok(match &item.kind {
                        ItemKind::Map(m) => Some(m.map_id.clone()),
                        _ => None,
                    })
                })?,
            };
            ret_str(cf, id.as_deref())
        },
        "setMapID" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, MapItemObject, m, *m.map_id.borrow_mut() = id);
            Ok(0)
        },
        "IsMap" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, true)
        },
        "checkDefaultAnnotationsLoaded" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let first = with_this!(
                cf,
                MapItemObject,
                m,
                !m.default_annotations_loaded.replace(true)
            );
            ret_bool(cf, first)
        },
        "clearDefaultAnnotations" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, MapItemObject, m, clear_default_annotations(m));
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.inventory.types.MapItem.clearDefaultAnnotations
fn clear_default_annotations(item: &MapItemObject) {
    item.default_annotations_loaded.set(false);
    item.symbols.borrow_mut().clear_default_annotations();
}

/// The text of a symbol-object or API method that adds a symbol
fn add_text(cf: &FrameRef, n: i32, translated: bool) -> Ret {
    want_args(n, true, 4)?;
    let text = string_arg_nn(cf, 1)?;
    // (String, UIFont, x, y) takes the default layer; V2 also has (String, String layerID, x, y)
    let layer = match cf.get(2) {
        Object::String(_) => string_arg(cf, 2)?,
        _ => {
            enum_arg(cf, 2, "zombie.ui.UIFont", "UIFont")?;
            None
        }
    };
    let (x, y) = (float_arg(cf, 3)?, float_arg(cf, 4)?);
    let api = api_of(cf)?;
    let index = api.symbols.borrow_mut().add_text(
        &text,
        translated,
        layer.as_deref(),
        NewSymbol::at(x, y, [1.0; 4]),
    );
    let o = symbol_object(&api, index as i32)?;
    ret(cf, o)
}

fn api_method(name: &str) -> Option<Imp> {
    Some(match name {
        "addTranslatedText" => |_, _, cf, n| add_text(cf, n, true),
        "addUntranslatedText" => |_, _, cf, n| add_text(cf, n, false),
        "addTexture" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let id = string_arg_nn(cf, 1)?;
            let (x, y) = (float_arg(cf, 2)?, float_arg(cf, 3)?);
            let t = symbol_texture(s, &id);
            let api = api_of(cf)?;
            let index = api
                .symbols
                .borrow_mut()
                .add_texture(&id, NewSymbol::at(x, y, [1.0; 4]), t);
            let o = symbol_object(&api, index as i32)?;
            ret(cf, o)
        },
        "hitTest" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let api = api_of(cf)?;
            let ui = api.ui.upgrade().ok_or_else(npe)?;
            let map = ui.map.borrow();
            let hit = with_symbol_context(s, &ui.style, |cx| {
                let mut state = ui.symbols.borrow_mut();
                state.check_layout(&map, cx);
                let mut symbols = api.symbols.borrow_mut();
                state.layout.hit_test(&map, &mut symbols, x, y, cx)
            })?;
            ret_int(cf, hit)
        },
        "getSymbolCount" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let count = with_list(cf, |l| l.symbols.len())?;
            ret_int(cf, count as i32)
        },
        "getSymbolByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let o = symbol_object(&api_of(cf)?, i)?;
            ret(cf, o)
        },
        "removeSymbolByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            if !with_list(cf, |l| l.remove_symbol_by_index(i))? {
                return Err(out_of_bounds(i));
            }
            Ok(0)
        },
        "removeSymbol" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = match cf.get(1) {
                Object::Userdata(u) => u.as_any().downcast_ref::<SymbolObject>().map(|o| o.id),
                _ => None,
            }
            .ok_or_else(npe)?;
            let removed = with_list(cf, |l| match l.index_of(id) {
                Some(i) => l.remove_symbol_by_index(i as i32),
                None => false,
            })?;
            if !removed {
                return Err(Fail::Java(Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: Some("invalid symbol".to_string()),
                }));
            }
            Ok(0)
        },
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_list(cf, |l| l.clear())?;
            Ok(0)
        },
        "clearUserAnnotations" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_list(cf, |l| l.clear_user_annotations())?;
            Ok(0)
        },
        "getDefaultLayerID" | "getDefaultTextLayerID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(DEFAULT_TEXT_LAYER_ID))
        },
        "getDisplayScale" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let layer_id = string_arg(cf, 1)?;
            let (scale, apply_zoom) = (float_arg(cf, 2)?, bool_arg(cf, 3)?);
            let ui = api_of(cf)?.ui.upgrade().ok_or_else(npe)?;
            let map = ui.map.borrow();
            let layer = ui
                .style
                .get_text_style_layer_or_default(layer_id.as_deref());
            let height = with_tm(s, |tm| font_height(tm, &layer))?;
            let mut scale = scale * layer.calculate_scale(height);
            if apply_zoom {
                let world_scale = map.api_get_world_scale();
                if map.renderer.get_boolean("MiniMapSymbols") {
                    scale = crate::zombie::core::math::pz_math::min(world_scale, 1.0);
                } else {
                    scale *= world_scale;
                }
            }
            ret_float(cf, scale)
        },
        "getTextLayoutWidth" => |s, _, cf, n| text_layout_size(s, cf, n, false),
        "getTextLayoutHeight" => |s, _, cf, n| text_layout_size(s, cf, n, true),
        "isUserEditing" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_list(cf, |l| l.user_editing)?;
            ret_bool(cf, b)
        },
        "setUserEditing" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_list(cf, |l| l.user_editing = b)?;
            Ok(0)
        },
        "setAuthorHidden" => |_, _, _, n| {
            want_args(n, true, 2)?;
            Ok(0)
        },
        "isAuthorHidden" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            ret_bool(cf, false)
        },
        "sendShareSymbol" => |_, _, _, n| {
            want_args(n, true, 2)?;
            Ok(0)
        },
        "sendRemoveSymbol" | "sendModifySymbol" | "sendSetPrivateSymbol" => |_, _, _, n| {
            want_args(n, true, 1)?;
            Ok(0)
        },
        "reinitDefaultAnnotations" => |s, _, _, n| {
            want_args(n, true, 0)?;
            let item = get_singleton(s);
            clear_default_annotations(&item);
            Ok(0)
        },
        "initDefaultAnnotations" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let ui = api_of(cf)?.ui.upgrade().ok_or_else(npe)?;
            init_default_annotations(s, t, &ui)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn text_layout_size(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, height: bool) -> Ret {
    want_args(n, true, 2)?;
    let text = string_arg_nn(cf, 1)?;
    let layer_id = string_arg(cf, 2)?;
    let ui = api_of(cf)?.ui.upgrade().ok_or_else(npe)?;
    let layer = ui
        .style
        .get_text_style_layer_or_default(layer_id.as_deref());
    let v = with_tm(s, |tm| {
        let mut layout = TextLayout::default();
        layout.set(&text, &layer, tm);
        if height {
            layout.num_lines().wrapping_mul(font_height(tm, &layer))
        } else {
            layout.max_line_length
        }
    })?;
    ret_int(cf, v)
}

/// zombie.worldMap.symbols.WorldMapSymbolsV2.initDefaultAnnotations: each map directory's
/// worldmap-annotations.lua, its function called with the map's table
fn init_default_annotations(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    ui: &UIWorldMapObject,
) -> Result<(), Fail> {
    let item = get_singleton(s);
    let current = ui.symbols.borrow().symbols.clone();
    let shows_singleton = current.is_some_and(|c| Rc::ptr_eq(&c, &item.symbols));
    if shows_singleton && item.default_annotations_loaded.replace(true) {
        return Ok(());
    }
    let Some(client) = s.state.client.borrow().clone() else {
        return Ok(());
    };
    for dir in lot_directories(s)? {
        let name = format!("media/maps/{dir}/worldmap-annotations.lua");
        let path = client.fs.get_string_or(&name).to_owned();
        if !crate::vfs::exists(&client.fs.open_path(&path)) {
            continue;
        }
        s.loader.borrow_mut().remove_loaded(&path);
        let function = s.run_lua(t, &path).map_err(Fail::Lua)?;
        if matches!(function, Object::Closure(_) | Object::Function(_)) {
            let table = ui.element.0.borrow().table.clone();
            let table = table.map_or(Object::Nil, Object::Table);
            t.pcall_args(&function, &[table]).map_err(Fail::Lua)?;
        }
    }
    Ok(())
}

fn symbol_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getWorldX" => |_, _, cf, n| base_float(cf, n, |s| s.base().x),
        "getWorldY" => |_, _, cf, n| base_float(cf, n, |s| s.base().y),
        "getScale" => |_, _, cf, n| base_float(cf, n, |s| s.base().scale),
        "getAnchorX" => |_, _, cf, n| base_float(cf, n, |s| s.base().anchor_x),
        "getAnchorY" => |_, _, cf, n| base_float(cf, n, |s| s.base().anchor_y),
        "getRotation" => |_, _, cf, n| base_float(cf, n, |s| s.base().rotation),
        "getMinZoom" => |_, _, cf, n| base_float(cf, n, |s| s.base().min_zoom()),
        "getMaxZoom" => |_, _, cf, n| base_float(cf, n, |s| s.base().max_zoom()),
        "getRed" => |_, _, cf, n| base_float(cf, n, |s| s.base().r),
        "getGreen" => |_, _, cf, n| base_float(cf, n, |s| s.base().g),
        "getBlue" => |_, _, cf, n| base_float(cf, n, |s| s.base().b),
        "getAlpha" => |_, _, cf, n| base_float(cf, n, |s| s.base().a),
        "isUserDefined" => |_, _, cf, n| base_bool(cf, n, |s| s.base().user_defined),
        "isMatchPerspective" => |_, _, cf, n| base_bool(cf, n, |s| s.base().match_perspective),
        "isApplyZoom" => |_, _, cf, n| base_bool(cf, n, |s| s.base().apply_zoom),
        "hasCustomColor" => |_, _, cf, n| base_bool(cf, n, |s| s.has_custom_color()),
        "isText" => |_, _, cf, n| base_bool(cf, n, |s| matches!(s, WorldMapSymbol::Text { .. })),
        "isTexture" => {
            |_, _, cf, n| base_bool(cf, n, |s| matches!(s, WorldMapSymbol::Texture { .. }))
        }
        "setUserDefined" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().user_defined = b)?;
            Ok(0)
        },
        "setMatchPerspective" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().match_perspective = b)?;
            Ok(0)
        },
        "setApplyZoom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().apply_zoom = b)?;
            Ok(0)
        },
        "setCollide" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().collide = b)?;
            Ok(0)
        },
        "setVisible" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().visible = b)?;
            Ok(0)
        },
        "setAnchor" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            with_symbol(cf, |s| s.base_mut().set_anchor(x, y))?;
            Ok(0)
        },
        "setRotation" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d = float_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().set_rotation(d))?;
            Ok(0)
        },
        "setMinZoom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let z = float_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().min_zoom = Some(z))?;
            Ok(0)
        },
        "setMaxZoom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let z = float_arg(cf, 1)?;
            with_symbol(cf, |s| s.base_mut().max_zoom = Some(z))?;
            Ok(0)
        },
        "setRGBA" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let [r, g, b, a] = [1, 2, 3, 4].map(|i| float_arg(cf, i));
            let (r, g, b, a) = (r?, g?, b?, a?);
            with_symbol(cf, |s| s.base_mut().set_rgba(r, g, b, a))?;
            Ok(0)
        },
        "setPosition" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            change_symbol(cf, |s| {
                s.base_mut().x = x;
                s.base_mut().y = y;
            })
        },
        // V2's setScale invalidates the layout, V1's does not
        "setScale" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let scale = float_arg(cf, 1)?;
            if with_this!(cf, SymbolObject, o, o.api.v2) {
                change_symbol(cf, |s| s.base_mut().scale = scale)
            } else {
                with_symbol(cf, |s| s.base_mut().scale = scale)?;
                Ok(0)
            }
        },
        "getDisplayX" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |ui, state, symbol, _| {
                state.layout.get_layout(symbol.id()).x + world_origin(ui)[0]
            })?;
            ret_float(cf, v)
        },
        "getDisplayY" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |ui, state, symbol, _| {
                state.layout.get_layout(symbol.id()).y + world_origin(ui)[1]
            })?;
            ret_float(cf, v)
        },
        "getDisplayWidth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |_, state, symbol, cx| {
                state.layout.size_scaled(symbol, cx)[0]
            })?;
            ret_float(cf, v)
        },
        "getDisplayHeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |_, state, symbol, cx| {
                state.layout.size_scaled(symbol, cx)[1]
            })?;
            ret_float(cf, v)
        },
        "getDisplayScale" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |_, state, symbol, cx| {
                ui_display_scale(symbol, state.layout.scale_args(), cx)
            })?;
            ret_float(cf, v)
        },
        "isVisible" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |ui, state, symbol, _| {
                is_visible(symbol, ui, state.layout.mini_map_symbols)
            })?;
            ret_bool(cf, v)
        },
        "renderOutline" => |s, _, cf, n| render_outline(s, cf, n),
        "createCopy" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let copy = with_symbol(cf, |s| s.create_copy())?;
            let api = with_this!(cf, SymbolObject, o, o.api.clone());
            let index = api.symbols.borrow_mut().add_symbol(copy);
            let o = symbol_object(&api, index as i32)?;
            ret(cf, o)
        },
        "setSharing" => |_, _, _, n| {
            want_args(n, true, 1)?;
            Ok(0)
        },
        "isShared" | "isVisibleToEveryone" | "isVisibleToFaction" | "isVisibleToSafehouse" => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                ret_bool(cf, false)
            }
        }
        "isPrivate" | "canClientModify" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, true)
        },
        // GameClient.username, null outside a client
        "getAuthor" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Nil)
        },
        "isAuthorLocalPlayer" => |_, _, _, n| {
            want_args(n, true, 0)?;
            Err(Fail::Java(Throwable::Java {
                class: "java.lang.IllegalStateException",
                message: Some("not client".to_string()),
            }))
        },
        "getVisibleToPlayerCount" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, 0)
        },
        "getVisibleToPlayerByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            ret(cf, Object::Nil)
        },
        "setTranslatedText" => |_, _, cf, n| set_text(cf, n, true),
        "setUntranslatedText" => |_, _, cf, n| set_text(cf, n, false),
        "getTranslatedText" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |_, _, symbol, cx| translated_text(symbol, cx))?;
            ret_str(cf, Some(&v))
        },
        "getUntranslatedText" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_view(s, cf, |_, _, symbol, cx| {
                untranslated_text(symbol, cx.illiterate)
            })?;
            ret_str(cf, v.as_deref())
        },
        "getLayerID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_symbol(cf, |s| s.layer_id().to_string())?;
            ret_str(cf, Some(&v))
        },
        "setLayerID" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            let Some(id) = id.filter(|i| !string_utils::is_null_or_whitespace(Some(i))) else {
                return Err(Fail::Java(Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: Some("invalid layer \"null\"".to_string()),
                }));
            };
            change_symbol(cf, |s| {
                if let WorldMapSymbol::Text { layer_id, .. } = s {
                    *layer_id = Some(id);
                }
            })
        },
        "getFont" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let font: Option<UIFont> = with_view(s, cf, |_, _, symbol, cx| {
                font_of(&style_layer(symbol, cx.style))
            })?;
            let v = font.map_or(Object::Nil, |f| s.field("zombie.ui.UIFont", f.name()));
            ret(cf, v)
        },
        "getSymbolID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_symbol(cf, |s| match s {
                WorldMapSymbol::Texture { symbol_id, .. } => Some(symbol_id.clone()),
                WorldMapSymbol::Text { .. } => None,
            })?;
            ret_str(cf, v.as_deref())
        },
        _ => return None,
    })
}

fn base_float(cf: &FrameRef, n: i32, f: fn(&WorldMapSymbol) -> f32) -> Ret {
    want_args(n, true, 0)?;
    let v = with_symbol(cf, |s| f(s))?;
    ret_float(cf, v)
}

fn base_bool(cf: &FrameRef, n: i32, f: fn(&WorldMapSymbol) -> bool) -> Ret {
    want_args(n, true, 0)?;
    let v = with_symbol(cf, |s| f(s))?;
    ret_bool(cf, v)
}

/// WorldMapTextSymbolV1/V2.setTranslatedText and setUntranslatedText: a blank text does nothing
fn set_text(cf: &FrameRef, n: i32, is_translated: bool) -> Ret {
    want_args(n, true, 1)?;
    let new = string_arg(cf, 1)?;
    let Some(new) = new.filter(|t| !string_utils::is_null_or_whitespace(Some(t))) else {
        return Ok(0);
    };
    change_symbol(cf, |s| {
        if let WorldMapSymbol::Text {
            text, translated, ..
        } = s
        {
            *text = new;
            *translated = is_translated;
        }
    })
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.renderOutline: four UIElement.DrawLine
fn render_outline(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 5)?;
    let [r, g, b, a, thickness] = [1, 2, 3, 4, 5].map(|i| float_arg(cf, i));
    let (r, g, b, a, thickness) = (r?, g?, b?, a?, thickness? / 2.0);
    let ui = with_this!(cf, SymbolObject, o, o.api.ui.upgrade().ok_or_else(npe))?;
    // the original does not check the layout here
    let symbols = with_this!(cf, SymbolObject, o, Ok::<_, Fail>(o.api.symbols.clone()))?;
    let id = with_this!(cf, SymbolObject, o, o.id);
    let map = ui.map.borrow();
    let [lt, rt, rb, lb] = with_symbol_context(s, &ui.style, |cx| {
        let symbols = symbols.borrow();
        let i = symbols.index_of(id).ok_or_else(npe)?;
        let mut state = ui.symbols.borrow_mut();
        Ok::<_, Fail>(state.layout.outline_points(&map, &symbols.symbols[i], cx))
    })??;
    let (ax, ay) = (get_absolute_x(&ui.element), get_absolute_y(&ui.element));
    let (visible, xs, ys) = {
        let e = ui.element.0.borrow();
        (e.visible, e.x_scroll, e.y_scroll)
    };
    if !visible {
        return Ok(0);
    }
    let mut sprites = s.state.sprite_renderer.borrow_mut();
    for (from, to) in [(lt, rt), (rt, rb), (lb, rb), (lt, lb)] {
        let ends = [
            ((from[0] + ax) + xs) as i32 as f32,
            ((from[1] + ay) + ys) as i32 as f32,
            ((to[0] + ax) + xs) as i32 as f32,
            ((to[1] + ay) + ys) as i32 as f32,
        ];
        let out = sprites.populating.get_active_state();
        out.renderline(None, ends, r, g, b, a, thickness);
    }
    Ok(0)
}

fn double(cf: &FrameRef, i: i32) -> Result<f64, Fail> {
    match cf.get(i) {
        Object::Number(d) => Ok(d),
        o => Err(type_error("double", &o)),
    }
}

fn element_of(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<UIWorldMapObject>(cf)
}

fn draw(s: &Rc<JavaStatics>, runs: Rc<Vec<crate::zombie::core::opengl::vbo_renderer::Run>>) {
    if !runs.is_empty() {
        let mut sprites = s.state.sprite_renderer.borrow_mut();
        sprites.populating.get_active_state().draw_generic(runs);
    }
}

/// zombie.worldMap.UIWorldMap.DrawSymbol
pub(super) fn draw_symbol(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 13)?;
    let tex = match cf.get(1) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<super::exposed_game::TextureObject>()
            .map(|t| t.0.clone())
            .ok_or_else(|| type_error("Texture", &Object::Userdata(u.clone())))?,
        Object::Nil => return Err(npe()),
        o => return Err(type_error("Texture", &o)),
    };
    let (x, y) = (double(cf, 2)?, double(cf, 3)?);
    let (w, h) = (double(cf, 4)?, double(cf, 5)?);
    let (degrees, scale) = (double(cf, 6)?, double(cf, 7)?);
    let match_perspective = bool_arg(cf, 8)?;
    bool_arg(cf, 9)?;
    let rgba = [
        double(cf, 10)?,
        double(cf, 11)?,
        double(cf, 12)?,
        double(cf, 13)?,
    ];
    let u = element_of(cf)?;
    let ui = u
        .as_any()
        .downcast_ref::<UIWorldMapObject>()
        .ok_or_else(npe)?;
    let abs = [get_absolute_x(&ui.element), get_absolute_y(&ui.element)];
    let runs = ui_world_map_draw::draw_symbol(
        &ui.map.borrow(),
        abs,
        &tex.borrow(),
        [x, y],
        w,
        h,
        degrees,
        scale,
        match_perspective,
        rgba,
    );
    draw(s, runs);
    Ok(0)
}

/// zombie.worldMap.UIWorldMap.DrawTextSdf
pub(super) fn draw_text_sdf(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 9)?;
    let font = super::exposed_game::font_arg(cf, 1)?;
    let text: Vec<u16> = string_arg_nn(cf, 2)?.encode_utf16().collect();
    let at = [double(cf, 3)?, double(cf, 4)?];
    let scale = double(cf, 5)?;
    let rgba = [
        double(cf, 6)?,
        double(cf, 7)?,
        double(cf, 8)?,
        double(cf, 9)?,
    ];
    let u = element_of(cf)?;
    let ui = u
        .as_any()
        .downcast_ref::<UIWorldMapObject>()
        .ok_or_else(npe)?;
    let (xs, ys) = {
        let e = ui.element.0.borrow();
        (e.x_scroll, e.y_scroll)
    };
    let origin = [
        get_absolute_x(&ui.element) + xs,
        get_absolute_y(&ui.element) + ys,
    ];
    let runs = with_tm(s, |tm| {
        ui_world_map_draw::draw_text_sdf(tm, font, &text, origin, at, scale, rgba)
    })?;
    draw(s, runs);
    Ok(0)
}

/// zombie.worldMap.UIWorldMap.DrawTextSdfRotated
pub(super) fn draw_text_sdf_rotated(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 14)?;
    let layer_id = string_arg(cf, 1)?;
    let text = string_arg_nn(cf, 2)?;
    let por = [double(cf, 3)?, double(cf, 4)?];
    let anchor = [double(cf, 5)?, double(cf, 6)?];
    let (degrees, scale) = (double(cf, 7)?, double(cf, 8)?);
    let match_perspective = bool_arg(cf, 9)?;
    bool_arg(cf, 10)?;
    let rgba = [
        double(cf, 11)?,
        double(cf, 12)?,
        double(cf, 13)?,
        double(cf, 14)?,
    ];
    let u = element_of(cf)?;
    let ui = u
        .as_any()
        .downcast_ref::<UIWorldMapObject>()
        .ok_or_else(npe)?;
    let abs = [get_absolute_x(&ui.element), get_absolute_y(&ui.element)];
    let map = ui.map.borrow();
    let runs = with_tm(s, |tm| {
        ui_world_map_draw::draw_text_sdf_rotated(
            &map,
            &ui.style,
            tm,
            abs,
            layer_id.as_deref(),
            &text,
            por,
            anchor,
            degrees,
            scale,
            match_perspective,
            rgba,
        )
    })?;
    draw(s, runs);
    Ok(0)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        MAP_ITEM => map_item_method(name),
        V1 | V2 => api_method(name),
        _ if class.starts_with("zombie.worldMap.symbols.WorldMapSymbolsV") => symbol_method(name),
        _ => None,
    }
}
