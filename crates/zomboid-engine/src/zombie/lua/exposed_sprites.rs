//! The tile sprites as Lua sees them (zombie.iso.sprite.IsoSpriteManager, IsoSprite, their PropertyContainer) and the
//! erosion system (zombie.erosion.ErosionMain, ErosionConfig, season.ErosionSeason). The sprites are those of the
//! session's world load (`ChunkTables`): what Lua changes in a tile's properties does not reach the world scene, which
//! loads its own. ErosionMain.mainTimer runs every ten minutes of the game (`ingame_time`); the Lua
//! method of that name is NOT PORTED, nor for a single player LoadGridsquare, ChunkLoaded.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, singleton,
    string_arg, string_arg_nn, this, translator_get_text, type_error, want_args, ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::item_place::not_ported;
use super::world_init_host::ChunkTables;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::properties::iso_property_type;
use crate::zombie::core::properties::property_container::PropertyContainer;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::erosion::erosion_main::ErosionMain;
use crate::zombie::erosion::season::erosion_season::ErosionSeason;
use crate::zombie::iso::sprite::iso_sprite::IsoSprite;
use crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef;
use crate::zombie::iso::sprite_details::iso_flag_type::{IsoFlagType, VALUES as FLAGS};
use crate::zombie::iso::weather::climate_manager::ClimateManager;

pub(super) const SPRITE: &str = "zombie.iso.sprite.IsoSprite";
/// An attached sprite of an object: the port keeps no IsoSpriteInstance, so all of one sprite are one Lua value
pub(super) const SPRITE_INSTANCE: &str = "zombie.iso.sprite.IsoSpriteInstance";
pub(super) const PROPERTIES: &str = "zombie.core.properties.PropertyContainer";
const MANAGER: &str = "zombie.iso.sprite.IsoSpriteManager";
const FLAG: &str = "zombie.iso.SpriteDetails.IsoFlagType";
const OBJECT_TYPE: &str = "zombie.iso.SpriteDetails.IsoObjectType";
const PROPERTY_TYPE: &str = "zombie.core.properties.IsoPropertyType";
const DIRECTIONS: &str = "zombie.iso.IsoDirections";
const EROSION: &str = "zombie.erosion.ErosionMain";
const CONFIG: &str = "zombie.erosion.ErosionConfig";
const DEBUG: &str = "zombie.erosion.ErosionConfig$Debug";
const SEASON: &str = "zombie.erosion.season.ErosionSeason";

/// A sprite of the world's sprite manager, or its PropertyContainer (`class`): one value each, as Lua compares them by
/// identity.
pub struct SpriteObject {
    r: SpriteRef,
    class: &'static str,
}

/// The sprite of an IsoSprite value
pub(super) fn sprite_ref(o: &Object) -> Result<SpriteRef, Fail> {
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    let s = u.as_any().downcast_ref::<SpriteObject>();
    Ok(s.ok_or_else(npe)?.r)
}

impl Userdata for SpriteObject {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class)
    }
    fn java_to_string(&self) -> String {
        format!(
            "{}@{:x}",
            self.class,
            (std::ptr::from_ref(self) as usize >> 4) & 0x7fff_ffff
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// ErosionMain.instance, or a part of it (its config, the config's debug section, its season).
pub struct ErosionObject(&'static str);

impl Userdata for ErosionObject {
    fn class(&self) -> &'static JavaClass {
        class_named(self.0)
    }
    fn java_to_string(&self) -> String {
        format!(
            "{}@{:x}",
            self.0,
            (std::ptr::from_ref(self) as usize >> 4) & 0x7fff_ffff
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of `r` as `class`.
pub(super) fn sprite_object(s: &JavaStatics, r: SpriteRef, class: &'static str) -> Object {
    let mut made = s.state.sprites.borrow_mut();
    let o = made
        .entry((r, class))
        .or_insert_with(|| Rc::new(SpriteObject { r, class }));
    Object::Userdata(o.clone())
}

/// Runs `f` on the world load's tables: those of the save, or of a new game that has no WorldDictionary.bin yet.
pub(super) fn with_sprites<R>(
    s: &JavaStatics,
    f: impl FnOnce(&mut ChunkTables) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let tables = s.state.world_tables.borrow().clone();
    if let Some(t) = &tables {
        if let Some(Ok(t)) = t.borrow_mut().as_mut() {
            return f(t);
        }
    }
    let new_game = s.state.new_world_tables.borrow().clone();
    if let Some(t) = &new_game {
        if let Some(t) = t.borrow_mut().as_mut() {
            return f(t);
        }
    }
    Err(Fail::Lua(Throwable::runtime(
        "the chunk loads' tables are not loaded",
    )))
}

fn receiver(cf: &FrameRef) -> Result<SpriteRef, Fail> {
    let u = this::<SpriteObject>(cf)?;
    let o = u.as_any().downcast_ref::<SpriteObject>();
    o.map(|o| o.r).ok_or_else(npe)
}

/// Runs `f` on the receiver sprite.
fn on_sprite<R>(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&IsoSprite, &TilePropertyAliasMap) -> R,
) -> Result<R, Fail> {
    let r = receiver(cf)?;
    with_sprites(s, |t| Ok(f(t.sprites.sprite(r), &t.alias)))
}

/// Runs `f` on the receiver's properties, which it may change.
fn change<R>(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&mut PropertyContainer, &TilePropertyAliasMap) -> R,
) -> Result<R, Fail> {
    let r = receiver(cf)?;
    with_sprites(s, |t| {
        Ok(f(&mut t.sprites.sprite_mut(r).properties, &t.alias))
    })
}

/// What the overloads of `has`, `get`, `set` and `unset` take to name a property.
pub(super) enum Key {
    Flag(IsoFlagType),
    Name(String),
}

/// zombie.iso.SpriteDetails.IsoFlagType.fromIndex: `values()[index]`
fn flag_at(i: i32) -> Result<IsoFlagType, Fail> {
    usize::try_from(i)
        .ok()
        .and_then(|i| FLAGS.get(i).copied())
        .ok_or_else(|| {
            Fail::Java(Throwable::Java {
                class: "java.lang.ArrayIndexOutOfBoundsException",
                message: Some(format!(
                    "Index {i} out of bounds for length {}",
                    FLAGS.len()
                )),
            })
        })
}

/// IsoObjectType.index() of an IsoObjectType argument.
pub(super) fn object_type_arg(cf: &FrameRef, i: i32) -> Option<i32> {
    let Object::Userdata(u) = cf.get(i) else {
        return None;
    };
    let e = u.as_any().downcast_ref::<JavaEnum>()?;
    (e.class.name == OBJECT_TYPE).then_some(e.ordinal)
}

pub(super) fn key_arg(cf: &FrameRef, i: i32) -> Result<Key, Fail> {
    let o = cf.get(i);
    match &o {
        Object::Nil => Err(npe()),
        Object::String(v) => Ok(Key::Name(String::from_utf16_lossy(v))),
        // the Double overload: IsoFlagType.fromIndex
        Object::Number(v) => flag_at(*v as i32).map(Key::Flag),
        Object::Userdata(u) => match u.as_any().downcast_ref::<JavaEnum>() {
            Some(e) if e.class.name == FLAG => flag_at(e.ordinal).map(Key::Flag),
            Some(e) if e.class.name == PROPERTY_TYPE => iso_property_type::name_of(e.name)
                .map(|n| Key::Name(n.to_string()))
                .ok_or_else(npe),
            _ => Err(type_error("IsoPropertyType", &o)),
        },
        _ => Err(type_error("IsoPropertyType", &o)),
    }
}

fn has(p: &PropertyContainer, a: &TilePropertyAliasMap, k: &Key) -> bool {
    match k {
        Key::Flag(f) => p.has(*f),
        Key::Name(n) => p.has_str(a, n),
    }
}

/// A property's value; a flag is not one of `get`'s overloads.
fn value(s: &JavaStatics, cf: &FrameRef) -> Ret {
    let Key::Name(name) = key_arg(cf, 1)? else {
        return Err(type_error("IsoPropertyType", &cf.get(1)));
    };
    if let Some(v) = super::world_object::properties_get(s, cf, &name)? {
        return ret_str(cf, v.as_deref());
    }
    let v = on_sprite(s, cf, |o, a| o.properties.get(a, &name).map(str::to_string))?;
    ret_str(cf, v.as_deref())
}

fn list(items: Vec<Object>) -> Object {
    let l = ArrayListObject::default();
    *l.0.borrow_mut() = items;
    Object::Userdata(Rc::new(l))
}

/// A getter without parameters of the receiver's IsoSprite: `|sprite, alias| value`.
macro_rules! sprite_get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let f: fn(&IsoSprite, &TilePropertyAliasMap) -> _ = $f;
            let v = on_sprite(s, cf, f)?;
            $ret(cf, v)
        }
    };
}

fn sprite_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoSprite.getProperties: `properties`
        "getProperties" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, sprite_object(s, receiver(cf)?, PROPERTIES))
        },
        // IsoSprite.getProperty(IsoPropertyType) and (String): `getProperties().get(_)`
        "getProperty" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            value(s, cf)
        },
        // IsoSprite.hasProperty(IsoFlagType), (IsoPropertyType), (String) and is(IsoFlagType): `getProperties().has(_)`
        "hasProperty" | "is" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let k = key_arg(cf, 1)?;
            let b = on_sprite(s, cf, |o, a| has(&o.properties, a, &k))?;
            ret_bool(cf, b)
        },
        // IsoSprite.isWallSE: `is(IsoFlagType.WallSE)`
        "isWallSE" => sprite_get!(ret_bool, |o, _| o.properties.has(IsoFlagType::WallSE)),
        // IsoSprite.getID: `id`
        "getID" => sprite_get!(ret_int, |o, _| o.id),
        // IsoSprite.getName: `name`
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_sprite(s, cf, |o, _| o.name.clone())?;
            ret_str(cf, v.as_deref())
        },
        // IsoSprite.getParentObjectName: `parentObjectName`
        "getParentObjectName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_sprite(s, cf, |o, _| o.parent_object_name.clone())?;
            ret_str(cf, v.as_deref())
        },
        // IsoSprite.getType and getTileType: `tileType`
        "getType" | "getTileType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_sprite(s, cf, |o, _| o.tile_type.name())?;
            ret(cf, s.field(OBJECT_TYPE, v))
        },
        _ => return None,
    })
}

fn properties_method(name: &str) -> Option<Imp> {
    Some(match name {
        // PropertyContainer.get(IsoPropertyType) and (String)
        "get" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            value(s, cf)
        },
        // PropertyContainer.has(IsoFlagType), (Double), (IsoPropertyType) and (String). NOT PORTED: the array one
        "has" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let k = key_arg(cf, 1)?;
            if let Some(b) = super::world_object::properties_has(s, cf, &k)? {
                return ret_bool(cf, b);
            }
            let b = on_sprite(s, cf, |o, a| has(&o.properties, a, &k))?;
            ret_bool(cf, b)
        },
        // PropertyContainer.set: (String), (String, String), (IsoPropertyType, String), either with a boolean,
        // (IsoFlagType) and (IsoFlagType, String), which ignores the string
        "set" => |s, _, cf, n| {
            if !(2..=4).contains(&n) {
                want_args(n, true, 1)?;
            }
            // set(null, _): a null name is dropped
            if cf.get(1).is_nil() {
                return Ok(0);
            }
            let k = key_arg(cf, 1)?;
            let v = if n > 2 { string_arg(cf, 2)? } else { None };
            let check = if n > 3 { bool_arg(cf, 3)? } else { true };
            change(s, cf, |p, a| match k {
                Key::Flag(f) => p.set(f),
                Key::Name(name) => p.set_str(a, &name, v.as_deref().unwrap_or(""), check),
            })?;
            Ok(0)
        },
        // PropertyContainer.unset(String) and unset(IsoFlagType)
        "unset" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let k = key_arg(cf, 1)?;
            change(s, cf, |p, a| match k {
                Key::Flag(f) => p.unset(f),
                Key::Name(name) => p.unset_str(a, &name),
            })?;
            Ok(0)
        },
        // PropertyContainer.propertyEquals: `StringUtils.equalsIgnoreCase(get(_), value)`
        "propertyEquals" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let Key::Name(name) = key_arg(cf, 1)? else {
                return Err(type_error("IsoPropertyType", &cf.get(1)));
            };
            let v = string_arg(cf, 2)?;
            let b = on_sprite(s, cf, |o, a| match &v {
                Some(v) => o.properties.property_equals(a, &name, v),
                None => o.properties.get(a, &name).is_none(),
            })?;
            ret_bool(cf, b)
        },
        // PropertyContainer.getFlagsList
        "getFlagsList" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_sprite(s, cf, |o, _| o.properties.get_flags_list())?;
            let v = v.into_iter().map(|f| s.field(FLAG, f.name())).collect();
            ret(cf, list(v))
        },
        // PropertyContainer.getPropertyNames: sorted
        "getPropertyNames" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_sprite(s, cf, |o, a| {
                let names = o.properties.get_property_names(a);
                names.into_iter().map(Object::str).collect()
            })?;
            ret(cf, list(v))
        },
        "getSurface" => sprite_get!(ret_int, |o, a| o.properties.get_surface(a)),
        "isSurfaceOffset" => sprite_get!(ret_bool, |o, a| o.properties.is_surface_offset(a)),
        "isTable" => sprite_get!(ret_bool, |o, a| o.properties.is_table(a)),
        "isTableTop" => sprite_get!(ret_bool, |o, a| o.properties.is_table_top(a)),
        "getStackReplaceTileOffset" => {
            sprite_get!(ret_int, |o, a| o
                .properties
                .get_stack_replace_tile_offset(a))
        }
        "getItemHeight" => sprite_get!(ret_int, |o, a| o.properties.get_item_height(a)),
        "getSlopedSurfaceHeightMin" => {
            sprite_get!(ret_int, |o, a| o
                .properties
                .get_sloped_surface_height_min(a))
        }
        "getSlopedSurfaceHeightMax" => {
            sprite_get!(ret_int, |o, a| o
                .properties
                .get_sloped_surface_height_max(a))
        }
        // PropertyContainer.getSlopedSurfaceDirection: an IsoDirections or null
        "getSlopedSurfaceDirection" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_sprite(s, cf, |o, a| o.properties.get_sloped_surface_direction(a))?;
            ret(cf, v.map_or(Object::Nil, |d| s.field(DIRECTIONS, d.name())))
        },
        _ => return None,
    })
}

fn manager_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoSpriteManager.getSprite(int): null for an unknown id; getSprite(String): makes an unknown one
        "getSprite" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = match cf.get(1) {
                Object::Number(id) => {
                    with_sprites(s, |t| Ok(t.sprites.get_sprite_by_id(id as i32)))?
                }
                _ => {
                    let name = string_arg_nn(cf, 1)?;
                    Some(with_sprites(s, |t| Ok(t.sprites.get_sprite(&name)))?)
                }
            };
            ret(cf, r.map_or(Object::Nil, |r| sprite_object(s, r, SPRITE)))
        },
        // IsoSpriteManager.AddSprite(String) and AddSprite(String, int)
        "AddSprite" => |s, _, cf, n| {
            let name = string_arg_nn(cf, 1)?;
            let id = if n > 2 { Some(int_arg(cf, 2)?) } else { None };
            let r = with_sprites(s, |t| {
                Ok(match id {
                    Some(id) => t.sprites.add_sprite_with_id(&name, id),
                    None => t.sprites.add_sprite(&name),
                })
            })?;
            ret(cf, sprite_object(s, r, SPRITE))
        },
        _ => return None,
    })
}

/// ErosionMain.instance or a part of it, one value of each.
fn part(s: &JavaStatics, class: &'static str) -> Object {
    s.singleton(class, || Object::Userdata(Rc::new(ErosionObject(class))))
}

/// The season of ErosionMain.instance, for the `OnInitSeasons` handlers.
pub(super) fn season(s: &JavaStatics) -> Object {
    part(s, SEASON)
}

pub(super) fn with_erosion<R>(
    s: &JavaStatics,
    f: impl FnOnce(&mut ErosionMain) -> Result<R, Fail>,
) -> Result<R, Fail> {
    f(s.state.erosion.borrow_mut().as_mut().ok_or_else(npe)?)
}

/// A getter without parameters of ErosionMain: `|main| value`.
macro_rules! erosion_get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let f: fn(&mut ErosionMain) -> _ = $f;
            let v = with_erosion(s, |m| Ok(f(m)))?;
            $ret(cf, v)
        }
    };
}

fn ret_double(cf: &FrameRef, v: f64) -> Ret {
    ret(cf, Object::Number(v))
}

fn main_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getConfig" => |s, _, cf, _| ret(cf, part(s, CONFIG)),
        "getSeasons" => |s, _, cf, _| ret(cf, part(s, SEASON)),
        "getSpriteManager" => |s, _, cf, _| ret(cf, singleton(s, class_named(MANAGER))),
        "getEtick" => erosion_get!(ret_int, |m| m.e_ticks),
        "isSnow" => erosion_get!(ret_bool, |m| m.is_snow),
        // `snowFrac` and `snowFracYesterday`: only a client of a server sets them (receiveState)
        "getSnowFraction" | "getSnowFractionYesterday" => erosion_get!(ret_int, |_| 0),
        "mainTimer" => |_, _, _, _| Err(not_ported("ErosionMain.mainTimer")),
        _ => return None,
    })
}

/// zombie.iso.weather.ClimateManager.DayInfo.season of `currentDay`: a season of its own, not ErosionMain's.
pub(super) struct DaySeason(pub(super) Rc<RefCell<ClimateManager>>);

impl Userdata for DaySeason {
    fn class(&self) -> &'static JavaClass {
        class_named(SEASON)
    }
    fn java_to_string(&self) -> String {
        format!(
            "{SEASON}@{:x}",
            (std::ptr::from_ref(self) as usize >> 4) & 0x7fff_ffff
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl DaySeason {
    pub(super) fn with<R>(
        &self,
        f: impl FnOnce(&mut ErosionSeason) -> Result<R, Fail>,
    ) -> Result<R, Fail> {
        let mut manager = self.0.borrow_mut();
        let day = manager.current_day.as_mut().ok_or_else(npe)?;
        f(day.season.as_mut().ok_or_else(npe)?)
    }
}

/// Runs `f` on the ErosionSeason the method was called on.
fn with_season<R>(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&mut ErosionSeason) -> Result<R, Fail>,
) -> Result<R, Fail> {
    if let Object::Userdata(u) = cf.get(0) {
        if let Some(day) = u.as_any().downcast_ref::<DaySeason>() {
            return day.with(f);
        }
    }
    with_erosion(s, |m| f(&mut m.season))
}

/// A getter without parameters of ErosionSeason: `|season| value`.
macro_rules! season_get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let f: fn(&mut ErosionSeason) -> _ = $f;
            let v = with_season(s, cf, |m| Ok(f(m)))?;
            $ret(cf, v)
        }
    };
}

fn season_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getLat" => season_get!(ret_int, |m| m.get_lat()),
        "getTempMax" => season_get!(ret_int, |m| m.get_temp_max()),
        "getTempMin" => season_get!(ret_int, |m| m.get_temp_min()),
        "getTempDiff" => season_get!(ret_int, |m| m.get_temp_diff()),
        "getSeasonLag" => season_get!(ret_int, |m| m.get_season_lag()),
        "getHighNoon" => season_get!(ret_float, |m| m.get_high_noon()),
        "getSeedA" => season_get!(ret_int, |m| m.get_seed_a()),
        "getSeedB" => season_get!(ret_int, |m| m.get_seed_b()),
        "getSeedC" => season_get!(ret_int, |m| m.get_seed_c()),
        "getCurDayPercent" => season_get!(ret_float, |m| m.get_cur_day_percent()),
        "getMaxDaylightWinter" => {
            season_get!(ret_double, |m| m.get_max_daylight_winter())
        }
        "getMaxDaylightSummer" => {
            season_get!(ret_double, |m| m.get_max_daylight_summer())
        }
        "getDusk" => season_get!(ret_float, |m| m.get_dusk()),
        "getDawn" => season_get!(ret_float, |m| m.get_dawn()),
        "getDaylight" => season_get!(ret_float, |m| m.get_daylight()),
        "getDayTemperature" => season_get!(ret_float, |m| m.get_day_temperature()),
        "getDayMeanTemperature" => {
            season_get!(ret_float, |m| m.get_day_mean_temperature())
        }
        "getSeason" => season_get!(ret_int, |m| m.get_season()),
        "getDayHighNoon" => season_get!(ret_float, |m| m.get_day_high_noon()),
        "getSeasonName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_season(s, cf, |m| Ok(m.get_season_name()))?;
            ret_str(cf, Some(v))
        },
        // ErosionSeason.getSeasonNameTranslated: `namesTranslated[curSeason]`
        "getSeasonNameTranslated" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            const KEYS: [&str; 6] = [
                "Default", "Spring", "SummerE", "SummerL", "Autumn", "Winter",
            ];
            let i = with_season(s, cf, |m| Ok(m.get_season()))?;
            let key = KEYS.get(i as usize).ok_or_else(npe)?;
            let text = translator_get_text(s, &format!("IGUI_Season_{key}"), &[])?;
            ret_str(cf, Some(&text))
        },
        "isSeason" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            let b = with_season(s, cf, |m| Ok(m.is_season(v)))?;
            ret_bool(cf, b)
        },
        "getSeasonDay" => season_get!(ret_float, |m| m.get_season_day()),
        "getSeasonDays" => season_get!(ret_float, |m| m.get_season_days()),
        "getSeasonStrength" => season_get!(ret_float, |m| m.get_season_strength()),
        "getSeasonProgression" => {
            season_get!(ret_float, |m| m.get_season_progression())
        }
        "getDayNoiseVal" => season_get!(ret_float, |m| m.get_day_noise_val()),
        "isRainDay" => season_get!(ret_bool, |m| m.is_rain_day()),
        "getRainDayStrength" => season_get!(ret_float, |m| m.get_rain_day_strength()),
        "getRainYearAverage" => season_get!(ret_float, |m| m.get_rain_year_average()),
        "isThunderDay" => season_get!(ret_bool, |m| m.is_thunder_day()),
        "isSunnyDay" => season_get!(ret_bool, |m| m.is_sunny_day()),
        "isEndlessDay" => season_get!(ret_bool, |m| m.is_endless_day()),
        "isEndlessNight" => season_get!(ret_bool, |m| m.is_endless_night()),
        "getWinterStartDay" => |_, _, _, _| Err(not_ported("ErosionSeason.getWinterStartDay")),
        // ErosionSeason.init(lat, tempMax, tempMin, tempDiff, seasonLag, noon, seedA, seedB, seedC)
        "init" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            let i = |k| int_arg(cf, k);
            let (a, b, c, d, e) = (i(1)?, i(2)?, i(3)?, i(4)?, i(5)?);
            let noon = float_arg(cf, 6)?;
            let (sa, sb, sc) = (i(7)?, i(8)?, i(9)?);
            with_season(s, cf, |m| {
                m.init(a, b, c, d, e, noon, sa, sb, sc);
                Ok(())
            })?;
            Ok(0)
        },
        // ErosionSeason.setRain(jan, ..., dec)
        "setRain" => |s, _, cf, n| {
            want_args(n, true, 12)?;
            let mut months = [0.0; 12];
            for (m, i) in months.iter_mut().zip(1..) {
                *m = float_arg(cf, i)?;
            }
            with_season(s, cf, |m| {
                m.set_rain(months);
                Ok(())
            })?;
            Ok(0)
        },
        // ErosionSeason.setDay(day, month, year)
        "setDay" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (d, mo, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            with_season(s, cf, |m| {
                m.set_day(d, mo, y);
                Ok(())
            })?;
            Ok(0)
        },
        "setCurSeason" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_season(s, cf, |m| {
                m.set_cur_season(v);
                Ok(())
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

/// The IsoPropertyType receiver's property name (`name`; the constant's own name is JavaEnum's).
fn property_type_name(cf: &FrameRef) -> Result<&'static str, Fail> {
    let u = this::<JavaEnum>(cf)?;
    let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
    iso_property_type::name_of(e.name).ok_or_else(npe)
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // ErosionMain.getInstance: null before ErosionGlobals.Boot
        (EROSION, "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let made = s.state.erosion.borrow().is_some();
            ret(cf, if made { part(s, EROSION) } else { Object::Nil })
        },
        // IsoPropertyType.lookup: the constant whose name is this one (BY_NAME), or an exception
        (PROPERTY_TYPE, "lookup") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            let constant = name.as_deref().and_then(iso_property_type::constant_of);
            match constant {
                Some(c) => ret(cf, s.field(PROPERTY_TYPE, c)),
                None => Err(Fail::Java(Throwable::Java {
                    class:
                        "zombie.core.properties.IsoPropertyType$IsoPropertyTypeNotFoundException",
                    message: Some(format!(
                        "Property Name not found: {}",
                        name.as_deref().unwrap_or("null")
                    )),
                })),
            }
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        MANAGER => manager_method(name),
        SPRITE => sprite_method(name),
        PROPERTIES => properties_method(name),
        SPRITE_INSTANCE => Some(match name {
            // IsoSpriteInstance.getParentSprite: `parentSprite`
            "getParentSprite" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                // one of an object's child sprites
                if let Object::Userdata(u) = cf.get(0) {
                    let i = u
                        .as_any()
                        .downcast_ref::<super::world_object::SpriteInstance>();
                    if let Some(i) = i {
                        return ret(cf, i.0.clone());
                    }
                }
                let r = receiver(cf)?;
                ret(cf, sprite_object(s, r, SPRITE))
            },
            _ => return None,
        }),
        EROSION => main_method(name),
        SEASON => season_method(name),
        CONFIG => Some(match name {
            "getDebug" => |s, _, cf, _| ret(cf, part(s, DEBUG)),
            _ => return None,
        }),
        DEBUG => Some(match name {
            "getEnabled" => erosion_get!(ret_bool, |m| m.cfg.debug.enabled),
            "getStartDay" => erosion_get!(ret_int, |m| m.cfg.debug.startday),
            "getStartMonth" => erosion_get!(ret_int, |m| m.cfg.debug.startmonth),
            _ => return None,
        }),
        // IsoFlagType.index
        FLAG if name == "index" => Some(|_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<JavaEnum>(cf)?;
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            ret_int(cf, e.ordinal)
        }),
        PROPERTY_TYPE => Some(match name {
            "getName" => |_, _, cf, _| ret_str(cf, Some(property_type_name(cf)?)),
            "isProperty" => |_, _, cf, n| {
                want_args(n, true, 1)?;
                let v = string_arg(cf, 1)?;
                let name = property_type_name(cf)?;
                ret_bool(cf, v.is_some_and(|v| v.eq_ignore_ascii_case(name)))
            },
            _ => return None,
        }),
        _ => None,
    }
}
