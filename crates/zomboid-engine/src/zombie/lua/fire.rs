//! zombie.iso.objects.IsoFireManager and IsoFire in the menu session: the fire stack, what each fire does on its
//! square and to its neighbours, what a burning square loses, and what Lua calls.
//!
//! NOT PORTED: the tutorial, corpses burning on the square (IsoGridSquare.BurnTick), sheet ropes
//! and window sheets, the parts of a multi-square object on other squares, what the items of a burning container add
//! to an explosion, the heat a `perm` fire (a campfire's) gives (IsoHeatSource).
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use super::appliances::{adjust_for_framerate, rand_next};
use super::exposed_doors::{request, WorldRequest};
use super::exposed_methods::{bool_arg, int_arg, npe, ret, ret_bool, string_arg_nn, want_args};
use super::exposed_player::{
    square_arg, square_object, GridSquareObject, IsoPlayerObject, MapObjectObject,
};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use crate::java::JavaRandom;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::audio::audio_system::EmitterOwner;
use crate::zombie::audio::fire_sounds::BurningFire;
use crate::zombie::characters::body_damage::body_part_type;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::chunk_save::{ClassSave, ObjectSave};
use crate::zombie::iso::iso_fire::{self, FireAnim, FireStep, IsoFire};
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
use crate::zombie::sandbox_options::Value as Option_;

type Js = Rc<JavaStatics>;
type At = (i32, i32, i32);

const MANAGER: &str = "zombie.iso.objects.IsoFireManager";
const FIRE: &str = "zombie.iso.objects.IsoFire";
/// IsoFireManager.maxFireObjects
const MAX_FIRES: usize = 75;
/// IsoGridSquare.FIRE_IMMUNE_THRESHOLD
const FIRE_IMMUNE: i32 = 800_000;

/// IsoFireManager.FireStack, by the squares: a square is there once per fire on it, in the order of its `objects`, and IsoGameCharacter.onFire
/// of the player.
#[derive(Default)]
pub struct Fires(
    pub(super) RefCell<Vec<At>>,
    pub(super) Cell<bool>,
    /// The fireplaces and barbecues of the loaded chunks, with their `minuteAccumulator`.
    pub(super) RefCell<Vec<(At, f32)>>,
    /// The frame of their flames, between 0 and 30
    pub(super) Cell<f32>,
    /// The emitter of each that is lit, and its `soundInstance`
    pub(super) RefCell<BTreeMap<At, (EmitterOwner, i64)>>,
);

/// The session's Rand.
struct Rand<'a>(&'a Js);

impl JavaRandom for Rand<'_> {
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        rand_next(self.0, bound).unwrap_or(0)
    }
    fn next_float(&mut self) -> f32 {
        0.0
    }
}

pub(super) fn next(s: &Js, n: i32) -> i32 {
    Rand(s).next_int_bound(n)
}

/// The request to the scene; the square's Lua list of objects follows it, as the original's is the square's own.
fn changed(s: &Js, r: WorldRequest) {
    if let WorldRequest::AddObject { at, .. } | WorldRequest::RemoveObject { at, .. } = &r {
        if let Some(q) = s.state.squares.borrow().get(at) {
            match &r {
                WorldRequest::AddObject { index, .. } => q.fire_added(*index),
                WorldRequest::RemoveObject { index, .. } => q.object_removed(*index),
                _ => {}
            }
        }
    }
    request(s, r);
}

fn with_square<R>(
    s: &Js,
    at: At,
    f: impl FnOnce(&mut IsoGridSquare, &mut IsoSpriteManager) -> R,
) -> Result<Option<R>, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    with_sprites(s, |t| {
        let mut grid = grid.borrow_mut();
        Ok(grid.square_mut(at).map(|q| f(q, &mut t.sprites)))
    })
}

/// `with_square` with the names of the tile properties too.
fn with_square_and_names<R>(
    s: &Js,
    at: At,
    f: impl FnOnce(&IsoGridSquare, &IsoSpriteManager, &TilePropertyAliasMap) -> Option<R>,
) -> Option<R> {
    let grid = s.state.world_grid.borrow().clone()?;
    with_sprites(s, |t| {
        let mut grid = grid.borrow_mut();
        Ok(grid.square_mut(at).and_then(|q| f(q, &t.sprites, &t.alias)))
    })
    .ok()
    .flatten()
}

pub(super) fn has_square(s: &Js, at: At) -> bool {
    matches!(with_square(s, at, |_, _| ()), Ok(Some(())))
}

/// The place in `objects` of the square's fire number `nth`.
fn fire_index(q: &IsoGridSquare, nth: usize) -> Option<usize> {
    let fires = q.objects.iter().enumerate();
    let mut fires = fires.filter(|(_, o)| matches!(o.kind, ObjectKind::IsoFire));
    fires.nth(nth).map(|(i, _)| i)
}

/// How many fires of the stack are on the square.
fn stacked(s: &Js, at: At) -> usize {
    let all = s.state.fires.0.borrow();
    all.iter().filter(|&&v| v == at).count()
}

/// The stack, each entry with the number of its fire on the square.
fn stack(s: &Js) -> Vec<(At, usize)> {
    let all = s.state.fires.0.borrow();
    let number = |i: usize| all[..i].iter().filter(|&&v| v == all[i]).count();
    (0..all.len()).map(|i| (all[i], number(i))).collect()
}

fn state_of(o: &IsoObject) -> Option<&IsoFire> {
    match o.save.as_deref().map(|v| &v.class) {
        Some(ClassSave::Fire(f)) => Some(f),
        _ => None,
    }
}

/// IsoGridSquare.getFire: the first fire on the square.
pub(super) fn fire_at(s: &Js, at: At) -> Option<IsoFire> {
    nth_fire(s, at, 0)
}

fn nth_fire(s: &Js, at: At, nth: usize) -> Option<IsoFire> {
    with_square(s, at, |q, _| {
        fire_index(q, nth).and_then(|i| state_of(&q.objects[i]).cloned())
    })
    .ok()
    .flatten()
    .flatten()
}

fn store(s: &Js, at: At, nth: usize, f: &IsoFire) -> Result<(), Fail> {
    with_square(s, at, |q, _| {
        if let Some(i) = fire_index(q, nth) {
            q.objects[i]
                .save
                .get_or_insert_with(Box::<ObjectSave>::default)
                .class = ClassSave::Fire(Box::new(f.clone()));
        }
    })?;
    Ok(())
}

fn calendar_millis(s: &Js) -> i64 {
    let mut ms = -1;
    super::exposed_game_time::with_game_time(s, |g| ms = g.calendar_millis());
    ms
}

/// The object as the world scene (and so the chunk's save) takes it: the save holds the calendar's time.
fn placed(s: &Js, o: &IsoObject, sm: &IsoSpriteManager) -> Box<super::building::PlacedObject> {
    let mut o = o.clone();
    if let Some(ClassSave::Fire(f)) = o.save.as_deref_mut().map(|v| &mut v.class) {
        f.saved_update_time = calendar_millis(s);
    }
    Box::new(super::building::PlacedObject::new(&o, sm))
}

/// Tells the scene the fire as it is now.
fn tell(s: &Js, at: At, nth: usize, add: bool) -> Result<(), Fail> {
    let found = with_square(s, at, |q, sm| {
        fire_index(q, nth).map(|i| (i, placed(s, &q.objects[i], sm)))
    })?;
    if let Some(Some((index, object))) = found {
        changed(
            s,
            if add {
                WorldRequest::AddObject { at, index, object }
            } else {
                WorldRequest::SetObject { at, index, object }
            },
        );
    }
    Ok(())
}

fn fire_spreads(s: &Js) -> Result<bool, Fail> {
    let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let o = o.0.borrow();
    Ok(matches!(o.get("FireSpread"), Some(Option_::Boolean(true))))
}

fn is_raining(s: &Js) -> bool {
    super::exposed_game_time::with_climate(s, |c| c.is_raining()).unwrap_or(false)
}

fn trigger(s: &Js, t: &mut KahluaThread, event: &str, arg: Object) -> Result<(), Fail> {
    let env = s.env()?;
    s.events
        .trigger_event(event, &env, t, &[arg])
        .map_err(Fail::Lua)?;
    Ok(())
}

/// The fire's square goes out of the stack and loses the fire.
/// zombie.iso.objects.IsoFire.extinctFire
fn extinct(s: &Js, at: At, nth: usize) -> Result<(), Fail> {
    let removed = with_square(s, at, |q, sm| {
        let i = fire_index(q, nth);
        if let Some(i) = i {
            q.remove_object(i);
            q.recalc_properties(sm);
        }
        q.properties.unset(F::burning);
        q.properties.unset(F::smoke);
        i
    })?;
    if let Some(Some(index)) = removed {
        changed(s, WorldRequest::RemoveObject { at, index });
    }
    let gone = stack(s).iter().position(|&v| v == (at, nth));
    if let Some(i) = gone {
        s.state.fires.0.borrow_mut().remove(i);
    }
    Ok(())
}

/// zombie.iso.objects.IsoFireManager.Add: a full stack loses its oldest fire.
fn add(s: &Js, at: At) -> Result<(), Fail> {
    let all = stack(s);
    if all.len() >= MAX_FIRES {
        let mut oldest = None;
        let mut age = 0;
        for &(v, nth) in &all {
            if let Some(f) = nth_fire(s, v, nth) {
                if f.age > age {
                    age = f.age;
                    oldest = Some((v, nth));
                }
            }
        }
        if let Some((v, nth)) = oldest {
            extinct(s, v, nth)?;
        }
    }
    s.state.fires.0.borrow_mut().push(at);
    Ok(())
}

/// A new fire or smoke on the square, in the stack, the square's objects and the scene.
fn place(s: &Js, at: At, f: IsoFire) -> Result<(), Fail> {
    add(s, at)?;
    with_square(s, at, |q, _| {
        let mut o = IsoObject::new(ObjectKind::IsoFire, None);
        o.save = Some(Box::default());
        if let Some(v) = o.save.as_deref_mut() {
            v.sprite_id = -1;
            v.class = ClassSave::Fire(Box::new(f));
        }
        q.objects.push(o);
    })?;
    tell(s, at, stacked(s, at).saturating_sub(1), true)
}

/// zombie.iso.objects.IsoFire.addToWorld of a `perm` fire a script put on the square. The original has it among the cell's
/// static updaters and not in FireStack: here one list holds both, without the 75 that `add` keeps.
pub(super) fn permanent_added(s: &Js, at: At) {
    s.state.fires.0.borrow_mut().push(at);
}

/// The state of the fire a script holds, on its square or not yet
fn change_fire(cf: &FrameRef, s: &Js, f: impl FnOnce(&mut IsoFire)) -> Result<(), Fail> {
    let u = super::exposed_doors::receiver(cf)?;
    let fire = super::exposed_doors::map_object(&u)?;
    super::building::change(s, fire, |o| {
        match o.save.as_deref_mut().map(|v| &mut v.class) {
            Some(ClassSave::Fire(v)) => f(v),
            _ => return Err(npe()),
        }
        Ok(())
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != FIRE {
        return None;
    }
    Some(match name {
        // IsoObject.AttachAnim(object, anim, frames, increase, x, y, looping, hold, delete, bias, tint[, randomFrame]).
        // NOT PORTED: the IsoSpriteInstance it gives back, the offset, another increase than FIRE_ANIM_DELAY, the tint
        "AttachAnim" => |s, _, cf, n| {
            if n != 13 {
                want_args(n, true, 11)?;
            }
            let fire = match string_arg_nn(cf, 1)?.as_str() {
                "Fire" => true,
                "Smoke" => false,
                _ => return Err(not_ported("this animation on a fire")),
            };
            let kind = string_arg_nn(cf, 2)?.parse();
            let kind = kind.map_err(|_| not_ported("this animation on a fire"))?;
            let random = n == 13 && bool_arg(cf, 12)?;
            let frame = if random { next(s, 30) as f32 } else { 0.0 };
            change_fire(cf, s, |f| f.anims.push(FireAnim { fire, kind, frame }))?;
            ret(cf, Object::Nil)
        },
        "getLightRadius" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let mut radius = 0;
            let u = super::exposed_doors::receiver(cf)?;
            super::exposed_doors::map_object(&u)?.with(s, |o, _| {
                radius = state_of(o).ok_or_else(npe)?.light_radius;
                Ok(())
            })?;
            super::exposed_methods::ret_int(cf, radius)
        },
        "setLightRadius" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let radius = int_arg(cf, 1)?;
            change_fire(cf, s, |f| {
                f.light_radius = radius;
                f.light = f.light.map(|_| radius);
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.objects.IsoFireManager.StartFire
pub(super) fn start_fire(
    s: &Js,
    t: &mut KahluaThread,
    at: At,
    ignite_on_any: bool,
    energy: i32,
    life: i32,
) -> Result<(), Fail> {
    if energy <= 0 {
        return Ok(());
    }
    let checked = with_square(s, at, |q, sm| {
        let requirement = iso_fire::floor_requirement(q, sm);
        let can = iso_fire::can_add(q, ignite_on_any);
        (requirement, can, q.has(F::vegitation))
    })?;
    let Some((requirement, can, vegetation)) = checked else {
        return Err(npe());
    };
    let energy = (energy - requirement.unwrap_or(0)).max(5);
    if !can {
        return Ok(());
    }
    let mut f = iso_fire::new_fire(energy, life, vegetation, requirement, &mut Rand(s));
    f.light = Some(5);
    with_square(s, at, |q, _| q.properties.set(F::burning))?;
    place(s, at, f)?;
    // LuaEventManager.triggerEvent("OnNewFire"): the constructor's, here with the fire already on its square
    let square = Object::Userdata(square_object(&s.state, at.0, at.1, at.2));
    let fire = match &square {
        Object::Userdata(u) => {
            let q = u
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            let last = q.objects(s)?.0.borrow().last().cloned();
            last.unwrap_or(Object::Nil)
        }
        _ => Object::Nil,
    };
    trigger(s, t, "OnNewFire", fire)?;
    if next(s, 5) == 0 {
        s.state.vehicles.add_world_sound([at.0, at.1, at.2], 20, 20);
    }
    Ok(())
}

/// zombie.iso.objects.IsoFireManager.StartSmoke
pub(super) fn start_smoke(
    s: &Js,
    at: At,
    ignite_on_any: bool,
    energy: i32,
    life: i32,
) -> Result<(), Fail> {
    let can = with_square(s, at, |q, _| iso_fire::can_add(q, ignite_on_any))?;
    if can != Some(true) {
        return Ok(());
    }
    let f = iso_fire::new_smoke(energy, life, true, &mut Rand(s));
    with_square(s, at, |q, _| q.properties.set(F::smoke))?;
    place(s, at, f)
}

/// zombie.iso.objects.IsoFireManager.explode
pub(super) fn explode(s: &Js, t: &mut KahluaThread, at: At, power: i32) -> Result<(), Fail> {
    for x in -2..=2 {
        for y in -2..=2 {
            for z in 0..=1 {
                let v = (at.0 + x, at.1 + y, at.2 + z);
                if !has_square(s, v) || next(s, 100) >= power {
                    continue;
                }
                let can = with_square(s, v, |q, _| iso_fire::can_add(q, true))?;
                if can != Some(true) {
                    continue;
                }
                let energy = 100 + next(s, 250 + power - 100);
                start_fire(s, t, v, true, energy, 0)?;
                burn_walls(s, t, v, true)?;
            }
        }
    }
    Ok(())
}

/// zombie.iso.IsoGridSquare.Burn
pub(super) fn burn(s: &Js, t: &mut KahluaThread, at: At) -> Result<(), Fail> {
    burn_walls(s, t, at, true)?;
    let square = Object::Userdata(square_object(&s.state, at.0, at.1, at.2));
    trigger(s, t, "OnGridBurnt", square)
}

/// zombie.iso.objects.IsoTrap.refreshSmokeBombSmoke, of the square's smoke
pub(super) fn refresh_smoke(s: &Js, at: At) -> Result<(), Fail> {
    let Some(mut f) = fire_at(s, at) else {
        return Ok(());
    };
    f.energy = 40;
    f.life = (800 + next(s, 3000 - 800)) / 5;
    f.life_stage = 4;
    f.life_stage_duration = f.life / 4;
    f.life_stage_timer = f.life_stage_duration;
    store(s, at, 0, &f)
}

/// The burns of zombie.iso.objects.IsoTrap.explosion on a player.
pub(super) fn burn_parts(
    s: &Js,
    t: &mut KahluaThread,
    p: &IsoPlayerObject,
    chance: i32,
) -> Result<(), Fail> {
    let options = super::exposed_methods::sandbox_options_instance(s, t)?;
    let severity = options
        .0
        .borrow()
        .get_int("InjurySeverity")
        .ok_or_else(npe)?;
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    for part in 0..body_part_type::MAX {
        if next(s, 100) < chance {
            let rand = &mut *client.rand_standard.borrow_mut();
            let mut player = p.player.borrow_mut();
            if let Some(part) = player.character.body_damage.body_parts.get_mut(part) {
                part.set_burned(rand, severity);
            }
        }
    }
    Ok(())
}

/// IsoGridSquare.stopFire
pub(super) fn stop_fire(s: &Js, at: At) -> Result<(), Fail> {
    while fire_at(s, at).is_some() {
        extinct(s, at, 0)?;
    }
    with_square(s, at, |q, sm| {
        q.save.get_or_insert_with(Box::default).burnt_out = true;
        q.properties.unset(F::burning);
        q.recalc_properties(sm);
    })?;
    Ok(())
}

/// IsoGridSquare.BurnWalls: the square's objects turn into their burnt tiles or are gone; fuel explodes.
pub(super) fn burn_walls(s: &Js, t: &mut KahluaThread, at: At, explodes: bool) -> Result<(), Fail> {
    let below = |dir: (i32, i32)| {
        with_square(s, (at.0 + dir.0, at.1 + dir.1, at.2), |q, sm| {
            q.get_floor(sm).is_some()
        })
        .ok()
        .flatten()
            == Some(true)
    };
    // IsoCell.isBasementWallAdjacentToTheVoid_North / West
    let (floor_north, floor_west) = (below((0, -1)), below((-1, 0)));
    let done = with_square(s, at, |q, sm| {
        let mut requests = Vec::new();
        let power = burn_square(s, q, sm, at, (floor_north, floor_west), &mut requests);
        (power, requests)
    })?;
    let Some((power, requests)) = done else {
        return Ok(());
    };
    for r in requests {
        changed(s, r);
    }
    if power > 0 && explodes {
        // NOT PORTED: the sound "BurnedObjectExploded"
        explode(s, t, at, power)?;
    }
    with_square(s, at, |q, sm| {
        q.save.get_or_insert_with(Box::default).burnt_out = true;
        q.recalc_properties(sm);
    })?;
    Ok(())
}

/// The loop of BurnWalls over one square; what it gives is the power of the explosion.
fn burn_square(
    s: &Js,
    q: &mut IsoGridSquare,
    sm: &mut IsoSpriteManager,
    at: At,
    (floor_north, floor_west): (bool, bool),
    out: &mut Vec<WorldRequest>,
) -> i32 {
    // the barricades of the square's doors and windows
    let barricaded: Vec<usize> = (0..q.objects.len())
        .filter(|&i| matches!(q.objects[i].kind, ObjectKind::IsoBarricade(_)))
        .rev()
        .collect();
    for i in barricaded {
        q.remove_object(i);
        out.push(WorldRequest::RemoveObject { at, index: i });
    }
    if q.has(F::burntOut) {
        return 0;
    }
    let burnt = |sm: &mut IsoSpriteManager, name: String| Some(sm.get_sprite(&name));
    let either = |a: u32, b: u32| {
        if next(s, 2) == 0 {
            a
        } else {
            b
        }
    };
    let wall = |sm: &mut IsoSpriteManager, n: u32| burnt(sm, format!("walls_burnt_01_{n}"));
    let floor = |sm: &mut IsoSpriteManager| {
        // Rand.Next(1, 2) is always 1, and draws
        let n = 1 + next(s, 1);
        burnt(sm, format!("floors_burnt_01_{n}"))
    };
    let has_floor = q.get_floor(sm).is_some();
    let mut power = 0;
    let mut i = 0;
    while i < q.objects.len() {
        let index = i;
        i += 1;
        let o = &q.objects[index];
        let Some(sprite) = o.sprite else { continue };
        let (name, props, firerequirement, burnt_tile, tile_type, wall_se) = {
            let sp = sm.sprite(sprite);
            (
                sp.name.clone(),
                sp.properties.clone(),
                sp.firerequirement,
                sp.burnt_tile.clone(),
                sp.tile_type,
                sp.properties.has(F::WallSE),
            )
        };
        let Some(name) = name else { continue };
        let to_void = |wall_type: F, floor_there: bool| {
            at.2 < 0
                && (props.has(wall_type) || props.has(F::WallNW))
                && (!has_floor || !floor_there)
        };
        if props.has(F::water)
            || name.contains("_burnt_")
            || firerequirement >= FIRE_IMMUNE
            || to_void(F::WallN, floor_north)
            || to_void(F::WallW, floor_west)
        {
            continue;
        }
        let thumpable = matches!(o.kind, ObjectKind::IsoThumpable(_));
        let mut replace = false;
        let mut new_sprite = None;
        if thumpable && burnt_tile.is_some() {
            new_sprite = burnt(sm, burnt_tile.clone().unwrap_or_default());
            replace = true;
        } else if burnt_tile.is_some() || tile_type == T::tree {
            new_sprite = match &burnt_tile {
                Some(b) => burnt(sm, b.clone()),
                None => {
                    let n = 15 + next(s, 4) + 1;
                    burnt(sm, format!("fencing_burnt_01_{n}"))
                }
            };
        } else if matches!(
            o.kind,
            ObjectKind::IsoBarricade(_) | ObjectKind::IsoMannequin
        ) {
            q.remove_object(index);
            out.push(WorldRequest::RemoveObject { at, index });
            i -= 1;
            continue;
        } else if matches!(o.kind, ObjectKind::IsoGenerator) {
            let fuel = match o.save.as_deref().map(|v| &v.class) {
                Some(ClassSave::Generator(g)) => g.fuel,
                _ => 0.0,
            };
            if fuel > 0.0 {
                power += 20;
            }
            // setSurroundingElectricity: the generator that leaves the square is dropped by the generators' update
            q.remove_object(index);
            out.push(WorldRequest::RemoveObject { at, index });
            i -= 1;
            continue;
        } else if !o
            .save
            .as_deref()
            .and_then(|v| v.name.as_deref())
            .is_some_and(|n| n.eq_ignore_ascii_case("Campfire"))
        {
            let has = |f: F| props.has(f);
            let prefix = |p: &str| name.starts_with(p);
            let suffix = name.rsplit('_').next().unwrap_or_default().to_string();
            if tile_type == T::wall
                && !has(F::DoorWallW)
                && !has(F::DoorWallN)
                && !has(F::WindowN)
                && !has(F::WindowW)
                && !prefix("walls_exterior_roofs_")
                && !prefix("fencing_")
                && !prefix("fixtures_railings_")
            {
                if has(F::collideW) && !has(F::collideN) {
                    new_sprite = wall(sm, either(0, 4));
                } else if has(F::collideN) && !has(F::collideW) {
                    new_sprite = wall(sm, either(1, 5));
                } else if has(F::collideW) && has(F::collideN) {
                    new_sprite = wall(sm, either(2, 6));
                } else if wall_se {
                    new_sprite = wall(sm, either(3, 7));
                }
            } else {
                if matches!(
                    o.kind,
                    ObjectKind::IsoDoor(_) | ObjectKind::IsoWindow(_) | ObjectKind::IsoCurtain(_)
                ) {
                    q.remove_object(index);
                    out.push(WorldRequest::RemoveObject { at, index });
                    i -= 1;
                    continue;
                }
                if has(F::WindowW) {
                    new_sprite = wall(sm, either(8, 12));
                } else if has(F::WindowN) {
                    new_sprite = wall(sm, either(9, 13));
                } else if has(F::DoorWallW) {
                    new_sprite = wall(sm, either(10, 14));
                } else if has(F::DoorWallN) {
                    new_sprite = wall(sm, either(11, 15));
                } else if has(F::solidfloor) && !has(F::exterior) {
                    new_sprite = burnt(sm, "floors_burnt_01_0".into());
                } else if matches!(o.kind, ObjectKind::IsoRadio | ObjectKind::IsoTelevision) {
                    q.remove_object(index);
                    out.push(WorldRequest::RemoveObject { at, index });
                    i -= 1;
                    continue;
                } else if !o.containers.is_empty()
                    || o.save.as_deref().is_some_and(|v| !v.containers.is_empty())
                {
                    new_sprite = floor(sm);
                    replace = true;
                } else if has(F::solidtrans) || has(F::bed) || has(F::waterPiped) {
                    new_sprite = floor(sm);
                } else if prefix("walls_exterior_roofs_") {
                    new_sprite = burnt(sm, format!("walls_burnt_roofs_01_{suffix}"));
                } else if !prefix("roofs_accents") {
                    if prefix("roofs_") {
                        new_sprite = burnt(sm, format!("roofs_burnt_01_{suffix}"));
                    } else if (!prefix("fencing_") && !prefix("fixtures_railings_"))
                        || (!has(F::HoppableN) && !has(F::HoppableW))
                    {
                        if has(F::attachedN)
                            || has(F::attachedW)
                            || has(F::attachedS)
                            || has(F::attachedE)
                        {
                            q.remove_object(index);
                            out.push(WorldRequest::RemoveObject { at, index });
                            i -= 1;
                            continue;
                        }
                        if thumpable {
                            new_sprite = floor(sm);
                        }
                    } else if has(F::transparentW) && !has(F::transparentN) {
                        new_sprite = burnt(sm, "fencing_burnt_01_0".into());
                    } else if has(F::transparentN) && !has(F::transparentW) {
                        new_sprite = burnt(sm, "fencing_burnt_01_1".into());
                    } else {
                        new_sprite = burnt(sm, "fencing_burnt_01_2".into());
                    }
                }
            }
            replace |= thumpable;
        } else {
            continue;
        }
        let o = &mut q.objects[index];
        if let Some(to) = new_sprite {
            o.sprite = Some(to);
        }
        if replace {
            // IsoObject.getNew with the sprite of the burnt one
            *o = IsoObject::new(ObjectKind::IsoObject, o.sprite);
        }
        o.attached_anim_sprite = None;
        let id = o.sprite.map(|v| sm.sprite(v).id);
        let v = o.save.get_or_insert_with(Box::default);
        v.sprite_id = id.unwrap_or(v.sprite_id);
        v.overlay_sprite = None;
        v.attached.clear();
        out.push(WorldRequest::RemoveObject { at, index });
        out.push(WorldRequest::AddObject {
            at,
            index,
            object: placed(s, o, sm),
        });
    }
    power
}

/// zombie.iso.objects.IsoFire.Spread
fn spread(s: &Js, t: &mut KahluaThread, at: At, f: &mut IsoFire) -> Result<(), Fail> {
    if !fire_spreads(s)? || f.life_stage >= 4 {
        return Ok(());
    }
    let mut spreads = next(s, 3) + 1;
    if next(s, 50) == 0 {
        spreads += 15;
    }
    for _ in 0..spreads {
        let (dx, dy, dz) = [
            (0, -1, 0),
            (1, -1, 0),
            (1, 0, 0),
            (1, 1, 0),
            (0, 1, 0),
            (-1, 1, 0),
            (-1, 0, 0),
            (-1, -1, 0),
            (-1, -1, -1),
            (-1, 0, -1),
            (0, -1, -1),
            (0, 0, -1),
            (0, 0, 1),
        ][next(s, 13).rem_euclid(13) as usize];
        let to = (at.0 + dx, at.1 + dy, at.2 + dz);
        let found = with_square(s, to, |q, sm| {
            iso_fire::can_add(q, false)
                .then(|| (iso_fire::energy_requirement(q, sm), q.has(F::exterior)))
        })?;
        let Some(Some((requirement, exterior))) = found else {
            continue;
        };
        if f.energy >= requirement {
            f.energy -= requirement;
            if is_raining(s) {
                return Ok(());
            }
            let energy = if exterior { f.energy } else { requirement * 2 };
            start_fire(s, t, to, false, energy, 0)?;
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoFire.update, without the sounds, the tutorial and `perm` (which only animates).
fn update(s: &Js, t: &mut KahluaThread, at: At, nth: usize, timer: f32) -> Result<(), Fail> {
    let Some(mut f) = nth_fire(s, at, nth) else {
        s.state.fires.0.borrow_mut().retain(|&v| v != at);
        return Ok(());
    };
    let (was, lit) = (f.life_stage, f.light);
    with_square(s, at, |q, _| {
        q.properties.set(if f.life_stage < 4 {
            F::burning
        } else {
            F::smoke
        });
    })?;
    // getMultipliedSecondsSinceLastUpdate() * 60 is twice the thirty-fps multiplier
    for a in &mut f.anims {
        a.frame += 0.5 * timer * 2.0;
        if a.frame >= 30.0 {
            a.frame = 0.0;
        }
    }
    if !f.smoke && f.light.is_none() {
        f.light = Some(if f.perm { f.light_radius } else { 5 });
    }
    let mut gone = false;
    if !f.perm {
        let mut timers = Vec::new();
        if f.saved_update_time != -1 {
            let now = calendar_millis(s);
            let saved = f.saved_update_time.min(now);
            f.saved_update_time = -1;
            timers.push((now - saved) as f32 / 30.0);
        }
        timers.push(timer);
        for timer in timers {
            if gone {
                break;
            }
            f.update_from_timer(timer, &mut Rand(s), |f, step| -> Result<(), Fail> {
                match step {
                    FireStep::Burn => {
                        store(s, at, nth, f)?;
                        burn_walls(s, t, at, true)?;
                        let q = Object::Userdata(square_object(&s.state, at.0, at.1, at.2));
                        trigger(s, t, "OnGridBurnt", q)?;
                    }
                    FireStep::Spread => spread(s, t, at, f)?,
                    FireStep::Extinct => {
                        gone = true;
                        extinct(s, at, nth)?;
                    }
                }
                Ok(())
            })?;
        }
    }
    if !gone {
        store(s, at, nth, &f)?;
        if (was, lit) != (f.life_stage, f.light) {
            tell(s, at, nth, false)?;
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoFireManager.Update: every fire of the stack as it was when the frame began.
pub(super) fn update_all(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    let all = s.state.fires.0.borrow().clone();
    if all.is_empty() {
        return Ok(());
    }
    let mut timer = 0.0;
    super::exposed_game_time::with_game_time(s, |g| timer = g.get_thirty_fps_multiplier());
    let mut first = Ok(());
    let mut burning: Vec<At> = Vec::new();
    for at in all {
        // the fires of this square that had their turn and are still there
        let nth = burning.iter().filter(|&&v| v == at).count();
        let before = stacked(s, at);
        if before <= nth {
            continue;
        }
        let done = update(s, t, at, nth, timer);
        if stacked(s, at) >= before {
            burning.push(at);
        }
        if let Err(e) = done {
            s.state.fires.0.borrow_mut().retain(|&v| v != at);
            first = first.and(Err(e));
        }
    }
    first
}

/// The fires of a chunk that came in join the stack (IsoFire.addToWorld), those of one that is gone leave it.
pub(super) fn chunk_loaded(s: &Js, found: &[At], heaters: &[At]) -> Result<(), Fail> {
    let mut all = s.state.fires.2.borrow_mut();
    for &at in heaters {
        if !all.iter().any(|v| v.0 == at) {
            all.push((at, 0.0));
        }
    }
    drop(all);
    for &at in found {
        // once per fire on it, however often the chunk is told
        if nth_fire(s, at, stacked(s, at)).is_some() {
            add(s, at)?;
        }
    }
    Ok(())
}

pub(super) fn chunk_gone(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) {
    state
        .fires
        .0
        .borrow_mut()
        .retain(|v| (v.0.div_euclid(8), v.1.div_euclid(8)) != (wx, wy));
    state
        .fires
        .2
        .borrow_mut()
        .retain(|(v, _)| (v.0.div_euclid(8), v.1.div_euclid(8)) != (wx, wy));
}

pub(super) fn at_of(u: &Rc<dyn Userdata>) -> Result<At, Fail> {
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    Ok((q.x, q.y, q.z))
}

// ---- the flames ----

/// A frame of an attached animation of a fire, a fireplace or a barbecue.
#[derive(Clone, Debug, PartialEq)]
pub struct Flame {
    pub at: At,
    /// "Fire", or "Smoke"
    pub fire: bool,
    /// the number of the animation: `Fire_0<kind>_<frame>`
    pub kind: u8,
    pub frame: u8,
    pub scale: f32,
    pub alpha: f32,
    /// From the top corner of the square to the texture's bottom centre, or to its top left corner (`top_left`), in
    /// pixels of zoom 1
    pub offset: [f32; 2],
    pub top_left: bool,
}

/// What burns in the loaded chunks: its flames, and the fires as FireSounds hears them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flames {
    pub sprites: Vec<Flame>,
    pub fires: Vec<BurningFire>,
}

/// zombie.iso.objects.IsoFire.isCampfire
fn is_campfire(q: &IsoGridSquare) -> bool {
    q.objects.iter().skip(1).any(|o| {
        let saved = o.save.as_deref().and_then(|v| v.name.as_deref());
        !matches!(o.kind, ObjectKind::IsoWorldInventoryObject)
            && saved
                .or(o.name.as_deref())
                .is_some_and(|n| n.eq_ignore_ascii_case("Campfire"))
    })
}

/// zombie.iso.objects.IsoFire.renderAnimatedAttachments: the alpha of its smoke, which fades as the fire goes out
fn smoke_alpha(f: &IsoFire) -> f32 {
    if f.life_stage != 5 {
        return 1.0;
    }
    let duration = f.life_stage_duration as f32 / 2.0;
    let v = 1.0 - f.life_stage_timer as f32 / duration;
    // setAlphaAndTarget takes it between 0 and 1
    let gone = if v == 0.0 {
        0.0
    } else {
        2.0f32.powf(10.0 * v - 10.0)
    };
    (1.0 - gone).clamp(0.0, 1.0)
}

/// Where the flame of a lit fireplace is attached: IsoFireplace.updateFireSprite. None: the overlay alone shows the fire.
fn fireplace_flame(
    o: &IsoObject,
    sm: &IsoSpriteManager,
    custom: Option<&str>,
) -> Option<(i32, i32)> {
    let sprite = sm.sprite(o.sprite?);
    let name = sprite.name.as_deref().unwrap_or_default();
    match name {
        "camping_03_16" => return Some((4, -26)),
        "camping_03_19" => return Some((4, -14)),
        "crafted_02_42" => return Some((4, -4)),
        "crafted_05_6"
        | "crafted_05_7"
        | "appliances_cooking_01_16"
        | "appliances_cooking_01_17" => return None,
        _ => {}
    }
    if custom == Some("Metal Drum") {
        Some((0, 20))
    } else if sprite.properties.has(F::collideW) {
        Some((30, -16))
    } else if sprite.properties.has(F::collideN) {
        Some((-22, -16))
    } else {
        None
    }
}

/// The flames of this frame: IsoFire, IsoFireplace and IsoBarbecue.renderAnimatedAttachments.
///
/// NOT PORTED: the frame a fireplace's flame starts at is drawn from the square, not from Rand; the 2 pixels a `perm` fire
/// is moved by.
pub(super) fn flames(s: &Js) -> Flames {
    let mut out = Flames::default();
    for (at, nth) in stack(s) {
        let Some(f) = nth_fire(s, at, nth) else {
            continue;
        };
        let campfire = with_square(s, at, |q, _| is_campfire(q))
            .ok()
            .flatten()
            .unwrap_or(false);
        for a in &f.anims {
            out.sprites.push(Flame {
                at,
                fire: a.fire,
                kind: a.kind,
                frame: a.frame.clamp(0.0, 29.0) as u8,
                scale: if campfire { 0.75 } else { 1.0 },
                alpha: if a.fire { 1.0 } else { smoke_alpha(&f) },
                offset: [0.0, 32.0],
                top_left: false,
            });
        }
        out.fires.push(BurningFire {
            fire: (at, nth),
            life_stage: f.life_stage,
            smoke: f.smoke,
            campfire,
        });
    }
    let clock = s.state.fires.3.get();
    for &(at, _) in s.state.fires.2.borrow().iter() {
        let flame = with_square_and_names(s, at, |q, sm, alias| {
            let o = &q.objects[heater_index(q)?];
            match &o.save.as_deref()?.class {
                ClassSave::Fireplace { lit: true, .. } => {
                    let custom = sm
                        .sprite(o.sprite?)
                        .properties
                        .get(alias, "CustomName")
                        .map(str::to_owned);
                    let (x, y) = fireplace_flame(o, sm, custom.as_deref())?;
                    let start = (at.0 * 7 + at.1 * 13).rem_euclid(30);
                    Some(Flame {
                        at,
                        fire: true,
                        kind: 1,
                        frame: ((clock as i32 + start) % 30) as u8,
                        scale: 0.5,
                        alpha: 1.0,
                        offset: [-x as f32, -y as f32],
                        top_left: false,
                    })
                }
                ClassSave::Barbecue { lit: true, .. } => Some(Flame {
                    at,
                    fire: false,
                    kind: 1,
                    frame: clock as u8 % 30,
                    scale: 2.0,
                    alpha: 1.0,
                    offset: [-64.0, -192.0 - 116.0],
                    top_left: true,
                }),
                _ => None,
            }
        });
        out.sprites.extend(flame);
    }
    out
}

// ---- fireplaces and barbecues ----

/// `useFuel` of the minutes that passed, and the smouldering of one that went out. What changed is given back.
/// zombie.iso.objects.IsoFireplace.update and IsoBarbecue.update
fn burn_fuel(fuel: &mut i32, lit: &mut bool, since: &mut i32, minutes: i32, propane: bool) -> bool {
    let was = (*fuel > 0, *lit);
    let use_fuel = |fuel: &mut i32, amount: i32| *fuel = (*fuel - (*fuel).min(amount)).max(0);
    if *lit {
        use_fuel(fuel, minutes);
        // extinguish(): nothing smoulders, as it only goes out with no fuel
        if *fuel <= 0 {
            *lit = false;
        }
    } else if *since != -1 && !propane {
        let smoulder = minutes.min(10 - *since);
        *since += minutes;
        use_fuel(fuel, smoulder);
        if *fuel <= 0 || *since >= 10 {
            *since = -1;
        }
    }
    was != (*fuel > 0, *lit)
}

fn heater_index(q: &IsoGridSquare) -> Option<usize> {
    q.objects.iter().position(|o| {
        matches!(
            o.kind,
            ObjectKind::IsoFireplace | ObjectKind::IsoBarbecue { .. }
        )
    })
}

fn update_heater(s: &Js, at: At, accumulator: f32) -> Result<Option<f32>, Fail> {
    let hours = super::appliances::world_age_hours(s) as f32;
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    // IsoBarbecue.isPropaneBBQ
    let propane = with_sprites(s, |t| {
        let mut grid = grid.borrow_mut();
        Ok(grid.square_mut(at).is_some_and(|q| {
            heater_index(q).is_some_and(|i| {
                let o = &q.objects[i];
                matches!(o.kind, ObjectKind::IsoBarbecue { .. })
                    && o.has_property_str(&t.sprites, &t.alias, "propaneTank")
            })
        }))
    })?;
    let done = with_square(s, at, |q, sm| {
        let index = heater_index(q)?;
        let o = &mut q.objects[index];
        let mut accumulator = accumulator;
        let mut changed = false;
        let save = o.save.as_deref_mut()?;
        let (lit, last, since, fuel) = match (&mut save.class, &mut o.kind) {
            (
                ClassSave::Fireplace {
                    fuel_amount_minutes,
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                },
                _,
            ) => (
                lit,
                last_update_time,
                minutes_since_extinguished,
                fuel_amount_minutes,
            ),
            (
                ClassSave::Barbecue {
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                    ..
                },
                ObjectKind::IsoBarbecue {
                    fuel_amount_minutes,
                    ..
                },
            ) => (
                lit,
                last_update_time,
                minutes_since_extinguished,
                fuel_amount_minutes,
            ),
            _ => return None,
        };
        if *last < 0.0 || *last > hours {
            *last = hours;
        }
        if hours > *last {
            accumulator += (hours - *last) * 60.0;
            let minutes = accumulator.floor() as i32;
            if minutes > 0 {
                changed = burn_fuel(fuel, lit, since, minutes, propane);
                accumulator -= minutes as f32;
            }
        }
        *last = hours;
        let told = changed.then(|| (index, placed(s, &q.objects[index], sm)));
        Some((accumulator, told))
    })?;
    let Some(Some((accumulator, told))) = done else {
        return Ok(None);
    };
    if let Some((index, object)) = told {
        changed(s, WorldRequest::SetObject { at, index, object });
    }
    Ok(Some(accumulator))
}

/// Every fireplace and barbecue of the loaded chunks; one off its square leaves.
pub(super) fn update_heaters(s: &Js) -> Result<(), Fail> {
    let all = s.state.fires.2.borrow().clone();
    if all.is_empty() {
        return Ok(());
    }
    // `frame += animFrameIncrease * dt`, as in `update`
    let mut timer = 0.0;
    super::exposed_game_time::with_game_time(s, |g| timer = g.get_thirty_fps_multiplier());
    let frame = s.state.fires.3.get() + 0.5 * timer * 2.0;
    s.state.fires.3.set(if frame >= 30.0 { 0.0 } else { frame });
    let mut kept = Vec::with_capacity(all.len());
    for (at, accumulator) in all {
        if let Some(accumulator) = update_heater(s, at, accumulator)? {
            kept.push((at, accumulator));
        }
    }
    *s.state.fires.2.borrow_mut() = kept;
    update_heater_sounds(s)
}

/// zombie.iso.objects.IsoFireplace.updateSound and IsoBarbecue.updateSound of all of them
fn update_heater_sounds(s: &Js) -> Result<(), Fail> {
    let Some(host) = s.state.audio.borrow().clone() else {
        return Ok(());
    };
    // isLit: a fireplace, or a barbecue with propane or without
    let mut lit: BTreeMap<At, (bool, bool)> = BTreeMap::new();
    for &(at, _) in s.state.fires.2.borrow().iter() {
        let kind = with_square_and_names(s, at, |q, sm, names| {
            let o = &q.objects[heater_index(q)?];
            match o.save.as_deref()?.class {
                ClassSave::Fireplace { lit: true, .. } => Some((true, false)),
                ClassSave::Barbecue { lit: true, .. } => {
                    Some((false, o.has_property_str(sm, names, "propaneTank")))
                }
                _ => None,
            }
        });
        if let Some(kind) = kind {
            lit.insert(at, kind);
        }
    }
    let mut sounds = s.state.fires.4.borrow_mut();
    let mut a = host.system.borrow_mut();
    sounds.retain(|at, (owner, instance)| {
        let on = lit.contains_key(at);
        if let Some(id) = owner.get().filter(|_| !on) {
            let (e, core) = a.emitter(id);
            e.stop_or_trigger_sound(core, *instance);
        }
        on
    });
    for (at, (fireplace, propane)) in lit {
        let (owner, instance) = sounds.entry(at).or_default();
        let id = owner.get().unwrap_or_else(|| {
            let (x, y) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
            let id = a.get_free_emitter_at(x, y, at.2 as f32);
            a.set_emitter_owner(id, owner);
            owner.set(Some(id));
            id
        });
        if a.emitter(id).0.is_playing(*instance) {
            continue;
        }
        let bench = if fireplace {
            let u = super::animals::objects::object_of(s, at, "IsoFireplace")?;
            let o = u.as_ref().map(super::exposed_doors::map_object);
            let name = |o| super::crafting::entity::bench_sound(s, o, Some("Running"), None);
            o.transpose()?.map(name).transpose()?.flatten()
        } else {
            None
        };
        let name = bench.as_deref().unwrap_or(match (fireplace, propane) {
            (true, _) => "FireplaceRunning",
            (_, true) => "BBQPropaneRunning",
            _ => "BBQRegularRunning",
        });
        let (e, core) = a.emitter(id);
        *instance = e.play_sound(core, name);
    }
    Ok(())
}

// ---- the burning player ----

/// IsoGameCharacter.fireKillRate
const FIRE_KILL_RATE: f32 = 0.0038;

/// zombie.characters.IsoGameCharacter.SetOnFire: a burn on a part from the left hand on.
pub(super) fn set_on_fire(s: &Js, t: &mut KahluaThread, p: &IsoPlayerObject) -> Result<(), Fail> {
    if s.state.fires.1.replace(true) {
        return Ok(());
    }
    // the flame's offsets (AttachAnim on the character, NOT DRAWN)
    next(s, 16);
    next(s, 20);
    let first = body_part_type::HAND_L as i32;
    let part = first + next(s, body_part_type::MAX as i32 - first);
    let options = super::exposed_methods::sandbox_options_instance(s, t)?;
    let severity = options
        .0
        .borrow()
        .get_int("InjurySeverity")
        .ok_or_else(npe)?;
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let rand = &mut *client.rand_standard.borrow_mut();
    let mut player = p.player.borrow_mut();
    if let Some(part) = player
        .character
        .body_damage
        .body_parts
        .get_mut(part as usize)
    {
        part.set_burned(rand, severity);
    }
    Ok(())
}

/// ReduceGeneralHealth, OnPlayerGetDamage and BodyDamage.OnFire
fn burn_player(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    damage: f32,
) -> Result<(), Fail> {
    {
        let mut player = p.player.borrow_mut();
        let c = &mut player.character;
        if c.body_damage.overall_body_health <= 10.0 && c.asleep {
            p.sleep.state.borrow_mut().force_wake_up = true;
        }
        c.body_damage.reduce_health_of_all_parts(damage);
    }
    let env = s.env()?;
    let who: Rc<dyn Userdata> = p.clone();
    let args = [
        Object::Userdata(who),
        Object::str("FIRE"),
        Object::Number(f64::from(damage)),
    ];
    s.events
        .trigger_event("OnPlayerGetDamage", &env, t, &args)
        .map_err(Fail::Lua)?;
    p.player.borrow_mut().character.body_damage.is_on_fire = true;
    Ok(())
}

/// zombie.characters.IsoGameCharacter.FireCheck and ReduceHealthWhenBurning of the player. NOT PORTED: god mode,
/// the player's seat in a vehicle.
pub(super) fn update_player(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
) -> Result<(), Fail> {
    let (at, asleep) = {
        let player = p.player.borrow();
        let c = &player.character;
        let at = (
            c.moving.x.floor() as i32,
            c.moving.y.floor() as i32,
            c.moving.z.floor() as i32,
        );
        (at, c.asleep)
    };
    let mut timer = 0.0;
    super::exposed_game_time::with_game_time(s, |g| timer = g.get_thirty_fps_multiplier());
    if !s.state.fires.1.get() && with_square(s, at, |q, _| q.has(F::burning))? == Some(true) {
        if next(s, adjust_for_framerate(s, 70)) != 0 {
            burn_player(s, t, p, FIRE_KILL_RATE * timer * 60.0 / 2.0)?;
            // IsoGameCharacter.forceAwake
            if asleep {
                p.sleep.state.borrow_mut().force_wake_up = true;
            }
        } else {
            set_on_fire(s, t, p)?;
        }
    }
    if s.state.fires.1.get() && p.health.get() > 0.0 {
        burn_player(s, t, p, FIRE_KILL_RATE * timer * 60.0)?;
        let running = p.motion.get().1;
        if next(s, adjust_for_framerate(s, if running { 150 } else { 400 })) == 0 {
            s.state.fires.1.set(false);
        }
    }
    Ok(())
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isOnFire" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, s.state.fires.1.get())
        },
        "setOnFire" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.fires.1.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        "SetOnFire" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let p = u
                .as_any()
                .downcast_ref::<IsoPlayerObject>()
                .ok_or_else(npe)?;
            set_on_fire(s, t, p)?;
            Ok(0)
        },
        "StopBurning" => |s, _, _, n| {
            want_args(n, true, 0)?;
            s.state.fires.1.set(false);
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "haveFire" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = at_of(&square_arg(cf, 0)?)?;
            ret_bool(cf, fire_at(s, at).is_some())
        },
        "stopFire" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            stop_fire(s, at_of(&square_arg(cf, 0)?)?)?;
            Ok(0)
        },
        // only a client sends it
        "transmitStopFire" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            square_arg(cf, 0)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if (class, name) == (FIRE, "new") {
        // IsoFire(cell, square): the `perm` one of a campfire. NOT PORTED: the others
        return Some(|_, _, cf, n| {
            want_args(n, false, 2)?;
            let at = at_of(&square_arg(cf, 1)?)?;
            let mut o = IsoObject::new(ObjectKind::IsoFire, None);
            o.save = Some(Box::new(ObjectSave {
                sprite_id: -1,
                class: ClassSave::Fire(Box::new(IsoFire {
                    perm: true,
                    light_radius: 1,
                    saved_update_time: -1,
                    ..IsoFire::default()
                })),
                ..ObjectSave::default()
            }));
            let v = MapObjectObject::loose(at, FIRE);
            *v.loose.object.borrow_mut() = Some(Box::new(o));
            ret(cf, Object::Userdata(v))
        });
    }
    if class != MANAGER {
        return None;
    }
    Some(match name {
        // (cell, square, igniteOnAny, fireStartingEnergy[, life])
        "StartFire" => |s, t, cf, n| {
            if n != 4 {
                want_args(n, false, 5)?;
            }
            let at = at_of(&square_arg(cf, 1)?)?;
            let life = if n == 5 { int_arg(cf, 4)? } else { 0 };
            start_fire(s, t, at, bool_arg(cf, 2)?, int_arg(cf, 3)?, life)?;
            ret(cf, Object::Nil)
        },
        "StartSmoke" => |s, _, cf, n| {
            want_args(n, false, 5)?;
            let at = at_of(&square_arg(cf, 1)?)?;
            start_smoke(s, at, bool_arg(cf, 2)?, int_arg(cf, 3)?, int_arg(cf, 4)?)?;
            ret(cf, Object::Nil)
        },
        "explode" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let at = at_of(&square_arg(cf, 1)?)?;
            explode(s, t, at, int_arg(cf, 2)?)?;
            ret(cf, Object::Nil)
        },
        _ => |_, _, _, _| Err(not_ported("this IsoFireManager method")),
    })
}
