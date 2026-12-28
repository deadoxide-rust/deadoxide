//! What the `OnLoadMapZones` handlers call (metazoneHandler.lua, the maps' basements.lua): the registration methods of
//! IsoWorld, IsoMetaGrid and BasementsV1, and LuaManager.GlobalObject.getLotDirectories. The meta grid is the loading
//! world's, lent to Lua while the event runs (`MapZones::grid`) and again once the world is loaded (see `live_zones`, which
//! has the Zone objects).
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    float_arg, int_arg, ret, singleton, string_arg, string_arg_nn, table_arg, ud, want_args,
    ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{
    classes::OBJECT, JavaClass, Object, Throwable, Userdata, R,
};
use crate::zombie::basements::{basements_v1, BasementsPerMap};
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::iso_water_flow::IsoWaterFlow;
use crate::zombie::iso::register_zones::ZoneClass;
use crate::zombie::world_map::streets::world_map_streets::WorldMapStreets;

/// What the handlers register into, besides Lua itself.
#[derive(Default)]
pub struct MapZones {
    /// IsoWorld.instance.metaGrid while `OnLoadMapZones` runs, and once the world is loaded (`live_zones`)
    pub grid: Option<IsoMetaGrid>,
    /// Basements.basementsPerMap
    pub basements: Vec<BasementsPerMap>,
    pub water_flow: IsoWaterFlow,
    /// ZombiePopulationManager.spawnOrigins: x, y, width, height
    pub spawn_origins: Vec<[i32; 4]>,
    /// What the original logs (`DebugLog.log`, `DebugType`)
    pub log: Vec<String>,
}

const fn class(name: &'static str) -> JavaClass {
    JavaClass {
        name,
        superclass: Some(&OBJECT),
        interfaces: &[],
    }
}
static ANIMAL_ZONE: JavaClass = class("zombie.characters.animals.AnimalZone");
static MANNEQUIN_ZONE: JavaClass = class("zombie.iso.objects.IsoMannequin$MannequinZone");
static WORLD_GEN_ZONE: JavaClass = class("zombie.iso.worldgen.zones.WorldGenZone");
static BASEMENT_SPAWN_LOCATION: JavaClass = class("zombie.basements.BasementSpawnLocation");

/// A registered zone or basement location as the handlers get it: only its class.
struct Registered(&'static JavaClass);

impl Userdata for Registered {
    fn class(&self) -> &'static JavaClass {
        self.0
    }
    fn java_to_string(&self) -> String {
        self.0.name.to_string()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn ret_zone(cf: &FrameRef, zone: Option<ZoneClass>) -> Ret {
    let class = match zone {
        None => return ret(cf, Object::Nil),
        Some(ZoneClass::Zone) => class_named("zombie.iso.zones.Zone"),
        Some(ZoneClass::VehicleZone) => class_named("zombie.iso.zones.VehicleZone"),
        Some(ZoneClass::AnimalZone) => &ANIMAL_ZONE,
        Some(ZoneClass::MannequinZone) => &MANNEQUIN_ZONE,
        Some(ZoneClass::WorldGenZone) => &WORLD_GEN_ZONE,
    };
    ret(cf, ud(Rc::new(Registered(class))))
}

pub(super) fn with_grid<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut IsoMetaGrid, &mut Vec<String>) -> R<T>,
) -> Result<T, Fail> {
    let mut m = s.state.map_zones.borrow_mut();
    let MapZones { grid, log, .. } = &mut *m;
    let grid = grid.as_mut().ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: the meta grid outside OnLoadMapZones",
        ))
    })?;
    Ok(f(grid, log)?)
}

/// The x, y, z, width and height parameters from position `i`.
fn box_args(cf: &FrameRef, i: i32) -> Result<[i32; 5], Fail> {
    let mut r = [0; 5];
    for (k, v) in r.iter_mut().enumerate() {
        *v = int_arg(cf, i + k as i32)?;
    }
    Ok(r)
}

/// IsoMetaGrid's registrations with the parameters (name, type, x, y, z, width, height, properties).
type Register = fn(
    &mut IsoMetaGrid,
    Option<&str>,
    Option<&str>,
    [i32; 5],
    Option<&crate::se::krka::kahlua::vm::object::TableRef>,
) -> R<Option<ZoneClass>>;

fn register(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, f: Register) -> Ret {
    want_args(n, true, 8)?;
    let (name, type_) = (string_arg(cf, 1)?, string_arg(cf, 2)?);
    let r = box_args(cf, 3)?;
    let p = table_arg(cf, 8)?;
    let zone = with_grid(s, |g, _| {
        f(g, name.as_deref(), type_.as_deref(), r, p.as_ref())
    })?;
    ret_zone(cf, zone)
}

/// zombie.iso.IsoMetaGrid.getLotDirectories: of `Core.gameMap`, "DEFAULT" replaced by the one group of maps there is.
pub(super) fn lot_directories(s: &Rc<JavaStatics>) -> Result<Vec<String>, Fail> {
    let mut map = s.state.game.borrow().game_map.clone();
    if map == "DEFAULT" {
        map = super::exposed_spawn_select::default_map(s)?;
    }
    let media = s.loader.borrow().game_root().join("media");
    Ok(IsoMetaGrid::lot_directories(&media, &map))
}

/// zombie.iso.IsoWorld.registerNavZones: the streets of every map folder that has a `streets.xml`.
fn register_nav_zones(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    let dirs = lot_directories(s)?;
    let media = s.loader.borrow().game_root().join("media");
    for dir in dirs {
        let file = match s.state.client.borrow().as_ref() {
            Some(c) => c.fs.get_media_file(&format!("maps/{dir}/streets.xml")),
            None => media.join("maps").join(&dir).join("streets.xml"),
        };
        if file.is_file() {
            let streets = WorldMapStreets::read(&file)?;
            with_grid(s, |g, log| streets.register_nav_zones(g, log))?;
        }
    }
    Ok(())
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // zombie.Lua.LuaManager.GlobalObject.getLotDirectories
        "getLotDirectories" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let dirs = lot_directories(s)?.iter().map(|d| Object::str(d)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(dirs)))))
        },
        _ => return None,
    })
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.basements.Basements", "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, singleton(s, class_named("zombie.basements.Basements")))
        },
        ("zombie.basements.Basements", "getAPIv1") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(
                cf,
                singleton(s, class_named("zombie.basements.BasementsV1")),
            )
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.iso.IsoWorld" => iso_world(name),
        "zombie.iso.IsoMetaGrid" => iso_meta_grid(name),
        "zombie.basements.BasementsV1" => basements_v1(name),
        _ => None,
    }
}

fn iso_world(name: &str) -> Option<Imp> {
    Some(match name {
        "getMetaGrid" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, singleton(s, class_named("zombie.iso.IsoMetaGrid")))
        },
        // registerZoneNoOverlap only calls registerZone
        "registerZone" | "registerZoneNoOverlap" => |s, _, cf, n| {
            want_args(n, true, 7)?;
            let (name, type_) = (string_arg(cf, 1)?, string_arg(cf, 2)?);
            let [x, y, z, w, h] = box_args(cf, 3)?;
            let before = with_grid(s, |g, log| {
                let before = g.zones.len();
                g.register_new_zone(name.as_deref(), type_.as_deref(), x, y, z, w, h, log);
                Ok(before)
            })?;
            super::live_zones::registered(s, cf, before)
                .unwrap_or_else(|| ret_zone(cf, Some(ZoneClass::Zone)))
        },
        "registerVehiclesZone" => {
            |s, _, cf, n| register(s, cf, n, IsoMetaGrid::register_vehicles_zone)
        }
        "registerMannequinZone" => {
            |s, _, cf, n| register(s, cf, n, IsoMetaGrid::register_mannequin_zone)
        }
        "registerRoomTone" => |s, _, cf, n| {
            want_args(n, true, 8)?;
            string_arg(cf, 1)?;
            let type_ = string_arg(cf, 2)?;
            let [x, y, z, ..] = box_args(cf, 3)?;
            let p = table_arg(cf, 8)?;
            with_grid(s, |g, _| {
                g.register_room_tone(type_.as_deref(), x, y, z, p.as_ref())
            })?;
            Ok(0)
        },
        // zombie.popman.ZombiePopulationManager.registerSpawnOrigin
        "registerSpawnOrigin" => |s, _, cf, n| {
            want_args(n, true, 5)?;
            let r = [
                int_arg(cf, 1)?,
                int_arg(cf, 2)?,
                int_arg(cf, 3)?,
                int_arg(cf, 4)?,
            ];
            table_arg(cf, 5)?;
            if r.iter().all(|v| *v >= 0) {
                s.state.map_zones.borrow_mut().spawn_origins.push(r);
            }
            Ok(0)
        },
        "registerWaterFlow" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let (flow, speed) = (float_arg(cf, 3)?, float_arg(cf, 4)?);
            let mut m = s.state.map_zones.borrow_mut();
            m.water_flow.add_flow(x, y, flow, speed);
            Ok(0)
        },
        "registerWaterZone" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            let mut zone = [0.0; 6];
            for (i, v) in zone.iter_mut().enumerate() {
                *v = float_arg(cf, i as i32 + 1)?;
            }
            let mut m = s.state.map_zones.borrow_mut();
            let m = &mut *m;
            m.water_flow.add_zone(zone, &mut m.log);
            Ok(0)
        },
        "registerNavZones" => |s, _, _, n| {
            want_args(n, true, 0)?;
            register_nav_zones(s)?;
            Ok(0)
        },
        "checkVehiclesZones" => |s, _, _, n| {
            want_args(n, true, 0)?;
            with_grid(s, |g, log| {
                g.check_vehicles_zones(log);
                Ok(())
            })?;
            Ok(0)
        },
        "removeZonesForLotDirectory" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let dir = string_arg_nn(cf, 1)?;
            with_grid(s, |g, _| g.remove_zones_for_lot_directory(&dir))?;
            Ok(0)
        },
        _ => return None,
    })
}

fn iso_meta_grid(name: &str) -> Option<Imp> {
    Some(match name {
        // the overload with a geometry name and a table of points
        "registerGeometryZone" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            let (name, type_) = (string_arg(cf, 1)?, string_arg(cf, 2)?);
            let z = int_arg(cf, 3)?;
            let geometry = string_arg(cf, 4)?;
            let (points, p) = (table_arg(cf, 5)?, table_arg(cf, 6)?);
            let zone = with_grid(s, |g, log| {
                g.register_geometry_zone_from_table(
                    name.as_deref(),
                    type_.as_deref(),
                    z,
                    geometry.as_deref(),
                    points.as_ref(),
                    p.as_ref(),
                    log,
                )
            })?;
            ret_zone(cf, zone)
        },
        "registerWorldGenZone" => {
            |s, _, cf, n| register(s, cf, n, IsoMetaGrid::register_world_gen_zone)
        }
        _ => return None,
    })
}

/// BasementsV1's `add...(String mapID, KahluaTable table)` methods.
type AddTable = fn(
    &mut Vec<BasementsPerMap>,
    Option<&str>,
    Option<&crate::se::krka::kahlua::vm::object::TableRef>,
) -> R<()>;

fn add_table(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, f: AddTable) -> Ret {
    want_args(n, true, 2)?;
    let (map, table) = (string_arg(cf, 1)?, table_arg(cf, 2)?);
    let mut m = s.state.map_zones.borrow_mut();
    f(&mut m.basements, map.as_deref(), table.as_ref())?;
    Ok(0)
}

fn basements_v1(name: &str) -> Option<Imp> {
    Some(match name {
        "addAccessDefinitions" => {
            |s, _, cf, n| add_table(s, cf, n, basements_v1::add_access_definitions)
        }
        "addBasementDefinitions" => {
            |s, _, cf, n| add_table(s, cf, n, basements_v1::add_basement_definitions)
        }
        "addSpawnLocations" => |s, _, cf, n| add_table(s, cf, n, basements_v1::add_spawn_locations),
        "registerBasementSpawnLocation" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            let map = string_arg(cf, 1)?;
            string_arg(cf, 2)?;
            string_arg(cf, 3)?;
            let r = box_args(cf, 4)?;
            let p = table_arg(cf, 9)?;
            basements_v1::register_basement_spawn_location(
                &mut s.state.map_zones.borrow_mut().basements,
                map.as_deref(),
                r,
                p.as_ref(),
            )?;
            ret(cf, ud(Rc::new(Registered(&BASEMENT_SPAWN_LOCATION))))
        },
        _ => return None,
    })
}
