//! zombie.iso.weather.ClimateForecaster, its DayForecast and ForecastValue, and zombie.iso.weather.Temperature's
//! texts: what the weather channel of the radio (`media/lua/server/radio/ISWeatherChannel.lua`) reads. The forecasts
//! themselves are `iso::weather::climate_forecaster`'s. NOT PORTED: DayForecast.getWeatherPeriod and getAirFront.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_core::option_bool;
use super::exposed_game_time::{ClimateManagerObject, CLIMATE_MANAGER};
use super::exposed_methods::{
    float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, this, ud, want_args,
    ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::java::{float_to_string, math_round_f32};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::iso::weather::climate_forecaster::{
    ClimateForecaster, DayForecast, ForecastValue,
};

const FORECASTER: &str = "zombie.iso.weather.ClimateForecaster";
const DAY: &str = "zombie.iso.weather.ClimateForecaster$DayForecast";
const VALUE: &str = "zombie.iso.weather.ClimateForecaster$ForecastValue";
const TEMPERATURE: &str = "zombie.iso.weather.Temperature";

/// The value of a day, by the field that holds it.
type Field = fn(&DayForecast) -> &ForecastValue;

/// What of the ClimateManager's forecaster this is; a day is its place in `ClimateForecaster::days`.
#[derive(Clone, Copy)]
enum What {
    Forecaster,
    Day(usize),
    Value(usize, Field),
}

struct ForecastObject {
    manager: Rc<dyn Userdata>,
    what: What,
}

impl Userdata for ForecastObject {
    fn class(&self) -> &'static JavaClass {
        class_named(match self.what {
            What::Forecaster => FORECASTER,
            What::Day(_) => DAY,
            What::Value(..) => VALUE,
        })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn object(manager: &Rc<dyn Userdata>, what: What) -> Object {
    let manager = manager.clone();
    ud(Rc::new(ForecastObject { manager, what }))
}

/// Runs `f` on the receiver and on its forecaster.
fn with<R>(
    cf: &FrameRef,
    f: impl FnOnce(&ForecastObject, &ClimateForecaster) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let u = this::<ForecastObject>(cf)?;
    let me = u
        .as_any()
        .downcast_ref::<ForecastObject>()
        .ok_or_else(npe)?;
    let manager = me.manager.as_any().downcast_ref::<ClimateManagerObject>();
    let manager = manager.ok_or_else(npe)?.manager.borrow();
    f(me, &manager.climate_forecaster)
}

fn day<R>(cf: &FrameRef, f: impl FnOnce(&DayForecast) -> R) -> Result<R, Fail> {
    with(cf, |me, all| match me.what {
        What::Day(i) => all.days.get(i).map(f).ok_or_else(npe),
        _ => Err(npe()),
    })
}

fn value(cf: &FrameRef, f: fn(&ForecastValue) -> f32) -> Result<f32, Fail> {
    with(cf, |me, all| match me.what {
        What::Value(i, of) => all.days.get(i).map(|d| f(of(d))).ok_or_else(npe),
        _ => Err(npe()),
    })
}

/// A getter of a DayForecast's field.
macro_rules! of_day {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = day(cf, $f)?;
            $ret(cf, v)
        }
    };
}

/// A getter of one of a DayForecast's ForecastValues.
macro_rules! value_of_day {
    ($field:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = with(cf, |me, _| match me.what {
                What::Day(i) => Ok(object(&me.manager, What::Value(i, |d| &d.$field))),
                _ => Err(npe()),
            })?;
            ret(cf, o)
        }
    };
}

/// A getter of a ForecastValue's field.
macro_rules! of_value {
    ($field:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = value(cf, |v| v.$field)?;
            ret_float(cf, v)
        }
    };
}

/// zombie.iso.weather.ClimateManager.getWindAngleString
fn wind_angle_string(angle: f32) -> &'static str {
    const ANGLES: [f32; 9] = [22.5, 67.5, 112.5, 157.5, 202.5, 247.5, 292.5, 337.5, 382.5];
    const NAMES: [&str; 9] = ["SE", "S", "SW", "W", "NW", "N", "NE", "E", "SE"];
    ANGLES
        .iter()
        .position(|a| angle < *a)
        .map_or(NAMES[NAMES.len() - 1], |i| NAMES[i])
}

/// zombie.iso.weather.Temperature.CelsiusToFahrenheit
pub(super) fn celsius_to_fahrenheit(celsius: f32) -> f32 {
    celsius * 1.8 + 32.0
}

pub(super) fn displays_celsius(s: &Rc<JavaStatics>) -> bool {
    option_bool(s, "optionTemperatureDisplayCelsius")
}

fn postfix(celsius: bool) -> &'static str {
    if celsius {
        "°C"
    } else {
        "°F"
    }
}

/// zombie.iso.weather.Temperature.getTemperatureString (its cache of the last text changes nothing)
fn temperature_string(celsius: f32, display_celsius: bool) -> String {
    let v = if display_celsius {
        celsius
    } else {
        celsius_to_fahrenheit(celsius)
    };
    let v = math_round_f32(v * 10.0) as f32 / 10.0;
    format!("{} {}", float_to_string(v), postfix(display_celsius))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (CLIMATE_MANAGER, "getClimateForecaster") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let manager: Rc<dyn Userdata> = this::<ClimateManagerObject>(cf)?;
            ret(cf, object(&manager, What::Forecaster))
        },
        // getForecast() is getForecast(0)
        (FORECASTER, "getForecast") => |_, _, cf, n| {
            let offset = if n == 1 { 0 } else { int_arg(cf, 1)? };
            want_args(n, true, i32::from(n != 1))?;
            let o = with(cf, |me, all| {
                let at = all.index_of_offset(offset);
                Ok(at.map_or(Object::Nil, |i| object(&me.manager, What::Day(i))))
            })?;
            ret(cf, o)
        },
        (FORECASTER, "getForecasts") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let list = with(cf, |me, all| {
                let of = |i: &usize| object(&me.manager, What::Day(*i));
                Ok(all.forecasts.iter().map(of).collect())
            })?;
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(list)))))
        },
        (FORECASTER, "getDaysTillFirstWeather") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |_, all| Ok(all.get_days_till_first_weather()))?;
            ret_int(cf, v)
        },
        (DAY, "getIndexOffset") => of_day!(ret_int, |d| d.index_offset),
        (DAY, "getTemperature") => value_of_day!(temperature),
        (DAY, "getHumidity") => value_of_day!(humidity),
        (DAY, "getWindDirection") => value_of_day!(wind_direction),
        (DAY, "getWindPower") => value_of_day!(wind_power),
        (DAY, "getCloudiness") => value_of_day!(cloudiness),
        (DAY, "isWeatherStarts") => of_day!(ret_bool, |d| d.weather_starts),
        (DAY, "getWeatherStartTime") => of_day!(ret_float, |d| d.weather_start_time),
        (DAY, "getWeatherEndTime") => of_day!(ret_float, |d| d.weather_end_time),
        (DAY, "isChanceOnSnow") => of_day!(ret_bool, |d| d.chance_on_snow),
        (DAY, "getAirFrontString") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = day(cf, |d| d.air_front_string)?;
            ret_str(cf, Some(v))
        },
        (DAY, "isHasFog") => of_day!(ret_bool, |d| d.has_fog),
        (DAY, "getWeatherOverlap") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = with(cf, |me, all| match me.what {
                What::Day(i) => {
                    let over = all.days.get(i).ok_or_else(npe)?.weather_overlap;
                    Ok(over.map_or(Object::Nil, |i| object(&me.manager, What::Day(i))))
                }
                _ => Err(npe()),
            })?;
            ret(cf, o)
        },
        (DAY, "getMeanWindAngleString") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = day(cf, |d| wind_angle_string(d.wind_direction.total_mean))?;
            ret_str(cf, Some(v))
        },
        (DAY, "getFogStrength") => of_day!(ret_float, |d| d.fog_strength),
        (DAY, "getFogDuration") => of_day!(ret_float, |d| d.fog_duration),
        (DAY, "isHasHeavyRain") => of_day!(ret_bool, |d| d.has_heavy_rain),
        (DAY, "isHasStorm") => of_day!(ret_bool, |d| d.has_storm),
        (DAY, "isHasTropicalStorm") => of_day!(ret_bool, |d| d.has_tropical_storm),
        (DAY, "isHasBlizzard") => of_day!(ret_bool, |d| d.has_blizzard),
        (DAY, "getDawn") => of_day!(ret_float, |d| d.dawn),
        (DAY, "getDusk") => of_day!(ret_float, |d| d.dusk),
        (DAY, "getDayLightHours") => of_day!(ret_float, |d| d.day_light_hours),
        (VALUE, "getDayMin") => of_value!(day_min),
        (VALUE, "getDayMax") => of_value!(day_max),
        (VALUE, "getDayMean") => of_value!(day_mean),
        (VALUE, "getNightMin") => of_value!(night_min),
        (VALUE, "getNightMax") => of_value!(night_max),
        (VALUE, "getNightMean") => of_value!(night_mean),
        (VALUE, "getTotalMin") => of_value!(total_min),
        (VALUE, "getTotalMax") => of_value!(total_max),
        (VALUE, "getTotalMean") => of_value!(total_mean),
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (CLIMATE_MANAGER, "getWindAngleString") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = wind_angle_string(float_arg(cf, 0)?);
            ret_str(cf, Some(v))
        },
        (CLIMATE_MANAGER, "ToKph") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = float_arg(cf, 0)? * 120.0;
            ret_float(cf, v)
        },
        (CLIMATE_MANAGER, "ToMph") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = float_arg(cf, 0)? * 74.5645;
            ret_float(cf, v)
        },
        (TEMPERATURE, "getCelsiusPostfix") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_str(cf, Some(postfix(true)))
        },
        (TEMPERATURE, "getFahrenheitPostfix") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_str(cf, Some(postfix(false)))
        },
        (TEMPERATURE, "getTemperaturePostfix") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let v = postfix(displays_celsius(s));
            ret_str(cf, Some(v))
        },
        (TEMPERATURE, "getTemperatureString") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = temperature_string(float_arg(cf, 0)?, displays_celsius(s));
            ret_str(cf, Some(&v))
        },
        (TEMPERATURE, "CelsiusToFahrenheit") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = celsius_to_fahrenheit(float_arg(cf, 0)?);
            ret_float(cf, v)
        },
        _ => return None,
    })
}
