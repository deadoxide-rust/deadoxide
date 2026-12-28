//! zombie.inventory.types.Food as a fertilized egg: its hours, and what comes out of it.
//!
//! NOT PORTED: eggs inside bags and in containers of the map that this session did not lay (nothing looks for them),
//! and the warmth that ends an egg (Food.update belongs to `appliances`).
use std::rc::Rc;

use super::super::crafting::item_ops::write;
use super::super::exposed_inventory_item::item_arg;
use super::super::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, want_args,
};
use super::super::exposer::{Fail, Imp, JavaStatics};
use super::super::item_place::{
    add_item, container_of, id_of, item_of, loose_item, read_item, remove, values_of,
    write_container,
};
use super::super::{container_items, floor_items, new_game_player, vehicles};
use super::with_live;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::animals::live::ground::{EggHatch, FertileEgg};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::types::food::EggSave;

type Item = Rc<dyn Userdata>;

fn hour(s: &Rc<JavaStatics>) -> i64 {
    let mut hour = 0;
    super::super::exposed_game_time::with_game_time(s, |g| hour = g.get_hour());
    i64::from(hour)
}

/// zombie.inventory.types.Food.setTimeToHatch: the sandbox's part of it
fn time_to_hatch(time: i32, egg_hatch: i32) -> i32 {
    let modifier = match egg_hatch {
        1 => 0.1f32,
        2 => 0.5f32,
        3 => 0.7f32,
        5 => 2.5f32,
        6 => 10.0f32,
        _ => 1.0f32,
    };
    (time as f32 * modifier) as i32
}

fn new_egg() -> EggSave {
    EggSave {
        time_to_hatch: 0,
        fertilized_time: 0,
        animal: String::new(),
        breed: String::new(),
        genome: Vec::new(),
        mother_id: 0,
    }
}

/// The fertilized part of zombie.characters.animals.IsoAnimal.createEgg. The hatching time in `hatch` is the
/// definition's; `ground` has no thread to ask the sandbox options with, so they come from the last tick.
pub fn fertilize(s: &Rc<JavaStatics>, u: &Item, hatch: &FertileEgg) -> Result<(), Fail> {
    let egg_hatch = s.state.live_animals.egg_hatch.get();
    write(u, |i| match &mut i.kind {
        ItemKind::Food(f) => {
            f.base_hunger = hatch.hunger;
            f.hung_change = hatch.hunger;
            f.egg = Some(Box::new(EggSave {
                time_to_hatch: time_to_hatch(hatch.time_to_hatch, egg_hatch),
                fertilized_time: 0,
                animal: hatch.animal.clone(),
                breed: hatch.breed.clone(),
                genome: hatch.genome.values().cloned().collect(),
                mother_id: hatch.mother_id,
            }));
            Ok(())
        }
        // `(Food) CreateItem(eggType)`
        _ => Err(npe()),
    })?
}

/// zombie.inventory.types.Food.setFertilizedTime; an egg nobody fertilized keeps none
pub fn set_fertilized_time(u: &Item, time: i32) -> Result<(), Fail> {
    write(u, |i| {
        if let ItemKind::Food(f) = &mut i.kind {
            if let Some(egg) = &mut f.egg {
                egg.fertilized_time = time;
            }
        }
    })
}

/// The hours of zombie.inventory.types.Food.checkEggHatch: what hatches when they are over
pub fn check(s: &Rc<JavaStatics>, u: &Item) -> Result<Option<EggHatch>, Fail> {
    let id = id_of(u)?;
    let now = hour(s);
    let mut checks = s.state.live_animals.egg_checks.borrow_mut();
    // `lastEggTimeCheck`, a field no save has: 0 at first
    let last = checks.entry(id).or_insert(0);
    // nothing to write in the hours between
    let done = read_item(u, |i| {
        Ok(match &i.kind {
            ItemKind::Food(f) => f.egg.as_ref().is_none_or(|e| {
                e.animal.is_empty() || *last == now && e.fertilized_time < e.time_to_hatch
            }),
            _ => true,
        })
    })?;
    if done {
        return Ok(None);
    }
    let new_hour = *last != now;
    let hatch = write(u, |i| {
        let ItemKind::Food(f) = &mut i.kind else {
            return None;
        };
        let egg = f.egg.as_deref_mut()?;
        if new_hour {
            egg.fertilized_time += 1;
        }
        if egg.fertilized_time < egg.time_to_hatch {
            return None;
        }
        egg.fertilized_time = 0;
        Some(EggHatch {
            animal: egg.animal.clone(),
            breed: egg.breed.clone(),
            genome: egg.genome.clone(),
            mother_id: egg.mother_id,
        })
    })?;
    if hatch.is_none() {
        *last = now;
    }
    Ok(hatch)
}

/// The rest of zombie.inventory.types.Food.checkEggHatch(null): an egg in a container becomes a `Base.Animal` there
/// (one in a trailer too: `inInv` is asked first), one on the ground an animal.
fn hatch_loose(s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Item) -> Result<bool, Fail> {
    let Some(hatch) = check(s, u)? else {
        return Ok(false);
    };
    let c = container_of(item_of(u)?)?;
    let c = match c {
        Some(c) => {
            let ty = write_container(&c, |c| c.r#type.clone())?;
            (!ty.eq_ignore_ascii_case("floor")).then_some(c)
        }
        None => None,
    };
    let on_ground = container_items::world_item(u)?;
    let at = match (&on_ground, &c) {
        (Some(w), _) => w.at,
        (None, Some(_)) => (0, 0, 0),
        (None, None) => return Ok(false),
    };
    let baby = with_live(s, t, |live, cx| live.hatch(&hatch, at, cx))?;
    if let Some(c) = c {
        let item = new_game_player::create_item(s, t, "Base.Animal")?.ok_or_else(npe)?;
        let item = loose_item(item)?;
        super::inventory::set_animal(s, &item, baby)?;
        add_item(s, t, &c, &item)?;
        remove(s, t, &c, u)?;
    } else {
        super::on_all(s, |live| live.add_to_world(baby))?;
        if let Some(w) = on_ground {
            floor_items::transmit_remove(s, t, &w)?;
        }
    }
    Ok(true)
}

/// Food.update of the eggs outside the hutches, once an hour: the ones the player carries and the ones laid here
pub fn tick(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<(), Fail> {
    let session = &s.state.live_animals;
    session
        .egg_hatch
        .set(vehicles::Cx { s, t }.sandbox_int("AnimalEggHatch")?);
    let now = hour(s);
    if session.egg_hour.replace(Some(now)) == Some(now) {
        return Ok(());
    }
    let mut eggs: Vec<Item> = Vec::new();
    let player = s.state.iso_players.borrow().first().cloned().flatten();
    if let Some(Object::Userdata(p)) = player {
        let c: Item = super::super::exposed_doors::as_player(&p)?
            .inventory
            .clone();
        eggs.extend(values_of(&c)?);
    }
    let in_nests: Vec<i64> = super::on_all(s, |live| {
        let nests = live.hutches.values().flat_map(|h| &h.nest_boxes);
        nests.flat_map(|n| n.eggs.iter().copied()).collect()
    })?;
    for (key, u) in session.items.all() {
        if !in_nests.contains(&key) && !eggs.iter().any(|e| Rc::ptr_eq(e, &u)) {
            eggs.push(u);
        }
    }
    for u in eggs {
        let fertilized = read_item(&u, |i| {
            Ok(matches!(&i.kind, ItemKind::Food(f) if f.egg.is_some()))
        });
        // an item that is gone keeps nothing
        if fertilized.unwrap_or(false) {
            hatch_loose(s, t, &u)?;
        }
    }
    Ok(())
}

macro_rules! get {
    ($ret:ident, $other:expr, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let v = read_item(&u, |i| match &i.kind {
                ItemKind::Food(f) => Ok(f.egg.as_deref().map_or($other, $f)),
                _ => Err(npe()),
            })?;
            $ret(cf, v)
        }
    };
}

fn change(u: &Item, f: impl FnOnce(&mut EggSave)) -> Result<i32, Fail> {
    write(u, |i| match &mut i.kind {
        ItemKind::Food(food) => {
            // an egg that is not fertilized saves none of these fields; it has them until then in the original
            if let Some(egg) = food.egg.as_deref_mut() {
                f(egg);
            }
            Ok(0)
        }
        _ => Err(npe()),
    })?
}

/// `ret_str` of a text that may be missing
fn ret_text(
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    v: Option<String>,
) -> Result<i32, Fail> {
    ret_str(cf, v.as_deref())
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.inventory.types.Food" {
        return None;
    }
    Some(match name {
        "isFertilized" => get!(ret_bool, false, |_: &EggSave| true),
        "setFertilized" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            write(&item_arg(cf, 0)?, |i| match &mut i.kind {
                ItemKind::Food(f) => {
                    if !v {
                        f.egg = None;
                    } else if f.egg.is_none() {
                        f.egg = Some(Box::new(new_egg()));
                    }
                    Ok(0)
                }
                _ => Err(npe()),
            })?
        },
        "getAnimalHatch" => get!(ret_text, None, |e: &EggSave| Some(e.animal.clone())),
        "setAnimalHatch" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?.unwrap_or_default();
            change(&item_arg(cf, 0)?, |e| e.animal = v)
        },
        "getAnimalHatchBreed" => get!(ret_text, None, |e: &EggSave| Some(e.breed.clone())),
        "setAnimalHatchBreed" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?.unwrap_or_default();
            change(&item_arg(cf, 0)?, |e| e.breed = v)
        },
        "getTimeToHatch" => get!(ret_int, 0, |e: &EggSave| e.time_to_hatch),
        "setTimeToHatch" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let option = vehicles::Cx { s, t }.sandbox_int("AnimalEggHatch")?;
            let v = time_to_hatch(int_arg(cf, 1)?, option);
            change(&item_arg(cf, 0)?, |e| e.time_to_hatch = v)
        },
        "getFertilizedTime" => get!(ret_int, 0, |e: &EggSave| e.fertilized_time),
        "setFertilizedTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            change(&item_arg(cf, 0)?, |e| e.fertilized_time = v)
        },
        "checkEggHatch" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = item_arg(cf, 0)?;
            let hutch = match cf.get(1) {
                Object::Nil => None,
                _ => Some(super::hutch::arg(s, t, cf, 1)?),
            };
            let Some(sq) = hutch else {
                let hatched = hatch_loose(s, t, &u)?;
                return ret_bool(cf, hatched);
            };
            let hatched = check(s, &u)?;
            if let Some(hatch) = &hatched {
                with_live(s, t, |live, cx| {
                    let baby = live.hatch(hatch, (0, 0, 0), cx)?;
                    live.add_animal_inside(sq, baby, cx)
                })?;
            }
            ret(cf, Object::Boolean(hatched.is_some()))
        },
        _ => return None,
    })
}
