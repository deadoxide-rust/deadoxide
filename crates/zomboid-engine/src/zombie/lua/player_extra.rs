//! The methods of zombie.characters.IsoPlayer (and of its XP, BodyDamage and Nutrition) that only a few scripts call:
//! the doors around the player, what was read, muscle strain, dirt and patches on the clothes, a controller's actions.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::exposed_character::{owner, NUTRITION};
use super::exposed_doors::{set_forward, square_or_nil};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    want_args,
};
use super::exposed_player::{has_trait, object, player_receiver, with_tables, IsoPlayerObject};
use super::exposed_world::enum_arg;
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::item_place::not_ported;
use super::new_game_player::{perk_arg, perk_level, shared};
use super::object_state::method;
use super::trees::add_strain;
use super::vehicles::Cx;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const PLAYER: &str = "zombie.characters.IsoPlayer";
const DIRECTIONS: &str = "zombie.iso.IsoDirections";
const BODY: &str = "zombie.characters.BodyDamage.BodyDamage";
const XP: &str = "zombie.characters.IsoGameCharacter$XP";

/// Fields of the one player that only scripts write and read.
#[derive(Default)]
pub struct PlayerExtra {
    /// IsoGameCharacter.isReading
    reading: Cell<bool>,
    /// IsoGameCharacter.autoWalk
    pub(super) auto_walk: Cell<bool>,
    /// IsoGameCharacter.sitOnFurnitureDirection
    pub(super) sit_direction: RefCell<Option<Object>>,
    /// SeatingManager.getTotalDeferredMovement of the nodes SitOnFurnitureFront, Left and Right
    pub(super) seat_steps: Cell<Option<[[f32; 2]; 3]>>,
    /// SmashWindowState.VEHICLE_PART, until the blow
    pub(super) smashing: RefCell<Option<Rc<super::vehicles::part::VehiclePartObject>>>,
    /// GrappledThrownIntoContainerState.TARGET_CONTAINER, until the corpse is in it
    pub(super) corpse_container: RefCell<Option<Held>>,
    /// how many blows on car windows the scene's player told of
    pub(super) car_blows: Cell<u32>,
}

pub(super) fn direction_arg(cf: &FrameRef, i: i32) -> Result<Option<D>, Fail> {
    let o = enum_arg(cf, i, DIRECTIONS, "IsoDirections")?;
    let o = o
        .as_ref()
        .and_then(|u| u.as_any().downcast_ref::<JavaEnum>());
    Ok(o.map(|e| D::from_index(e.ordinal)))
}

// ---- the doors around the player ----

/// The first of `at`'s special objects, in order, that passes
fn special(
    s: &Js,
    at: (i32, i32, i32),
    pick: impl Fn(&IsoObject, &super::world_init_host::ChunkTables) -> bool,
) -> Result<Option<usize>, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(q.and_then(|q| {
            let mut all = q.objects.iter().enumerate();
            all.find(|(_, o)| o.special && pick(o, t)).map(|(i, _)| i)
        }))
    })
}

/// zombie.iso.IsoGridSquare.getOpenDoor
fn open_door(s: &Js, at: (i32, i32, i32), dir: D) -> Result<Option<usize>, Fail> {
    special(s, at, |o, t| {
        super::world_click::edge_of(o, t, false) == Some((dir, true))
            // `thumpable.open` alone: a window that is open counts, a plain one has no edge
            && matches!(o.kind, ObjectKind::IsoDoor(_) | ObjectKind::IsoThumpable(_))
    })
}

/// zombie.iso.IsoGridSquare.getDoorOrWindowOrWindowFrame(dir, ignoreOpen): from the last object to the first
fn door_or_window(
    s: &Js,
    at: (i32, i32, i32),
    dir: D,
    ignore_open: bool,
) -> Result<Option<usize>, Fail> {
    let north = |n: bool| dir == if n { D::N } else { D::W };
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(q.and_then(|q| {
            q.objects.iter().rposition(|o| match &o.kind {
                ObjectKind::IsoDoor(_) | ObjectKind::IsoThumpable(_) => {
                    super::world_click::edge_of(o, t, ignore_open).map(|e| e.0) == Some(dir)
                }
                ObjectKind::IsoWindow(w) => north(w.north),
                ObjectKind::IsoWindowFrame { north: n } => north(*n),
                _ => false,
            })
        }))
    })
}

/// zombie.iso.IsoGridSquare.getDoor(facing): isEdgeElement(obj, NORTH_SOUTH or EAST_WEST) of a door
fn door(s: &Js, at: (i32, i32, i32), north: bool) -> Result<Option<usize>, Fail> {
    special(s, at, |o, _| match &o.kind {
        ObjectKind::IsoDoor(d) => d.north == north,
        ObjectKind::IsoThumpable(h) => h.is_door && h.north == north,
        _ => false,
    })
}

/// zombie.characters.IsoPlayer.getContextDoorOrWindowOrWindowFrame
fn context_door(s: &Js, t: &mut KahluaThread, p: &IsoPlayerObject, dir: D) -> Result<Object, Fail> {
    let Some(q) = p.current.borrow().clone() else {
        return Ok(Object::Nil);
    };
    let at = (q.x, q.y, q.z);
    let object = |at, i| super::exposed_doors::object_at(s, at, Some(i));
    if let Some(i) = open_door(s, at, dir)? {
        return object(at, i);
    }
    let there = (at.0 + dir.dx(), at.1 + dir.dy(), at.2);
    let adjacent = {
        let there = Some(there).filter(|&(x, y, z)| {
            with_tables(s, |g, _| Ok(g.get_grid_square(x, y, z).is_some())).unwrap_or(false)
        });
        square_or_nil(s, there)
    };
    let me: Held = q;
    let blocked = match (&adjacent, dir) {
        (Object::Nil, _) => true,
        (o, D::N | D::W | D::S | D::E) => {
            let b = method(s, t, &me, "isBlockedTo", std::slice::from_ref(o))?;
            matches!(b, Object::Boolean(true))
        }
        _ => true,
    };
    match dir {
        D::N | D::W => {
            if let Some(i) = door_or_window(s, at, dir, true)? {
                return object(at, i);
            }
            if let Some(i) = door(s, at, dir == D::N)? {
                return object(at, i);
            }
            if !blocked {
                let back = if dir == D::N { D::S } else { D::E };
                if let Some(i) = open_door(s, there, back)? {
                    return object(there, i);
                }
            }
        }
        D::S | D::E if !adjacent.is_nil() => {
            let edge = if dir == D::S { D::N } else { D::W };
            if let Some(i) = door_or_window(s, there, edge, blocked)? {
                return object(there, i);
            }
            if let Some(i) = door(s, there, dir == D::S)? {
                return object(there, i);
            }
        }
        _ => {}
    }
    Ok(Object::Nil)
}

// ---- the body ----

/// `addStiffness(part, painfactor * 2.5 * MuscleStrainFactor)` of each part
fn strain(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32, parts: &[usize]) -> Ret {
    want_args(n, true, 1)?;
    let p = player_receiver(cf)?;
    let pain = float_arg(cf, 1)?;
    let factor = Cx { s, t }.sandbox_double("MuscleStrainFactor")?;
    add_strain(&p, parts, pain, factor);
    Ok(0)
}

/// zombie.characters.IsoGameCharacter.exert
fn exert(p: &IsoPlayerObject, mut v: f32) {
    if has_trait(p, &["base:jogger"]) {
        v *= 0.9;
    }
    let stats = &mut p.player.borrow_mut().character.stats;
    stats.remove(CharacterStat::Endurance, v);
}

/// zombie.characters.IsoGameCharacter.exertForForcing
fn exert_for_forcing(s: &Js, t: &mut KahluaThread, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    const BY_LEVEL: [f32; 11] = [
        0.011, 0.01, 0.009, 0.008, 0.007, 0.006, 0.005, 0.004, 0.003, 0.0025, 0.002,
    ];
    let level = usize::try_from(perk_level(p, "Fitness")).ok();
    exert(
        p,
        level
            .and_then(|l| BY_LEVEL.get(l))
            .copied()
            .unwrap_or(0.012),
    );
    let Some(held) = super::item_place::hand(p, true)? else {
        return Ok(());
    };
    let weapon = super::item_place::read_item(&held, |i| {
        use crate::zombie::inventory::inventory_item::ItemKind;
        Ok(matches!(i.kind, ItemKind::Weapon(_)))
    })?;
    if !weapon {
        return Ok(());
    }
    if !has_trait(p, &["base:burglar"]) || super::crafting::item_ops::next(s, 100)? < 50 {
        let me: Held = p.clone();
        let args = [Object::Userdata(held)];
        method(s, t, &me, "addCombatMuscleStrain", &args)?;
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.getBaseForceOpenChance
fn base_force_open_chance(p: &IsoPlayerObject) -> i32 {
    match perk_level(p, "Strength") {
        2 | 3 => 4,
        4 | 5 => 6,
        6 | 7 => 10,
        8..=10 => 20,
        _ => 1,
    }
}

/// zombie.characters.IsoGameCharacter.modifyTraitXPBoost(CharacterTrait, isRemovingTrait)
fn modify_xp_boost(s: &Js, p: &IsoPlayerObject, cf: &FrameRef) -> Result<(), Fail> {
    let boosts = super::exposed_definitions::trait_xp_boosts(s, &cf.get(1))?;
    let removing = bool_arg(cf, 2)?;
    let player = &mut *p.player.borrow_mut();
    let desc = player.character.descriptor.as_mut().ok_or_else(npe)?;
    for (perk, level) in boosts {
        let add = if removing { -level } else { level };
        match desc.xp_boosts.iter_mut().find(|(k, _)| k == perk) {
            Some((_, v)) => *v += add,
            None => desc.xp_boosts.push((perk.to_owned(), add)),
        }
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.triggerContextualAction: the Lua's hook `ContextualAction`, unless the player is
/// at something else and the action cannot go on beside it
pub(super) fn trigger_contextual(
    s: &Js,
    t: &mut KahluaThread,
    me: &Held,
    action: &str,
    more: &[Object],
) -> Result<(), Fail> {
    const CONCURRENT: [&str; 9] = [
        "OpenDoor",
        "CloseDoor",
        "ClimbThroughWindow",
        "ClimbOverFence",
        "OpenHutch",
        "CloseCurtain",
        "OpenCurtain",
        "CloseWindow",
        "OpenWindow",
    ];
    if !CONCURRENT.contains(&action) {
        let busy = method(s, t, me, "isDoingActionThatCanBeCancelled", &[])?;
        if matches!(busy, Object::Boolean(true)) {
            return Ok(());
        }
    }
    let mut args = vec![Object::str(action), Object::Userdata(me.clone())];
    args.extend_from_slice(more);
    let hook = s.state.hooks.borrow().clone();
    if let Some(hook) = hook.and_then(|h| h.get("ContextualAction")) {
        hook.trigger(t, &args).map_err(Fail::Lua)?;
    }
    Ok(())
}

fn contextual_action(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    if !(2..=6).contains(&n) {
        want_args(n, true, 1)?;
    }
    let me: Held = player_receiver(cf)?;
    let action = string_arg(cf, 1)?.ok_or_else(npe)?;
    let more: Vec<_> = (2..n).map(|i| cf.get(i)).collect();
    trigger_contextual(s, t, &me, &action, &more)?;
    Ok(0)
}

/// A BloodBodyPartType argument, null allowed
fn blood_part_arg(cf: &FrameRef, i: i32) -> Result<Option<usize>, Fail> {
    if cf.get(i).is_nil() {
        return Ok(None);
    }
    super::world_object::part_arg(cf, i).map(Some)
}

/// `OnClothingUpdated` of the player
fn clothing_updated(s: &Js, t: &mut KahluaThread, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let env = s.env()?;
    let args = [object(p)];
    s.events
        .trigger_event("OnClothingUpdated", &env, t, &args)
        .map_err(Fail::Lua)?;
    Ok(())
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoPlayer.getDisplayName, getDisguisedDisplayName: `displayName`, the user name once it was empty
        "getDisplayName" | "getDisguisedDisplayName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let name = &mut p.player.borrow_mut().display_name;
            if name.is_empty() {
                *name = s.state.overhead.borrow().username.clone();
            }
            ret_str(cf, Some(name.as_str()))
        },
        "setDisplayName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?.unwrap_or_default();
            player_receiver(cf)?.player.borrow_mut().display_name = v;
            Ok(0)
        },
        // IsoPlayer.getVisual: `baseVisual`, the human one
        "getVisual" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let me: Held = player_receiver(cf)?;
            let v = method(s, t, &me, "getHumanVisual", &[])?;
            ret(cf, v)
        },
        "getContextDoorOrWindowOrWindowFrame" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let v = match direction_arg(cf, 1)? {
                Some(d) => context_door(s, t, &p, d)?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        "setAlreadyReadPages" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let pages = int_arg(cf, 2)?;
            let p = player_receiver(cf)?;
            let read = &mut p.player.borrow_mut().character.read_books;
            match read.iter_mut().find(|b| b.0 == ty) {
                Some(b) => b.1 = pages,
                None => read.push((ty, pages)),
            }
            Ok(0)
        },
        // IsoGameCharacter.faceDirection: setForwardIsoDirection
        "faceDirection" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (x, y) = direction_arg(cf, 1)?.ok_or_else(npe)?.to_vector();
            set_forward(s, &*player_receiver(cf)?, x, y)?;
            Ok(0)
        },
        // IsoGameCharacter.ignoreMovement: written by the animation states and vehicles. PLACEHOLDER: false, as the
        // states of the simulated player do not write it
        "getIgnoreMovement" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.onBed: set by the sitting state, which is NOT PORTED
        "isOnBed" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.isReading. NOT PORTED: the simulated body's boredom and stress while reading (`BodySim`
        // has the field, the scene does not ask for it)
        "setReading" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            s.state.player_extra.reading.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        "isReading" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, s.state.player_extra.reading.get())
        },
        "getSitOnFurnitureDirection" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            let v = s.state.player_extra.sit_direction.borrow().clone();
            ret(cf, v.unwrap_or(Object::Nil))
        },
        "setSitOnFurnitureDirection" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            let to = direction_arg(cf, 1)?.map(|_| cf.get(1));
            *s.state.player_extra.sit_direction.borrow_mut() = to;
            Ok(0)
        },
        // addBackMuscleStrain: Torso_Upper, Torso_Lower; addArmMuscleStrain: Hand_R, ForeArm_R, UpperArm_R
        "addBackMuscleStrain" => |s, t, cf, n| strain(s, t, cf, n, &[6, 7]),
        "addArmMuscleStrain" => |s, t, cf, n| strain(s, t, cf, n, &[1, 3, 5]),
        "triggerContextualAction" => contextual_action,
        // addHole(part): one layer
        "addHole" => |s, t, cf, n| {
            if n != 2 {
                return Err(not_ported("IsoGameCharacter.addHole of every layer"));
            }
            let p = player_receiver(cf)?;
            let part = match blood_part_arg(cf, 1)? {
                Some(part) => part,
                None => s.state.outfit_rng.borrow_mut().next_range(0, 18) as usize,
            };
            let b = super::item_garment::add_hole(s, t, &p, part)?;
            ret_bool(cf, b)
        },
        // addBasicPatch(part)
        "addBasicPatch" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let part = match blood_part_arg(cf, 1)? {
                Some(part) => part,
                None => super::crafting::item_ops::next(s, 18)? as usize,
            };
            super::item_garment::add_basic_patch(s, &p, part)?;
            clothing_updated(s, t, &p)?;
            Ok(0)
        },
        // addDirt(part, nbr, allLayers)
        "addDirt" => |s, t, cf, n| {
            want_args(n, true, 3)?;
            let p = player_receiver(cf)?;
            let part = blood_part_arg(cf, 1)?;
            let nbr = match cf.get(2) {
                Object::Nil => s.state.outfit_rng.borrow_mut().next_range(5, 10),
                _ => int_arg(cf, 2)?,
            };
            let all_layers = bool_arg(cf, 3)?;
            for _ in 0..nbr {
                let part = match part {
                    Some(part) => part,
                    None => s.state.outfit_rng.borrow_mut().next_range(0, 18) as usize,
                };
                super::item_garment::add_dirt(s, &p, part, all_layers)?;
            }
            clothing_updated(s, t, &p)?;
            Ok(0)
        },
        // addReadLiterature(name), (name, day)
        "addReadLiterature" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let p = player_receiver(cf)?;
            let title = string_arg(cf, 1)?.unwrap_or_default();
            if title.is_empty() || super::item_tooltip::is_literature_read(s, &p, &title)? {
                return Ok(0);
            }
            let day = if n == 3 {
                int_arg(cf, 2)?
            } else {
                let mut day = 0;
                super::exposed_game_time::with_game_time(s, |g| day = g.nights_survived);
                day
            };
            let c = &mut p.player.borrow_mut().character;
            c.read_literature.insert(title, day);
            Ok(0)
        },
        "addReadPrintMedia" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?.filter(|v| !v.trim().is_empty());
            let p = player_receiver(cf)?;
            let c = &mut p.player.borrow_mut().character;
            c.read_print_media.extend(id);
            Ok(0)
        },
        // addReadMap(item): addReadPrintMedia(getMediaId()) of a MapItem
        "addReadMap" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            use crate::zombie::inventory::inventory_item::ItemKind;
            let id = match cf.get(1) {
                Object::Nil => None,
                _ => super::item_place::read_item(
                    &super::exposed_inventory_item::item_arg(cf, 1)?,
                    |i| {
                        Ok(match &i.kind {
                            ItemKind::Map(m) => {
                                Some(i.stash_map.clone().unwrap_or_else(|| m.map_id.clone()))
                            }
                            _ => None,
                        })
                    },
                )?,
            };
            let p = player_receiver(cf)?;
            let c = &mut p.player.borrow_mut().character;
            c.read_print_media
                .extend(id.filter(|v| !v.trim().is_empty()));
            Ok(0)
        },
        "addKnownMediaLine" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?.filter(|v| !v.trim().is_empty());
            let p = player_receiver(cf)?;
            let known = &mut p.player.borrow_mut().known_media_lines;
            known.extend(id.map(|v| crate::java::trim(&v).to_owned()));
            Ok(0)
        },
        "isKnownMediaLine" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?.filter(|v| !v.trim().is_empty());
            let p = player_receiver(cf)?;
            let known = &p.player.borrow().known_media_lines;
            ret_bool(
                cf,
                id.is_some_and(|v| known.contains(crate::java::trim(&v))),
            )
        },
        "getWeldingSoundMod" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let level = perk_level(&*player_receiver(cf)?, "MetalWelding");
            ret_float(
                cf,
                match level {
                    2 => 0.8,
                    3 => 0.6,
                    4 => 0.4,
                    v if v >= 5 => 0.4,
                    _ => 1.0,
                },
            )
        },
        "modifyTraitXPBoost" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let p = player_receiver(cf)?;
            modify_xp_boost(s, &p, cf)?;
            Ok(0)
        },
        "getBaseForceOpenChance" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, base_force_open_chance(&*player_receiver(cf)?))
        },
        "exertForForcing" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            exert_for_forcing(s, t, &p)?;
            Ok(0)
        },
        // the cheats are never on, and their setters change nothing without debug, a client or a server
        "isGodMod" | "isNoClip" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        "isCheatSet" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        "setKnowAllRecipes" | "setBuildCheat" | "setMechanicsCheat" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            bool_arg(cf, 1)?;
            Ok(0)
        },
        // startReceivingBodyDamageUpdates, stopReceivingBodyDamageUpdates: a client's packets
        "startReceivingBodyDamageUpdates" | "stopReceivingBodyDamageUpdates" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            Ok(0)
        },
        "isAllChatMuted" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.player.borrow().all_chat_muted;
            ret_bool(cf, v)
        },
        "setAllChatMuted" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            player_receiver(cf)?.player.borrow_mut().all_chat_muted = v;
            Ok(0)
        },
        "isShowTag" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.player.borrow().show_tag;
            ret_bool(cf, v)
        },
        "setShowTag" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            player_receiver(cf)?.player.borrow_mut().show_tag = v;
            Ok(0)
        },
        "isFactionPvp" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.player.borrow().faction_pvp;
            ret_bool(cf, v)
        },
        "setFactionPvp" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            player_receiver(cf)?.player.borrow_mut().faction_pvp = v;
            Ok(0)
        },
        // IsoGameCharacter.getContainerToolTip
        "getContainerToolTip" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let me = Object::Userdata(player_receiver(cf)?);
            let Object::Userdata(c) = cf.get(1) else {
                return Err(npe());
            };
            let mut ask = |name: &str, args: &[Object]| {
                let b = method(s, t, &c, name, args)?;
                Ok::<_, Fail>(matches!(b, Object::Boolean(true)))
            };
            let me = std::slice::from_ref(&me);
            let v = if ask("doesVehicleDoorNeedOpening", &[])? {
                if ask("canCharacterOpenVehicleDoor", me)? {
                    "IGUI_Tooltip_DoorClosed"
                } else {
                    "IGUI_Tooltip_VehicleDoorLocked"
                }
            } else if ask("isLockedToCharacter", me)? {
                "IGUI_Tooltip_ContainerLocked"
            } else {
                ""
            };
            ret_str(cf, Some(v))
        },
        // IsoGameCharacter.canAccessContainer
        "canAccessContainer" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let me = [Object::Userdata(player_receiver(cf)?)];
            let Object::Userdata(c) = cf.get(1) else {
                return Err(npe());
            };
            let needs = method(s, t, &c, "doesVehicleDoorNeedOpening", &[])?;
            let b = if matches!(needs, Object::Boolean(true)) {
                let v = method(s, t, &c, "canCharacterOpenVehicleDoor", &me)?;
                matches!(v, Object::Boolean(true))
            } else {
                let v = method(s, t, &c, "isLockedToCharacter", &me)?;
                !matches!(v, Object::Boolean(true))
            };
            ret_bool(cf, b)
        },
        // the player is not in `square.getObjects()`
        "isExistInTheWorld" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let b = p.current.borrow().is_some();
            ret_bool(cf, b)
        },
        // resetBeardGrowingTime, resetHairGrowingTime: getHoursSurvived()
        "resetBeardGrowingTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let p = &mut *p.player.borrow_mut();
            p.character.beard_grow_timing = p.hours_survived as f32;
            Ok(0)
        },
        "resetHairGrowingTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let p = &mut *p.player.borrow_mut();
            p.character.hair_grow_timing = p.hours_survived as f32;
            Ok(0)
        },
        _ => return None,
    })
}

fn body_method(name: &str) -> Option<Imp> {
    macro_rules! set {
        ($arg:ident, $field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 1)?;
                let v = $arg(cf, 1)?;
                let p = owner(cf, BODY)?;
                p.player.borrow_mut().character.body_damage.$field = v;
                Ok(0)
            }
        };
    }
    Some(match name {
        "setCatchACold" => set!(float_arg, catch_a_cold),
        "setHasACold" => set!(bool_arg, has_a_cold),
        "setColdStrength" => set!(float_arg, cold_strength),
        "setTimeToSneezeOrCough" => set!(float_arg, time_to_sneeze_or_cough),
        // BodyDamage.remotePainLevel: a server's
        "getRemotePainLevel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            owner(cf, BODY)?;
            ret_int(cf, 0)
        },
        "decreaseBodyWetness" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let amount = float_arg(cf, 1)?;
            let p = owner(cf, BODY)?;
            let c = &mut p.player.borrow_mut().character;
            for part in &mut c.body_damage.body_parts {
                part.set_wetness(part.wetness - amount);
            }
            c.stats.remove(CharacterStat::Wetness, amount);
            Ok(0)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match (class, name) {
        (PLAYER, _) => player_method(name),
        (BODY, _) => body_method(name),
        // Nutrition.setWeight: held to 35; what a weight below it does to the health is NOT PORTED
        (NUTRITION, "setWeight") => Some(|_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Number(v) = cf.get(1) else {
                return Err(npe());
            };
            if v < 35.0 {
                return Err(not_ported("Nutrition.setWeight below 35: the health lost"));
            }
            owner(cf, NUTRITION)?.player.borrow_mut().nutrition.weight = v;
            Ok(0)
        }),
        // XP.setXPToLevel: `xpMap.put(perk, getTotalXpForLevel(level))`
        (XP, "setXPToLevel") => Some(|s, _, cf, n| {
            want_args(n, true, 2)?;
            let p = owner(cf, XP)?;
            let perk = perk_arg(cf, 1)?;
            let client = super::new_game_player::client(s)?;
            let perks = &shared(&client)?.perks;
            let v = super::exposed_character::total_xp_for_level(
                perks.perk_list.iter().find(|p| p.id == perk),
                int_arg(cf, 2)?,
            );
            let c = &mut p.player.borrow_mut().character;
            c.xp.xp_map.insert(perk.to_owned(), v);
            Ok(0)
        }),
        _ => None,
    }
}
