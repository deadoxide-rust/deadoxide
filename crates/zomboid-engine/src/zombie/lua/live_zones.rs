//! IsoWorld.metaGrid's zones for Lua while the world runs (zombie.iso.zones.Zone and the lookups of IsoMetaGrid): the
//! session lends its grid to `MapZones::grid` for good once the world is loaded, and takes it back around its own uses.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_doors::{At, WorldRequest};
use super::exposed_map_zones::with_grid;
use super::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, ud, want_args,
    ArrayListObject,
};
use super::exposed_player::square_xyz;
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::foraging::LocationObject;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::iso::iso_meta_grid::{IsoMetaGrid, ZoneRef};
use crate::zombie::iso::zones::zone::Zone;
use crate::zombie::vehicles::clipper::Clipper;

const ZONE: &str = "zombie.iso.zones.Zone";

/// The Zone objects handed to Lua, one per zone (Lua compares them by identity), and how many zones the load made.
#[derive(Default)]
pub struct LiveZones {
    objects: RefCell<HashMap<u32, Rc<ZoneObject>>>,
    loaded: Cell<usize>,
}

/// zombie.iso.zones.Zone as a Lua value.
pub struct ZoneObject {
    r: ZoneRef,
    /// A square whose `zone` this is: how the world scene finds its copy of the zone
    square: Cell<Option<At>>,
    /// `toString`, as the zone was when Lua last got it
    text: RefCell<String>,
}

impl Userdata for ZoneObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ZONE)
    }
    fn java_to_string(&self) -> String {
        self.text.borrow().clone()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl MenuSession {
    /// Gives the loaded world's grid to Lua.
    pub fn lend_meta_grid(&mut self) {
        let state = &self.lm.statics.state;
        if let Some(g) = self.world_load.meta_grid.take() {
            if state.live_zones.loaded.get() == 0 {
                state.live_zones.loaded.set(g.zones.len());
            }
            state.map_zones.borrow_mut().grid = Some(g);
        }
    }

    /// Takes the grid back for the session's own use.
    pub fn take_meta_grid(&mut self) {
        let lent = self.lm.statics.state.map_zones.borrow_mut().grid.take();
        if lent.is_some() {
            self.world_load.meta_grid = lent;
        }
    }

    /// `new IsoWorld()`: no grid, and no zone of the old one.
    pub(super) fn drop_meta_grid(&mut self) {
        self.world_load.meta_grid = None;
        let state = &self.lm.statics.state;
        state.map_zones.borrow_mut().grid = None;
        state.live_zones.objects.borrow_mut().clear();
        state.live_zones.loaded.set(0);
        self.drop_fish_zones();
    }
}

/// zombie.iso.zones.Zone.toString
fn zone_text(z: &Zone) -> String {
    let text = |v: &Option<String>| v.clone().unwrap_or_else(|| "null".into());
    let (a, b) = z.id.unwrap_or_default();
    // java.util.UUID.toString
    let id = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a as u64 >> 32,
        (a >> 16) as u16,
        a as u16,
        b as u64 >> 48,
        b as u64 & 0xffff_ffff_ffff
    );
    format!(
        "Zone{{name='{}', type='{}', x={}, y={}, w={}, h={}, id={id}}}",
        text(&z.name),
        text(&z.type_),
        z.x,
        z.y,
        z.w,
        z.h
    )
}

fn zone_object(s: &JavaStatics, r: ZoneRef) -> Rc<ZoneObject> {
    let mut all = s.state.live_zones.objects.borrow_mut();
    let new = || {
        Rc::new(ZoneObject {
            r,
            square: Cell::new(None),
            text: RefCell::default(),
        })
    };
    let o = all.entry(r.0).or_insert_with(new).clone();
    if let Some(g) = &s.state.map_zones.borrow().grid {
        *o.text.borrow_mut() = zone_text(&g.zones[r.0 as usize]);
    }
    o
}

fn give(s: &JavaStatics, cf: &FrameRef, r: Option<ZoneRef>) -> Ret {
    ret(cf, r.map_or(Object::Nil, |r| ud(zone_object(s, r))))
}

/// The zone Lua gets for the one just registered: the last of the grid (None when it was left out as suspicious).
pub(super) fn registered(s: &JavaStatics, cf: &FrameRef, before: usize) -> Option<Ret> {
    let count = s.state.map_zones.borrow().grid.as_ref()?.zones.len();
    (count > before).then(|| give(s, cf, Some(ZoneRef(count as u32 - 1))))
}

fn list(s: &JavaStatics, cf: &FrameRef, zones: Vec<ZoneRef>) -> Ret {
    let zones = zones.into_iter().map(|r| ud(zone_object(s, r))).collect();
    ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(zones)))))
}

/// The Zone argument; null is None.
fn zone_arg(cf: &FrameRef, i: i32) -> Result<Option<ZoneRef>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u.as_any().downcast_ref::<ZoneObject>() {
            Some(z) => Ok(Some(z.r)),
            None => Err(super::exposed_methods::type_error("Zone", &cf.get(i))),
        },
        o => Err(super::exposed_methods::type_error("Zone", &o)),
    }
}

fn with_zone<T>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&mut Zone) -> T,
) -> Result<T, Fail> {
    let r = zone_arg(cf, 0)?.ok_or_else(npe)?;
    let v = with_grid(s, |g, _| Ok(g.zones.get_mut(r.0 as usize).map(f)))?;
    v.ok_or_else(npe)
}

fn five(cf: &FrameRef) -> Result<[i32; 5], Fail> {
    let mut v = [0; 5];
    for (k, v) in v.iter_mut().enumerate() {
        *v = int_arg(cf, k as i32 + 1)?;
    }
    Ok(v)
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        ZONE => zone_method(name),
        "zombie.iso.IsoMetaGrid" => grid_method(name),
        // zombie.iso.IsoGridSquare.getZone: `zone`, which the square's first RecalcProperties asks of the grid.
        // shortcut: a zone registered since the load is never a square's, though the squares streamed in after it
        // would take it if no preferred zone holds them (only ForageZone is registered in play, and Lua skips it)
        "zombie.iso.IsoGridSquare" if name == "getZone" => Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let loaded = s.state.live_zones.loaded.get();
            let r = with_grid(s, |g, _| Ok(g.get_zone_at(at.0, at.1, at.2, loaded)))?;
            if let Some(r) = r {
                zone_object(s, r).square.set(Some(at));
            }
            give(s, cf, r)
        }),
        _ => None,
    }
}

/// `square.getZone().getType()`, None without a zone or a type
pub(super) fn zone_type_of_square(
    s: &Rc<JavaStatics>,
    (x, y, z): (i32, i32, i32),
) -> Option<String> {
    let loaded = s.state.live_zones.loaded.get();
    let zone = with_grid(s, |g, _| {
        let r = g.get_zone_at(x, y, z, loaded);
        Ok(r.and_then(|r| g.zones[r.0 as usize].type_.clone()))
    });
    zone.ok().flatten()
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // zombie.Lua.LuaManager.GlobalObject.getZones: IsoMetaGrid.getZonesAt
        "getZones" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let (x, y, z) = (int_arg(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            let zones = with_grid(s, |g, _| Ok(g.get_zones_at(x, y, z)))?;
            list(s, cf, zones)
        },
        // LuaManager.GlobalObject.testHelicopter: pickRandomTarget; endHelicopter: deactivate
        "testHelicopter" => |s, _, _, n| {
            want_args(n, false, 0)?;
            s.state.helicopter_request.set(Some(true));
            Ok(0)
        },
        "endHelicopter" => |s, _, _, n| {
            want_args(n, false, 0)?;
            s.state.helicopter_request.set(Some(false));
            Ok(0)
        },
        _ => return None,
    })
}

fn grid_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getZoneAt" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let r = with_grid(s, |g, _| Ok(g.get_zone_at(x, y, z, usize::MAX)))?;
            give(s, cf, r)
        },
        // NOT PORTED: the overload that fills the caller's list
        "getZonesAt" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let zones = with_grid(s, |g, _| Ok(g.get_zones_at(x, y, z)))?;
            list(s, cf, zones)
        },
        "getZonesIntersecting" => |s, _, cf, n| {
            want_args(n, true, 5)?;
            let [x, y, z, w, h] = five(cf)?;
            let zones = with_grid(s, |g, _| Ok(g.get_zones_intersecting(x, y, z, w, h)))?;
            list(s, cf, zones)
        },
        "getZoneWithBoundsAndType" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            let bounds = five(cf)?;
            let type_ = string_arg(cf, 6)?;
            let r = with_grid(s, |g, _| {
                Ok(g.get_zone_with_bounds_and_type(bounds, type_.as_deref()))
            })?;
            give(s, cf, r)
        },
        "isZoneAbove" => |s, _, cf, n| {
            want_args(n, true, 5)?;
            let (one, two) = (zone_arg(cf, 1)?, zone_arg(cf, 2)?);
            let (x, y, z) = (int_arg(cf, 3)?, int_arg(cf, 4)?, int_arg(cf, 5)?);
            let v = with_grid(s, |g, _| Ok(g.is_zone_above(one, two, x, y, z)))?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

fn zone_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$z:ident| $v:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_zone(s, cf, |$z| $v)?;
                $ret(cf, v)
            }
        };
    }
    Some(match name {
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_zone(s, cf, |z| z.name.clone())?;
            ret_str(cf, v.as_deref())
        },
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_zone(s, cf, |z| z.type_.clone())?;
            ret_str(cf, v.as_deref())
        },
        "getOriginalName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_zone(s, cf, |z| z.original_name.clone())?;
            ret_str(cf, v.as_deref())
        },
        "getX" => get!(ret_int, |z| z.x),
        "getY" => get!(ret_int, |z| z.y),
        "getZ" => get!(ret_int, |z| z.z),
        "getWidth" => get!(ret_int, |z| z.w),
        "getHeight" => get!(ret_int, |z| z.h),
        "isPoint" => get!(ret_bool, |z| z.is_point()),
        "isPolygon" => get!(ret_bool, |z| z.is_polygon()),
        "isPolyline" => get!(ret_bool, |z| z.is_polyline()),
        "isRectangle" => get!(ret_bool, |z| z.is_rectangle()),
        "haveCons" => get!(ret_bool, |z| z.have_construction),
        "getLastActionTimestamp" => get!(ret_int, |z| z.last_action_timestamp),
        "contains" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let v = with_zone(s, cf, |zone| zone.contains(x, y, z))?;
            ret_bool(cf, v)
        },
        "getTotalArea" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_zone(s, cf, |z| z.get_total_area(&mut Clipper::default()))?;
            ret_float(
                cf,
                v.map_err(|e| Fail::Lua(Throwable::runtime(format!("{e:?}"))))?,
            )
        },
        "intersects" => |s, _, cf, n| {
            want_args(n, true, 5)?;
            let [x, y, z, w, h] = five(cf)?;
            let v = with_zone(s, cf, |zone| zone.intersects(x, y, z, w, h))?;
            ret_bool(cf, v)
        },
        "pickRandomLocation" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let to = cf.get(1);
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let v = with_zone(s, cf, |z| {
                let mut rand = client.rand_standard.borrow_mut();
                z.pick_random_location(&mut rand, &mut Clipper::default())
            })?;
            let v = v.map_err(|e| Fail::Lua(Throwable::runtime(format!("{e:?}"))))?;
            let Some(v) = v else {
                return ret(cf, Object::Nil);
            };
            let Object::Userdata(u) = &to else {
                return Err(npe());
            };
            let location = u.as_any().downcast_ref::<LocationObject>();
            location.ok_or_else(npe)?.0.set(v);
            ret(cf, to)
        },
        "setName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with_zone(s, cf, |z| z.name = v)?;
            Ok(0)
        },
        "setOriginalName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with_zone(s, cf, |z| z.original_name = v)?;
            Ok(0)
        },
        "setLastActionTimestamp" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_zone(s, cf, |z| z.last_action_timestamp = v)?;
            Ok(0)
        },
        // `(float) GameTime.instance.getWorldAgeHours() - this.hourLastSeen`
        "getHoursSinceLastSeen" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let hours = super::appliances::world_age_hours(s) as f32;
            let v = with_zone(s, cf, |z| hours - z.hour_last_seen as f32)?;
            ret_float(cf, v)
        },
        "setHaveConstruction" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let have = bool_arg(cf, 1)?;
            with_zone(s, cf, |z| z.have_construction = have)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let at = u.as_any().downcast_ref::<ZoneObject>();
            // shortcut: `false` stays in the session (the scene's file keeps the mark); only debug tools send it
            if let (true, Some(at)) = (have, at.and_then(|z| z.square.get())) {
                super::exposed_doors::request(s, WorldRequest::HaveConstruction { at });
            }
            Ok(0)
        },
        // a server's
        "sendToServer" => |_, _, _, _| Ok(0),
        _ => return None,
    })
}

impl IsoMetaGrid {
    /// zombie.iso.IsoMetaGrid.getZoneAt, with IsoMetaChunk.getZoneAt: from the last zone back, the first preferred one,
    /// else the first found. `before`: only the grid's first zones count.
    pub fn get_zone_at(&mut self, x: i32, y: i32, z: i32, before: usize) -> Option<ZoneRef> {
        let zones = self.get_chunk_data_from_tile(x, y)?.zones().to_vec();
        let mut highest = None;
        for r in zones.into_iter().rev().filter(|r| (r.0 as usize) < before) {
            let zone = &mut self.zones[r.0 as usize];
            if zone.contains(x, y, z) {
                if zone.is_preferred_zone_for_square {
                    return Some(r);
                }
                if highest.is_none() {
                    highest = Some(r);
                }
            }
        }
        highest
    }

    /// zombie.iso.IsoMetaGrid.getZoneWithBoundsAndType
    pub fn get_zone_with_bounds_and_type(
        &mut self,
        [x, y, z, w, h]: [i32; 5],
        type_: Option<&str>,
    ) -> Option<ZoneRef> {
        let zones = self.get_zones_intersecting(x, y, z, w, h);
        zones.into_iter().find(|r| {
            let zone = &self.zones[r.0 as usize];
            let same_type = match (zone.type_.as_deref(), type_) {
                (Some(a), Some(b)) => crate::java::equals_ignore_case(a, b),
                (a, b) => a.unwrap_or("") == b.unwrap_or(""),
            };
            (zone.x, zone.y, zone.z, zone.w, zone.h) == (x, y, z, w, h) && same_type
        })
    }

    /// zombie.iso.IsoMetaGrid.isZoneAbove
    pub fn is_zone_above(
        &mut self,
        zone1: Option<ZoneRef>,
        zone2: Option<ZoneRef>,
        x: i32,
        y: i32,
        z: i32,
    ) -> bool {
        if zone1.is_none() || zone1 == zone2 {
            return false;
        }
        let zones = self.get_zones_at(x, y, z);
        // ArrayList.indexOf: -1 when it is not there
        let index = |z: Option<ZoneRef>| z.and_then(|z| zones.iter().position(|r| *r == z));
        index(zone1) > index(zone2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One cell with three zones over the same place: a preferred one between two that are not.
    fn grid() -> IsoMetaGrid {
        let mut g = IsoMetaGrid::one_cell();
        let mut log = Vec::new();
        for (name, type_, x, w) in [
            ("a", "ZombiesType", 0, 40),
            ("b", "Forest", 8, 16),
            ("c", "ForageZone", 0, 40),
        ] {
            g.register_new_zone(Some(name), Some(type_), x, 0, 0, w, 16, &mut log);
        }
        assert!(log.is_empty(), "{log:?}");
        g
    }

    #[test]
    fn a_preferred_zone_wins_over_a_later_one() {
        let mut g = grid();
        assert_eq!(g.get_zone_at(10, 3, 0, usize::MAX), Some(ZoneRef(1)));
        assert_eq!(g.get_zone_at(30, 3, 0, usize::MAX), Some(ZoneRef(2)));
        // the one registered in play left out
        assert_eq!(g.get_zone_at(30, 3, 0, 2), Some(ZoneRef(0)));
        assert_eq!(g.get_zone_at(50, 3, 0, usize::MAX), None);
        assert_eq!(g.get_zone_at(10, 3, 1, usize::MAX), None);
    }

    #[test]
    fn zones_are_found_by_bounds_and_compared_by_order() {
        let mut g = grid();
        let b = [0, 0, 0, 40, 16];
        assert_eq!(
            g.get_zone_with_bounds_and_type(b, Some("foragezone")),
            Some(ZoneRef(2))
        );
        assert_eq!(g.get_zone_with_bounds_and_type(b, Some("Forest")), None);
        let (a, c) = (Some(ZoneRef(0)), Some(ZoneRef(2)));
        assert!(g.is_zone_above(c, a, 3, 3, 0));
        assert!(!g.is_zone_above(a, c, 3, 3, 0));
        assert!(!g.is_zone_above(a, a, 3, 3, 0));
        // a zone that is not there is below every one that is
        assert!(g.is_zone_above(a, Some(ZoneRef(1)), 3, 3, 0));
        assert!(!g.is_zone_above(None, a, 3, 3, 0));
    }
}
