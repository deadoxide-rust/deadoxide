//! zombie.GameTime as a Lua value: `GameTime.instance` (the field initialiser `new GameTime()`; nothing replaces it
//! before a game starts), what `getGameTime()` and `GameTime.getInstance()` return, and MainScreenState.getInstance
//! (`instance`: null until MainScreenState.enter). Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{hash, ret, ret_bool, ret_float, ud, want_args, with_this};
use super::exposer::{class_named, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::game_time::GameTime;
use crate::zombie::iso::weather::climate_main_lua::Target;
use crate::zombie::iso::weather::climate_manager::ClimateManager;

const GAME_TIME: &str = "zombie.GameTime";

/// zombie.GameTime as a Lua value.
#[derive(Default)]
pub struct GameTimeObject(
    pub RefCell<GameTime>,
    /// GameTime.table as Lua has it, made from the saved one by the first getModData
    RefCell<Option<crate::se::krka::kahlua::vm::object::TableRef>>,
);

impl Userdata for GameTimeObject {
    fn class(&self) -> &'static JavaClass {
        class_named(GAME_TIME)
    }
    fn java_to_string(&self) -> String {
        format!("{GAME_TIME}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub(super) const CLIMATE_MANAGER: &str = "zombie.iso.weather.ClimateManager";

impl ClimateReading {
    pub const ZERO: ClimateReading = ClimateReading {
        day_light_strength: 0.0,
        night_strength: 0.0,
        precipitation_intensity: 0.0,
        snow_strength: 0.0,
        fog_intensity: 0.0,
        cloud_intensity: 0.0,
        wind_power: 0.0,
        moon_phase: 0,
        moon_float: 0.0,
    };

    pub fn of(m: &crate::zombie::iso::weather::climate_manager::ClimateManager) -> ClimateReading {
        use crate::zombie::iso::weather::climate_manager as cm;
        let f = |id| m.get_climate_float(id).get_final_value();
        ClimateReading {
            day_light_strength: f(cm::FLOAT_DAYLIGHT_STRENGTH),
            night_strength: f(cm::FLOAT_NIGHT_STRENGTH),
            precipitation_intensity: f(cm::FLOAT_PRECIPITATION_INTENSITY),
            snow_strength: m.snow_strength,
            fog_intensity: f(cm::FLOAT_FOG_INTENSITY),
            cloud_intensity: f(cm::FLOAT_CLOUD_INTENSITY),
            wind_power: m.wind_power,
            moon_phase: m.moon.get_current_moon_phase(),
            moon_float: m.moon.get_moon_float(),
        }
    }
}

/// The final values of the world scene's ClimateManager that the Lua reads, as of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClimateReading {
    pub day_light_strength: f32,
    pub night_strength: f32,
    pub precipitation_intensity: f32,
    pub snow_strength: f32,
    pub fog_intensity: f32,
    pub cloud_intensity: f32,
    pub wind_power: f32,
    /// ClimateMoon.currentPhase and currentFloat
    pub moon_phase: i32,
    pub moon_float: f32,
}

/// zombie.iso.weather.ClimateMoon.instance as a Lua value: it reads what the ClimateManager object holds.
pub struct ClimateMoonObject;

const CLIMATE_MOON: &str = "zombie.iso.weather.ClimateMoon";

impl Userdata for ClimateMoonObject {
    fn class(&self) -> &'static JavaClass {
        class_named(CLIMATE_MOON)
    }
    fn java_to_string(&self) -> String {
        format!("{CLIMATE_MOON}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The ClimateMoon getters.
fn moon_method(name: &str) -> Option<Imp> {
    Some(match name {
        // ClimateMoon.getCurrentMoonPhase: `currentPhase`
        "getCurrentMoonPhase" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            super::exposed_methods::ret_int(cf, climate(s).moon_phase)
        },
        // ClimateMoon.getMoonFloat: `currentFloat`
        "getMoonFloat" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, climate(s).moon_float)
        },
        _ => return None,
    })
}

/// The reading `ClimateManager.instance` holds.
fn climate(s: &Rc<JavaStatics>) -> ClimateReading {
    let Object::Userdata(u) = super::exposed_methods::singleton(s, class_named(CLIMATE_MANAGER))
    else {
        return ClimateReading::ZERO;
    };
    u.as_any()
        .downcast_ref::<ClimateManagerObject>()
        .map_or(ClimateReading::ZERO, |c| c.reading.get())
}

/// zombie.iso.weather.ClimateManager.instance as a Lua value: the readings the world scene sets each frame, and the
/// manager itself as the load made it (its colours and forecast; the scene's own one goes on from the save).
#[derive(Default)]
pub struct ClimateManagerObject {
    reading: std::cell::Cell<ClimateReading>,
    pub(super) manager: Rc<RefCell<ClimateManager>>,
    /// `currentDay.season`, one Lua value for as long as the manager lives
    season: std::cell::OnceCell<Object>,
    /// The Lua values of its colours and of its WeatherPeriod (None), made at first use
    pub(super) parts: RefCell<Vec<(Option<Target>, Object)>>,
}

impl ClimateManagerObject {
    /// `currentDay.getSeason()`; None while there is no day
    fn day_season(&self) -> Option<Object> {
        self.manager
            .borrow()
            .current_day
            .as_ref()?
            .season
            .as_ref()?;
        let new = || {
            ud(Rc::new(super::exposed_sprites::DaySeason(
                self.manager.clone(),
            )))
        };
        Some(self.season.get_or_init(new).clone())
    }
}

impl Userdata for ClimateManagerObject {
    fn class(&self) -> &'static JavaClass {
        class_named(CLIMATE_MANAGER)
    }
    fn java_to_string(&self) -> String {
        format!("{CLIMATE_MANAGER}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ClimateManager.instance` takes the world scene's values.
pub fn set_climate(s: &Rc<JavaStatics>, reading: ClimateReading) {
    if let Object::Userdata(u) = super::exposed_methods::singleton(s, class_named(CLIMATE_MANAGER))
    {
        if let Some(c) = u.as_any().downcast_ref::<ClimateManagerObject>() {
            c.reading.set(reading);
        }
    }
}

/// `GameTime.setInstance(new GameTime())`: a new Lua value too, as Lua compares objects by identity.
pub(super) fn new_game_time(s: &JavaStatics) {
    s.set_singleton(GAME_TIME, ud(Rc::new(GameTimeObject::default())));
}

/// A ClimateManager as a new Lua value.
pub(super) fn climate_object(manager: ClimateManager) -> Object {
    ud(Rc::new(ClimateManagerObject {
        reading: std::cell::Cell::new(ClimateReading::of(&manager)),
        manager: Rc::new(RefCell::new(manager)),
        season: Default::default(),
        parts: RefCell::default(),
    }))
}

/// `ClimateManager.setInstance(object)`
pub(super) fn set_climate_instance(s: &JavaStatics, object: Object) {
    s.set_singleton(CLIMATE_MANAGER, object);
}

/// Runs `f` on `ClimateManager.instance`; what the Lua reads of it follows. `Err`: the instance is not one.
pub fn with_climate<R>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut ClimateManager) -> R,
) -> Result<R, String> {
    let instance = super::exposed_methods::singleton(s, class_named(CLIMATE_MANAGER));
    let Object::Userdata(u) = &instance else {
        return Err("no ClimateManager".into());
    };
    let c = u
        .as_any()
        .downcast_ref::<ClimateManagerObject>()
        .ok_or("no ClimateManager")?;
    let mut manager = c.manager.borrow_mut();
    let r = f(&mut manager);
    c.reading.set(ClimateReading::of(&manager));
    Ok(r)
}

/// The ClimateManager getters (NOT PORTED: the wind's angle, the colours and the character temperature).
fn climate_method(name: &str) -> Option<Imp> {
    macro_rules! read {
        ($f:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_this!(cf, ClimateManagerObject, c, c.reading.get().$f);
                ret_float(cf, v)
            }
        };
    }
    Some(match name {
        "getDayLightStrength" => read!(day_light_strength),
        "getNightStrength" => read!(night_strength),
        "getPrecipitationIntensity" => read!(precipitation_intensity),
        "getSnowStrength" => read!(snow_strength),
        "getFogIntensity" => read!(fog_intensity),
        "getCloudIntensity" => read!(cloud_intensity),
        "getWindPower" => read!(wind_power),
        // ClimateManager.getSeason: `currentDay`'s season, else `season` (ErosionMain's) while there is no day yet
        "getSeason" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let day = with_this!(cf, ClimateManagerObject, c, c.day_season());
            ret(cf, day.unwrap_or_else(|| super::exposed_sprites::season(s)))
        },
        // ClimateManager.getSeasonName: of `season`, ErosionMain's
        "getSeasonName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = super::exposed_sprites::with_erosion(s, |m| Ok(m.season.get_season_name()))?;
            ret(cf, Object::str(v))
        },
        _ => return None,
    })
}

/// The singletons this module makes (`GameTime.instance`, `ClimateManager.instance`).
pub fn make_singleton(class: &str) -> Option<Object> {
    match class {
        GAME_TIME => Some(ud(Rc::new(GameTimeObject::default()))),
        CLIMATE_MANAGER => Some(ud(Rc::new(ClimateManagerObject::default()))),
        CLIMATE_MOON => Some(ud(Rc::new(ClimateMoonObject))),
        _ => None,
    }
}

/// zombie.FPSTracking.frameStep: `fpsMultiplier` from the time since the last frame, at most 5 (NOT PORTED: the
/// average frame rate).
pub fn frame_step(s: &Rc<JavaStatics>, delta_time_seconds: f64) {
    if delta_time_seconds > 0.0 {
        let frames = 1.0 / delta_time_seconds;
        with_game_time(s, |g| g.fps_multiplier = ((60.0 / frames) as f32).min(5.0));
    }
}

/// GameTime.load gave `GameTime.instance` this state.
pub(super) fn set_loaded_game_time(s: &Rc<JavaStatics>, loaded: GameTime) {
    if let Object::Userdata(u) = instance(s) {
        if let Some(g) = u.as_any().downcast_ref::<GameTimeObject>() {
            *g.0.borrow_mut() = loaded;
            *g.1.borrow_mut() = None;
        }
    }
}

/// GameTime.instance.setMultiplier; the speed controls' copy follows.
pub(super) fn set_multiplier(s: &Rc<JavaStatics>, multiplier: f32) {
    super::exposed_ui::ui_manager(s)
        .borrow_mut()
        .speed
        .multiplier = multiplier;
    with_game_time(s, |g| g.multiplier = multiplier);
}

/// The speed and GameTime's multiplier of zombie.ui.SpeedControls.SetCurrentGameSpeed.
pub(super) fn set_current_game_speed(s: &Rc<JavaStatics>, speed: i32) {
    let mut frame = 0.0;
    with_game_time(s, |g| {
        g.multiplier = 1.0;
        frame = g.get_multiplier();
    });
    let multiplier = {
        let mut ui = super::exposed_ui::ui_manager(s).borrow_mut();
        ui.speed.set_current_game_speed(speed, frame);
        ui.speed.multiplier
    };
    with_game_time(s, |g| g.multiplier = multiplier);
}

/// `GameTime.instance` as GameTime.save writes it: with the mod data the Lua has.
pub(super) fn game_time_to_save(s: &Rc<JavaStatics>) -> Result<GameTime, String> {
    let Object::Userdata(u) = instance(s) else {
        return Err("no GameTime".into());
    };
    let g = u
        .as_any()
        .downcast_ref::<GameTimeObject>()
        .ok_or("no GameTime")?;
    let mut time = g.0.borrow().clone();
    if let Some(live) = &*g.1.borrow() {
        time.table = Some(super::exposed_global_objects::saved_table(live, None));
    }
    Ok(time)
}

/// Runs `f` on `GameTime.instance`'s state.
pub fn with_game_time(s: &Rc<JavaStatics>, f: impl FnOnce(&mut GameTime)) {
    if let Object::Userdata(u) = instance(s) {
        if let Some(g) = u.as_any().downcast_ref::<GameTimeObject>() {
            f(&mut g.0.borrow_mut());
        }
    }
}

fn instance(s: &Rc<JavaStatics>) -> Object {
    super::exposed_methods::singleton(s, class_named(GAME_TIME))
}

/// The global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.getGameTime: `GameTime.instance`
        "getGameTime" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, instance(s))
        },
        // LuaManager.GlobalObject.getLoosingXpTick: 10 (30000 only with the debug mode's FastLooseXp)
        "getLoosingXpTick" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            super::exposed_methods::ret_int(cf, 10)
        },
        // LuaManager.GlobalObject.getLoosingXpValue: -1 (-100 only with that same debug cheat)
        "getLoosingXpValue" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            super::exposed_methods::ret_int(cf, -1)
        },
        // LuaManager.GlobalObject.getOnlinePlayers: a new empty ArrayList in single player
        "getOnlinePlayers" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            let list = super::exposed_methods::ArrayListObject(RefCell::new(Vec::new()));
            ret(cf, super::exposed_methods::ud(Rc::new(list)))
        },
        // LuaManager.GlobalObject.getClimateManager: `ClimateManager.getInstance()`
        "getClimateManager" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(
                cf,
                super::exposed_methods::singleton(s, class_named(CLIMATE_MANAGER)),
            )
        },
        // LuaManager.GlobalObject.getClimateMoon: `ClimateMoon.getInstance()`
        "getClimateMoon" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(
                cf,
                super::exposed_methods::singleton(s, class_named(CLIMATE_MOON)),
            )
        },
        // LuaManager.GlobalObject.isGamePaused: GameTime.isGamePaused, the speed controls' state
        "isGamePaused" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let p = super::exposed_ui::ui_manager(s)
                .borrow()
                .speed
                .is_game_paused();
            ret(cf, Object::Boolean(p))
        },
        // LuaManager.GlobalObject.setGameSpeed: `UIManager.getSpeedControls().SetCurrentGameSpeed(newSpeed)`, nothing
        // without speed controls
        "setGameSpeed" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let speed = super::exposed_methods::int_arg(cf, 0)?;
            if super::exposed_ui::ui_manager(s).borrow().speed.exists {
                set_current_game_speed(s, speed);
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.iso.objects.RainManager.isRaining: `ClimateManager.getInstance().isRaining()`
        ("zombie.iso.objects.RainManager", "isRaining") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let raining =
                with_climate(s, |c| c.is_raining()).map_err(super::exposed_ui::box_fail)?;
            ret_bool(cf, raining)
        },
        // zombie.GameTime.getInstance: `instance`
        (GAME_TIME, "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, instance(s))
        },
        // zombie.GameTime.isGamePaused: `speedControls != null && getCurrentGameSpeed() == 0`
        (GAME_TIME, "isGamePaused") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let p = super::exposed_ui::ui_manager(s)
                .borrow()
                .speed
                .is_game_paused();
            ret(cf, Object::Boolean(p))
        },
        // zombie.gameStates.MainScreenState.getInstance: `instance`, set at the end of MainScreenState.enter
        ("zombie.gameStates.MainScreenState", "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let o = s.main_screen_state.borrow().clone();
            ret(cf, o)
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == CLIMATE_MANAGER {
        return climate_method(name);
    }
    if class == CLIMATE_MOON {
        return moon_method(name);
    }
    Some(match (class, name) {
        // zombie.GameTime.getMultiplier: not a server or a client, and no IsoPlayer before a game starts, so not the
        // sleeping branch: multiplier, fps multiplier, bias, per-object multiplier and getSlomoMultiplier
        // (DebugOptions' slow motion: 1 with no debug option set) times 0.8 (zombie::game_time)
        (GAME_TIME, "getMultiplier") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let m = with_this!(cf, GameTimeObject, g, g.0.borrow().get_multiplier());
            ret_float(cf, m)
        },
        // GameTime.getWorldAgeHours
        (GAME_TIME, "getWorldAgeHours") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let h = with_this!(cf, GameTimeObject, g, g.0.borrow().get_world_age_hours());
            ret(cf, Object::Number(h))
        },
        // GameTime.getModData. NOT PORTED: what Lua writes there is not saved (GameWindow.save)
        (GAME_TIME, "getModData") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_this!(cf, GameTimeObject, g, {
                let mut live = g.1.borrow_mut();
                let saved = || match &g.0.borrow().table {
                    Some(t) => t.to_live(),
                    None => s.platform.new_table(),
                };
                live.get_or_insert_with(saved).clone()
            });
            ret(cf, Object::Table(t))
        },
        // GameTime.getCalender: `calender` set from the date and the time of day; a new object each call
        (GAME_TIME, "getCalender") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let millis = super::exercise::calendar_millis(s);
            ret(cf, super::exposed_calendar::pz_calendar_at(millis))
        },
        (GAME_TIME, "getYear") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().year);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "getDay") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().day);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "setDay") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().day = v);
            Ok(0)
        },
        (GAME_TIME, "getHelicopterDay1") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().helicopter_day1);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "getHelicopterDay") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().helicopter_day1);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "getHelicopterStartHour") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().helicopter_time1_start);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "getHelicopterEndHour") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().helicopter_time1_end);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "setHelicopterDay") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow_mut().helicopter_day1 = v.max(0)
            );
            Ok(0)
        },
        (GAME_TIME, "setHelicopterStartHour") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow_mut().helicopter_time1_start = v.clamp(0, 24)
            );
            Ok(0)
        },
        (GAME_TIME, "setHelicopterEndHour") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow_mut().helicopter_time1_end = v.clamp(0, 24)
            );
            Ok(0)
        },
        (GAME_TIME, "getNightsSurvived") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().nights_survived);
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "setNightsSurvived") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().nights_survived = v);
            Ok(0)
        },
        (GAME_TIME, "setTimeOfDay") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().time_of_day = v);
            Ok(0)
        },
        (GAME_TIME, "getMonth") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let m = with_this!(cf, GameTimeObject, g, g.0.borrow().month);
            super::exposed_methods::ret_int(cf, m)
        },
        (GAME_TIME, "getHour") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().get_hour());
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "getTimeOfDay") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_this!(cf, GameTimeObject, g, g.0.borrow().time_of_day);
            ret_float(cf, t)
        },
        (GAME_TIME, "getMinutes") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().get_minutes());
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "daysInMonth") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let year = super::exposed_methods::int_arg(cf, 1)?;
            let month = super::exposed_methods::int_arg(cf, 2)?;
            let v = with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow().days_in_month(year, month)
            );
            super::exposed_methods::ret_int(cf, v)
        },
        (GAME_TIME, "getMinutesPerDay") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().minutes_per_day);
            ret_float(cf, v)
        },
        (GAME_TIME, "getAmbientMin") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().ambient_min);
            ret_float(cf, v)
        },
        (GAME_TIME, "getAmbientMax") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, GameTimeObject, g, g.0.borrow().ambient_max);
            ret_float(cf, v)
        },
        (GAME_TIME, "getThirtyFPSMultiplier") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow().get_thirty_fps_multiplier()
            );
            ret_float(cf, v)
        },
        (GAME_TIME, "getRealworldSecondsSinceLastUpdate") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow().get_realworld_seconds_since_last_update()
            );
            ret_float(cf, v)
        },
        (GAME_TIME, "setMonth") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().month = v);
            Ok(0)
        },
        (GAME_TIME, "setYear") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().year = v);
            Ok(0)
        },
        (GAME_TIME, "setDusk") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().dusk = v);
            Ok(0)
        },
        (GAME_TIME, "setDawn") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().dawn = v);
            Ok(0)
        },
        (GAME_TIME, "setMinutesPerDay") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().minutes_per_day = v);
            Ok(0)
        },
        (GAME_TIME, "setViewDistMax") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_this!(cf, GameTimeObject, g, g.0.borrow_mut().view_dist_max = v);
            Ok(0)
        },
        (GAME_TIME, "setAmbientMin") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow_mut().ambient_min = v.clamp(0.0, 1.0)
            );
            Ok(0)
        },
        (GAME_TIME, "setAmbientMax") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_this!(
                cf,
                GameTimeObject,
                g,
                g.0.borrow_mut().ambient_max = v.clamp(0.0, 1.0)
            );
            Ok(0)
        },
        (GAME_TIME, "getTrueMultiplier") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let m = with_this!(cf, GameTimeObject, g, g.0.borrow().get_true_multiplier());
            ret_float(cf, m)
        },
        _ => return None,
    })
}

/// zombie.gameStates.MainScreenState as a Lua value (the state object `MainScreenState.instance` holds; none of its
/// methods is ported).
#[derive(Default)]
pub struct MainScreenStateObject;

impl Userdata for MainScreenStateObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.gameStates.MainScreenState")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.gameStates.MainScreenState@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// GameTime.getInstance().getMonth()
pub(super) fn month(s: &std::rc::Rc<super::exposer::JavaStatics>) -> i32 {
    let g = super::exposed_methods::singleton(s, super::exposer::class_named(GAME_TIME));
    match &g {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<GameTimeObject>()
            .map_or(0, |g| g.0.borrow().month),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::erosion::season::erosion_season::erosion_main_season;

    /// The season Lua holds follows the day of the ClimateManager, whatever ErosionMain's season says.
    #[test]
    fn the_season_of_a_day_that_turns() {
        let mut season = erosion_main_season(3, 1);
        season.set_day(8, 6, 1993);
        let mut manager = ClimateManager::default();
        manager.season.clone_from(&season);
        let object = ClimateManagerObject {
            manager: Rc::new(RefCell::new(manager)),
            ..Default::default()
        };
        assert!(object.day_season().is_none());
        let at = |day, month| {
            object
                .manager
                .borrow_mut()
                .update_day_info(day, month, 1993);
            let Some(Object::Userdata(u)) = object.day_season() else {
                panic!("no season");
            };
            let season = u
                .as_any()
                .downcast_ref::<super::super::exposed_sprites::DaySeason>();
            let read = season
                .expect("the day's")
                .with(|s| Ok((s.get_dawn(), s.get_dusk(), s.is_season(5))));
            (u.clone(), read.unwrap_or_else(|_| panic!("no day")))
        };
        let (first, july) = at(9, 6);
        let (second, next) = at(10, 6);
        let (_, december) = at(25, 11);
        assert!(Rc::ptr_eq(&first, &second));
        // after midsummer each day is shorter, December's are the shortest, and it is winter then
        let long = |v: (f32, f32, bool)| v.1 - v.0;
        assert!(long(next) < long(july), "{july:?} {next:?}");
        assert!(long(december) < long(next) - 3.0, "{december:?}");
        assert_eq!([july.2, december.2], [false, true]);
    }
}
