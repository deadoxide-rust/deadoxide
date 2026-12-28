//! The animals of the world stories: `new IsoAnimal(...)` on a square, and RVSAnimalTrailerOnRoad.spawnAnimals.
//!
//! A square that is not loaded gives no animal here; the original makes one outside the world.
use std::rc::Rc;

use super::super::exposer::{Fail, JavaStatics};
use super::super::item_place::{add_item, write_container};
use super::super::new_game_player::add_item_type;
use super::super::vehicles::vehicle::VehicleObject;
use super::{egg, on_animal, trailer, with_live};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Userdata;
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::{Cx, Key, Square};
use crate::zombie::characters::animals::live::LiveAnimals;
use crate::zombie::randomized_world::vehicle_story_bodies::AnimalState;

/// `new IsoAnimal(cell, x, y, z, type, breed)`, addToWorld, randomizeAge
fn put(
    live: &mut LiveAnimals,
    cx: &mut Cx,
    at: Square,
    kind: &str,
    breed: &str,
) -> Result<Key, String> {
    let env = cx.tick.env;
    let key = live.insert(IsoAnimal::new_of_breed(
        at,
        kind,
        Some(breed),
        cx.defs,
        &env,
        cx.rand,
    )?);
    live.add_to_world(key);
    if let Some(a) = live.get_mut(key) {
        a.current = cx.ground.loaded(at).then_some(at);
        a.animal.randomize_age(&env, cx.rand)?;
    }
    Ok(key)
}

/// An animal of a story. A dead one becomes a corpse at its next update.
pub fn add(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    at: Square,
    kind: &str,
    breed: &str,
    state: AnimalState,
) -> Result<(), Fail> {
    with_live(s, t, |live, cx| {
        let key = put(live, cx, at, kind, breed)?;
        let Some(a) = live.get_mut(key) else {
            return Ok(());
        };
        match state {
            AnimalState::Live => {}
            AnimalState::Herd => {
                if cx.rand.next_bool(2) {
                    a.animal.state_event_delay_timer = 0.0;
                }
            }
            AnimalState::Dead => a.animal.set_health(0.0),
            AnimalState::Escaped => {
                if cx.rand.next_bool(3) {
                    a.animal.state_event_delay_timer = 0.0;
                }
            }
            AnimalState::Stressed => a.animal.stress_level = 100.0,
            AnimalState::Tied(tree) => live.set_attached_tree(key, Some(tree)),
        }
        Ok(())
    })
}

/// RVSAnimalTrailerOnRoad.getAnimalType: male, female, minNbOfAnimals, maxNbOfAnimals
const TYPES: [(&str, &str, i32, i32); 6] = [
    ("bull", "cow", 1, 2),
    ("ram", "ewe", 2, 4),
    ("boar", "sow", 2, 4),
    ("cockerel", "hen", 3, 10),
    ("gobblers", "turkeyhen", 3, 6),
    ("rabdoe", "rabbuck", 3, 10),
];
/// getFoodType: type, min, max
const FOODS: [(&str, i32, i32); 3] = [
    ("Base.AnimalFeedBag", 2, 5),
    ("Base.HayTuft", 15, 50),
    ("Base.GrassTuft", 15, 50),
];

/// RVSAnimalTrailerOnRoad.getRandomSquare: the last square tried when none is free
fn random_square((x, y, z): Square, cx: &mut Cx) -> Option<Square> {
    let mut found = None;
    for _ in 0..20 {
        let at = (
            cx.rand.next_range(x - 5, x + 5),
            cx.rand.next_range(y - 5, y + 5),
            z,
        );
        found = cx.ground.loaded(at).then_some(at);
        if found.is_some() && cx.ground.is_free(at, false) {
            return found;
        }
    }
    found
}

/// RVSAnimalTrailerOnRoad.randomizeAnimal; `placed`: addToWorld and randomizeAge are done
fn randomize(
    live: &mut LiveAnimals,
    cx: &mut Cx,
    key: Key,
    male: Option<Key>,
    placed: bool,
) -> Result<(), String> {
    let env = cx.tick.env;
    let Some(a) = live.get_mut(key) else {
        return Ok(());
    };
    if !placed {
        a.animal.randomize_age(&env, cx.rand)?;
    }
    a.animal.set_wild(false, cx.rand);
    let health = cx.rand.next_float(0.5, 1.0);
    a.animal.set_health(health);
    a.animal.stress_level = cx.rand.next_float(30.0, 70.0);
    let pregnant = cx.rand.next_bool(5)
        && a.animal.female
        && male.is_some()
        && a.animal.get_days_survived() >= a.animal.get_min_age_for_baby();
    if pregnant {
        live.fertilize(key, male, true, cx)?;
        let times = (cx.rand.next_range(20, 60), cx.rand.next_range(20, 60));
        if let Some(a) = live.get_mut(key) {
            a.animal.data.pregnant_time = times.0;
            a.animal.data.fertilized_time = times.1;
        }
    }
    Ok(())
}

/// The animals beside the crash: all of them, and the females
fn beside(
    live: &mut LiveAnimals,
    cx: &mut Cx,
    square: Square,
) -> Result<(Vec<Key>, Vec<Key>), String> {
    let (male_type, female_type, min, max) =
        TYPES[cx.rand.next_range(0, TYPES.len() as i32) as usize];
    let mut nb = cx.rand.next_range(min, max);
    let mut breed = String::new();
    let (mut all, mut females) = (Vec::new(), Vec::new());
    let mut male = None;
    let breed_of = |live: &LiveAnimals, key: Key| {
        let name = live.get(key).and_then(|a| a.animal.data.breed.name.clone());
        name.unwrap_or_default()
    };
    if let Some(at) = random_square(square, cx) {
        let key = put(live, cx, at, male_type, "")?;
        randomize(live, cx, key, None, true)?;
        male = Some(key);
        all.push(key);
        breed = breed_of(live, key);
        nb -= 1;
    }
    let mut i = 0;
    while i < nb {
        i += 1;
        let Some(at) = random_square(square, cx) else {
            continue;
        };
        let key = put(live, cx, at, female_type, &breed)?;
        randomize(live, cx, key, male, true)?;
        all.push(key);
        breed = breed_of(live, key);
        females.push(key);
        let grown = live
            .get(key)
            .is_some_and(|a| a.animal.get_days_survived() >= a.animal.get_min_age_for_baby());
        if grown && cx.rand.next_bool(6) {
            if let Some(baby) = live.add_baby(key, cx)? {
                randomize(live, cx, baby, None, false)?;
                all.push(baby);
            }
            nb -= 1;
        }
    }
    Ok((all, females))
}

/// RVSAnimalTrailerOnRoad.spawnAnimals
pub fn trailer_animals(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    square: Square,
    v: Option<&VehicleObject>,
) -> Result<(), Fail> {
    let (all, females) = with_live(s, t, |live, cx| beside(live, cx, square))?;
    let Some(v) = v else { return Ok(()) };
    let opened = with_live(s, t, |_, cx| Ok(cx.rand.next_bool(3)))?;
    if opened {
        let door = v.part("TrunkDoorOpened");
        if let Some(door) = door.and_then(|p| p.door.borrow().clone()) {
            door.open.set(true);
        }
    }
    for key in all {
        let loose = opened
            && (with_live(s, t, |_, cx| Ok(cx.rand.next(100) <= 30))? || !fits(s, t, v, key)?);
        if !loose {
            trailer::add(s, t, v, key)?;
        } else if with_live(s, t, |_, cx| Ok(cx.rand.next_bool(10)))? {
            on_animal(s, key, |a| a.animal.set_health(0.0))?;
        }
    }
    let container = |part: &str| {
        let c = v.part(part).and_then(|p| p.get_item_container());
        c.map(|c| c as Rc<dyn Userdata>)
    };
    if let Some(c) = container("TrailerAnimalFood") {
        let (food, n) = with_live(s, t, |_, cx| {
            let f = FOODS[cx.rand.next_range(0, FOODS.len() as i32) as usize];
            Ok((f.0, cx.rand.next_range(f.1, f.2)))
        })?;
        for _ in 0..n {
            add_item_type(s, t, &c, food)?;
        }
    }
    let Some(first) = females.first() else {
        return Ok(());
    };
    let lays = on_animal(s, *first, |a| {
        let egg = a.animal.adef.egg_type.as_deref();
        egg.is_some_and(|e| !e.is_empty())
    })?;
    let Some(c) = container("TrailerAnimalEggs").filter(|_| lays) else {
        return Ok(());
    };
    for _ in 0..with_live(s, t, |_, cx| Ok(cx.rand.next_range(3, 10)))? {
        let (egg, time) = with_live(s, t, |live, cx| {
            let female = females[cx.rand.next_range(0, females.len() as i32) as usize];
            let egg = live.create_egg(female, cx)?;
            Ok((egg, cx.rand.next_range(2, 20)))
        })?;
        let Some(egg) = egg.and_then(|e| s.state.live_animals.items.get(e)) else {
            continue;
        };
        egg::set_fertilized_time(&egg, time)?;
        add_item(s, t, &c, &egg)?;
    }
    write_container(&c, |c| c.draw_clean = false)?;
    Ok(())
}

/// zombie.vehicles.BaseVehicle.canAddAnimalInTrailer
fn fits(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
    key: Key,
) -> Result<bool, Fail> {
    let size = on_animal(s, key, |a| a.animal.get_animal_trailer_size())?;
    Ok(v.need_script()?.animal_trailer_size >= trailer::total_size(s, t, v)? + size)
}
