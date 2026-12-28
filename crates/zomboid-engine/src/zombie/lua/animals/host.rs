//! The animals' part of a frame of the running game: the chunks that came and went (AnimalManagerMain,
//! AnimalPopulationManager), IsoAnimal.update of those in the world, their effects outside the animals' own code,
//! and what of them a save holds.
//!
//! NOT PORTED: the rats of
//! IsoChunk.doLoadGridsquare, and on a player they hit: the hole in the clothes, the knock down and the reaction.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

use super::super::client_boot::MenuSession;
use super::super::exposed_doors::as_player;
use super::super::exposed_map_zones::with_grid;
use super::super::exposed_methods::npe;
use super::super::exposer::{Fail, JavaStatics};
use super::super::world_object::call;
use super::super::{exposed_ui, exposed_xp, new_game_player, vehicles};
use super::ground::text;
use super::tracks::with_population;
use super::{
    animal, corpse, egg, hutch, inventory, object, objects, on_all, on_animal, ranch, thrown,
    tick_of, trailer, voices, with_live, AnimalSession,
};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::action::action_group::ActionGroups;
use crate::zombie::characters::animals::animal_population::{AnimalPopulation, AnimalZoneGrid};
use crate::zombie::characters::animals::live::anim::{AnimalAnim, AnimalAnimAssets};
use crate::zombie::characters::animals::live::ground::{Effect, Key, Square};
use crate::zombie::characters::animals::live::zones::{DesignationZoneAnimal, ZONE_TYPE};
use crate::zombie::characters::body_damage::body_part_type as bpt;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::advancedanimation::advanced_animator::load_defaults;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_set::AnimationSets;
use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::iso::areas::designation_zone::DesignationZone;
use crate::zombie::iso::iso_directions::IsoDirections;

/// What the frames keep
#[derive(Default)]
pub struct HostState {
    /// The chunks whose animals are here
    chunks: RefCell<BTreeSet<(i32, i32)>>,
    /// The save's designation zones are in the live animals
    started: Cell<bool>,
    /// The minute the carried, the hutches' and the trailers' animals were last written into their holders
    minute: Cell<i64>,
    /// The cell each real animal was saved to (`lastCellSavedTo`), to take the gone ones out of their files
    saved_to: RefCell<BTreeMap<Key, (i32, i32)>>,
    /// The failures already printed
    told: RefCell<BTreeSet<String>>,
}

impl AnimalSession {
    /// `new IsoWorld()`: nothing of the last world stays, but what its scripts and files define
    pub fn clear(&self) {
        let assets = self.anim_assets.take();
        let AnimalSession {
            live,
            rand,
            items,
            objects,
            zone_copy,
            rustling,
            player,
            hooks,
            in_items,
            anim_assets,
            dead_poses: _,
            tracks,
            zone_objects,
            trouble,
            egg_hatch: _,
            egg_checks,
            egg_hour,
            trailers,
            hutch_bodies,
            corpse_ids,
            dead_bodies,
            ranch,
            host,
            // they go with SoundManager.stop (`voices::reset`)
            voices: _,
        } = self;
        *anim_assets.borrow_mut() = assets;
        live.take();
        rand.take();
        items.retain(|_| false);
        objects.take();
        zone_copy.take();
        rustling.take();
        player.take();
        hooks.take();
        in_items.take();
        tracks.take();
        zone_objects.take();
        trouble.take();
        egg_checks.take();
        egg_hour.take();
        trailers.take();
        hutch_bodies.take();
        corpse_ids.take();
        dead_bodies.take();
        ranch.take();
        host.chunks.take();
        host.started.take();
        host.minute.take();
        host.saved_to.take();
        host.told.take();
    }
}

fn player_value(s: &Rc<JavaStatics>, index: i32) -> Result<Rc<dyn Userdata>, Fail> {
    match animal::player_object(s, Some(index)) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

/// zombie.characters.BodyDamage.BodyDamage.DamageFromAnimal (of IsoPlayer.hitConsequences)
fn hit_player(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    player: i32,
    animal: Key,
    mut damage: f32,
) -> Result<(), Fail> {
    const PLAYER: &str = "zombie.characters.IsoPlayer";
    const PART: &str = "zombie.characters.BodyDamage.BodyPart";
    let p = player_value(s, player)?;
    let part_index = super::draw(s, |r| r.next_range(bpt::HAND_L as i32, bpt::MAX as i32))?;
    let args = [
        Object::Userdata(p.clone()),
        Object::Number(f64::from(part_index)),
        Object::Boolean(true),
        Object::Boolean(false),
    ];
    let defense = match call(s, t, PLAYER, "getBodyPartClothingDefense", &args)? {
        Object::Number(v) => v as f32,
        _ => return Err(npe()),
    };
    if (super::draw(s, |r| r.next(100))? as f32) < defense {
        return Ok(());
    }
    let body = call(
        s,
        t,
        PLAYER,
        "getBodyDamage",
        &[Object::Userdata(p.clone())],
    )?;
    let kind = s.field(
        "zombie.characters.BodyDamage.BodyPartType",
        bpt::BODY_PART_TYPES[part_index as usize].0,
    );
    let damage_class = "zombie.characters.BodyDamage.BodyDamage";
    let part = call(s, t, damage_class, "getBodyPart", &[body, kind])?;
    let laceration = on_animal(s, animal, |a| a.animal.adef.can_do_laceration)?;
    let yes = Object::Boolean(true);
    if laceration && super::draw(s, |r| r.next_bool(6))? {
        call(s, t, PART, "generateDeepWound", std::slice::from_ref(&part))?;
    } else if laceration && super::draw(s, |r| r.next_bool(3))? {
        call(s, t, PART, "setCut", &[part.clone(), yes])?;
    } else if super::draw(s, |r| r.next_bool(2))? {
        call(
            s,
            t,
            PART,
            "setScratched",
            &[part.clone(), yes.clone(), yes],
        )?;
    }
    let index = part_index as usize;
    if index == bpt::HEAD || index == bpt::NECK {
        damage *= 4.0;
    }
    if index == bpt::TORSO_UPPER {
        damage *= 2.0;
    }
    let args = [part, Object::Number(f64::from(damage))];
    call(s, t, PART, "AddDamage", &args)?;
    let mut saved = as_player(&p)?.player.borrow_mut();
    let c = &mut saved.character;
    let pain = c.body_damage.initial_scratch_pain * bpt::get_pain_modifyer(part_index);
    c.stats.add(CharacterStat::Pain, pain);
    Ok(())
}

/// The real animals of a place go to the virtual ones (AnimalPopulationManager.virtualizeAnimal, and
/// removeChunkFromWorld for all of a chunk)
fn virtualize(s: &Rc<JavaStatics>, t: &mut KahluaThread, keys: &[Key]) -> Result<(), Fail> {
    let taken = with_live(s, t, |live, cx| {
        let mut taken = Vec::new();
        for key in keys {
            if live.get(*key).is_none_or(|a| a.deleted) {
                continue;
            }
            live.unloaded(*key, cx.tick.env.calendar_millis);
            voices::unloaded(s, *key);
            if let Some(a) = live.take(*key) {
                taken.push((a.animal, [a.forward.x, a.forward.y]));
            }
        }
        Ok(taken)
    })?;
    with_population(s, t, |population, cx| {
        for (a, forward) in taken {
            if let Err(e) = population.add_real_animal(a, forward, cx) {
                population.log.push(e);
            }
        }
    })?;
    Ok(())
}

fn act(s: &Rc<JavaStatics>, t: &mut KahluaThread, effect: Effect) -> Result<(), Fail> {
    match effect {
        Effect::Sound { animal, name } => {
            voices::play(s, animal, &name);
            Ok(())
        }
        Effect::BreedSound { animal, id } => voices::breed_sound_event(s, t, animal, &id),
        Effect::Xp {
            player,
            perk,
            amount,
        } => {
            let u = player_value(s, player)?;
            let p = as_player(&u)?.inventory.owner.upgrade().ok_or_else(npe)?;
            exposed_xp::add_xp(s, t, &p, perk, amount, true, false)
        }
        Effect::HitPlayer {
            player,
            animal,
            damage,
        } => hit_player(s, t, player, animal, damage),
        Effect::Died { animal } => {
            // a dead one in a trailer or in the hands stays what it is
            let kept = on_animal(s, animal, |a| a.vehicle.is_some() || a.in_container)?;
            let me = object(s, animal);
            let mut cx = vehicles::Cx { s, t };
            cx.trigger("OnCharacterDeath", &[me])?;
            if !kept {
                corpse::make(s, t, animal, false, true)?;
            }
            Ok(())
        }
        Effect::Virtualized { animal } => virtualize(s, t, &[animal]),
        Effect::Grown { from, to } => trailer::replace_grown(s, t, from, to),
        Effect::HutchDoors {
            hutch,
            open,
            egg_hatch,
        } => hutch::show_doors(s, hutch, open, egg_hatch),
        // the ropes are read from the animals; the body in a hutch is made when Lua asks for it (`hutch`)
        Effect::Detached { .. }
        | Effect::DiedInHutch { .. }
        | Effect::Added { .. }
        | Effect::Removed { .. } => Ok(()),
        Effect::Blood { x, y, z, kind } => {
            super::super::floor_blood::spill(s, [x, y, z], kind);
            Ok(())
        }
        // IsoGameCharacter.splatBloodFloorBig
        Effect::BloodFloorBig { animal } => {
            let at = on_animal(s, animal, |a| [a.animal.x, a.animal.y, a.animal.z])?;
            let kind = super::draw(s, |r| r.next(20))?;
            super::super::floor_blood::spill(s, at, kind);
            Ok(())
        }
        Effect::StopSound { animal, name } => {
            voices::stop_by_name(s, animal, &name);
            Ok(())
        }
        Effect::ThumpSound { animal, target } => voices::thump(s, animal, target),
        Effect::StressedSound { animal } => voices::play_stressed_sound(s, animal),
        Effect::VoiceWaits { animal, waits } => {
            voices::put_down(s, animal, &waits);
            Ok(())
        }
    }
}

/// Carries out what the animals asked of the world, in order; what that asks in turn is carried out by the call it
/// makes.
pub fn carry_out(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<(), Fail> {
    let effects = on_all(s, |live| std::mem::take(&mut live.effects))?;
    for effect in effects {
        let r = act(s, t, effect);
        super::failed(s, r);
    }
    Ok(())
}

/// zombie.characters.animals.AnimalManagerMain.fromWorker
fn from_worker(s: &Rc<JavaStatics>, t: &mut KahluaThread, loading: bool) -> Result<(), Fail> {
    let new = with_population(s, t, |p, _| std::mem::take(&mut p.to_main))?;
    let Some(new) = new.filter(|n| !n.is_empty()) else {
        return Ok(());
    };
    with_live(s, t, |live, cx| {
        for group in new {
            let mut group = group.borrow_mut();
            let (gx, gy, gz) = (group.x, group.y, group.z);
            let at = (
                pz_math::fastfloor(gx),
                pz_math::fastfloor(gy),
                pz_math::fastfloor(gz),
            );
            if !cx.ground.loaded(at) {
                continue;
            }
            let min_x = (pz_math::fastfloor(at.0 as f32 / 8.0) * 8) as f32;
            let min_y = (pz_math::fastfloor(at.1 as f32 / 8.0) * 8) as f32;
            let [fx, fy] = group.forward_direction;
            let mut keys: Vec<Key> = Vec::new();
            for mut a in std::mem::take(&mut group.animals) {
                if a.virtual_id == 0.0 && a.migration_group.as_deref().is_none_or(str::is_empty) {
                    (a.x, a.y) = (gx, gy);
                } else {
                    let x = gx + cx.rand.next_range(-3, 3) as f32;
                    let y = gy + cx.rand.next_range(-3, 3) as f32;
                    a.x = pz_math::clamp(x, min_x + 0.1f32, min_x + 8.0f32 - 0.1f32);
                    a.y = pz_math::clamp(y, min_y + 0.1f32, min_y + 8.0f32 - 0.1f32);
                }
                a.z = gz;
                a.dir = IsoDirections::from_index(cx.rand.next(8));
                a.virtual_id = group.id;
                a.migration_group.clone_from(&group.migration_group);
                let (x, y) = (cx.rand.next(360) as f32, cx.rand.next(360) as f32);
                let key = live.insert(a);
                live.add_to_world(key);
                let tile = live.get(key).map_or(at, |a| a.tile());
                let here = cx.ground.loaded(tile).then_some(tile);
                let zone = live.zone_at(tile);
                if let Some(a) = live.get_mut(key) {
                    a.set_forward(fx + x, fy + y);
                    a.current = here;
                    a.last = here;
                    if !loading && zone.is_some() {
                        a.animal.from_meta = true;
                    }
                }
                keys.push(key);
            }
            // the mothers a loaded group remembers by id
            for key in &keys {
                let id = live.get(*key).and_then(|a| a.animal.mother);
                let of_group = |k: &&Key| live.get(**k).map(|a| a.animal.animal_id) == id;
                let mother = id.and_then(|_| keys.iter().find(of_group).copied());
                if let Some(mother) = mother.filter(|m| m != key) {
                    live.set_mother(*key, mother);
                }
            }
        }
        Ok(())
    })
}

/// The hutches a chunk brought, which their animals live in from now on
fn take_hutches(s: &Rc<JavaStatics>, t: &mut KahluaThread, chunk: (i32, i32)) -> Result<(), Fail> {
    for i in 0..64 {
        let at: Square = (chunk.0 * 8 + i % 8, chunk.1 * 8 + i / 8, 0);
        let Some(u) = objects::object_of(s, at, "IsoHutch")? else {
            continue;
        };
        let o = super::super::exposed_doors::map_object(&u)?;
        if objects::hutch_save(s, o)?.master.is_some() {
            hutch::take_over(s, t, at)?;
        }
    }
    Ok(())
}

/// zombie.characters.animals.AnimalPopulationManager.removeChunkFromWorld of the chunks that left
fn unload(s: &Rc<JavaStatics>, t: &mut KahluaThread, gone: &[(i32, i32)]) -> Result<(), Fail> {
    with_population(s, t, |p, _| {
        for (x, y) in gone {
            p.unload_chunk(*x, *y);
        }
    })?;
    let chunk = |x: f32, y: f32| (pz_math::fastfloor(x / 8.0), pz_math::fastfloor(y / 8.0));
    let keys: Vec<Key> = on_all(s, |live| {
        let here = live.iter().filter(|(_, a)| {
            let lives = a.in_world && !a.deleted && a.hutch.is_none() && !a.in_container;
            lives && a.vehicle.is_none() && gone.contains(&chunk(a.animal.x, a.animal.y))
        });
        here.map(|(k, _)| k).collect()
    })?;
    if !keys.is_empty() {
        virtualize(s, t, &keys)?;
    }
    with_live(s, t, |live, cx| {
        live.zones_unloading(cx);
        let hutches: Vec<Square> = live.hutches.keys().copied().collect();
        for at in hutches {
            if !gone.contains(&chunk(at.0 as f32, at.1 as f32)) {
                continue;
            }
            // its animals went to the save with the object (`hutch::store`)
            let Some(h) = live.hutches.remove(&at) else {
                continue;
            };
            let nested = h.nest_boxes.iter().filter_map(|n| n.animal);
            let dead = h.dead_bodies_inside.values().copied();
            let all: Vec<Key> = h
                .animal_inside
                .values()
                .copied()
                .chain(nested)
                .chain(dead)
                .collect();
            for key in all {
                live.take(key);
            }
        }
        Ok(())
    })
}

/// `getAdvancedAnimator()` and `getActionContext()` of the animals that have none yet
fn give_animations(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    let without: Vec<(Key, String, Option<String>)> = on_all(s, |live| {
        let none = live.iter().filter(|(_, a)| a.in_world && a.anim.is_none());
        none.map(|(k, a)| {
            let def = &a.animal.adef;
            (
                k,
                def.animset.clone().unwrap_or_default(),
                def.body_model_str.clone(),
            )
        })
        .collect()
    })?;
    for (key, set, model) in without {
        let Some(assets) = assets_of(s, &set, model.as_deref())? else {
            continue;
        };
        let seed = super::draw(s, |r| i64::from(r.next(i32::MAX)))?;
        let anim = AnimalAnim::new(&assets, seed);
        on_animal(s, key, |a| a.anim = Some(anim))?;
    }
    Ok(())
}

/// The assets of an `animset`, loaded by the first that asks
pub(super) fn assets_of(
    s: &Rc<JavaStatics>,
    set: &str,
    model: Option<&str>,
) -> Result<Option<AnimalAnimAssets>, Fail> {
    let known = s.state.live_animals.anim_assets.borrow().get(set).cloned();
    if let Some(known) = known {
        return Ok(known);
    }
    let assets = load_assets(s, set, model)?;
    let mut all = s.state.live_animals.anim_assets.borrow_mut();
    all.insert(set.to_string(), assets.clone());
    Ok(assets)
}

/// ActionGroup.getActionGroup and AnimationSet.GetAnimationSet of an `animset`, with the clips of the model's
/// `animationsMesh`; None (said once) when a file of them does not load
fn load_assets(
    s: &Rc<JavaStatics>,
    set: &str,
    model: Option<&str>,
) -> Result<Option<AnimalAnimAssets>, Fail> {
    let client = new_game_player::client(s)?;
    let shared = new_game_player::shared(&client)?;
    let load = || -> Result<AnimalAnimAssets, String> {
        let model = model.ok_or("no bodyModel")?;
        let script = shared.scripts.get_model_script(model);
        let mesh = script.and_then(|m| m.animations_mesh.as_deref());
        let mesh = mesh.ok_or_else(|| format!("{model}: no animationsMesh"))?;
        let fs = &client.fs;
        let (motion_scale, rotation_scale) = load_defaults(fs)?;
        Ok(AnimalAnimAssets {
            action_group: ActionGroups::default().get_action_group_rc(fs, set),
            anim_set: AnimationSets::default().get_animation_set_rc(fs, set, false)?,
            clips: AnimationClips::shared_with_keyframes(fs, mesh)?,
            motion_scale,
            rotation_scale,
        })
    };
    match load() {
        Ok(assets) => Ok(Some(assets)),
        Err(e) => {
            let line = format!("the animations of {set}: {e}");
            s.state.live_animals.trouble.borrow_mut().push(line);
            Ok(None)
        }
    }
}

/// The world's own tables reach the animals: the virtual ones and the designation zones of the save
fn start(s: &Rc<JavaStatics>, save_dir: PathBuf, zones: &[DesignationZone]) -> Result<(), Fail> {
    let generator = match super::paths::ZoneGenerator::new(s, &save_dir) {
        Ok(g) => Some(g),
        Err(e) => {
            let line = format!("ZoneGenerator: {}", text(e));
            s.state.live_animals.trouble.borrow_mut().push(line);
            None
        }
    };
    s.state.live_animals.tracks.borrow_mut().generator = generator;
    let population = with_grid(s, |g, _| {
        Ok(AnimalPopulation::new(AnimalZoneGrid::of(g), Some(save_dir)))
    })?;
    s.state.live_animals.tracks.borrow_mut().population = Some(population);
    on_all(s, |live| {
        let ours = zones.iter().filter(|z| z.zone_type == ZONE_TYPE);
        for saved in ours {
            if live.zone(saved.id).is_none() {
                live.zones.push(DesignationZoneAnimal::from_saved(saved));
            }
        }
    })
}

/// zombie.iso.objects.IsoHutch.save of every hutch, as its object holds it from now on
fn store_hutches(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    let all: Vec<Square> = on_all(s, |live| live.hutches.keys().copied().collect())?;
    for at in all {
        if super::is_loaded(s, at)? {
            hutch::store(s, at)?;
        }
    }
    Ok(())
}

fn step(s: &Rc<JavaStatics>, t: &mut KahluaThread, loading: bool) -> Result<(), Fail> {
    let host = &s.state.live_animals.host;
    let now = s.state.vehicles.chunks.borrow().clone();
    let had = host.chunks.replace(now.clone());
    let new: Vec<(i32, i32)> = now.difference(&had).copied().collect();
    let gone: Vec<(i32, i32)> = had.difference(&now).copied().collect();
    if !gone.is_empty() {
        let r = unload(s, t, &gone);
        super::failed(s, r);
    }
    if !new.is_empty() {
        let r = with_population(s, t, |p, cx| {
            for (x, y) in &new {
                p.load_chunk(*x, *y, cx);
            }
        });
        super::failed(s, r);
        for chunk in &new {
            let r = take_hutches(s, t, *chunk);
            super::failed(s, r);
        }
        let r = ranch::add_ranch_animals(s, t, &new);
        super::failed(s, r);
    }
    let r = from_worker(s, t, loading);
    super::failed(s, r);
    let r = give_animations(s);
    super::failed(s, r);

    let tick = tick_of(s, t)?;
    // IsoAnimal.update of one that hangs on a hook
    let hanging: Vec<Key> = on_all(s, |live| {
        let on = live.iter().filter(|(_, a)| {
            let to = a.animal.attach_back_to_hook;
            a.in_world && !a.deleted && a.animal.on_hook && to.0 > 0 && to.1 > 0
        });
        on.map(|(k, _)| k).collect()
    })?;
    for key in hanging {
        let r = animal::reattach_back_to_hook(s, t, key);
        super::failed(s, r);
    }
    let errors = with_live(s, t, |live, cx| Ok(live.tick(cx)))?;
    s.state.live_animals.trouble.borrow_mut().extend(errors);

    let minute = tick.env.calendar_millis / 60_000;
    let store = host.minute.replace(minute) != minute;
    let r = objects::update_hooks(s, t, tick.env.multiplier, tick.world_age_hours);
    super::failed(s, r);
    let r = trailer::tick(s, t, store);
    super::failed(s, r);
    let r = inventory::tick(s, t, store);
    super::failed(s, r);
    let r = egg::tick(s, t);
    super::failed(s, r);
    if store {
        let r = corpse::update_bodies(s, t);
        super::failed(s, r);
        let r = store_hutches(s);
        super::failed(s, r);
    }
    let r = voices::update(s, t);
    super::failed(s, r);
    // IsoWorld.update's AnimalZones.updateVirtualAnimals
    let r = with_population(s, t, |p, cx| p.update_virtual_animals(cx));
    super::failed(s, r);
    Ok(())
}

impl MenuSession {
    /// The animals' part of a frame, once the world's chunks of this frame are known (`vehicles::host`).
    pub fn tick_animals(&mut self) {
        let s = Rc::clone(&self.lm.statics);
        let host = &s.state.live_animals.host;
        let loading = !host.started.get();
        if loading {
            // no meta grid: no world yet
            if s.state.map_zones.borrow().grid.is_none() {
                return;
            }
            let save = PathBuf::from(GameLoadingHost::current_save_dir(self));
            let meta = self.world_load.map_meta.as_ref();
            let zones = meta.map_or(&[][..], |m| &m.designation_zones);
            let r = start(&s, save, zones);
            super::failed(&s, r);
            host.started.set(true);
        }
        if exposed_ui::ui_manager(&s).borrow().speed.is_game_paused() {
            return;
        }
        let r = step(&s, &mut self.lm.thread, loading);
        super::failed(&s, r);
        for line in s.state.live_animals.trouble.take() {
            // each once: a failure of one animal comes back every frame
            if host.told.borrow().len() < 200 && host.told.borrow_mut().insert(line.clone()) {
                eprintln!("animals: {line}");
            }
        }
    }

    /// The zones of `map_meta.bin`: the ones of the animals are the live ones now.
    pub(in crate::zombie::lua) fn animal_zones_to_save(&self, zones: &mut Vec<DesignationZone>) {
        let s = &self.lm.statics;
        if !s.state.live_animals.host.started.get() {
            return;
        }
        if let Ok(live) = on_all(s, |live| live.saved_zones()) {
            zones.retain(|z| z.zone_type != ZONE_TYPE);
            zones.extend(live);
        }
    }

    /// zombie.characters.animals.AnimalPopulationManager.save: the real animals go to the files of their cells with
    /// the virtual ones; then `map_animals.bin` (IsoMetaGrid.save). What fails is given back.
    pub(in crate::zombie::lua) fn save_animals(&mut self) -> Vec<String> {
        let s = Rc::clone(&self.lm.statics);
        if !s.state.live_animals.host.started.get() {
            return Vec::new();
        }
        let r = save_all(&s, &mut self.lm.thread);
        let mut errors: Vec<String> = Vec::new();
        match r {
            Ok(Some(bytes)) => self.write_to_save("map_animals.bin", &bytes),
            Ok(None) => {}
            Err(e) => errors.push(format!("animals: {}", text(e))),
        }
        errors.append(&mut s.state.live_animals.trouble.take());
        errors
    }
}

fn save_all(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<Option<Vec<u8>>, Fail> {
    let r = store_hutches(s);
    super::failed(s, r);
    // AnimalManagerMain.saveRealAnimals; through `with_live`, so that what Lua wrote in their tables is there
    let (keys, animals): (Vec<Key>, Vec<_>) = with_live(s, t, |live, _| {
        let real = live.iter().filter(|(_, a)| {
            let lives = a.in_world && !a.deleted && a.hutch.is_none() && !a.in_container;
            lives && a.vehicle.is_none()
        });
        let real = real.map(|(k, a)| {
            let forward = [a.forward.x, a.forward.y];
            (k, (a.animal.clone(), forward, a.last_cell_saved_to))
        });
        Ok(real.unzip())
    })?;
    let saved_before = s.state.live_animals.host.saved_to.take();
    let now = super::now_millis(s);
    let done = with_population(s, t, |p, cx| {
        for (_, cell) in saved_before.iter().filter(|(k, _)| !keys.contains(k)) {
            // IsoAnimal.removeFromWorld's `AnimalManagerMain.removeFromWorld`
            p.remove_from_world(Some(*cell), cx);
        }
        let to = p.save_real_animals(animals, cx);
        p.save(now);
        p.save_metacells();
        (to, p.zones.save())
    })?;
    let Some((to, zones)) = done else {
        return Ok(None);
    };
    on_all(s, |live| {
        let mut saved = s.state.live_animals.host.saved_to.borrow_mut();
        for (key, cell) in keys.iter().zip(to) {
            if let Some(a) = live.get_mut(*key) {
                a.last_cell_saved_to = cell;
            }
            if let Some(cell) = cell {
                saved.insert(*key, cell);
            }
        }
    })?;
    zones.map(Some).map_err(thrown)
}
