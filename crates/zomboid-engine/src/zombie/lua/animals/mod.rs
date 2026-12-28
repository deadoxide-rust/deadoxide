//! The live animals of the session (zombie.characters.animals, zombie.iso.areas.DesignationZoneAnimal, IsoHutch,
//! IsoFeedingTrough, IsoButcherHook, IsoAnimalTrack) as the Lua and the host reach them.
//!
//! [`with_live`] lends the animals with everything they act on (`Cx`); a call that comes back into them from a Lua
//! event it raised fails instead of running, which the original allows. Their draws come from a generator of their
//! own, started from the session's one (`Rand` in the original): the ground draws from that one while an animal acts.
pub mod animal;
pub mod avatar;
pub mod corpse;
pub mod data;
pub mod draw;
pub mod egg;
pub mod ground;
pub mod host;
pub mod hutch;
pub mod inventory;
pub mod objects;
pub mod paths;
pub mod player;
pub mod ranch;
pub mod story;
pub mod tracks;
pub mod trailer;
pub mod voices;
pub mod zones;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use self::ground::{text, Items, PlayerCalls, SessionGround, ZoneCopy};
use super::exposed_methods::npe;
use super::exposed_player::{with_tables, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Throwable, Userdata};
use crate::zombie::characters::animals::animal_data::{AnimalEnv, AnimalSandbox};
use crate::zombie::characters::animals::animal_gene::Rand;
use crate::zombie::characters::animals::iso_animal::AnimalDefs;
use crate::zombie::characters::animals::live::anim::AnimalAnimAssets;
use crate::zombie::characters::animals::live::ground::{Cx, Key, Square, Tick};
use crate::zombie::characters::animals::live::{LiveAnimal, LiveAnimals};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
use crate::zombie::core::skinnedmodel::animation::pose::SkeletonPose;

type DeadPose = Option<(Rc<SkeletonPose>, Rc<AnimationClips>)>;

/// What the session keeps of the animals
#[derive(Default)]
pub struct AnimalSession {
    live: RefCell<Option<LiveAnimals>>,
    rand: RefCell<Option<Rand>>,
    pub items: Items,
    /// The Lua value of each animal: one per animal, as Lua compares them by identity
    objects: RefCell<HashMap<Key, Rc<animal::AnimalObject>>>,
    zone_copy: RefCell<Rc<ZoneCopy>>,
    rustling: RefCell<Vec<(Square, usize)>>,
    pub player: Cell<PlayerCalls>,
    /// zombie.iso.IsoButcherHook's fields, by the hook's square
    pub hooks: RefCell<BTreeMap<Square, objects::Hook>>,
    /// The animal of each AnimalInventoryItem Lua asked for, by the item's id
    pub in_items: RefCell<HashMap<i32, inventory::Held>>,
    /// `AnimSets` the host loaded, by `AnimalDefinitions.animset`; None for one that does not load
    pub anim_assets: RefCell<HashMap<String, Option<AnimalAnimAssets>>>,
    /// The pose of a corpse of an `animset`, and the skeleton it is of
    pub dead_poses: RefCell<HashMap<String, DeadPose>>,
    pub tracks: RefCell<tracks::Tracks>,
    pub zone_objects: RefCell<zones::ZoneObjects>,
    /// What failed since the host asked
    pub trouble: RefCell<Vec<String>>,
    /// The sandbox option AnimalEggHatch, as the last tick read it
    pub egg_hatch: Cell<i32>,
    /// Food.lastEggTimeCheck by the egg's id, and the hour the loose eggs were last looked at
    pub egg_checks: RefCell<HashMap<i32, i64>>,
    pub egg_hour: Cell<Option<i64>>,
    /// zombie.vehicles.BaseVehicle.animals, by the vehicle's id
    pub trailers: RefCell<BTreeMap<i32, Vec<Key>>>,
    /// The IsoDeadBody of a dead animal in a hutch
    pub hutch_bodies: RefCell<HashMap<Key, Rc<dyn Userdata>>>,
    /// The corpses the animals know by number
    pub corpse_ids: RefCell<Vec<Weak<MapObjectObject>>>,
    /// The corpse of an item (`getDeadBodyObject`), by the item's id
    pub dead_bodies: RefCell<HashMap<i32, Rc<MapObjectObject>>>,
    pub ranch: RefCell<Option<ranch::RanchDefs>>,
    pub host: host::HostState,
    pub voices: RefCell<voices::AnimalVoices>,
}

/// Whether the square is there (`getCell().getGridSquare(...) != null`)
pub fn is_loaded(s: &JavaStatics, at: Square) -> Result<bool, Fail> {
    with_tables(s, |g, _| {
        use crate::zombie::iso::iso_grid_square::GetSquare;
        Ok(g.get_grid_square(at.0, at.1, at.2).is_some())
    })
}

/// `GameTime.getCalender().getTimeInMillis()`
pub fn now_millis(s: &Rc<JavaStatics>) -> i64 {
    let mut now = 0;
    super::exposed_game_time::with_game_time(s, |g| now = g.calendar_millis());
    now
}

pub fn thrown(e: String) -> Fail {
    Fail::Java(Throwable::runtime(e))
}

fn busy() -> Fail {
    not_ported("a call into the animals from inside one of their own updates")
}

/// The generator of the animals: `new RandAbstract` over the next draws of the session's.
fn make_rand(s: &Rc<JavaStatics>) -> Result<Rand, Fail> {
    let client = super::new_game_player::client(s)?;
    let mut from = client.rand_standard.borrow_mut();
    let mut seed = [0u8; 4];
    for b in &mut seed {
        *b = from.next(256) as u8;
    }
    Ok(RandAbstract::new(CellularAutomatonRng::new(seed)))
}

impl AnimalSession {
    /// The animals' generator from `seed` on, for a run that is compared with the original's
    pub fn seed(&self, seed: [u8; 4]) {
        *self.rand.borrow_mut() = Some(RandAbstract::new(CellularAutomatonRng::new(seed)));
    }
}

/// What zombie.characters.animals.IsoAnimal.save writes of a live animal's Lua value
pub fn saved_bytes(s: &Rc<JavaStatics>, animal: &Object) -> Result<Vec<u8>, String> {
    let Object::Userdata(u) = animal else {
        return Err("not an animal".into());
    };
    let a = u.as_any().downcast_ref::<animal::AnimalObject>();
    let key = a.ok_or("not an animal")?.key;
    let now = now_millis(s);
    let live = s.state.live_animals.live.borrow();
    let a = live.as_ref().and_then(|l| l.get(key));
    let mut w = crate::java_nio::ByteBufferWriter::new();
    a.ok_or("the animal is gone")?
        .animal
        .save(&mut w, true, now);
    Ok(w.bytes().to_vec())
}

/// The clocks, the weather and the sandbox options of this moment.
pub fn tick_of(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<Tick, Fail> {
    let mut v = super::vehicles::Cx { s, t };
    let sandbox = AnimalSandbox {
        stats_modifier: v.sandbox_int("AnimalStatsModifier")?,
        meta_stats_modifier: v.sandbox_int("AnimalMetaStatsModifier")?,
        pregnancy_time: v.sandbox_int("AnimalPregnancyTime")?,
        age_modifier: v.sandbox_int("AnimalAgeModifier")?,
        milk_inc_modifier: v.sandbox_int("AnimalMilkIncModifier")?,
        wool_inc_modifier: v.sandbox_int("AnimalWoolIncModifier")?,
        egg_hatch: v.sandbox_int("AnimalEggHatch")?,
        mating_season: v.sandbox_bool("AnimalMatingSeason")?,
        meta_predator: v.sandbox_bool("AnimalMetaPredator")?,
    };
    let since_apo = v.sandbox_int("TimeSinceApo")?;
    let (multiplier, lock_fps, raining) = (v.multiplier(), v.lock_fps(), v.is_raining()?);
    let world_age_hours = v.world_age_hours();
    let (mut hour, mut month, mut calendar_millis) = (0, 0, 0);
    super::exposed_game_time::with_game_time(s, |g| {
        hour = g.get_hour();
        month = g.month;
        calendar_millis = g.calendar_millis();
    });
    let rain = super::exposed_game_time::with_climate(s, |c| c.get_precipitation_intensity());
    Ok(Tick {
        env: AnimalEnv {
            hour,
            month,
            calendar_millis,
            // GameTime.getWorldAgeDaysSinceBegin
            world_age_days_since_begin: world_age_hours / 24.0 + f64::from((since_apo - 1) * 30),
            multiplier,
            raining,
            sandbox,
        },
        thirty_fps_multiplier: multiplier / 1.6f32,
        world_age_hours,
        rain_intensity: rain.map_err(thrown)?,
        puddles_size: super::loading_host::iso_puddles(s).climate_floats[3].value(),
        lock_fps,
        wall_millis: s.platform.current_time_millis.get(),
    })
}

/// Only the animals' environment, for the methods that read it
pub fn env_of(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<AnimalEnv, Fail> {
    Ok(tick_of(s, t)?.env)
}

/// IsoMetaGrid's animal zones: the copy, taken again when their number changed
fn zone_copy(s: &Rc<JavaStatics>) -> Rc<ZoneCopy> {
    let session = &s.state.live_animals;
    let had = session.zone_copy.borrow().clone();
    // the virtual animals have the grid's zones, and those they made of the paths
    if let Ok(tracks) = session.tracks.try_borrow() {
        if let Some(p) = &tracks.population {
            let z = &p.zones;
            if z.zones.len() == had.zones.len() && z.handler().len() == had.by_id.len() {
                return had;
            }
            let copy = Rc::new(ZoneCopy {
                zones: z.zones.clone(),
                by_id: z.handler().iter().map(|(k, v)| (*k, *v)).collect(),
            });
            *session.zone_copy.borrow_mut() = copy.clone();
            return copy;
        }
    }
    // there is no meta grid outside a game: no zones then
    let new = super::exposed_map_zones::with_grid(s, |grid, _| {
        let same = grid.animal_zones.len() == had.zones.len()
            && grid.animal_zone_handler.len() == had.by_id.len();
        Ok((!same).then(|| ZoneCopy {
            zones: grid.animal_zones.clone(),
            by_id: grid
                .animal_zone_handler
                .iter()
                .map(|(k, v)| (*k, *v))
                .collect(),
        }))
    });
    if let Ok(Some(new)) = new {
        *session.zone_copy.borrow_mut() = Rc::new(new);
    }
    let copy = session.zone_copy.borrow().clone();
    copy
}

/// What Lua wrote in the animals' `modData` tables goes to the animals.
fn store_mod_data(s: &Rc<JavaStatics>, live: &mut LiveAnimals) {
    for (key, o) in s.state.live_animals.objects.borrow().iter() {
        let table = o.mod_data.borrow();
        if let (Some(t), Some(a)) = (table.as_ref(), live.get_mut(*key)) {
            a.animal.mod_data = super::exposed_global_objects::saved_table(t, None);
        }
    }
}

/// Runs `f` with the live animals and what they act on, then carries out what they asked of the world.
pub fn with_live<R>(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    f: impl FnOnce(&mut LiveAnimals, &mut Cx) -> Result<R, String>,
) -> Result<R, Fail> {
    super::exposed_animals::ensure_loaded(s).map_err(thrown)?;
    let tick = tick_of(s, t)?;
    let zones = zone_copy(s);
    let session = &s.state.live_animals;
    let r = {
        let mut rand = session.rand.try_borrow_mut().map_err(|_| busy())?;
        if rand.is_none() {
            *rand = Some(make_rand(s)?);
        }
        let rand = rand.as_mut().ok_or_else(npe)?;
        let mut live = session.live.try_borrow_mut().map_err(|_| busy())?;
        let live = live.get_or_insert_with(|| LiveAnimals::new(tick.wall_millis));
        store_mod_data(s, live);
        let defs = s.state.animals.borrow();
        let (Some(all), Some(genome)) = (&defs.animal_defs, &defs.genome) else {
            return Err(npe());
        };
        let mut ground = SessionGround {
            s,
            t: RefCell::new(&mut *t),
            items: &session.items,
            zones,
            trouble: RefCell::default(),
            rustling: &session.rustling,
            player: &session.player,
        };
        let mut cx = Cx {
            defs: AnimalDefs { defs: all, genome },
            rand,
            tick: &tick,
            ground: &mut ground,
        };
        let r = f(live, &mut cx);
        let trouble = ground.trouble.take();
        session.trouble.borrow_mut().extend(trouble);
        r.map_err(thrown)
    };
    host::carry_out(s, t)?;
    r
}

/// Reads or changes one animal, without the world.
pub fn on_animal<R>(
    s: &Rc<JavaStatics>,
    key: Key,
    f: impl FnOnce(&mut LiveAnimal) -> R,
) -> Result<R, Fail> {
    let mut live = s.state.live_animals.live.try_borrow_mut();
    let live = live.as_mut().map_err(|_| busy())?;
    let animal = live.as_mut().and_then(|l| l.get_mut(key));
    animal.map(f).ok_or_else(npe)
}

/// Reads all the animals, without the world.
pub fn on_all<R>(s: &Rc<JavaStatics>, f: impl FnOnce(&mut LiveAnimals) -> R) -> Result<R, Fail> {
    let mut live = s.state.live_animals.live.try_borrow_mut();
    let live = live.as_mut().map_err(|_| busy())?;
    let now = s.platform.current_time_millis.get();
    Ok(f(live.get_or_insert_with(|| LiveAnimals::new(now))))
}

/// A draw of the animals' generator outside `with_live`
pub fn draw<R>(s: &Rc<JavaStatics>, f: impl FnOnce(&mut Rand) -> R) -> Result<R, Fail> {
    let session = &s.state.live_animals;
    let mut rand = session.rand.try_borrow_mut().map_err(|_| busy())?;
    if rand.is_none() {
        *rand = Some(make_rand(s)?);
    }
    rand.as_mut().map(f).ok_or_else(npe)
}

/// The Lua value of an animal
pub fn object(s: &Rc<JavaStatics>, key: Key) -> Object {
    let mut all = s.state.live_animals.objects.borrow_mut();
    let o = all
        .entry(key)
        .or_insert_with(|| Rc::new(animal::AnimalObject::new(key)));
    Object::Userdata(o.clone())
}

pub fn object_or_nil(s: &Rc<JavaStatics>, key: Option<Key>) -> Object {
    key.map_or(Object::Nil, |k| object(s, k))
}

/// The `modData` of an animal as Lua has it, made by the first getModData
pub fn mod_data(s: &Rc<JavaStatics>, key: Key) -> Result<TableRef, Fail> {
    let Object::Userdata(u) = object(s, key) else {
        return Err(npe());
    };
    let o = u.as_any().downcast_ref::<animal::AnimalObject>();
    let o = o.ok_or_else(npe)?;
    if let Some(t) = &*o.mod_data.borrow() {
        return Ok(t.clone());
    }
    let t = on_animal(s, key, |a| a.animal.mod_data.to_live())?;
    *o.mod_data.borrow_mut() = Some(t.clone());
    Ok(t)
}

pub fn mod_data_get(s: &Rc<JavaStatics>, key: Key, name: &str) -> Result<Object, Fail> {
    KahluaTableImpl::rawget(&mod_data(s, key)?, &Object::str(name)).map_err(Fail::Lua)
}

/// Runs what a Lua call returned; the text of a failure
pub fn failed<R>(s: &Rc<JavaStatics>, r: Result<R, Fail>) -> Option<R> {
    r.map_err(|e| s.state.live_animals.trouble.borrow_mut().push(text(e)))
        .ok()
}

/// The global functions this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    corpse::static_method(class, name)
        .or_else(|| animal::static_method(class, name))
        .or_else(|| zones::static_method(class, name))
        .or_else(|| hutch::static_method(class, name))
        .or_else(|| objects::static_method(class, name))
        .or_else(|| tracks::static_method(class, name))
        .or_else(|| player::static_method(class, name))
}

/// The methods of the animals' classes.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    corpse::instance_method(class, name)
        .or_else(|| animal::instance_method(class, name))
        .or_else(|| data::instance_method(class, name))
        .or_else(|| zones::instance_method(class, name))
        .or_else(|| hutch::instance_method(class, name))
        .or_else(|| objects::instance_method(class, name))
        .or_else(|| tracks::instance_method(class, name))
        .or_else(|| inventory::instance_method(class, name))
        .or_else(|| egg::instance_method(class, name))
        .or_else(|| trailer::instance_method(class, name))
        .or_else(|| player::instance_method(class, name))
}

/// The animals among IsoGridSquare.getMovingObjects
pub fn on_square(s: &Rc<JavaStatics>, at: Square) -> Vec<Object> {
    let keys = on_all(s, |live| {
        let here = live
            .iter()
            .filter(|(_, a)| a.in_world && !a.deleted && a.current == Some(at));
        here.map(|(k, _)| k).collect::<Vec<Key>>()
    });
    let keys = keys.unwrap_or_default();
    keys.into_iter().map(|k| object(s, k)).collect()
}
