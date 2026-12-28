//! What the foraging Lua (media/lua/client/Foraging, shared/Foraging) asks of Java beyond the zones (`live_zones`) and
//! the search mode's circle (`exposed_search_mode`): the finds shown on the ground (zombie.iso.IsoMarkers), the arrow
//! that points at them (zombie.iso.WorldMarkers.PlayerHomingPoint), day and night, and the event of a find.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, singleton,
    string_arg, this, type_error, ud, want_args,
};
use super::exposed_player::{player_receiver, square_arg, square_xyz, xyz};
use super::exposed_player::{GridSquareObject, IsoPlayerObject};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::placement::CursorItem;
use crate::java_fdlibm;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::math::pz_math as m;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use crate::zombie::iso::weather::climate_manager::FLOAT_FOG_INTENSITY;

type Js = Rc<JavaStatics>;

const ISO_MARKERS: &str = "zombie.iso.IsoMarkers";
const ISO_MARKER: &str = "zombie.iso.IsoMarkers$IsoMarker";
const WORLD_MARKERS: &str = "zombie.iso.WorldMarkers";
const HOMING: &str = "zombie.iso.WorldMarkers$PlayerHomingPoint";
const LOCATION: &str = "zombie.characters.IsoGameCharacter$Location";
const SQUARE: &str = "zombie.iso.IsoGridSquare";
const GAME_TIME: &str = "zombie.GameTime";

/// IsoMarkers.instance and WorldMarkers.instance: what they hold.
/// NOT PORTED: WorldMarkers' direction arrows and square markers (the tutorial's and mods')
#[derive(Default)]
pub struct Markers {
    iso: RefCell<Vec<Rc<IsoMarker>>>,
    next_iso_id: Cell<i32>,
    /// `homingPoints[0]`
    homing: RefCell<Vec<Rc<HomingPoint>>>,
    next_homing_id: Cell<i32>,
}

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, super::exposed_methods::hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}

/// zombie.iso.IsoMarkers.IsoMarker
struct IsoMarker {
    id: i32,
    textures: Vec<TextureRef>,
    item: Option<Rc<dyn Userdata>>,
    square: RefCell<Rc<dyn Userdata>>,
    /// x, y, z
    at: Cell<[f32; 3]>,
    /// r, g, b, a
    color: Cell<[f32; 4]>,
    active: Cell<bool>,
    removed: Cell<bool>,
    rotation: Cell<f32>,
    circle_size: Cell<f32>,
}
userdata!(IsoMarker, ISO_MARKER);

/// zombie.iso.WorldMarkers.PlayerHomingPoint
struct HomingPoint {
    id: i32,
    texture: RefCell<Option<TextureRef>>,
    p: RefCell<Point>,
}
userdata!(HomingPoint, HOMING);

/// The fields of a PlayerHomingPoint, with its constructor's values.
struct Point {
    x: i32,
    y: i32,
    color: [f32; 4],
    angle: f32,
    target_angle: f32,
    custom_target_angle: bool,
    angle_lerp_val: f32,
    movement_lerp_val: f32,
    dist: i32,
    targ_render: (f32, f32),
    render: (f32, f32),
    render_offset_x: f32,
    render_offset_y: f32,
    render_width: f32,
    render_height: f32,
    render_size_mod: f32,
    target_screen: (f32, f32),
    target_on_screen: bool,
    stick_to_char_dist: f32,
    active: bool,
    home_on_target_in_view: bool,
    home_on_target_dist: i32,
    home_on_offset_x: f32,
    home_on_offset_y: f32,
    removed: bool,
}

/// zombie.characters.IsoGameCharacter.Location
pub(super) struct LocationObject(pub Cell<[i32; 3]>);
userdata!(LocationObject, LOCATION);

fn on<T: 'static, R>(cf: &FrameRef, f: impl FnOnce(&T) -> Result<R, Fail>) -> Result<R, Fail> {
    let u = this::<T>(cf)?;
    f(u.as_any().downcast_ref::<T>().ok_or_else(npe)?)
}

/// `$f` of the receiver `$t`.
macro_rules! get {
    ($t:ty, $ret:ident, |$o:ident| $v:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on::<$t, _>(cf, |$o| Ok($v))?;
            $ret(cf, v)
        }
    };
}

/// The receiver `$t` changed with argument 1.
macro_rules! set {
    ($t:ty, $arg:ident, |$o:ident, $v:ident| $change:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let $v = $arg(cf, 1)?;
            on::<$t, _>(cf, |$o| {
                $change;
                Ok(())
            })?;
            Ok(0)
        }
    };
}

fn put(c: &Cell<[f32; 4]>, i: usize, v: f32) {
    let mut a = c.get();
    a[i] = v;
    c.set(a);
}

/// zombie.iso.IsoMarkers.addIsoMarker: of a sprite's name, of a table of names, or of an item
/// (IsoMarker.init). NOT PORTED: InventoryItem.setWorldAlpha, so an item's model does not fade with the distance
fn add_iso_marker(s: &Js, cf: &FrameRef, n: i32) -> Result<i32, Fail> {
    let of_item = matches!(cf.get(1), Object::Userdata(_));
    want_args(n, true, if of_item { 7 } else { 6 })?;
    let square = square_arg(cf, 2)?;
    let (x, y, z) = xyz(&square)?;
    let mut color = [0.0f32; 4];
    for (i, c) in color.iter_mut().enumerate() {
        *c = float_arg(cf, 3 + i as i32)?;
    }
    let mut textures = Vec::new();
    let mut item = None;
    match cf.get(1) {
        Object::Nil => {}
        Object::Table(t) => {
            let len = KahluaTableImpl::len(&t).map_err(Fail::Lua)?;
            for i in 1..=len {
                let name = KahluaTableImpl::rawget(&t, &Object::Number(f64::from(i)));
                if let Object::String(name) = name.map_err(Fail::Lua)? {
                    let name = String::from_utf16_lossy(&name);
                    textures.extend(super::exposed_inventory_item::try_get_texture(s, &name)?);
                }
            }
        }
        Object::Userdata(u) => {
            let class = u.class().name;
            // `getWorldTexture()`, else the icon's own name. shortcut: always the icon, which is only drawn when the
            // item has no model or while it loads
            let t = super::item_place::read_item(&u, |i| {
                super::exposed_inventory_item::texture(s, i, class)
            })?;
            textures.extend(t);
            item = Some(u);
        }
        _ => {
            if let Some(name) = string_arg(cf, 1)? {
                textures.extend(super::exposed_inventory_item::try_get_texture(s, &name)?);
            }
        }
    }
    let rotation = if of_item { float_arg(cf, 7)? } else { 0.0 };
    let markers = &s.state.markers;
    let id = markers.next_iso_id.get();
    markers.next_iso_id.set(id.wrapping_add(1));
    // setPos runs only for a texture that was found
    let at = if textures.is_empty() {
        [0.0; 3]
    } else {
        position(x, y, z)
    };
    let marker = Rc::new(IsoMarker {
        id,
        textures,
        item,
        square: RefCell::new(square),
        at: Cell::new(at),
        color: Cell::new(color),
        active: Cell::new(true),
        removed: Cell::new(false),
        rotation: Cell::new(rotation),
        circle_size: Cell::new(0.0),
    });
    markers.iso.borrow_mut().push(marker.clone());
    ret(cf, ud(marker))
}

/// zombie.iso.IsoMarkers.IsoMarker.setPos
fn position(x: i32, y: i32, z: i32) -> [f32; 3] {
    [x as f32 + 0.5f32, y as f32 + 0.5f32, z as f32 + 0.01f32]
}

/// The id of argument 1: an int, or the id of the marker or the point given.
fn id_arg(cf: &FrameRef) -> Result<i32, Fail> {
    if let Object::Userdata(u) = cf.get(1) {
        if let Some(o) = u.as_any().downcast_ref::<IsoMarker>() {
            return Ok(o.id);
        }
        if let Some(o) = u.as_any().downcast_ref::<HomingPoint>() {
            return Ok(o.id);
        }
        return Err(type_error("int", &cf.get(1)));
    }
    int_arg(cf, 1)
}

fn iso_markers_method(name: &str) -> Option<Imp> {
    Some(match name {
        "addIsoMarker" => |s, _, cf, n| add_iso_marker(s, cf, n),
        "removeIsoMarker" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = id_arg(cf)?;
            let all = s.state.markers.iso.borrow();
            let found = all.iter().rev().find(|o| o.id == id);
            if let Some(o) = found {
                o.removed.set(true);
            }
            ret_bool(cf, found.is_some())
        },
        "getIsoMarker" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = int_arg(cf, 1)?;
            let all = s.state.markers.iso.borrow();
            let found = all.iter().find(|o| o.id == id).cloned();
            ret(cf, found.map_or(Object::Nil, ud))
        },
        "reset" => |s, _, _, n| {
            want_args(n, true, 0)?;
            s.state.markers.iso.borrow_mut().clear();
            Ok(0)
        },
        _ => return None,
    })
}

fn iso_marker_method(name: &str) -> Option<Imp> {
    type O = IsoMarker;
    Some(match name {
        "getID" => get!(O, ret_int, |o| o.id),
        "remove" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            on::<O, _>(cf, |o| {
                o.removed.set(true);
                Ok(0)
            })
        },
        "isRemoved" => get!(O, ret_bool, |o| o.removed.get()),
        "getX" => get!(O, ret_float, |o| o.at.get()[0]),
        "getY" => get!(O, ret_float, |o| o.at.get()[1]),
        "getZ" => get!(O, ret_float, |o| o.at.get()[2]),
        "getR" => get!(O, ret_float, |o| o.color.get()[0]),
        "getG" => get!(O, ret_float, |o| o.color.get()[1]),
        "getB" => get!(O, ret_float, |o| o.color.get()[2]),
        "getA" => get!(O, ret_float, |o| o.color.get()[3]),
        "setR" => set!(O, float_arg, |o, v| put(&o.color, 0, v)),
        "setG" => set!(O, float_arg, |o, v| put(&o.color, 1, v)),
        "setB" => set!(O, float_arg, |o, v| put(&o.color, 2, v)),
        "setA" | "setAlpha" => set!(O, float_arg, |o, v| put(&o.color, 3, v)),
        "getSquare" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let q = on::<O, _>(cf, |o| Ok(o.square.borrow().clone()))?;
            ret(cf, Object::Userdata(q))
        },
        "setSquare" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let q = square_arg(cf, 1)?;
            on::<O, _>(cf, |o| {
                *o.square.borrow_mut() = q;
                Ok(0)
            })
        },
        "setPos" => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            on::<O, _>(cf, |o| {
                o.at.set(position(x, y, z));
                Ok(0)
            })
        },
        "isActive" => get!(O, ret_bool, |o| o.active.get()),
        "setActive" => set!(O, bool_arg, |o, v| o.active.set(v)),
        "setRotation" => set!(O, float_arg, |o, v| o.rotation.set(v)),
        "getCircleSize" => get!(O, ret_float, |o| o.circle_size.get()),
        "setCircleSize" => set!(O, float_arg, |o, v| o.circle_size.set(v)),
        "setColor" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let c = [
                float_arg(cf, 1)?,
                float_arg(cf, 2)?,
                float_arg(cf, 3)?,
                float_arg(cf, 4)?,
            ];
            on::<O, _>(cf, |o| {
                o.color.set(c);
                Ok(0)
            })
        },
        _ => return None,
    })
}

/// zombie.iso.WorldMarkers.PlayerHomingPoint.setTexture
fn homing_texture(s: &Js, name: Option<&str>) -> Result<Option<TextureRef>, Fail> {
    let name = name.unwrap_or("arrow_triangle");
    super::instance_item::shared_texture(s, &format!("media/textures/highlights/{name}.png"))
}

fn player_arg(cf: &FrameRef, i: i32) -> Result<(), Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => Ok(()),
        Object::Nil => Err(npe()),
        o => Err(type_error("IsoPlayer", &o)),
    }
}

/// zombie.iso.WorldMarkers.addPlayerHomingPoint: (player, x, y), with (r, g, b, a), or with
/// (texture, r, g, b, a, homeOnTarget, homeOnDist)
fn add_homing_point(s: &Js, cf: &FrameRef, n: i32) -> Result<i32, Fail> {
    player_arg(cf, 1)?;
    let (x, y) = (int_arg(cf, 2)?, int_arg(cf, 3)?);
    let rgba = |first: i32| -> Result<[f32; 4], Fail> {
        Ok([
            float_arg(cf, first)?,
            float_arg(cf, first + 1)?,
            float_arg(cf, first + 2)?,
            float_arg(cf, first + 3)?,
        ])
    };
    let (texture, color, home, dist) = match n {
        4 => (Some("arrow_triangle".to_string()), [1.0; 4], true, 20),
        8 => (Some("arrow_triangle".to_string()), rgba(4)?, true, 20),
        _ => {
            want_args(n, true, 10)?;
            let texture = string_arg(cf, 4)?;
            (texture, rgba(5)?, bool_arg(cf, 9)?, int_arg(cf, 10)?)
        }
    };
    let (w, h) = super::exposed_methods::core_size(s);
    let markers = &s.state.markers;
    let id = markers.next_homing_id.get();
    markers.next_homing_id.set(id.wrapping_add(1));
    let point = Rc::new(HomingPoint {
        id,
        texture: RefCell::new(homing_texture(s, texture.as_deref())?),
        p: RefCell::new(Point {
            x,
            y,
            color,
            angle: 0.0,
            target_angle: 0.0,
            custom_target_angle: false,
            angle_lerp_val: 0.25,
            movement_lerp_val: 0.25,
            dist: 0,
            targ_render: (w as f32 / 2.0, h as f32 / 2.0),
            // `renderX = targRenderX` runs before targRenderX is set
            render: (0.0, 0.0),
            render_offset_x: 0.0,
            render_offset_y: 50.0,
            render_width: 32.0,
            render_height: 32.0,
            render_size_mod: 1.0,
            target_screen: (0.0, 0.0),
            target_on_screen: false,
            stick_to_char_dist: 130.0,
            active: true,
            home_on_target_in_view: home,
            home_on_target_dist: dist,
            home_on_offset_x: 0.0,
            home_on_offset_y: 0.0,
            removed: false,
        }),
    });
    markers.homing.borrow_mut().push(point.clone());
    ret(cf, ud(point))
}

/// Takes the point `id` away: removeHomingPoint, removePlayerHomingPoint.
fn remove_homing_point(s: &Js, id: i32) -> bool {
    let mut all = s.state.markers.homing.borrow_mut();
    let Some(i) = all.iter().rposition(|o| o.id == id) else {
        return false;
    };
    all.remove(i).p.borrow_mut().removed = true;
    true
}

fn world_markers_method(name: &str) -> Option<Imp> {
    Some(match name {
        "addPlayerHomingPoint" => |s, _, cf, n| add_homing_point(s, cf, n),
        "removeHomingPoint" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            ret_bool(cf, remove_homing_point(s, id_arg(cf)?))
        },
        "removePlayerHomingPoint" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            player_arg(cf, 1)?;
            let id = match cf.get(2) {
                Object::Userdata(u) => {
                    let o = u.as_any().downcast_ref::<HomingPoint>().map(|o| o.id);
                    o.ok_or_else(|| type_error("PlayerHomingPoint", &cf.get(2)))?
                }
                _ => int_arg(cf, 2)?,
            };
            ret_bool(cf, remove_homing_point(s, id))
        },
        "removeAllHomingPoints" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_arg(cf, 1)?;
            s.state.markers.homing.borrow_mut().clear();
            Ok(0)
        },
        _ => return None,
    })
}

fn homing_method(name: &str) -> Option<Imp> {
    type O = HomingPoint;
    Some(match name {
        "getID" => get!(O, ret_int, |o| o.id),
        "setTexture" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let t = homing_texture(s, string_arg(cf, 1)?.as_deref())?;
            on::<O, _>(cf, |o| {
                *o.texture.borrow_mut() = t;
                Ok(0)
            })
        },
        "remove" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            on::<O, _>(cf, |o| {
                o.p.borrow_mut().removed = true;
                Ok(0)
            })
        },
        "isRemoved" => get!(O, ret_bool, |o| o.p.borrow().removed),
        "isActive" => get!(O, ret_bool, |o| o.p.borrow().active),
        "setActive" => set!(O, bool_arg, |o, v| o.p.borrow_mut().active = v),
        "getX" => get!(O, ret_int, |o| o.p.borrow().x),
        "getY" => get!(O, ret_int, |o| o.p.borrow().y),
        "setX" => set!(O, int_arg, |o, v| o.p.borrow_mut().x = v),
        "setY" => set!(O, int_arg, |o, v| o.p.borrow_mut().y = v),
        "getR" => get!(O, ret_float, |o| o.p.borrow().color[0]),
        "getG" => get!(O, ret_float, |o| o.p.borrow().color[1]),
        "getB" => get!(O, ret_float, |o| o.p.borrow().color[2]),
        "getA" => get!(O, ret_float, |o| o.p.borrow().color[3]),
        "setR" => set!(O, float_arg, |o, v| o.p.borrow_mut().color[0] = v),
        "setG" => set!(O, float_arg, |o, v| o.p.borrow_mut().color[1] = v),
        "setB" => set!(O, float_arg, |o, v| o.p.borrow_mut().color[2] = v),
        "setA" => set!(O, float_arg, |o, v| o.p.borrow_mut().color[3] = v),
        "getHomeOnTargetDist" => get!(O, ret_int, |o| o.p.borrow().home_on_target_dist),
        "setHomeOnTargetDist" => {
            set!(O, int_arg, |o, v| o.p.borrow_mut().home_on_target_dist = v)
        }
        "getTargetAngle" => get!(O, ret_float, |o| o.p.borrow().target_angle),
        "setTargetAngle" => set!(O, float_arg, |o, v| o.p.borrow_mut().target_angle = v),
        "isCustomTargetAngle" => get!(O, ret_bool, |o| o.p.borrow().custom_target_angle),
        "setCustomTargetAngle" => {
            set!(O, bool_arg, |o, v| o.p.borrow_mut().custom_target_angle = v)
        }
        "getAngleLerpVal" => get!(O, ret_float, |o| o.p.borrow().angle_lerp_val),
        "setAngleLerpVal" => set!(O, float_arg, |o, v| o.p.borrow_mut().angle_lerp_val = v),
        "getMovementLerpVal" => get!(O, ret_float, |o| o.p.borrow().movement_lerp_val),
        "setMovementLerpVal" => {
            set!(O, float_arg, |o, v| o.p.borrow_mut().movement_lerp_val = v)
        }
        "isHomeOnTargetInView" => get!(O, ret_bool, |o| o.p.borrow().home_on_target_in_view),
        "setHomeOnTargetInView" => {
            set!(O, bool_arg, |o, v| o
                .p
                .borrow_mut()
                .home_on_target_in_view = v)
        }
        "getRenderWidth" => get!(O, ret_float, |o| o.p.borrow().render_width),
        "setRenderWidth" => set!(O, float_arg, |o, v| o.p.borrow_mut().render_width = v),
        "getRenderHeight" => get!(O, ret_float, |o| o.p.borrow().render_height),
        "setRenderHeight" => set!(O, float_arg, |o, v| o.p.borrow_mut().render_height = v),
        "getStickToCharDist" => get!(O, ret_float, |o| o.p.borrow().stick_to_char_dist),
        "setStickToCharDist" => {
            set!(O, float_arg, |o, v| o.p.borrow_mut().stick_to_char_dist = v)
        }
        "getRenderOffsetX" => get!(O, ret_float, |o| o.p.borrow().render_offset_x),
        "setRenderOffsetX" => set!(O, float_arg, |o, v| o.p.borrow_mut().render_offset_x = v),
        "getRenderOffsetY" => get!(O, ret_float, |o| o.p.borrow().render_offset_y),
        "setRenderOffsetY" => set!(O, float_arg, |o, v| o.p.borrow_mut().render_offset_y = v),
        "getHomeOnOffsetX" => get!(O, ret_float, |o| o.p.borrow().home_on_offset_x),
        "setHomeOnOffsetX" => set!(O, float_arg, |o, v| o.p.borrow_mut().home_on_offset_x = v),
        "getHomeOnOffsetY" => get!(O, ret_float, |o| o.p.borrow().home_on_offset_y),
        "setHomeOnOffsetY" => set!(O, float_arg, |o, v| o.p.borrow_mut().home_on_offset_y = v),
        "setXOffsetScaled" => {
            set!(O, float_arg, |o, v| o.p.borrow_mut().home_on_offset_x =
                v * 2.0)
        }
        "setYOffsetScaled" => {
            set!(O, float_arg, |o, v| o.p.borrow_mut().home_on_offset_y =
                v * 2.0)
        }
        "setTableSurface" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            on::<O, _>(cf, |o| {
                o.p.borrow_mut().home_on_offset_y = -60.0;
                Ok(0)
            })
        },
        "setHighCounter" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            on::<O, _>(cf, |o| {
                o.p.borrow_mut().home_on_offset_y = -100.0;
                Ok(0)
            })
        },
        _ => return None,
    })
}

/// `SandboxOptions.getInstance().dayNightCycle.getValue()`
fn day_night_cycle(s: &Js) -> Result<Option<i32>, Fail> {
    let options = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let v = options.0.borrow().get_int("DayNightCycle");
    Ok(v)
}

/// zombie.GameTime.isDay
fn is_day(s: &Js) -> Result<bool, Fail> {
    // isEndlessDay
    if day_night_cycle(s)? == Some(2) {
        return Ok(true);
    }
    let (dawn, dusk) = super::exposed_game_time::with_climate(s, |c| {
        let season = c.get_season();
        (season.get_dawn(), season.get_dusk())
    })
    .map_err(super::exposed_ui::box_fail)?;
    let mut time = 0.0f32;
    super::exposed_game_time::with_game_time(s, |g| time = g.time_of_day);
    Ok(time >= dawn && time <= dusk)
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        ISO_MARKERS => return iso_markers_method(name),
        ISO_MARKER => return iso_marker_method(name),
        WORLD_MARKERS => return world_markers_method(name),
        HOMING => return homing_method(name),
        _ => {}
    }
    Some(match (class, name) {
        (LOCATION, "getX") => get!(LocationObject, ret_int, |o| o.0.get()[0]),
        (LOCATION, "getY") => get!(LocationObject, ret_int, |o| o.0.get()[1]),
        (LOCATION, "getZ") => get!(LocationObject, ret_int, |o| o.0.get()[2]),
        (LOCATION, "set") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let v = [int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?];
            on::<LocationObject, _>(cf, |o| {
                o.0.set(v);
                Ok(())
            })?;
            ret(cf, cf.get(0))
        },
        (GAME_TIME, "isEndlessDay") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, day_night_cycle(s)? == Some(2))
        },
        (GAME_TIME, "isEndlessNight") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, day_night_cycle(s)? == Some(3))
        },
        (GAME_TIME, "isDay") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, is_day(s)?)
        },
        (GAME_TIME, "isNight") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, day_night_cycle(s)? == Some(3) || !is_day(s)?)
        },
        // zombie.iso.IsoGridSquare.isNotBlocked. Of the moving objects only the player counts
        (SQUARE, "isNotBlocked") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (at, count) = (square_xyz(cf)?, bool_arg(cf, 1)?);
            let there = player_at(s) == Some(at);
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            let mut grid = grid.borrow_mut();
            let q = grid.square_mut(at).ok_or_else(npe)?;
            ret_bool(cf, q.is_not_blocked(count, there))
        },
        // zombie.iso.IsoGridSquare.getDarkMulti(int). PLACEHOLDER: 1 (the world scene owns the lighting, as for
        // getLightLevel); the foraging Lua asks it only in the dark
        (SQUARE, "getDarkMulti") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            on::<GridSquareObject, _>(cf, |_| Ok(()))?;
            ret_float(cf, 1.0)
        },
        // zombie.characters.IsoPlayer.isJustMoved: the frame's movement keys. shortcut: the session is told only that
        // the player moves, which follows the keys by a frame
        ("zombie.characters.IsoPlayer", "isJustMoved") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, player_receiver(cf)?.motion.get().0)
        },
        _ => return None,
    })
}

/// The square player 0 stands on.
fn player_at(s: &Js) -> Option<(i32, i32, i32)> {
    let player = s.state.iso_players.borrow().first().cloned().flatten();
    let Some(Object::Userdata(u)) = player else {
        return None;
    };
    let p = u.as_any().downcast_ref::<IsoPlayerObject>()?;
    let o = &p.player.borrow().character.moving;
    Some((m::fastfloor(o.x), m::fastfloor(o.y), m::fastfloor(o.z)))
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // IsoGameCharacter.Location(), Location(int, int, int)
        (LOCATION, "new") => |_, _, cf, n| {
            let mut v = [0; 3];
            if n != 0 {
                want_args(n, false, 3)?;
                for (i, v) in v.iter_mut().enumerate() {
                    *v = int_arg(cf, i as i32)?;
                }
            }
            ret(cf, ud(Rc::new(LocationObject(Cell::new(v)))))
        },
        // zombie.iso.IsoUtils.XToScreen, YToScreen(float objectX, objectY, objectZ, int screenZ)
        ("zombie.iso.IsoUtils", "XToScreen") => |_, _, cf, n| {
            want_args(n, false, 4)?;
            ret_float(cf, x_to_screen(float_arg(cf, 0)?, float_arg(cf, 1)?, 2))
        },
        ("zombie.iso.IsoUtils", "YToScreen") => |_, _, cf, n| {
            want_args(n, false, 4)?;
            let (x, y, z) = (float_arg(cf, 0)?, float_arg(cf, 1)?, float_arg(cf, 2)?);
            ret_float(cf, y_to_screen(x, y, z, int_arg(cf, 3)?, 2))
        },
        _ => return None,
    })
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getIsoMarkers" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, singleton(s, class_named(ISO_MARKERS)))
        },
        "getWorldMarkers" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, singleton(s, class_named(WORLD_MARKERS)))
        },
        // zombie.modding.ModUtilsJava.getRandomUUID
        "getRandomUUID" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            let (most, least) = crate::zombie::iso::map_zone::random_uuid();
            let (a, b) = (most as u64, least as u64);
            let id = format!(
                "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
                a >> 32,
                a >> 16 & 0xffff,
                a & 0xffff,
                b >> 48,
                b & 0xffff_ffff_ffff
            );
            ret_str(cf, Some(&id))
        },
        // zombie.Lua.LuaManager.GlobalObject.sendIconFound: the event of a find, which gives the experience
        "sendIconFound" => |s, thread, cf, n| {
            want_args(n, false, 3)?;
            let (player, kind) = (cf.get(0), string_arg(cf, 1)?);
            // the float of the original is a double in Lua
            let distance = f64::from(float_arg(cf, 2)?);
            let kind = kind.map_or(Object::Nil, |k| Object::str(&k));
            let env = s.env()?;
            let args = [player, kind, Object::Number(distance)];
            s.events.trigger_event("OnItemFound", &env, thread, &args)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.WorldMarkers.GetDistance
fn distance(dx: i32, dy: i32, sx: i32, sy: i32) -> i32 {
    let (x, y) = (
        f64::from(dx.wrapping_sub(sx)),
        f64::from(dy.wrapping_sub(sy)),
    );
    (x * x + y * y).sqrt() as i32
}

/// zombie.iso.WorldMarkers.getAngle
fn angle_to(px: i32, py: i32, tx: i32, ty: i32) -> f32 {
    let (y, x) = (
        f64::from(ty.wrapping_sub(py)),
        f64::from(tx.wrapping_sub(px)),
    );
    let angle = java_fdlibm::atan2(y, x).to_degrees() as f32;
    if angle < 0.0 {
        angle + 360.0
    } else {
        angle
    }
}

/// zombie.iso.WorldMarkers.angleDegrees
fn angle_degrees(mut angle: f32) -> f32 {
    if angle < 0.0 {
        angle += 360.0;
    }
    if angle > 360.0 {
        angle -= 360.0;
    }
    angle
}

/// zombie.core.math.PZMath.lerpAngle
fn lerp_angle(src: f32, dest: f32, alpha: f32) -> f32 {
    let lerped = src + alpha * m::get_closest_angle(src, dest);
    m::wrap(lerped, -std::f32::consts::PI, std::f32::consts::PI)
}

/// What WorldMarkers.updateHomingPoints reads of the frame.
struct View {
    /// the player's square
    player: (i32, i32),
    /// the screen's size
    size: (f32, f32),
    zoom: f32,
    multiplier: f32,
}

impl Point {
    /// zombie.iso.WorldMarkers.updateHomingPoints, one point. `to_screen`: XToScreenExact, YToScreenExact over the zoom
    fn update(&mut self, v: &View, to_screen: impl Fn(f32, f32) -> (f32, f32)) {
        let zoom = v.zoom;
        self.render_size_mod = 1.0;
        if zoom > 1.0 {
            self.render_size_mod /= zoom;
        }
        let (px, py) = v.player;
        self.dist = distance(px, py, self.x, self.y);
        self.target_on_screen = false;
        if (self.dist as f32) < 200.0 {
            let (x, y) = to_screen(self.x as f32, self.y as f32);
            self.target_screen = (
                x + self.home_on_offset_x / zoom,
                y + self.home_on_offset_y / zoom,
            );
            let (x, y) = self.target_screen;
            // PlayerScreen.isOnScreen
            self.target_on_screen = x >= 0.0 && x < v.size.0 && y >= 0.0 && y < v.size.1;
        }
        let base_x = v.size.0 / 2.0 + self.render_offset_x / zoom;
        let base_y = v.size.1 / 2.0 + self.render_offset_y / zoom;
        let target = (self.target_screen.0 as i32, self.target_screen.1 as i32);
        if !self.custom_target_angle {
            self.target_angle = if self.target_on_screen {
                let angle = angle_to(base_x as i32, base_y as i32, target.0, target.1);
                angle_degrees(angle_degrees(180.0 - angle) - 90.0)
            } else {
                let angle = angle_to(self.x, self.y, px, py);
                angle_degrees(angle_degrees(180.0 - angle) + 45.0)
            };
        }
        if self.target_angle != self.angle {
            self.angle = m::rad_to_deg(lerp_angle(
                m::deg_to_rad(self.angle),
                m::deg_to_rad(self.target_angle),
                self.angle_lerp_val * v.multiplier,
            ));
        }
        let along = |angle: f32, length: f32| {
            let radians = f64::from(angle).to_radians();
            (
                base_x + length * java_fdlibm::sin(radians) as f32,
                base_y + length * java_fdlibm::cos(radians) as f32,
            )
        };
        self.targ_render = along(self.angle, self.stick_to_char_dist / zoom);
        if self.target_on_screen {
            let (tx, ty) = self.targ_render;
            let of_render = distance(tx as i32, ty as i32, target.0, target.1) as f32;
            let of_base = distance(base_x as i32, base_y as i32, target.0, target.1) as f32;
            if of_base < of_render
                || self.home_on_target_in_view && self.dist <= self.home_on_target_dist
            {
                self.targ_render = along(self.target_angle, of_base * 0.75);
            }
        }
        // PlayerScreen.clampToInnerX, clampToInnerY
        self.targ_render.0 = m::clamp(self.targ_render.0, 100.0, 100.0 + (v.size.0 - 200.0));
        self.targ_render.1 = m::clamp(self.targ_render.1, 100.0, 100.0 + (v.size.1 - 200.0));
        let alpha = self.movement_lerp_val * v.multiplier;
        if self.targ_render.0 != self.render.0 {
            self.render.0 = m::lerp(self.render.0, self.targ_render.0, alpha);
        }
        if self.targ_render.1 != self.render.1 {
            self.render.1 = m::lerp(self.render.1, self.targ_render.1, alpha);
        }
    }

    /// zombie.iso.WorldMarkers.renderHomingPoint with DrawTextureAngle: the four corners and the colour
    fn quad(&self, fog: f32) -> ([f32; 8], [f32; 4]) {
        let mut angle = 180.0 - self.angle;
        if angle < 0.0 {
            angle += 360.0;
        }
        let [r, g, b, mut alpha] = self.color;
        if fog > 0.0 && alpha < 1.0 {
            let diff = 1.0 - alpha;
            alpha = m::clamp_01(alpha + diff * fog * 2.0);
        }
        let dx = f64::from(self.render_width * self.render_size_mod / 2.0);
        let dy = f64::from(self.render_height * self.render_size_mod / 2.0);
        let radian = (180.0 + f64::from(angle)).to_radians();
        let (cos, sin) = (java_fdlibm::cos(radian), java_fdlibm::sin(radian));
        let (x_cos, x_sin, y_cos, y_sin) = (cos * dx, sin * dx, cos * dy, sin * dy);
        let corners = [
            (x_cos - y_sin, y_cos + x_sin),
            (-x_cos - y_sin, y_cos - x_sin),
            (-x_cos + y_sin, -y_cos - x_sin),
            (x_cos + y_sin, -y_cos + x_sin),
        ];
        let mut xy = [0.0f32; 8];
        for (k, (x, y)) in corners.into_iter().enumerate() {
            xy[2 * k] = (x + f64::from(self.render.0)) as f32;
            xy[2 * k + 1] = (y + f64::from(self.render.1)) as f32;
        }
        (xy, [r, g, b, alpha])
    }
}

impl MenuSession {
    /// zombie.iso.WorldMarkers.render: the arrows moved, then drawn.
    pub(super) fn render_world_markers(&mut self) {
        let s = self.lm.statics.clone();
        s.state
            .markers
            .homing
            .borrow_mut()
            .retain(|o| !o.p.borrow().removed);
        let camera = s.state.camera.borrow().clone();
        let (Some(camera), Some((px, py, _))) = (camera, player_at(&s)) else {
            return;
        };
        let (w, h) = super::exposed_methods::core_size(&s);
        let mut view = View {
            player: (px, py),
            size: (w as f32, h as f32),
            zoom: camera.zoom,
            multiplier: 1.0,
        };
        super::exposed_game_time::with_game_time(&s, |g| view.multiplier = g.get_multiplier());
        let fog = super::exposed_game_time::with_climate(&s, |c| {
            c.climate_floats[FLOAT_FOG_INTENSITY].final_value
        })
        .unwrap_or(0.0);
        let to_screen = |x, y| {
            (
                camera.iso_to_screen_x(x, y),
                camera.iso_to_screen_y(x, y, 0.0),
            )
        };
        let mut renderer = s.state.sprite_renderer.borrow_mut();
        for o in s.state.markers.homing.borrow().iter() {
            let mut p = o.p.borrow_mut();
            if !p.active {
                continue;
            }
            p.update(&view, to_screen);
            if let Some(t) = &*o.texture.borrow() {
                let (xy, color) = p.quad(fog);
                renderer
                    .populating
                    .get_active_state()
                    .render_texture_quad(t, xy, color);
            }
        }
    }

    /// zombie.iso.IsoMarkers.renderIsoMarkers: the pictures of the markers; an item's model is the host's
    /// (`marker_items`). PLACEHOLDER: drawn after the world and so over what should hide them, the original has a depth
    /// test; the debug circle (`circleSize`) is not drawn
    pub(super) fn render_iso_markers(&mut self) {
        let s = &self.lm.statics;
        s.state
            .markers
            .iso
            .borrow_mut()
            .retain(|o| !o.removed.get());
        let camera = s.state.camera.borrow();
        let client = s.state.client.borrow().clone();
        let (Some(c), Some(client), Some(player)) = (&*camera, client, player_at(s)) else {
            return;
        };
        let mut renderer = s.state.sprite_renderer.borrow_mut();
        for o in s.state.markers.iso.borrow().iter() {
            let [x, y, z] = o.at.get();
            if o.item.is_some() || !o.active.get() || m::fastfloor(z) != player.2 {
                continue;
            }
            for t in &o.textures {
                let (w, h) = {
                    let mut textures = client.textures.borrow_mut();
                    let root = textures.root().to_path_buf();
                    let mut t = t.borrow_mut();
                    (
                        t.get_width(&root, &mut textures.png_size) as f32,
                        t.get_height(&root, &mut textures.png_size) as f32,
                    )
                };
                let (w, h) = (w / c.zoom, h / c.zoom);
                let [r, g, b, a] = o.color.get();
                renderer.populating.get_active_state().render(
                    Some(t),
                    c.iso_to_screen_x(x, y) - w / 2.0,
                    c.iso_to_screen_y(x, y, z) - h,
                    w,
                    h,
                    r,
                    g,
                    b,
                    a,
                );
            }
        }
    }

    /// The items IsoMarkers draws this frame as models on the ground.
    pub(super) fn marker_items(&self) -> Vec<CursorItem> {
        let s = &self.lm.statics;
        let floor = player_at(s).map(|p| p.2);
        let all = s.state.markers.iso.borrow();
        let shown = all.iter().filter(|o| {
            !o.removed.get()
                && o.active.get()
                && !o.textures.is_empty()
                && Some(m::fastfloor(o.at.get()[2])) == floor
        });
        let item = |o: &Rc<IsoMarker>| {
            let u = o.item.as_ref()?;
            let item = super::item_place::read_item(u, |i| Ok(Box::new(i.clone())));
            let mut item = item.ok()?;
            item.world_z_rotation = o.rotation.get();
            Some(CursorItem {
                item,
                at: o.at.get(),
            })
        };
        shown.filter_map(item).collect()
    }

    /// `ui.render()` of an element that follows the game world, by its place in UIManager's list
    pub(super) fn render_world_element(&mut self, id: &str) -> Result<(), String> {
        let s = self.lm.statics.clone();
        let element = {
            let ui = super::exposed_ui::ui_manager(&s).borrow();
            id.parse().ok().and_then(|i: usize| ui.ui.get(i).cloned())
        };
        let Some(e) = element else { return Ok(()) };
        super::exposed_ui::render(&s, &mut self.lm.thread, &e)
            .map_err(|e| format!("UIElementInterface.render: {e:?}"))
    }

    /// zombie.iso.WorldMarkers.reset, zombie.iso.IsoMarkers.reset
    pub(super) fn reset_markers(&self) {
        let markers = &self.lm.statics.state.markers;
        markers.iso.borrow_mut().clear();
        markers.homing.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Screen angles: 0 east, 90 south; a point's angle: the original turns it so that the arrow looks at the target.
    #[test]
    fn angles() {
        assert_eq!(angle_to(0, 0, 10, 0), 0.0);
        assert_eq!(angle_to(0, 0, 0, 10), 90.0);
        assert_eq!(angle_to(0, 0, 0, -10), 270.0);
        assert_eq!(distance(3, 4, 0, 0), 5);
        assert_eq!(angle_degrees(-90.0), 270.0);
        assert_eq!(angle_degrees(370.0), 10.0);
        // the short way over the end of the circle
        let near = lerp_angle(3.0, -3.0, 0.5).abs();
        assert!((near - std::f32::consts::PI).abs() < 0.01, "{near}");
    }
}
