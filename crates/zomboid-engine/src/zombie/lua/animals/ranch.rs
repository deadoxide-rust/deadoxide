//! zombie.randomizedWorld.randomizedRanch: the farm animals a "Ranch" zone gets when its chunks load the first time.
//!
//! NOT PORTED: `Zone.hourLastSeen` of a save's own `map_zone.bin` (the world scene's file): a ranch that has a
//! designation zone of its very place is taken as seen. One whose zone the player removed fills again after a load.
use std::rc::Rc;

use super::super::exposed_map_zones::with_grid;
use super::super::exposed_methods::{npe, translator_get_text};
use super::super::exposer::{Fail, JavaStatics};
use super::super::vehicles;
use super::{animal, thrown, with_live};
use crate::java;
use crate::java_formatter::FormatArg;

use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};
use crate::zombie::characters::animals::animal_gene::Rand;
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::Cx;
use crate::zombie::characters::animals::live::zones::ZoneId;
use crate::zombie::characters::animals::live::LiveAnimals;
use crate::zombie::iso::iso_meta_grid::ZoneRef;
use crate::zombie::iso::zones::zone::Zone;
use crate::zombie::vehicles::clipper::Clipper;

/// zombie.randomizedWorld.randomizedRanch.RanchZoneDefinitions
#[derive(Clone, Debug, Default)]
struct RanchDef {
    chance: i32,
    female_type: Option<String>,
    male_type: Option<String>,
    min_female_nb: i32,
    max_female_nb: i32,
    min_male_nb: i32,
    max_male_nb: i32,
    forced_breed: Option<String>,
    chance_for_baby: i32,
    global_name: Option<String>,
    possible_def: Vec<RanchDef>,
    male_chance: i32,
}

/// RanchZoneDefinitions' statics
#[derive(Default)]
pub struct RanchDefs {
    defs: java::JavaHashMap<Vec<RanchDef>>,
    total_chance: i32,
}

fn table_of(o: &Object) -> Result<&TableRef, Fail> {
    match o {
        Object::Table(t) => Ok(t),
        _ => Err(npe()),
    }
}

/// `Float.valueOf(valueStr).intValue()`
fn number(v: &str) -> Result<i32, Fail> {
    let v = v.trim_end_matches(['f', 'F', 'd', 'D']).parse::<f32>();
    let v = v.map_err(|e| thrown(format!("java.lang.NumberFormatException: {e}")))?;
    Ok(v as i32)
}

/// zombie.randomizedWorld.randomizedRanch.RanchZoneDefinitions.loadDefinitions
fn load_definitions(s: &Rc<JavaStatics>) -> Result<RanchDefs, Fail> {
    let mut all = RanchDefs::default();
    let definitions = KahluaTableImpl::rawget_table(&s.env()?, "RanchZoneDefinitions");
    let Some(definitions) = definitions.map_err(Fail::Lua)? else {
        return Ok(all);
    };
    let animals = KahluaTableImpl::rawget_table(&definitions, "type").map_err(Fail::Lua)?;
    for (_, row) in KahluaTableImpl::iterate_snapshot(&animals.ok_or_else(npe)?) {
        let mut def = RanchDef::default();
        let mut kind = None;
        for (key, value) in KahluaTableImpl::iterate_snapshot(table_of(&row)?) {
            let text = value.java_to_string();
            let text = java::trim(&text);
            match java::to_lower_case(&key.java_to_string()).as_str() {
                "type" => kind = Some(text.to_string()),
                "chance" => {
                    def.chance = number(text)?;
                    all.total_chance = all.total_chance.wrapping_add(def.chance);
                }
                "minfemalenb" => def.min_female_nb = number(text)?,
                "malechance" => def.male_chance = number(text)?,
                "globalname" => def.global_name = Some(text.to_string()),
                "maxfemalenb" => def.max_female_nb = number(text)?,
                "minmalenb" => def.min_male_nb = number(text)?,
                "maxmalenb" => def.max_male_nb = number(text)?,
                "chanceforbaby" => def.chance_for_baby = number(text)?,
                "forcedbreed" => def.forced_breed = Some(text.to_string()),
                "femaletype" => def.female_type = Some(text.to_string()),
                "maletype" => def.male_type = Some(text.to_string()),
                "possibledef" => {
                    // loadPossibleDef: of the definitions read before this one
                    def.possible_def = Vec::new();
                    for (_, name) in KahluaTableImpl::iterate_snapshot(table_of(&value)?) {
                        let name = name.java_to_string();
                        if let Some(l) = all.defs.get(java::trim(&name)) {
                            def.possible_def.extend(l.iter().cloned());
                        }
                    }
                }
                _ => {}
            }
        }
        // a row without a type has the null key, which no zone asks for
        let kind = kind.unwrap_or_default();
        let mut there = all.defs.get(&kind).cloned().unwrap_or_default();
        there.push(def);
        all.defs.put(kind, there);
    }
    Ok(all)
}

/// The walk every choice shares: the first whose chance reaches the draw
fn pick(defs: &[RanchDef], rand: i32, index: &mut i32) -> Option<RanchDef> {
    for def in defs {
        if def.chance + *index >= rand {
            return Some(def.clone());
        }
        *index += def.chance;
    }
    None
}

impl RanchDefs {
    /// zombie.randomizedWorld.randomizedRanch.RandomizedRanchBase.getRandomDef
    fn get_random_def(&self, kind: Option<&str>, rand: &mut Rand) -> Option<RanchDef> {
        let drawn = rand.next(self.total_chance);
        let mut index = 0;
        if let Some(kind) = kind.filter(|k| !k.is_empty()) {
            let possible = self.defs.get(kind)?;
            let total = possible.iter().fold(0i32, |t, d| t.wrapping_add(d.chance));
            let drawn = rand.next(total);
            return pick(possible, drawn, &mut index);
        }
        self.defs
            .values()
            .find_map(|possible| pick(possible, drawn, &mut index))
    }
}

/// zombie.randomizedWorld.randomizedRanch.RandomizedRanchBase.getDefInPossibleDefList
fn get_def_in_possible_def_list(possible: &[RanchDef], rand: &mut Rand) -> Option<RanchDef> {
    let total = possible.iter().fold(0i32, |t, d| t.wrapping_add(d.chance));
    let drawn = rand.next(total);
    pick(possible, drawn, &mut 0)
}

/// zombie.iso.zones.Zone.getRandomFreeSquareInZone
fn random_free_square(zone: &mut Zone, cx: &mut Cx) -> Result<Option<(i32, i32, i32)>, String> {
    let mut clipper = Clipper::default();
    for _ in 0..100 {
        let at = zone.pick_random_location(cx.rand, &mut clipper);
        let Some([x, y, z]) = at.map_err(|e| format!("{e:?}"))? else {
            return Ok(None);
        };
        if cx.ground.loaded((x, y, z)) && cx.ground.is_free((x, y, z), true) {
            return Ok(Some((x, y, z)));
        }
    }
    Ok(None)
}

/// `new IsoAnimal(cell, x, y, z, type, breed)`, `setWild(false)` of a female, `addToWorld`, `randomizeAge`
fn put_animal(
    live: &mut LiveAnimals,
    cx: &mut Cx,
    at: (i32, i32, i32),
    kind: &str,
    breed: Option<&str>,
    female: bool,
) -> Result<u32, String> {
    let env = cx.tick.env;
    let mut a = IsoAnimal::new_of_breed(at, kind, breed, cx.defs, &env, cx.rand)?;
    if female {
        a.set_wild(false, cx.rand);
    }
    let key = live.insert(a);
    live.add_to_world(key);
    if let Some(a) = live.get_mut(key) {
        a.current = cx.ground.loaded(at).then_some(at);
        a.animal.randomize_age(&env, cx.rand)?;
    }
    Ok(key)
}

/// The dead of a world older than 60 days: `Rand.NextBool(Math.max(0, days - worldAge))`
fn found_dead(days: i32, cx: &mut Cx) -> bool {
    let age = cx.tick.env.world_age_days_since_begin;
    age > 60.0 && cx.rand.next_bool(0.max(days.wrapping_sub(age as i32)))
}

/// zombie.randomizedWorld.randomizedRanch.RandomizedRanchBase.randomizeRanch: the `globalName` of the definition it
/// filled the zone with, for the zone's name
fn randomize_ranch(
    defs: &RanchDefs,
    zone: &mut Zone,
    live: &mut LiveAnimals,
    cx: &mut Cx,
) -> Result<Option<String>, String> {
    let Some(mut chosen) = defs.get_random_def(zone.name.as_deref(), cx.rand) else {
        return Ok(None);
    };
    if !chosen.possible_def.is_empty() {
        let def = get_def_in_possible_def_list(&chosen.possible_def, cx.rand);
        chosen = def.ok_or("java.lang.NullPointerException: choosenDef")?;
    }
    let def_of = |kind: &Option<String>| kind.as_deref().and_then(|k| cx.defs.get_def(k));
    let (Some(female), Some(male)) = (def_of(&chosen.female_type), def_of(&chosen.male_type))
    else {
        return Ok(None);
    };
    let names =
        |def: &crate::zombie::characters::animals::animal_definitions::AnimalDefinitions| {
            let all = def.breeds.iter().map(|b| b.name.clone());
            all.collect::<Vec<Option<String>>>()
        };
    let (female_breeds, male_breeds) = (names(&female), names(&male));
    let female_type = chosen.female_type.clone().unwrap_or_default();
    let male_type = chosen.male_type.clone().unwrap_or_default();
    let forced = chosen.forced_breed.clone().filter(|b| !b.is_empty());
    let mut breed = forced.filter(|b| female.get_breed_by_name(b).is_some());
    let random_breed = breed.is_none();

    let female_nb = cx
        .rand
        .next_range(chosen.min_female_nb, chosen.max_female_nb + 1);
    let mut male_nb = cx
        .rand
        .next_range(chosen.min_male_nb, chosen.max_male_nb + 1);
    if cx.rand.next(100) > chosen.male_chance {
        male_nb = 0;
    }
    for _ in 0..female_nb {
        if random_breed {
            breed =
                female_breeds[cx.rand.next_range(0, female_breeds.len() as i32) as usize].clone();
        }
        // without a free square the rest of the zone stays as it is, its name too
        let Some((x, y, _)) = random_free_square(zone, cx)? else {
            return Ok(None);
        };
        let at = (x, y, zone.z);
        let key = put_animal(live, cx, at, &female_type, breed.as_deref(), true)?;
        let can_have_baby = live.get(key).is_some_and(|a| a.animal.can_have_baby());
        let mut baby = None;
        if can_have_baby && cx.rand.next(100) <= chosen.chance_for_baby {
            baby = live.add_baby(key, cx)?;
            let env = cx.tick.env;
            if let Some(b) = baby.and_then(|b| live.get_mut(b)) {
                b.animal.set_wild(false, cx.rand);
            }
            if let Some(a) = live.get_mut(key).filter(|a| a.animal.adef.can_be_milked) {
                let milk = cx.rand.next_float(5.0, a.animal.get_max_milk());
                a.animal.set_milk_quantity(&env, milk, cx.rand);
            }
            if let Some(b) = baby.and_then(|b| live.get_mut(b)) {
                b.animal.randomize_age(&env, cx.rand)?;
            }
        }
        if found_dead(190, cx) {
            for dead in [Some(key), baby].into_iter().flatten() {
                if let Some(a) = live.get_mut(dead) {
                    a.animal.set_health(0.0);
                }
            }
        }
    }
    for _ in 0..male_nb {
        if random_breed {
            breed = male_breeds[cx.rand.next_range(0, male_breeds.len() as i32) as usize].clone();
        }
        let x = cx.rand.next_range(zone.x, zone.x + zone.w);
        let y = cx.rand.next_range(zone.y, zone.y + zone.h);
        let key = put_animal(
            live,
            cx,
            (x, y, zone.z),
            &male_type,
            breed.as_deref(),
            false,
        )?;
        if found_dead(250, cx) {
            if let Some(a) = live.get_mut(key) {
                a.animal.set_health(0.0);
            }
        }
    }
    Ok(Some(chosen.global_name.unwrap_or_else(|| "null".into())))
}

/// The draw of zombie.randomizedWorld.randomizedRanch.RandomizedRanchBase.doRandomRanch
fn chance_of(option: i32) -> Option<i32> {
    match option {
        1 => None,
        2 => Some(7),
        4 => Some(20),
        5 => Some(55),
        6 => Some(85),
        7 => Some(120),
        _ => Some(6),
    }
}

/// zombie.randomizedWorld.randomizedRanch.RandomizedRanchBase.checkRanchStory
fn check_ranch_story(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    r: ZoneRef,
    option: i32,
) -> Result<(), Fail> {
    let zone = with_grid(s, |g, _| Ok(g.zones.get(r.0 as usize).cloned()))?;
    let Some(mut zone) = zone else { return Ok(()) };
    if zone.type_.as_deref() != Some("Ranch") || zone.hour_last_seen != 0 {
        return Ok(());
    }
    let defs = &s.state.live_animals.ranch;
    if defs.borrow().is_none() {
        *defs.borrow_mut() = Some(load_definitions(s)?);
    }
    let defs = defs.borrow();
    let defs = defs.as_ref().ok_or_else(npe)?;
    let from = (zone.x, zone.y);
    let to = (zone.x + zone.w, zone.y + zone.h);
    let filled = with_live(s, t, |live, cx| {
        let far = (to.0 - 1, to.1 - 1, zone.z);
        if !cx.ground.loaded((from.0, from.1, zone.z)) || !cx.ground.loaded(far) {
            return Ok(None);
        }
        let known = |z: &crate::zombie::characters::animals::live::zones::DesignationZoneAnimal| {
            (z.x, z.y, z.z, z.w, z.h) == (from.0, from.1, zone.z, zone.w, zone.h)
        };
        if live.zones.iter().any(|z| known(z) && z.hour_last_seen > 0) {
            return Ok(Some((None, 1)));
        }
        let id: ZoneId = live.add_zone("Ranch", from, zone.z, to, cx)?;
        for other in live.all_d_zones(Vec::new(), id, None) {
            let seen = live.zone(other).map(|z| (z.hour_last_seen, z.name.clone()));
            if let (Some((hour, name)), Some(z)) = (seen.filter(|s| s.0 > 0), live.zone_mut(id)) {
                z.name = name;
                z.hour_last_seen = hour;
            }
        }
        let mut seen = 1;
        let mut name = None;
        if live.zone(id).is_some_and(|z| z.hour_last_seen == 0) {
            // doRandomRanch
            seen += 1;
            if let Some(chance) = chance_of(option) {
                if cx.rand.next(100) < chance {
                    name = randomize_ranch(defs, &mut zone, live, cx)?;
                }
            }
        }
        if let Some(z) = live.zone_mut(id) {
            z.hour_last_seen += 1;
        }
        let name = name.map(|n| (id, n, cx.rand.next(10000)));
        Ok(Some((name, seen)))
    })?;
    let Some((name, seen)) = filled else {
        return Ok(());
    };
    with_grid(s, |g, _| {
        if let Some(z) = g.zones.get_mut(r.0 as usize) {
            z.hour_last_seen += seen;
        }
        Ok(())
    })?;
    if let Some((id, name, number)) = name {
        let kind = animal::get_text(s, &format!("IGUI_AnimalType_Global_{name}"))?;
        let args = [FormatArg::Str(kind), FormatArg::Str(number.to_string())];
        let text = translator_get_text(s, "UI_Ranch", &args)?;
        super::on_all(s, |live| {
            if let Some(z) = live.zone_mut(id) {
                z.name = text;
            }
        })?;
    }
    Ok(())
}

/// zombie.iso.IsoChunk.AddRanchAnimals of the chunks that came in
pub fn add_ranch_animals(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    chunks: &[(i32, i32)],
) -> Result<(), Fail> {
    let mut zones: Vec<ZoneRef> = Vec::new();
    with_grid(s, |g, _| {
        for (x, y) in chunks {
            let of_chunk = g.get_chunk_data(*x, *y);
            let of_chunk = of_chunk.map_or_else(Vec::new, |c| c.zones().to_vec());
            for r in of_chunk {
                let z = g.zones.get(r.0 as usize);
                let ranch =
                    z.is_some_and(|z| z.type_.as_deref() == Some("Ranch") && z.hour_last_seen == 0);
                if ranch && !zones.contains(&r) {
                    zones.push(r);
                }
            }
        }
        Ok(())
    })?;
    if zones.is_empty() {
        return Ok(());
    }
    let option = vehicles::Cx { s, t }.sandbox_int("AnimalRanchChance")?;
    for r in zones {
        check_ranch_story(s, t, r, option)?;
    }
    Ok(())
}
