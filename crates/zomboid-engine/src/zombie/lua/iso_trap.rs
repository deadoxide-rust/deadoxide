//! zombie.iso.objects.IsoTrap in the menu session: the devices put on the ground (noise makers, smoke bombs, pipe bombs)
//! with their timer, their sensor, their remote control and their noise.
//!
//! Whom a blast hits: `trap_hits`. NOT PORTED: animals, for the sensor and for the blast.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::appliances::world_age_hours;
use super::exposed_doors::{change_at, map_object, on, receiver, request, WorldRequest};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, want_args,
};
use super::exposed_player::{
    square_arg, square_object, GridSquareObject, IsoPlayerObject, MapObjectObject,
};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{loose_item, read_item};
use super::trap_hits::{explosion, Blast, BlastKind, BlastWeapon};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::audio::audio_system::EmitterOwner;
use crate::zombie::characters::iso_zombie_hit::HitWeapon;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_float, script_int, script_str,
};
use crate::zombie::iso::chunk_save::{ClassSave, TrapSave};
use crate::zombie::iso::iso_grid_square::{line_clear, GetSquare, TestResults};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::zombie::scripting::item::Item as ScriptItem;

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;
type At = (i32, i32, i32);

pub(super) const CLASS: &str = "zombie.iso.objects.IsoTrap";

/// What a trap has that its save does not.
struct Trap {
    object: Rc<MapObjectObject>,
    /// `weapon`, once Lua or the update asked for it
    weapon: RefCell<Option<Value>>,
    /// `beep`: GameTimer.start
    beep: Cell<f64>,
    last_world_sound_time: Cell<f32>,
    /// weapon.getAttackTargetSquare: the square of a new trap, none for one read from the save
    target_square: Cell<Option<At>>,
    /// it is in IsoCell.processIsoObject
    running: Cell<bool>,
    emitter: EmitterOwner,
}

/// The traps, on a square or not yet, and the clock of zombie.core.utils.OnceEvery, which only their sensor asks here.
#[derive(Default)]
pub struct Traps {
    all: RefCell<Vec<Rc<Trap>>>,
    /// What the blasts do to the scene's zombies, for the scene to take
    pub blasts: RefCell<Vec<Blast>>,
    current_millis: Cell<i64>,
    prev_millis: Cell<i64>,
    milli_fraction: Cell<f32>,
}

impl Traps {
    /// zombie.core.utils.OnceEvery.update, then `new OnceEvery(1.0F).Check()`
    fn sensor_check(&self, delta_seconds: f32) -> bool {
        let prev = self.current_millis.get();
        let delta = delta_seconds * 1000.0f32 + self.milli_fraction.get();
        let whole = delta as i64;
        self.milli_fraction.set(delta - whole as f32);
        self.prev_millis.set(prev);
        self.current_millis.set(prev + whole);
        prev % 1000 > (prev + whole) % 1000 || 1000 < whole
    }
}

/// `getObjectIndex() != -1`
fn on_square(o: &MapObjectObject) -> bool {
    o.loose.object.borrow().is_none()
}

fn state(s: &Js, o: &MapObjectObject) -> Result<TrapSave, Fail> {
    let of = |o: &IsoObject| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::Trap(v)) => Ok((**v).clone()),
        _ => Err(npe()),
    };
    if let Some(o) = &*o.loose.object.borrow() {
        return of(o);
    }
    on(s, o, |_, o, _, _| of(o))
}

fn set_state(s: &Js, o: &MapObjectObject, v: TrapSave) -> Result<(), Fail> {
    let class = ClassSave::Trap(Box::new(v));
    if let Some(o) = &mut *o.loose.object.borrow_mut() {
        o.save.get_or_insert_default().class = class;
        return Ok(());
    }
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, |o| {
        o.save.get_or_insert_default().class = class.clone();
    })?;
    let class = Box::new(class);
    request(s, WorldRequest::Class { at, index, class });
    Ok(())
}

/// The part of the object that Lua does not see.
fn trap_of(s: &Js, o: &MapObjectObject) -> Result<Rc<Trap>, Fail> {
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let mut all = s.state.traps.all.borrow_mut();
    if let Some(v) = all.iter().find(|v| Rc::ptr_eq(&v.object, &me)) {
        return Ok(v.clone());
    }
    let v = Rc::new(Trap {
        object: me,
        weapon: RefCell::default(),
        beep: Cell::new(world_age_hours(s)),
        last_world_sound_time: Cell::new(0.0),
        target_square: Cell::new(None),
        running: Cell::new(false),
        emitter: Default::default(),
    });
    all.push(v.clone());
    Ok(v)
}

/// `getItem`, `getHandWeapon`: `weapon`
fn weapon_of(s: &Js, t: &Trap) -> Result<Option<Value>, Fail> {
    if t.weapon.borrow().is_none() {
        let item = state(s, &t.object)?.item;
        *t.weapon.borrow_mut() = item.map(|i| loose_item(*i)).transpose()?;
    }
    Ok(t.weapon.borrow().clone())
}

/// The square's traps of a chunk that is loaded.
pub(super) fn chunk_loaded(s: &Js, found: &[(At, usize)]) -> Result<(), Fail> {
    for (at, index) in found {
        if let Object::Userdata(u) = super::exposed_doors::object_at(s, *at, Some(*index))? {
            let trap = trap_of(s, map_object(&u)?)?;
            trap.running.set(true);
            restore_sprite(s, &trap)?;
        }
    }
    Ok(())
}

pub(super) fn chunk_gone(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) {
    let all = state.traps.all.borrow().clone();
    for t in all {
        if (t.object.at.0.div_euclid(8), t.object.at.1.div_euclid(8)) == (wx, wy) {
            remove_from_world(state, &t);
        }
    }
}

/// zombie.iso.objects.IsoTrap.removeFromWorld
fn remove_from_world(state: &super::exposed_methods::State, t: &Rc<Trap>) {
    if let (Some(id), Some(audio)) = (t.emitter.take(), state.audio.borrow().clone()) {
        let mut a = audio.system.borrow_mut();
        let noisy = match t.object.loose.object.borrow().as_deref() {
            Some(o) => noise_started(o),
            None => {
                let grid = state.world_grid.borrow().clone();
                let (x, y, z) = t.object.at;
                grid.is_some_and(|g| {
                    // lent while the chunk is replaced: its traps' noise ends with it
                    let Ok(g) = g.try_borrow() else {
                        return true;
                    };
                    let q = g.get_grid_square(x, y, z);
                    let o = q.and_then(|q| q.objects.get(t.object.index.get()));
                    // named so that the borrow of the grid ends after it
                    #[allow(clippy::let_and_return)]
                    let noisy = o.is_some_and(noise_started);
                    noisy
                })
            }
        };
        if noisy {
            let (e, core) = a.emitter(id);
            e.stop_all(core);
        }
        a.return_ownership_of_emitter(id);
    }
    let mut all = state.traps.all.borrow_mut();
    all.retain(|o| !Rc::ptr_eq(o, t));
}

/// `noiseStartTime > 0`
fn noise_started(o: &IsoObject) -> bool {
    matches!(
        o.save.as_ref().map(|v| &v.class),
        Some(ClassSave::Trap(v)) if v.noise_start_time > 0.0
    )
}

fn stop_all_sounds(state: &super::exposed_methods::State, t: &Trap) {
    if let (Some(id), Some(audio)) = (t.emitter.get(), state.audio.borrow().clone()) {
        let mut a = audio.system.borrow_mut();
        let (e, core) = a.emitter(id);
        e.stop_all(core);
    }
}

/// The sound of a trap on no square: an emitter of the world that nobody owns.
fn play_loose(s: &Js, (x, y, z): At, name: &str) {
    if let Some(audio) = s.state.audio.borrow().clone() {
        let mut a = audio.system.borrow_mut();
        let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        let (e, core) = a.emitter(id);
        e.play_sound(core, name);
    }
}

/// `getOrCreateEmitter().playSound(name)`; `once`: only when the emitter is not playing it
fn play(s: &Js, t: &Trap, name: &str, once: bool) {
    let Some(audio) = s.state.audio.borrow().clone() else {
        return;
    };
    let mut a = audio.system.borrow_mut();
    let id = t.emitter.get().unwrap_or_else(|| {
        let (x, y, z) = t.object.at;
        let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        t.emitter.set(Some(id));
        a.take_ownership_of_emitter(id);
        id
    });
    let (e, core) = a.emitter(id);
    if !(once && e.is_playing_name(name)) {
        e.play_sound(core, name);
    }
}

/// The picture `initSprite` takes: the placed sprite, else the item's icon (the noise makers), else a sack.
fn sprite_name(script: &ScriptItem) -> String {
    let text = |name: &str| script_str(script, name).filter(|v| !v.is_empty());
    match (text("placedSprite"), text("icon")) {
        (Some(v), _) => v.to_string(),
        (None, Some(icon)) if icon != "None" => format!("Item_{icon}"),
        _ => "media/inventory/world/WItem_Sack.png".into(),
    }
}

/// zombie.iso.objects.IsoTrap.initSprite.
/// The world scene draws only a placed sprite; the icon and its `scaleWorldIcon` are drawn with the items on the ground
/// (the client's `ground_items`), as is the device's model.
fn init_sprite(sprites: &mut IsoSpriteManager, name: &str) -> SpriteRef {
    match sprites.named_map.get(name) {
        Some(r) => *r,
        None => sprites.create_sprite(Some(name)),
    }
}

/// IsoTrap.load: `initSprite(weapon)`. A sprite without an id is not in the file.
fn restore_sprite(s: &Js, trap: &Trap) -> Result<(), Fail> {
    let o = &trap.object;
    if on(s, o, |_, o, _, _| Ok(o.sprite.is_some()))? {
        return Ok(());
    }
    let Some(w) = weapon_of(s, trap)? else {
        return Ok(());
    };
    let name = super::container_items::with_script_and_all(s, &w, |_, i, _| sprite_name(i))?;
    let sprite =
        super::exposed_sprites::with_sprites(s, |t| Ok(init_sprite(&mut t.sprites, &name)))?;
    change_at(s, o.at, o.index.get(), |o| o.sprite = Some(sprite))
}

/// `new IsoTrap(attacker, weapon, cell, square)`
fn new_trap(s: &Js, weapon: &Value, q: &GridSquareObject) -> Result<Rc<MapObjectObject>, Fail> {
    let bytes = |i: &InventoryItem| super::floor_items::saved_bytes(s, i, i);
    let (item, explosion_timer) = read_item(weapon, |i| {
        let timer = match &i.kind {
            ItemKind::Weapon(w) => w.explosion_timer,
            _ => return Err(npe()),
        };
        Ok((i.clone(), timer))
    })?;
    let raw_item = bytes(&item)?;
    let (mut save, sprite) =
        super::container_items::with_script_and_all(s, weapon, |i, script, _| {
            let text = |name: &str| script_str(script, name).map(str::to_string);
            let sensor_range = script_int(script, "sensorRange");
            let save = TrapSave {
                sensor_range,
                fire_starting_chance: script_int(script, "fireStartingChance"),
                fire_starting_energy: script_int(script, "fireStartingEnergy"),
                fire_range: script_int(script, "fireRange"),
                explosion_power: script_int(script, "explosionPower"),
                explosion_range: script_int(script, "explosionRange"),
                explosion_duration: script_int(script, "explosionDuration"),
                explosion_start_time: 0.0,
                smoke_range: script_int(script, "smokeRange"),
                noise_range: script_int(script, "noiseRange"),
                noise_duration: script_int(script, "noiseDuration"),
                noise_start_time: 0.0,
                extra_damage: script_float(script, "extraDamage"),
                remote_control_id: i.remote_control_id,
                timer_before_explosion: explosion_timer,
                count_down_sound: text("countDownSound"),
                explosion_sound: text("explosionSound"),
                item: None,
                raw_item: Vec::new(),
                instant_explosion: is_instant(i, script, explosion_timer),
            };
            (save, sprite_name(script))
        })?;
    save.item = Some(Box::new(item));
    save.raw_item = raw_item;
    let object = super::exposed_sprites::with_sprites(s, |t| {
        let sprite = init_sprite(&mut t.sprites, &sprite);
        let mut o = IsoObject::new(ObjectKind::IsoTrap, Some(sprite));
        let v = o.save.get_or_insert_default();
        v.sprite_id = t.sprites.sprite(sprite).id;
        v.class = ClassSave::Trap(Box::new(save));
        Ok(o)
    })?;
    let o = MapObjectObject::loose((q.x, q.y, q.z), CLASS);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    Ok(o)
}

/// zombie.inventory.types.HandWeapon.isInstantExplosion
fn is_instant(i: &InventoryItem, script: &ScriptItem, explosion_timer: i32) -> bool {
    explosion_timer <= 0
        && script_int(script, "sensorRange") <= 0
        && i.remote_control_id == -1
        && !script_bool(script, "canBeRemote")
}

/// zombie.iso.objects.IsoTrap.place
fn place(s: &Js, t: &mut KahluaThread, u: &Value) -> Result<(), Fail> {
    let o = map_object(u)?;
    let q = square_object(&s.state, o.at.0, o.at.1, o.at.2);
    let q = q.as_any().downcast_ref::<GridSquareObject>();
    super::building::add_object(s, q.ok_or_else(npe)?, u, -1, false)?;
    let trap = trap_of(s, o)?;
    trap.running.set(true);
    // HandWeapon.isInstantExplosion, not the trap's own flag
    let instant = match weapon_of(s, &trap)? {
        Some(w) => super::container_items::with_script_and_all(s, &w, |i, script, _| {
            let timer = match &i.kind {
                ItemKind::Weapon(w) => w.explosion_timer,
                _ => 0,
            };
            is_instant(i, script, timer)
        })?,
        None => false,
    };
    if instant {
        trigger_explosion(s, t, &trap)?;
    }
    Ok(())
}

/// zombie.iso.objects.IsoTrap.triggerExplosion
fn trigger_explosion(s: &Js, t: &mut KahluaThread, trap: &Rc<Trap>) -> Result<(), Fail> {
    let at = trap.object.at;
    let me: Value = trap.object.clone();
    let square = square_object(&s.state, at.0, at.1, at.2);
    let args = [Object::Userdata(me.clone()), Object::Userdata(square)];
    s.events
        .trigger_event("OnThrowableExplode", &s.env()?, t, &args)?;
    let mut v = state(s, &trap.object)?;
    v.timer_before_explosion = 0;
    let now = world_age_hours(s) as f32;
    // playExplosionSound
    if let Some(sound) = v
        .explosion_sound
        .as_deref()
        .filter(|n| !n.trim().is_empty())
    {
        if !on_square(&trap.object) {
            if v.instant_explosion {
                play_loose(s, at, sound);
            }
        } else {
            if v.noise_range > 0 && v.noise_duration > 0 {
                v.noise_start_time = now;
            }
            play(s, trap, sound, true);
            if sound.eq_ignore_ascii_case("SmokeBombLoop") {
                play(s, trap, "SmokeBombExplode", false);
            }
        }
    }
    if v.noise_range > 0 {
        noise(s, t, at, v.noise_range)?;
    } else if v.explosion_sound.is_some() {
        noise(s, t, at, 50)?;
    }
    if v.explosion_range > 0 {
        let weapon = blast_weapon(s, trap)?;
        circle_explosion(s, t, at, &v, v.explosion_range, Mode::Explosion(&weapon))?;
    }
    if v.fire_range > 0 {
        circle_explosion(s, t, at, &v, v.fire_range, Mode::Fire)?;
    }
    if v.smoke_range > 0 {
        circle_explosion(s, t, at, &v, v.smoke_range, Mode::Smoke)?;
    }
    if v.explosion_duration > 0 {
        if v.explosion_start_time == 0.0 {
            v.explosion_start_time = now;
        }
        return set_state(s, &trap.object, v);
    }
    set_state(s, &trap.object, v)?;
    let reused = match weapon_of(s, trap)? {
        Some(w) => super::container_items::with_script_and_all(s, &w, |_, i, _| {
            script_bool(i, "canBeReused")
        })?,
        None => false,
    };
    if !reused {
        remove(s, trap)?;
    }
    Ok(())
}

/// zombie.iso.objects.IsoTrap.ExplosionMode
#[derive(Clone, Copy)]
enum Mode<'a> {
    Explosion(&'a BlastWeapon),
    Fire,
    Smoke,
}

/// The distance and the line of sight drawCircleExplosion and refreshSmokeBombSmoke ask of a square.
fn reached(s: &Js, (x, y, z): At, to: At, radius: i32) -> Result<bool, Fail> {
    let (dx, dy) = (to.0 as f32 - x as f32, to.1 as f32 - y as f32);
    if (f64::from(dx * dx + dy * dy)).sqrt() as f32 > radius as f32 {
        return Ok(false);
    }
    let r = super::exposed_player::with_tables(s, |g, t| {
        Ok(line_clear(
            &t.sprites, &t.alias, g, x, y, z, to.0, to.1, to.2, false, 10000, false,
        ))
    })?;
    Ok(!matches!(
        r,
        TestResults::Blocked | TestResults::ClearThroughClosedDoor
    ))
}

/// `getHandWeapon` as a blast's hits read it
fn blast_weapon(s: &Js, trap: &Trap) -> Result<BlastWeapon, Fail> {
    let weapon = weapon_of(s, trap)?.ok_or_else(npe)?;
    let (hit, damage) = super::container_items::with_script_and_all(s, &weapon, |_, i, _| {
        let damage = (script_float(i, "minDamage"), script_float(i, "maxDamage"));
        (HitWeapon::from_explosive(i), damage)
    })?;
    let at = trap.target_square.get();
    Ok(BlastWeapon {
        weapon: Rc::new(hit.map_err(|e| super::item_place::not_ported(&e))?),
        damage,
        from: at.map(|(x, y, z)| [x as f32, y as f32, z as f32]),
    })
}

/// zombie.iso.objects.IsoTrap.drawCircleExplosion. Outside multiplayer there is no NonPvpZone.
fn circle_explosion(
    s: &Js,
    t: &mut KahluaThread,
    at: At,
    v: &TrapSave,
    radius: i32,
    mode: Mode,
) -> Result<(), Fail> {
    let radius = radius.min(15);
    let (chance, power) = (v.fire_starting_chance, v.fire_starting_energy);
    for x in at.0 - radius..=at.0 + radius {
        for y in at.1 - radius..=at.1 + radius {
            let to = (x, y, at.2);
            if !reached(s, at, to, radius)? || !super::fire::has_square(s, to) {
                continue;
            }
            let start_fire = super::fire::next(s, 100) < chance;
            match mode {
                Mode::Smoke => {
                    if start_fire {
                        super::fire::start_smoke(s, to, true, power, 0)?;
                    }
                    let mut blasts = s.state.traps.blasts.borrow_mut();
                    blasts.push(Blast {
                        at: to,
                        kind: BlastKind::Smoke,
                    });
                }
                Mode::Explosion(weapon) => {
                    let burn_square = super::fire::next(s, 100) < chance;
                    if v.explosion_power > 0 && burn_square {
                        super::fire::burn(s, t, to)?;
                    }
                    explosion(s, t, &s.state.traps, to, v, weapon)?;
                    if start_fire {
                        super::fire::start_fire(s, t, to, true, power, 0)?;
                    }
                }
                Mode::Fire => {
                    if start_fire {
                        super::fire::start_fire(s, t, to, true, power, 0)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// `f` of the player, if they stand on the square
pub(super) fn with_player_on(
    s: &Js,
    at: At,
    f: impl FnOnce(&Rc<IsoPlayerObject>) -> Result<(), Fail>,
) -> Result<(), Fail> {
    let player = s.state.iso_players.borrow().first().cloned().flatten();
    let Some(Object::Userdata(u)) = player else {
        return Ok(());
    };
    let p = u
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .and_then(|p| p.inventory.owner.upgrade())
        .ok_or_else(npe)?;
    let on = {
        let m = &p.player.borrow().character.moving;
        (fastfloor(m.x), fastfloor(m.y), fastfloor(m.z)) == at
    };
    if on {
        return f(&p);
    }
    Ok(())
}

/// `WorldSoundManager.instance.addSound(null, x, y, z, radius, 1)`
fn noise(s: &Js, t: &mut KahluaThread, (x, y, z): At, radius: i32) -> Result<(), Fail> {
    s.state.vehicles.add_world_sound([x, y, z], radius, 1);
    super::fishing::world_sound(s, t, (x, y, z), (radius, 1), Object::Nil)
}

/// `removeFromWorld(); removeFromSquare()`
fn remove(s: &Js, trap: &Rc<Trap>) -> Result<(), Fail> {
    let at = trap.object.at;
    remove_from_world(&s.state, trap);
    let q = square_object(&s.state, at.0, at.1, at.2);
    let q = q.as_any().downcast_ref::<GridSquareObject>();
    let u: Value = trap.object.clone();
    super::floor_items::remove_from_square(s, q.ok_or_else(npe)?, &u)?;
    Ok(())
}

pub(super) fn update_all(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    let mut delta = 0.0;
    super::exposed_game_time::with_game_time(s, |g| delta = g.get_time_delta());
    let sensor = s.state.traps.sensor_check(delta);
    let mut all = s.state.traps.all.borrow().clone();
    all.retain(|o| o.running.get());
    if all.is_empty() {
        return Ok(());
    }
    let minutes = {
        let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
        let v = o.0.borrow().get_day_length_minutes();
        v
    };
    let mut first = Ok(());
    for trap in all {
        if !on_square(&trap.object) || state(s, &trap.object).is_err() {
            // taken away by Lua, or its chunk is gone
            remove_from_world(&s.state, &trap);
        } else if let Err(e) = update(s, t, &trap, minutes, sensor) {
            first = first.and(Err(e));
        }
    }
    first
}

/// zombie.iso.objects.IsoTrap.update
fn update(
    s: &Js,
    t: &mut KahluaThread,
    trap: &Rc<Trap>,
    day_minutes: i32,
    sensor: bool,
) -> Result<(), Fail> {
    let o = &trap.object;
    let mut v = state(s, o)?;
    let age = world_age_hours(s);
    // GameTimer(1).check()
    let period = 1.0 / f64::from(day_minutes) * 24.0 / 60.0;
    if v.timer_before_explosion > 0 && age - trap.beep.get() > period {
        trap.beep.set(age);
        v.timer_before_explosion -= 1;
        set_state(s, o, v.clone())?;
        if v.timer_before_explosion == 0 {
            // triggerExplosion(boolean sensor)
            if v.sensor_range <= 0 {
                trigger_explosion(s, t, trap)?;
                if !on_square(o) {
                    return Ok(());
                }
                v = state(s, o)?;
            }
        } else if let Some(w) = weapon_of(s, trap)? {
            if read_item(&w, |i| Ok(i.full_type.ends_with("Triggered")))? {
                let sound = match v.count_down_sound.as_deref() {
                    Some(sound) if !sound.trim().is_empty() => sound,
                    _ if v.timer_before_explosion == 1 => "TrapTimerExpired",
                    _ => "TrapTimerLoop",
                };
                play(s, trap, sound, false);
            }
        }
    }
    let now = age as f32;
    let scale = 60.0f32 / day_minutes as f32;
    // updateExplosionDuration
    if v.is_exploding() {
        let start = v.explosion_start_time.min(now);
        if start != v.explosion_start_time {
            v.explosion_start_time = start;
            set_state(s, o, v.clone())?;
        }
        if now - start > v.explosion_duration as f32 / 60.0 * scale {
            stop_all_sounds(&s.state, trap);
            remove(s, trap)?;
            return Ok(());
        }
        if v.smoke_range > 0 && on_square(o) {
            let radius = v.smoke_range;
            for x in o.at.0 - radius..=o.at.0 + radius {
                for y in o.at.1 - radius..=o.at.1 + radius {
                    let to = (x, y, o.at.2);
                    if super::fire::fire_at(s, to).is_some_and(|f| f.smoke)
                        && reached(s, o.at, to, radius)?
                    {
                        super::fire::refresh_smoke(s, to)?;
                        s.state.traps.blasts.borrow_mut().push(Blast {
                            at: to,
                            kind: BlastKind::Smoke,
                        });
                    }
                }
            }
        }
    } else if sensor && v.sensor_range > 0 && v.timer_before_explosion <= 0 && sensed(s, o, &v)? {
        trigger_explosion(s, t, trap)?;
        if !on_square(o) {
            return Ok(());
        }
        v = state(s, o)?;
    }
    update_sounds(s, t, trap, v, now, scale)
}

/// zombie.iso.objects.IsoTrap.updateVictimsInSensorRange, of the player and the scene's zombies
fn sensed(s: &Js, o: &MapObjectObject, v: &TrapSave) -> Result<bool, Fail> {
    let player = s.state.iso_players.borrow().first().cloned().flatten();
    let Some(Object::Userdata(u)) = player else {
        return Ok(false);
    };
    let p = u
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .ok_or_else(npe)?;
    let here = {
        let m = &p.player.borrow().character.moving;
        [m.x, m.y, m.z]
    };
    let mut near = vec![here];
    near.extend(s.state.vehicles.pedestrians.borrow().iter().map(|z| z.at));
    for at in near {
        if in_sensor_range(s, o, v, at)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn in_sensor_range(
    s: &Js,
    o: &MapObjectObject,
    v: &TrapSave,
    [x, y, z]: [f32; 3],
) -> Result<bool, Fail> {
    let (dx, dy) = (x - (o.at.0 as f32 + 0.5), y - (o.at.1 as f32 + 0.5));
    if fastfloor(z) != o.at.2 || dx * dx + dy * dy > (v.sensor_range * v.sensor_range) as f32 {
        return Ok(false);
    }
    let to = (fastfloor(x), fastfloor(y), fastfloor(z));
    let r = super::exposed_player::with_tables(s, |g, t| {
        let (a, b) = (o.at, to);
        Ok(line_clear(
            &t.sprites, &t.alias, g, a.0, a.1, a.2, b.0, b.1, b.2, false, 10000, false,
        ))
    })?;
    Ok(!matches!(
        r,
        TestResults::Blocked | TestResults::ClearThroughClosedDoor
    ))
}

/// zombie.iso.objects.IsoTrap.updateSounds
fn update_sounds(
    s: &Js,
    t: &mut KahluaThread,
    trap: &Rc<Trap>,
    v: TrapSave,
    now: f32,
    scale: f32,
) -> Result<(), Fail> {
    update_noise(s, t, trap, v, now, scale)?;
    if let (Some(id), Some(audio)) = (trap.emitter.get(), s.state.audio.borrow().clone()) {
        let mut a = audio.system.borrow_mut();
        let (e, core) = a.emitter(id);
        e.tick(core);
    }
    Ok(())
}

/// The noise of `updateSounds`
fn update_noise(
    s: &Js,
    t: &mut KahluaThread,
    trap: &Rc<Trap>,
    mut v: TrapSave,
    now: f32,
    scale: f32,
) -> Result<(), Fail> {
    if v.noise_start_time <= 0.0 {
        return Ok(());
    }
    let start = v.noise_start_time.min(now);
    let last = trap.last_world_sound_time.get().min(now);
    trap.last_world_sound_time.set(last);
    let over = now - start > v.noise_duration as f32 / 60.0 * scale;
    if over || start != v.noise_start_time {
        v.noise_start_time = if over { 0.0 } else { start };
        set_state(s, &trap.object, v.clone())?;
    }
    if over {
        stop_all_sounds(&s.state, trap);
        return Ok(());
    }
    if let Some(sound) = &v.explosion_sound {
        play(s, trap, sound, true);
    }
    if now - last > 0.016_666_668_f32 * scale {
        trap.last_world_sound_time.set(now);
        noise(s, t, trap.object.at, v.noise_range)?;
    }
    Ok(())
}

pub(super) fn static_method(name: &str) -> Option<Imp> {
    Some(match name {
        // (weapon, cell, square), (attacker, weapon, cell, square)
        "new" => |s, _, cf, n| {
            let first = i32::from(n == 4);
            want_args(n, false, 3 + first)?;
            let weapon = super::exposed_inventory_item::item_arg(cf, first)?;
            let q = square_arg(cf, first + 2)?;
            let q = q.as_any().downcast_ref::<GridSquareObject>();
            let o = new_trap(s, &weapon, q.ok_or_else(npe)?)?;
            let trap = trap_of(s, &o)?;
            *trap.weapon.borrow_mut() = Some(weapon);
            trap.target_square.set(Some(o.at));
            ret(cf, Object::Userdata(o))
        },
        // IsoTrap.triggerRemote(player, id, range)
        "triggerRemote" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let p = u
                .as_any()
                .downcast_ref::<IsoPlayerObject>()
                .ok_or_else(npe)?;
            let (id, range) = (int_arg(cf, 1)?, int_arg(cf, 2)?.min(15));
            if range <= 0 {
                return Ok(0);
            }
            let (px, py, pz) = {
                let m = &p.player.borrow().character.moving;
                (fastfloor(m.x), fastfloor(m.y), fastfloor(m.z))
            };
            let z = (pz - range / 2).max(-32)..(pz + range / 2).min(32);
            let mut all = s.state.traps.all.borrow().clone();
            // by level, row and column, as the original walks the squares
            all.retain(|o| o.running.get() && on_square(&o.object));
            all.sort_by_key(|o| {
                let (x, y, z) = o.object.at;
                (z, y, x, std::cmp::Reverse(o.object.index.get()))
            });
            for trap in all {
                let at = trap.object.at;
                let near = z.contains(&at.2)
                    && (py - range..py + range).contains(&at.1)
                    && (px - range..px + range).contains(&at.0);
                if near && state(s, &trap.object).is_ok_and(|v| v.remote_control_id == id) {
                    trigger_explosion(s, t, &trap)?;
                }
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// Methods of an IsoTrap.
pub(super) fn trap_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$v:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let $v = state(s, map_object(&receiver(cf)?)?)?;
                $ret(cf, $body)
            }
        };
    }
    macro_rules! set {
        ($arg:ident, $field:ident) => {
            |s, _, cf, n| {
                want_args(n, true, 1)?;
                let a = $arg(cf, 1)?;
                let u = receiver(cf)?;
                let o = map_object(&u)?;
                let mut v = state(s, o)?;
                v.$field = a;
                set_state(s, o, v)?;
                Ok(0)
            }
        };
    }
    fn string_arg(
        cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
        i: i32,
    ) -> Result<Option<String>, Fail> {
        super::exposed_methods::string_arg(cf, i)
    }
    Some(match name {
        "place" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            place(s, t, &receiver(cf)?)?;
            Ok(0)
        },
        "getItem" | "getHandWeapon" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let trap = trap_of(s, map_object(&receiver(cf)?)?)?;
            let w = weapon_of(s, &trap)?;
            ret(cf, w.map_or(Object::Nil, Object::Userdata))
        },
        "triggerExplosion" => |s, t, cf, n| {
            // the deprecated triggerExplosion(boolean sensor) does nothing for a sensor
            if n == 2 && bool_arg(cf, 1)? {
                return Ok(0);
            }
            let trap = trap_of(s, map_object(&receiver(cf)?)?)?;
            trigger_explosion(s, t, &trap)?;
            Ok(0)
        },
        "isExploding" => get!(ret_bool, |v| v.is_exploding()),
        "isInstantExplosion" => get!(ret_bool, |v| v.instant_explosion),
        "setInstantExplosion" => set!(bool_arg, instant_explosion),
        "getTimerBeforeExplosion" => get!(ret_int, |v| v.timer_before_explosion),
        "setTimerBeforeExplosion" => set!(int_arg, timer_before_explosion),
        "getSensorRange" => get!(ret_int, |v| v.sensor_range),
        "setSensorRange" => set!(int_arg, sensor_range),
        "getFireRange" => get!(ret_int, |v| v.fire_range),
        "setFireRange" => set!(int_arg, fire_range),
        "getFireStartingEnergy" => get!(ret_int, |v| v.fire_starting_energy),
        "setFireStartingEnergy" => set!(int_arg, fire_starting_energy),
        "getFireStartingChance" => get!(ret_int, |v| v.fire_starting_chance),
        "setFireStartingChance" => set!(int_arg, fire_starting_chance),
        "getExplosionPower" => get!(ret_int, |v| v.explosion_power),
        "setExplosionPower" => set!(int_arg, explosion_power),
        "getExplosionRange" => get!(ret_int, |v| v.explosion_range),
        "setExplosionRange" => set!(int_arg, explosion_range),
        "getExplosionDuration" => get!(ret_int, |v| v.explosion_duration),
        "setExplosionDuration" => set!(int_arg, explosion_duration),
        "getSmokeRange" => get!(ret_int, |v| v.smoke_range),
        "setSmokeRange" => set!(int_arg, smoke_range),
        "getNoiseRange" => get!(ret_int, |v| v.noise_range),
        "setNoiseRange" => set!(int_arg, noise_range),
        "getNoiseDuration" => get!(ret_int, |v| v.noise_duration),
        "setNoiseDuration" => set!(int_arg, noise_duration),
        "getExtraDamage" => get!(ret_float, |v| v.extra_damage),
        "setExtraDamage" => set!(float_arg, extra_damage),
        "getRemoteControlID" => get!(ret_int, |v| v.remote_control_id),
        "setRemoteControlID" => set!(int_arg, remote_control_id),
        "getCountDownSound" => get!(ret_str, |v| v.count_down_sound.as_deref()),
        "setCountDownSound" => set!(string_arg, count_down_sound),
        "getExplosionSound" => get!(ret_str, |v| v.explosion_sound.as_deref()),
        "setExplosionSound" => set!(string_arg, explosion_sound),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Once a second of play, whatever the frame; and at once when a frame is longer than that.
    #[test]
    fn sensor_clock() {
        let t = Traps::default();
        let hits = (0..300).filter(|_| t.sensor_check(1.0 / 60.0)).count();
        assert!((4..=5).contains(&hits), "{hits}");
        assert!(t.sensor_check(1.5));
    }
}
