//! What `OnClimateManagerInit` handlers reach of zombie.iso.weather.ClimateManager: its colours
//! (zombie.iso.weather.ClimateColorInfo), its WeatherPeriod and the season colours. Same conventions as
//! `exposed_methods`; the manager itself is `exposed_game_time`'s ClimateManagerObject.
use std::rc::{Rc, Weak};

use super::exposed_game_time::{ClimateManagerObject, CLIMATE_MANAGER};
use super::exposed_methods::{bool_arg, float_arg, hash, int_arg, npe, ret, this, ud, want_args};
use super::exposer::{class_named, Fail, Imp};
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::color::Color;
use crate::zombie::iso::weather::climate_color_info::ClimateColorInfo;
use crate::zombie::iso::weather::climate_main_lua::{
    color_mut, manager_getter, period_getter, Target,
};
use crate::zombie::iso::weather::climate_manager::ClimateManager;

const COLOR_INFO: &str = "zombie.iso.weather.ClimateColorInfo";
const WEATHER_PERIOD: &str = "zombie.iso.weather.WeatherPeriod";

/// A ClimateColorInfo (`Some`) or the WeatherPeriod of a ClimateManager.
struct PartObject {
    manager: Weak<dyn Userdata>,
    color: Option<Target>,
}

impl Userdata for PartObject {
    fn class(&self) -> &'static JavaClass {
        class_named(if self.color.is_some() {
            COLOR_INFO
        } else {
            WEATHER_PERIOD
        })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The part `color` of `manager`: the same Lua value each time, as the original's object is.
fn part(manager: &Rc<dyn Userdata>, color: Option<Target>) -> Result<Object, Fail> {
    let object = manager
        .as_any()
        .downcast_ref::<ClimateManagerObject>()
        .ok_or_else(npe)?;
    let mut parts = object.parts.borrow_mut();
    if let Some((_, o)) = parts.iter().find(|(c, _)| *c == color) {
        return Ok(o.clone());
    }
    let made = ud(Rc::new(PartObject {
        manager: Rc::downgrade(manager),
        color,
    }));
    parts.push((color, made.clone()));
    Ok(made)
}

/// Runs `f` on the receiver's ClimateManager and the colour it is (None: the WeatherPeriod).
fn with_part<R>(
    u: &Rc<dyn Userdata>,
    f: impl FnOnce(&mut ClimateManager, Option<Target>) -> R,
) -> Result<R, Fail> {
    let p = u.as_any().downcast_ref::<PartObject>().ok_or_else(npe)?;
    let manager = p.manager.upgrade().ok_or_else(npe)?;
    let object = manager
        .as_any()
        .downcast_ref::<ClimateManagerObject>()
        .ok_or_else(npe)?;
    let r = f(&mut object.manager.borrow_mut(), p.color);
    Ok(r)
}

/// `ClimateManager.getColXxx` / `getFogTintXxx`, by the name the call has.
macro_rules! colour_getter {
    ($name:literal) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = part(
                &this::<ClimateManagerObject>(cf)?,
                Some(manager_getter($name).ok_or_else(npe)?),
            )?;
            ret(cf, o)
        }
    };
}

/// `WeatherPeriod.getCloudColorXxx`
macro_rules! cloud_getter {
    ($name:literal) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<PartObject>(cf)?;
            let p = u.as_any().downcast_ref::<PartObject>().ok_or_else(npe)?;
            let manager = p.manager.upgrade().ok_or_else(npe)?;
            let o = part(&manager, Some(period_getter($name).ok_or_else(npe)?))?;
            ret(cf, o)
        }
    };
}

/// `ClimateManager.setSeasonColorXxx(temperature, season, r, g, b, a, exterior)`: the index checks of the
/// `ClimateColorInfo[3][4]`.
macro_rules! season_setter {
    ($set:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 7)?;
            let (temperature, season) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let [r, g, b, a] = [
                float_arg(cf, 3)?,
                float_arg(cf, 4)?,
                float_arg(cf, 5)?,
                float_arg(cf, 6)?,
            ];
            let exterior = bool_arg(cf, 7)?;
            let (t, s) = (index(temperature, 3)?, index(season, 4)?);
            let u = this::<ClimateManagerObject>(cf)?;
            let object = u
                .as_any()
                .downcast_ref::<ClimateManagerObject>()
                .ok_or_else(npe)?;
            object.manager.borrow_mut().$set(t, s, r, g, b, a, exterior);
            Ok(0)
        }
    };
}

fn index(i: i32, length: usize) -> Result<usize, Fail> {
    usize::try_from(i)
        .ok()
        .filter(|i| *i < length)
        .ok_or_else(|| {
            Fail::Java(Throwable::Java {
                class: "java.lang.ArrayIndexOutOfBoundsException",
                message: Some(format!("Index {i} out of bounds for length {length}")),
            })
        })
}

/// The instance methods this module owns. NOT PORTED: ClimateColorInfo's Color overloads, and the rest of
/// WeatherPeriod.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (CLIMATE_MANAGER, "getColNightNoMoon") => colour_getter!("getColNightNoMoon"),
        (CLIMATE_MANAGER, "getColNightMoon") => colour_getter!("getColNightMoon"),
        (CLIMATE_MANAGER, "getGlobalLight") => colour_getter!("getGlobalLight"),
        (CLIMATE_MANAGER, "getColFog") => colour_getter!("getColFog"),
        (CLIMATE_MANAGER, "getColFogLegacy") => colour_getter!("getColFogLegacy"),
        (CLIMATE_MANAGER, "getColFogNew") => colour_getter!("getColFogNew"),
        (CLIMATE_MANAGER, "getFogTintStorm") => colour_getter!("getFogTintStorm"),
        (CLIMATE_MANAGER, "getFogTintTropical") => colour_getter!("getFogTintTropical"),
        (CLIMATE_MANAGER, "getWeatherPeriod") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = part(&this::<ClimateManagerObject>(cf)?, None)?;
            ret(cf, o)
        },
        (CLIMATE_MANAGER, "setSeasonColorDawn") => season_setter!(set_season_color_dawn),
        (CLIMATE_MANAGER, "setSeasonColorDay") => season_setter!(set_season_color_day),
        (CLIMATE_MANAGER, "setSeasonColorDusk") => season_setter!(set_season_color_dusk),
        (WEATHER_PERIOD, "getCloudColorReddish") => cloud_getter!("getCloudColorReddish"),
        (WEATHER_PERIOD, "getCloudColorGreenish") => cloud_getter!("getCloudColorGreenish"),
        (WEATHER_PERIOD, "getCloudColorBlueish") => cloud_getter!("getCloudColorBlueish"),
        (WEATHER_PERIOD, "getCloudColorPurplish") => cloud_getter!("getCloudColorPurplish"),
        (WEATHER_PERIOD, "getCloudColorTropical") => cloud_getter!("getCloudColorTropical"),
        (WEATHER_PERIOD, "getCloudColorBlizzard") => cloud_getter!("getCloudColorBlizzard"),
        // ClimateColorInfo.getInterior, getExterior. shortcut: a copy, so a change of it is not one of the climate's
        (COLOR_INFO, "getInterior") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            colour(cf, |c| c.interior)
        },
        (COLOR_INFO, "getExterior") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            colour(cf, |c| c.exterior)
        },
        // ClimateColorInfo.setInterior / setExterior(r, g, b, a)
        (COLOR_INFO, "setInterior") => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let [r, g, b, a] = rgba(cf)?;
            with_part(&this::<PartObject>(cf)?, |m, t| {
                if let Some(t) = t {
                    color_mut(m, t).set_interior(r, g, b, a);
                }
            })?;
            Ok(0)
        },
        (COLOR_INFO, "setExterior") => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let [r, g, b, a] = rgba(cf)?;
            with_part(&this::<PartObject>(cf)?, |m, t| {
                if let Some(t) = t {
                    color_mut(m, t).set_exterior(r, g, b, a);
                }
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

fn colour(
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    f: impl FnOnce(&ClimateColorInfo) -> [f32; 4],
) -> super::exposer::Ret {
    let c = with_part(&this::<PartObject>(cf)?, |m, t| {
        t.map(|t| f(color_mut(m, t)))
    })?;
    let [r, g, b, a] = c.ok_or_else(npe)?;
    let color = super::exposed_boot::ColorObject(std::cell::RefCell::new(Color { r, g, b, a }));
    ret(cf, ud(Rc::new(color)))
}

fn rgba(cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef) -> Result<[f32; 4], Fail> {
    Ok([
        float_arg(cf, 1)?,
        float_arg(cf, 2)?,
        float_arg(cf, 3)?,
        float_arg(cf, 4)?,
    ])
}
