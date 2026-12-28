//! What the player, a container and a square answer about the animals: zombie.characters.IsoPlayer's lists of led and
//! lured animals, the milk and water containers of zombie.inventory.ItemContainer, the floor of a square.
//!
//! The lists are the animals whose own field names the player, in the order the animals came into the world and not
//! in the one they were lured or tied in.
use std::rc::Rc;

use super::super::exposed_inventory_item::item_arg;
use super::super::exposed_methods::{
    bool_arg, npe, ret, ret_bool, ret_float, string_arg, ud, want_args, ArrayListObject,
};
use super::super::exposed_player::{player_receiver, square_xyz};
use super::super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::super::fluid_container::live_of;
use super::super::item_place::{hand, values_of};
use super::super::vehicles;
use super::super::world_object::call;
use super::animal::{self, PLAYER};
use super::objects::{ground_item, list};
use super::{object, object_or_nil, on_all, on_animal, with_live};
use crate::java::equals_ignore_case;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::animals::live::ground::{Key, Square, ZoneObject};
use crate::zombie::characters::animals::live::LiveAnimal;
use crate::zombie::iso::iso_directions::IsoDirections;

const PLAYER_CLASS: &str = "zombie.characters.IsoPlayer";
const CONTAINER: &str = "zombie.inventory.ItemContainer";
const SQUARE: &str = "zombie.iso.IsoGridSquare";
const DEAD_BODY: &str = "zombie.iso.objects.IsoDeadBody";
const HOOK: &str = "zombie.iso.IsoButcherHook";

type Item = Rc<dyn Userdata>;

fn keys(s: &Rc<JavaStatics>, f: impl Fn(&LiveAnimal) -> bool) -> Result<Vec<Key>, Fail> {
    on_all(s, |live| {
        let of = live.iter().filter(|(_, a)| f(a));
        of.map(|(k, _)| k).collect()
    })
}

/// `IsoPlayer.luredAnimals`
fn lured(s: &Rc<JavaStatics>) -> Result<Vec<Key>, Fail> {
    keys(s, |a| a.lured_by == Some(PLAYER))
}

/// `IsoPlayer.attachedAnimals`
fn attached(s: &Rc<JavaStatics>) -> Result<Vec<Key>, Fail> {
    keys(s, |a| a.attached_player == Some(PLAYER))
}

fn give(s: &Rc<JavaStatics>, cf: &FrameRef, all: Vec<Key>) -> Ret {
    ret(cf, list(all.into_iter().map(|k| object(s, k)).collect()))
}

/// zombie.iso.IsoGridSquare.getAnimals
fn animals_at(s: &Rc<JavaStatics>, at: Square) -> Result<Vec<Key>, Fail> {
    keys(s, |a| a.in_world && !a.deleted && a.current == Some(at))
}

fn set_luring(s: &Rc<JavaStatics>, luring: bool) {
    let player = &s.state.live_animals.player;
    let mut calls = player.get();
    calls.luring = luring;
    player.set(calls);
}

/// zombie.characters.IsoPlayer.lureAnimal
fn lure_animal(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    player: &Item,
    at: Square,
    item: &Item,
) -> Result<(), Fail> {
    let in_zone = on_all(s, |live| {
        let zone = live.zone_at(at);
        zone.and_then(|z| live.zone(z).map(|z| z.animals.clone()))
    })?;
    for id in in_zone.unwrap_or_default() {
        animal::lure(s, t, id, player, item)?;
    }
    for x in at.0 - 10..at.0 + 10 {
        for y in at.1 - 10..at.1 + 10 {
            for id in animals_at(s, (x, y, at.2))? {
                animal::lure(s, t, id, player, item)?;
            }
        }
    }
    Ok(())
}

/// zombie.characters.IsoPlayer.stopLuringAnimals: the walk by index over a list `cancelLuring` takes from, so every
/// second animal stays in it until its own update finds the player luring no more
fn stop_luring(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    eat: bool,
) -> Result<(), Fail> {
    let owner = player_receiver(cf)?;
    let Some(item) = hand(&owner, true)? else {
        return Ok(());
    };
    set_luring(s, false);
    let mut i = 0;
    while let Some(&id) = lured(s)?.get(i) {
        let food = s.state.live_animals.items.key(&item)?;
        with_live(s, t, |live, cx| {
            if eat {
                live.eat_from_lured(id, PLAYER, Some(food), cx)?;
            }
            live.cancel_luring(id, cx);
            Ok(())
        })?;
        i += 1;
    }
    Ok(())
}

/// zombie.characters.IsoPlayer.getUseableAnimal
fn useable_animal(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<Option<Key>, Fail> {
    let p = player_receiver(cf)?;
    let Some(here) = p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z)) else {
        return Ok(None);
    };
    let mut animals = Vec::new();
    for x in here.0 - 2..here.0 + 2 {
        for y in here.1 - 2..here.1 + 2 {
            animals.extend(animals_at(s, (x, y, here.2))?);
        }
    }
    let dir = IsoDirections::from_index(p.player.borrow().character.moving.dir);
    let looking = (here.0 + dir.dx(), here.1 + dir.dy());
    let mut closest_dist = 99.0f32;
    let mut closest = None;
    for id in animals {
        let Some(at) = on_animal(s, id, |a| a.current)? else {
            continue;
        };
        // DistToProper
        let (dx, dy) = ((looking.0 - at.0) as f32, (looking.1 - at.1) as f32);
        let dist = f64::from(dx * dx + dy * dy).sqrt() as f32;
        if dist < closest_dist {
            closest = Some(id);
            closest_dist = dist;
        }
    }
    Ok(closest)
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getAttachedAnimals" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            give(s, cf, attached(s)?)
        },
        "hasAttachedAnimals" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, !attached(s)?.is_empty())
        },
        // the animal's own field says it is led (`setAttachedPlayer`), so the list has nothing to add or drop
        "addAttachedAnimal" | "removeAttachedAnimal" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            animal::arg(cf, 1)?;
            Ok(0)
        },
        "removeAllAttachedAnimals" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            for id in attached(s)? {
                on_all(s, |live| live.set_attached_player(id, None))?;
            }
            Ok(0)
        },
        "getLuredAnimals" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            give(s, cf, lured(s)?)
        },
        "lureAnimal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let at = {
                let p = player_receiver(cf)?;
                let at = p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z));
                at.ok_or_else(npe)?
            };
            let (Object::Userdata(player), Object::Userdata(item)) = (cf.get(0), cf.get(1)) else {
                return Err(npe());
            };
            lure_animal(s, t, &player, at, &item)?;
            Ok(0)
        },
        "setIsLuringAnimals" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            set_luring(s, bool_arg(cf, 1)?);
            Ok(0)
        },
        "stopLuringAnimals" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            stop_luring(s, t, cf, bool_arg(cf, 1)?)?;
            Ok(0)
        },
        "getUseableAnimal" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = useable_animal(s, cf)?;
            ret(cf, object_or_nil(s, id))
        },
        "isAnimalCheat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        // PLACEHOLDER: IsoGameCharacter.addBlood, the blood on the skin and the clothes, puts none; an error would
        // stop the butchering that asks for it
        "addBlood" => |s, t, cf, n| {
            want_args(n, true, 4)?;
            player_receiver(cf)?;
            vehicles::Cx { s, t }.trigger("OnClothingUpdated", &[cf.get(0)])?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.inventory.InventoryItem.isAvailableFluidContainer
fn available(s: &Rc<JavaStatics>, item: &Item, kind: Option<&str>) -> Result<bool, Fail> {
    let Some(c) = live_of(s, item)? else {
        return Ok(false);
    };
    Ok(c.is_empty()
        || kind.filter(|k| !k.is_empty()).is_some_and(|k| {
            c.primary_name()
                .is_some_and(|name| equals_ignore_case(name, k))
        }))
}

fn all_available(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<Vec<Item>, Fail> {
    let Object::Userdata(c) = cf.get(0) else {
        return Err(npe());
    };
    let kind = string_arg(cf, 1)?;
    let mut all = Vec::new();
    for item in values_of(&c)? {
        if available(s, &item, kind.as_deref())? {
            all.push(item);
        }
    }
    Ok(all)
}

/// The items of the container whose fluid is mostly one of `fluids`, each with its fluid
fn sources(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    fluids: &[&str],
) -> Result<Vec<(Item, String)>, Fail> {
    let Object::Userdata(c) = cf.get(0) else {
        return Err(npe());
    };
    let mut all = Vec::new();
    for item in values_of(&c)? {
        let Some(live) = live_of(s, &item)?.filter(|c| !c.is_empty()) else {
            continue;
        };
        let name = live.primary_name().ok_or_else(npe)?;
        if fluids.contains(&name) {
            let name = name.to_string();
            all.push((item, name));
        }
    }
    Ok(all)
}

/// zombie.inventory.ItemContainer.getAllWaterFluidSources
fn water(s: &Rc<JavaStatics>, cf: &FrameRef, tainted: bool) -> Result<Vec<(Item, String)>, Fail> {
    let all = ["Water", "CarbonatedWater", "TaintedWater"];
    sources(s, cf, if tainted { &all } else { &all[..2] })
}

fn items(all: Vec<(Item, String)>) -> Object {
    list(all.into_iter().map(|(u, _)| Object::Userdata(u)).collect())
}

fn first(all: Vec<(Item, String)>) -> Object {
    let u = all.into_iter().next();
    u.map_or(Object::Nil, |(u, _)| Object::Userdata(u))
}

fn container_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getAvailableFluidContainer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let all = all_available(s, cf)?;
            ret(cf, list(all.into_iter().map(Object::Userdata).collect()))
        },
        "getFirstAvailableFluidContainer" | "getFirstFluidContainer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = all_available(s, cf)?.into_iter().next();
            ret(cf, u.map_or(Object::Nil, Object::Userdata))
        },
        "containsAvailableFluidContainer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            ret_bool(cf, !all_available(s, cf)?.is_empty())
        },
        "getAvailableFluidContainersCapacity" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let mut volume = 0.0f32;
            for item in all_available(s, cf)? {
                volume += super::super::fluid_container::free_capacity(s, &item)?;
            }
            ret_float(cf, volume)
        },
        "getAllWaterFluidSources" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let all = water(s, cf, bool_arg(cf, 1)?)?;
            ret(cf, items(all))
        },
        // getFirstWaterFluidSources(includeTainted[, taintedPriority])
        "getFirstWaterFluidSources" => |s, _, cf, n| {
            let tainted_priority = match n {
                3 => bool_arg(cf, 2)?,
                _ => {
                    want_args(n, true, 1)?;
                    false
                }
            };
            let mut all = water(s, cf, bool_arg(cf, 1)?)?;
            if tainted_priority {
                if let Some(i) = all.iter().position(|(_, name)| name == "TaintedWater") {
                    all.swap(0, i);
                }
            }
            ret(cf, first(all))
        },
        "getAllCleaningFluidSources" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = sources(s, cf, &["Bleach", "CleaningLiquid"])?;
            ret(cf, items(all))
        },
        "getFirstCleaningFluidSources" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = sources(s, cf, &["Bleach", "CleaningLiquid"])?;
            ret(cf, first(all))
        },
        _ => return None,
    })
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getAnimals" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            give(s, cf, animals_at(s, at)?)
        },
        "checkHaveGrass" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, super::ground::have_grass(s, square_xyz(cf)?)?)
        },
        "checkHaveDung" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            square_xyz(cf)?;
            let all = call(s, t, SQUARE, "getWorldObjects", &[cf.get(0)])?;
            let Object::Userdata(all) = all else {
                return Err(npe());
            };
            let all = all.as_any().downcast_ref::<ArrayListObject>();
            let all = all.ok_or_else(npe)?.0.borrow().clone();
            for o in all {
                let Object::Userdata(o) = o else {
                    return Err(npe());
                };
                let item = ground_item(s, &o, &s.state.live_animals.items)?;
                if matches!(item, Some(ZoneObject::Item { dung: true, .. })) {
                    return ret_bool(cf, true);
                }
            }
            ret_bool(cf, false)
        },
        _ => return None,
    })
}

/// The methods of an animal only its butchering asks for
fn animal_method(name: &str) -> Option<Imp> {
    Some(match name {
        "shouldBeSkeleton" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, animal::arg(cf, 0)?, |a| a.animal.should_be_skeleton)?;
            ret_bool(cf, v)
        },
        "getAdef" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let kind = on_animal(s, animal::arg(cf, 0)?, |a| a.animal.kind.clone())?;
            let defs = s.state.animals.borrow();
            let defs = defs.animal_defs.as_ref().ok_or_else(npe)?;
            let def = kind.and_then(|k| defs.get(&k).cloned());
            ret(cf, def.map_or(Object::Nil, ud))
        },
        "getCorpseSize" => |s, _, cf, n| corpse_number(s, cf, n, true),
        "getCorpseLength" => |s, _, cf, n| corpse_number(s, cf, n, false),
        // onDeath_ShouldDoSplatterAndSounds: the sound of the death (NOT PORTED: the blood on the ground of a weapon)
        "doDeathSplatterAndSounds" => |s, t, cf, n| {
            want_args(n, true, 3)?;
            let args = [cf.get(0), Object::str("death")];
            call(s, t, animal::ANIMAL, "playBreedSound", &args)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn corpse_number(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, size: bool) -> Ret {
    want_args(n, true, 0)?;
    let kind = on_animal(s, animal::arg(cf, 0)?, |a| a.animal.kind.clone())?;
    let defs = s.state.animals.borrow();
    let defs = defs.animal_defs.as_ref().ok_or_else(npe)?;
    let def = kind.and_then(|k| defs.get(&k)).ok_or_else(npe)?;
    let v = if size {
        def.corpse_size
    } else {
        def.corpse_length
    };
    ret_float(cf, v)
}

/// zombie.characters.animals.AnimalGene.checkGeneticDisorder(animal)
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if (class, name)
        != (
            "zombie.characters.animals.AnimalGene",
            "checkGeneticDisorder",
        )
    {
        return None;
    }
    Some(|s, _, cf, n| {
        use crate::zombie::characters::animals::animal_gene::check_genetic_disorder;
        want_args(n, false, 1)?;
        on_animal(s, animal::arg(cf, 0)?, |a| {
            let a = &mut a.animal;
            check_genetic_disorder(&a.full_genome, &mut a.genetic_disorder);
        })?;
        Ok(0)
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match (class, name) {
        (PLAYER_CLASS, _) => player_method(name),
        (CONTAINER, "getAnimalInventoryItem") => Some(|s, t, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(c) = cf.get(0) else {
                return Err(npe());
            };
            let id = on_animal(s, animal::arg(cf, 1)?, |a| a.animal.animal_id)?;
            let item = super::inventory::find_item(s, t, &c, id)?;
            ret(cf, item.map_or(Object::Nil, Object::Userdata))
        }),
        (CONTAINER, _) => container_method(name),
        (SQUARE, _) => square_method(name),
        (animal::ANIMAL, _) => animal_method(name),
        // PLACEHOLDER: the frames a corpse is hidden or drawn anew while it moves between the hook and the ground
        (DEAD_BODY, "setDoRender" | "setInvalidateNextRender") => Some(|_, _, cf, n| {
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            Ok(0)
        }),
        // resetModel and resetModelNextFrame: the client reads the animal's look every frame
        (HOOK, "updateAnimalModel") => Some(|s, t, cf, n| {
            want_args(n, true, 0)?;
            let me = cf.get(0);
            let animal = call(s, t, HOOK, "getAnimal", std::slice::from_ref(&me))?;
            if matches!(animal, Object::Nil) {
                return Err(npe());
            }
            call(s, t, HOOK, "reattachAnimal", &[me, animal])?;
            Ok(0)
        }),
        // GameEntity.sendSyncEntity: only a server or a client sends
        (_, "sendSyncEntity") if class.starts_with("zombie.inventory.") => Some(|_, _, cf, n| {
            want_args(n, true, 1)?;
            item_arg(cf, 0)?;
            Ok(0)
        }),
        _ => None,
    }
}
