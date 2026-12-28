//! zombie.iso.objects.IsoGenerator in the menu session: the fuel and the condition it loses with the hours, the squares
//! it gives electricity to (each chunk keeps the places of the generators that reach it, IsoChunk.addGeneratorPos) and
//! what Lua asks and changes.
//!
//! NOT PORTED: IsoStackedWasherDryer and fuel pumps as consumers. The animals' share of the noise.
//! `itemsPowered` is a HashMap in the original: here the first of two names that begin alike is the oldest.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::appliances::world_age_hours;
use super::exposed_doors::{
    change_at, map_object, object_at, on, receiver, request, room_index, with_room, WorldRequest,
};
use super::exposed_inventory_item::saved_item_object;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, want_args,
};
use super::exposed_player::{with_tables, GridSquareObject, IsoPlayerObject, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{not_ported, read_item, values_of};
use super::object_power::is_object_powered;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::audio::audio_system::EmitterOwner;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::iso::chunk_save::{ClassSave, GeneratorSave};
use crate::zombie::iso::iso_chunk::GeneratorRange;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::sandbox_options::Value as Option_;

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;
type At = (i32, i32, i32);

pub(super) const CLASS: &str = "zombie.iso.objects.IsoGenerator";
const DEFAULT_TYPE: &str = "Base.Generator";

/// The fields of an IsoGenerator that a save does not hold.
pub struct Generator {
    object: Rc<MapObjectObject>,
    update_surrounding: Cell<bool>,
    items_powered: RefCell<Vec<(String, String)>>,
    emitter: EmitterOwner,
}

/// IsoGenerator.AllGenerators, and IsoBuilding.isToxic of the buildings (by their index in the meta grid), which no
/// save holds.
#[derive(Default)]
pub struct Generators {
    all: RefCell<Vec<Rc<Generator>>>,
    pub(super) toxic: RefCell<HashSet<usize>>,
}

// ---- the sandbox options ----

/// SandboxOptions.allowExteriorGenerator
pub(super) fn allow_exterior(s: &JavaStatics) -> Result<bool, Fail> {
    let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let o = o.0.borrow();
    match o.get("AllowExteriorGenerator") {
        Some(Option_::Boolean(b)) => Ok(*b),
        _ => Err(npe()),
    }
}

fn fuel_consumption(s: &Js) -> Result<f64, Fail> {
    let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let o = o.0.borrow();
    match o.get("GeneratorFuelConsumption") {
        Some(Option_::Double(v)) => Ok(*v),
        _ => Err(npe()),
    }
}

/// zombie.iso.objects.IsoGenerator.setGeneratorRange
pub(super) fn range(s: &JavaStatics) -> Result<GeneratorRange, Fail> {
    let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let o = o.0.borrow();
    Ok(GeneratorRange {
        radius: o.get_int("GeneratorTileRange").ok_or_else(npe)?,
        vertical: o.get_int("GeneratorVerticalPowerRange").ok_or_else(npe)?,
    })
}

// ---- the saved fields ----

fn state(s: &Js, o: &MapObjectObject) -> Result<GeneratorSave, Fail> {
    on(s, o, |_, o, _, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::Generator(v)) => Ok(*v),
        _ if matches!(o.kind, ObjectKind::IsoGenerator) => Ok(GeneratorSave::default()),
        _ => Err(npe()),
    })
}

fn set_state(s: &Js, o: &MapObjectObject, v: GeneratorSave) -> Result<(), Fail> {
    if state(s, o)? == v {
        return Ok(());
    }
    let class = ClassSave::Generator(v);
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, |o| {
        o.save.get_or_insert_default().class = class.clone();
    })?;
    request(
        s,
        WorldRequest::Class {
            at,
            index,
            class: Box::new(class),
        },
    );
    Ok(())
}

/// The running generator of the object, which is in `AllGenerators` from its square's load on.
fn generator_of(s: &Js, o: &MapObjectObject) -> Result<Rc<Generator>, Fail> {
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let mut all = s.state.generators.all.borrow_mut();
    if let Some(v) = all.iter().find(|v| Rc::ptr_eq(&v.object, &me)) {
        return Ok(v.clone());
    }
    let v = Rc::new(Generator {
        object: me,
        update_surrounding: Cell::new(false),
        items_powered: RefCell::default(),
        emitter: Default::default(),
    });
    all.push(v.clone());
    Ok(v)
}

/// `rawget("totalPowerDraw")`, which IsoGenerator.load reads
pub fn total_power_draw(entries: &[(LuaValue, LuaValue)]) -> Option<f32> {
    entries.iter().find_map(|(k, v)| match (k, v) {
        (LuaValue::String(k), LuaValue::Number(v)) if k == "totalPowerDraw" => Some(*v as f32),
        _ => None,
    })
}

/// `rawset("totalPowerDraw", ...)`
pub fn set_total_power_draw(entries: &mut Vec<(LuaValue, LuaValue)>, v: f32) {
    let value = LuaValue::Number(f64::from(v));
    let is = |k: &LuaValue| matches!(k, LuaValue::String(k) if k == "totalPowerDraw");
    match entries.iter_mut().find(|(k, _)| is(k)) {
        Some(e) => e.1 = value,
        None => entries.push((LuaValue::String("totalPowerDraw".into()), value)),
    }
}

// ---- its square and script ----

/// zombie.iso.objects.IsoGenerator.getGeneratorItemType
fn item_type(s: &Js, o: &MapObjectObject) -> Result<String, Fail> {
    let Some(sprite) = o.sprite_name(s)? else {
        return Ok(DEFAULT_TYPE.to_string());
    };
    let scripts = super::crafting::scripts(s)?;
    let mut found = None;
    // getGeneratorSpriteToType: the last item of a sprite stays in the map
    for item in scripts.all_items().into_iter().map(|i| &scripts.items[i]) {
        let of = crate::zombie::inventory::item_picker_roll::script_str(item, "worldObjectSprite");
        if of == Some(sprite.as_str())
            && crate::zombie::inventory::item_picker_roll::has_tag(item, "base:generator")
        {
            found = Some(item.full_name());
        }
    }
    Ok(found.unwrap_or_else(|| DEFAULT_TYPE.to_string()))
}

/// `getConditionLowerChance()`, `getSoundRadius()` and `getSoundVolume()` of its item's script, with what
/// `IsoGenerator.update` takes without one
fn script_numbers(s: &Js, o: &MapObjectObject) -> Result<(i32, i32, i32), Fail> {
    let ty = item_type(s, o)?;
    let scripts = super::crafting::scripts(s)?;
    let mut all = scripts.all_items().into_iter().map(|i| &scripts.items[i]);
    let item = all.find(|i| i.full_name() == ty);
    Ok(item.map_or((30, 20, 20), |i| {
        let v = |name| crate::zombie::inventory::item_picker_roll::script_int(i, name);
        let or_20 = |n: i32| if n > 0 { n } else { 20 };
        (
            v("conditionLowerChance"),
            or_20(v("soundRadius")),
            or_20(v("soundVolume")),
        )
    }))
}

// ---- its building ----

/// Whether the square at `at` is outdoors, in a room, and its building (`getRoom().building`).
pub(super) fn square_building(
    s: &Rc<JavaStatics>,
    at: At,
) -> Result<(bool, bool, Option<usize>), Fail> {
    let (exterior, room) = with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok((
            q.is_some_and(|q| q.has(IsoFlagType::exterior)),
            q.and_then(room_index),
        ))
    })?;
    let building = match room {
        Some(r) => Some(with_room(s, r, |r| r.building)?),
        None => None,
    };
    Ok((exterior, room.is_some(), building))
}

/// `if (!square.has(exterior) && square.getBuilding() != null) square.getBuilding().setToxic(toxic)`
fn set_toxic(s: &Js, at: At, toxic: bool) -> Result<(), Fail> {
    if let (false, _, Some(b)) = square_building(s, at)? {
        let mut all = s.state.generators.toxic.borrow_mut();
        if toxic {
            all.insert(b);
        } else {
            all.remove(&b);
        }
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.updateInternal's condition for the poisoned air: the player's building
/// (`getCurrentBuilding()`) is toxic and `isProtectedFromToxic(true)` is not, which draws from a gas mask's filter.
pub(super) fn toxic_air(s: &Js, p: &Rc<IsoPlayerObject>, multiplier: f32) -> Result<bool, Fail> {
    if s.state.generators.toxic.borrow().is_empty() {
        return Ok(false);
    }
    let at = {
        let ip = p.player.borrow();
        let m = &ip.character.moving;
        (fastfloor(m.x), fastfloor(m.y), fastfloor(m.z))
    };
    let toxic = match square_building(s, at)?.2 {
        Some(b) => s.state.generators.toxic.borrow().contains(&b),
        None => false,
    };
    Ok(toxic && !is_protected_from_toxic(s, p, multiplier)?)
}

/// zombie.characters.IsoGameCharacter.isProtectedFromToxic(true), with Clothing.hasFilter, hasTank, getUsedDelta and
/// drainGasMask(0.01F)
fn is_protected_from_toxic(s: &Js, p: &Rc<IsoPlayerObject>, multiplier: f32) -> Result<bool, Fail> {
    let worn: Vec<usize> = p
        .player
        .borrow()
        .worn_items
        .iter()
        .map(|(_, i)| *i)
        .collect();
    for saved in worn {
        let Object::Userdata(item) = saved_item_object(p, saved)? else {
            continue;
        };
        super::exposed_inventory_item::flush_mod_data(s)?;
        let found = super::container_items::with_script_and_all(s, &item, |i, script, scripts| {
            let tag = |t| crate::zombie::inventory::item_picker_roll::has_tag(script, t);
            let entries = || i.table.iter().flat_map(|t| t.entries.iter());
            let get = |key: &str| {
                let is = |k: &LuaValue| matches!(k, LuaValue::String(k) if k == key);
                entries().find(|(k, _)| is(k)).map(|(_, v)| v)
            };
            let text = |key| match get(key) {
                Some(LuaValue::String(v)) if v != "none" => Some(v.clone()),
                _ => None,
            };
            let used = match get("usedDelta") {
                Some(LuaValue::Number(v)) => *v as f32,
                _ => 0.0,
            };
            if tag("base:scba") && i.activated && text("tankType").is_some() && used > 0.0 {
                return (true, None);
            }
            let mask =
                tag("base:gasmask") || tag("base:respirator") || tag("base:improvisedgasmask");
            let filter = text("filterType").filter(|_| mask && used > 0.0);
            let Some(filter) = filter else {
                return (false, None);
            };
            let delta = scripts
                .all_items()
                .into_iter()
                .map(|n| &scripts.items[n])
                .find(|n| n.full_name() == filter)
                .map_or(0.0, |n| {
                    crate::zombie::inventory::item_picker_roll::script_float(n, "useDelta")
                });
            (true, Some((used - 0.01 * delta * multiplier).max(0.0)))
        })?;
        match found {
            (false, _) => {}
            (true, drained) => {
                if let Some(used) = drained {
                    let at = super::item_place::item_of(&item)?.place();
                    super::exposed_inventory_item::write_item(&at, |i| {
                        let t = i.table.get_or_insert_default();
                        let is =
                            |k: &LuaValue| matches!(k, LuaValue::String(k) if k == "usedDelta");
                        if let Some(e) = t.entries.iter_mut().find(|(k, _)| is(k)) {
                            e.1 = LuaValue::Number(f64::from(used));
                        }
                    })?;
                }
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// zombie.iso.objects.IsoGenerator.getSoundPrefix
fn sound_prefix(s: &Js, o: &MapObjectObject) -> Result<String, Fail> {
    Ok(o.property(s, "GeneratorSound")?
        .unwrap_or_else(|| "Generator".to_string()))
}

/// zombie.iso.objects.IsoGenerator.playGeneratorSound
fn play_sound(s: &Js, g: &Generator, suffix: &str) -> Result<(), Fail> {
    let name = sound_prefix(s, &g.object)? + suffix;
    let Some(audio) = s.state.audio.borrow().clone() else {
        return Ok(());
    };
    let mut a = audio.system.borrow_mut();
    let id = match g.emitter.get() {
        Some(id) => id,
        None => {
            let (x, y, z) = g.object.at;
            let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
            g.emitter.set(Some(id));
            a.set_emitter_owner(id, &g.emitter);
            id
        }
    };
    let (e, core) = a.emitter(id);
    e.play_sound(core, &name);
    Ok(())
}

/// zombie.iso.objects.IsoGenerator.stopAllSounds
fn stop_all_sounds(state: &super::exposed_methods::State, g: &Generator) {
    if let (Some(id), Some(audio)) = (g.emitter.get(), state.audio.borrow().clone()) {
        let mut a = audio.system.borrow_mut();
        let (e, core) = a.emitter(id);
        e.stop_all(core);
    }
}

// ---- the electricity around it ----

/// `java.text.DecimalFormat("#.####")`: at most four decimals, half to even
fn decimal(v: f64) -> String {
    let t = format!("{v:.4}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0" } else { t }.to_string()
}

fn total_power(s: &Js, o: &MapObjectObject) -> Result<f64, Fail> {
    Ok(f64::from(state(s, o)?.total_power_using) * fuel_consumption(s)?)
}

/// The containers' types of an object
fn container_types(o: &IsoObject) -> Vec<&str> {
    match &o.save {
        Some(v) if !v.containers.is_empty() => {
            v.containers.iter().map(|c| c.r#type.as_str()).collect()
        }
        _ => o.containers.iter().map(|c| c.type_name.as_str()).collect(),
    }
}

/// `couldBePoweredByGenerator()` and, for one that could, `getGeneratorPowerConsumption()` of each class
fn consumption(o: &IsoObject, street_light: bool) -> Option<f32> {
    let class = o.save.as_ref().map(|v| &v.class);
    let device = |f: fn(&crate::zombie::radio::devices::device_data::DeviceData) -> bool| matches!(class, Some(ClassSave::WaveSignal(Some(d))) if f(d));
    let washer = match class {
        Some(ClassSave::Washer { activated, .. } | ClassSave::Dryer { activated }) => *activated,
        Some(ClassSave::WasherDryer {
            dryer,
            washer_activated,
            dryer_activated,
            ..
        }) => {
            if *dryer {
                *dryer_activated
            } else {
                *washer_activated
            }
        }
        _ => false,
    };
    let when = |on: bool, power: f32| Some(if on { power } else { 0.0 });
    match &o.kind {
        ObjectKind::IsoStove => when(
            matches!(
                class,
                Some(ClassSave::Stove {
                    activated: true,
                    ..
                })
            ),
            0.09,
        ),
        ObjectKind::IsoClothingDryer
        | ObjectKind::IsoClothingWasher
        | ObjectKind::IsoCombinationWasherDryer => when(washer, 0.09),
        ObjectKind::IsoCarBatteryCharger => when(
            matches!(class, Some(ClassSave::Charger(c)) if c.activated),
            0.05,
        ),
        ObjectKind::IsoTelevision => when(device(|d| d.is_turned_on), 0.03),
        ObjectKind::IsoRadio => when(device(|d| d.is_turned_on && !d.is_battery_powered), 0.01),
        ObjectKind::IsoLightSwitch => (!street_light).then(|| {
            // one never saved is as CellLoader left it: activated
            let on = match class {
                Some(ClassSave::LightSwitch(l)) => l.activated,
                _ => true,
            };
            if on {
                0.002
            } else {
                0.0
            }
        }),
        _ => {
            let types = container_types(o);
            let (fridge, freezer) = (types.contains(&"fridge"), types.contains(&"freezer"));
            if !fridge && !freezer {
                return None;
            }
            let unplugged = o.save.as_ref().is_some_and(|v| v.unplugged);
            Some(match (fridge && freezer, unplugged) {
                (_, true) => 0.0,
                (true, _) => 0.13,
                _ => 0.08,
            })
        }
    }
}

/// zombie.iso.objects.IsoGenerator.setSurroundingElectricity
fn set_surrounding_electricity(s: &Js, g: &Generator) -> Result<(), Fail> {
    let o = &g.object;
    let at = o.at;
    let r = range(s)?;
    let mut now = state(s, o)?;
    let exterior = allow_exterior(s)?;
    g.items_powered.borrow_mut().clear();
    let mut total = 0.02f32;
    {
        let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
        let mut grid = grid.borrow_mut();
        for (wx, wy) in r.chunks(at) {
            if let Some(chunk) = grid.chunk_mut(wx * 8, wy * 8) {
                chunk.set_generator_pos(at, now.activated);
            }
        }
    }
    request(
        s,
        WorldRequest::GeneratorPower {
            at,
            on: now.activated,
            range: r,
        },
    );
    let (min_z, max_z) = r.levels(at.2);
    let consumers: Vec<(At, usize, f32)> = with_tables(s, |sq, t| {
        let mut found = Vec::new();
        for (wx, wy) in r.chunks(at) {
            for z in min_z..=max_z {
                for i in 0..64 {
                    let (x, y) = (wx * 8 + i % 8, wy * 8 + i / 8);
                    if !r.reaches(at, (x, y, z)) {
                        continue;
                    }
                    let Some(q) = sq.get_grid_square(x, y, z) else {
                        continue;
                    };
                    if !exterior && q.has(IsoFlagType::exterior) {
                        continue;
                    }
                    for (i, o) in q.objects.iter().enumerate() {
                        let street = o.sprite.is_some_and(|r| {
                            let p = &t.sprites.sprite(r).properties;
                            p.has_str(&t.alias, "streetlight")
                        });
                        if o.save.as_ref().is_some_and(|v| v.unplugged) {
                            continue;
                        }
                        if let Some(power) = consumption(o, street).filter(|p| *p > 0.0) {
                            found.push(((x, y, z), i, power));
                        }
                    }
                }
            }
        }
        Ok(found)
    })?;
    for (at, index, power) in consumers {
        let Object::Userdata(u) = object_at(s, at, Some(index))? else {
            continue;
        };
        let obj = map_object(&u)?;
        if !is_object_powered(s, obj, false)? {
            add_powered_item(s, g, obj, power, &mut total)?;
        }
    }
    now.total_power_using = total;
    set_state(s, o, now)
}

/// zombie.iso.objects.IsoGenerator.addPoweredItem
fn add_powered_item(
    s: &Js,
    g: &Generator,
    obj: &MapObjectObject,
    power: f32,
    total: &mut f32,
) -> Result<(), Fail> {
    let name = if obj.class().name.ends_with(".IsoLightSwitch") {
        super::crafting::text(s, "IGUI_Lights", &[])?
    } else if obj.class().name == super::battery_charger::CLASS {
        super::crafting::text(s, "IGUI_VehiclePartCatOther", &[])?
    } else if let Some(custom) = obj.property(s, "CustomName")? {
        let custom = match obj.property(s, "GroupName")? {
            Some(group) => format!("{group} {custom}"),
            None => custom,
        };
        super::world_object::moveable_display_name(s, &custom)?
    } else {
        super::crafting::text(s, "IGUI_VehiclePartCatOther", &[])?
    };
    let mut nbr = 1;
    let mut all = g.items_powered.borrow_mut();
    if let Some(i) = all.iter().position(|(k, _)| k.starts_with(&name)) {
        let (key, _) = all.remove(i);
        // `test.replaceAll("[\\D]", "")`: the digits of the name too
        let digits: String = key.chars().filter(char::is_ascii_digit).collect();
        nbr = crate::java::parse_int(&digits).ok_or_else(|| {
            not_ported("IsoGenerator.addPoweredItem of a name with a number of its own")
        })?;
        *total -= power * nbr as f32;
        nbr += 1;
    }
    let text = decimal(f64::from(power * nbr as f32) * fuel_consumption(s)?);
    all.push((format!("{name} x{nbr}"), format!(" ({text} L/h)")));
    *total += power * nbr as f32;
    Ok(())
}

/// zombie.iso.objects.IsoGenerator.updateFridgeFreezerItems
fn update_fridge_freezer_items(s: &Js, t: &mut KahluaThread, at: At) -> Result<(), Fail> {
    let r = range(s)?;
    let (min_z, max_z) = r.levels(at.2);
    let found: Vec<(At, usize)> = with_tables(s, |sq, _| {
        let mut found = Vec::new();
        for z in min_z..=max_z {
            for x in at.0 - r.radius..=at.0 + r.radius {
                for y in at.1 - r.radius..=at.1 + r.radius {
                    if !r.reaches(at, (x, y, z)) {
                        continue;
                    }
                    let Some(q) = sq.get_grid_square(x, y, z) else {
                        continue;
                    };
                    for (i, o) in q.objects.iter().enumerate() {
                        let cold = |t: &&str| matches!(*t, "fridge" | "freezer");
                        if container_types(o).iter().any(cold) {
                            found.push(((x, y, z), i));
                        }
                    }
                }
            }
        }
        Ok(found)
    })?;
    for (at, index) in found {
        let Object::Userdata(u) = object_at(s, at, Some(index))? else {
            continue;
        };
        for c in map_object(&u)?.containers(s)? {
            let cold = matches!(c.c.borrow().r#type.as_str(), "fridge" | "freezer");
            let c: Value = c.clone();
            if cold {
                for item in values_of(&c)? {
                    super::appliances::update_food_age(s, t, &item)?;
                }
            }
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoGenerator.setActivated
fn set_activated(s: &Js, t: &mut KahluaThread, g: &Generator, activated: bool) -> Result<(), Fail> {
    let o = &g.object;
    let mut now = state(s, o)?;
    if now.activated == activated {
        return Ok(());
    }
    if activated {
        now.last_hour = world_age_hours(s) as i32;
        set_state(s, o, now)?;
        play_sound(s, g, "Starting")?;
    } else {
        stop_all_sounds(&s.state, g);
        play_sound(s, g, "Stopping")?;
    }
    // the food was cooled, or not, until now
    update_fridge_freezer_items(s, t, o.at)?;
    set_toxic(s, o.at, activated)?;
    now.activated = activated;
    set_state(s, o, now)?;
    set_surrounding_electricity(s, g)?;
    let env = s.env()?;
    s.events
        .trigger_event("OnElectricityChanged", &env, t, &[])
        .map_err(Fail::Lua)?;
    Ok(())
}

/// zombie.iso.objects.IsoGenerator.update
fn update(s: &Js, t: &mut KahluaThread, g: &Generator) -> Result<(), Fail> {
    let o = &g.object;
    let now = state(s, o)?;
    if now.activated {
        let name = sound_prefix(s, o)? + "Loop";
        let playing = match (g.emitter.get(), s.state.audio.borrow().clone()) {
            (Some(id), Some(a)) => a.system.borrow_mut().emitter(id).0.is_playing_name(&name),
            _ => false,
        };
        if !playing {
            play_sound(s, g, "Loop")?;
        }
        let (_, mut radius, volume) = script_numbers(s, o)?;
        if square_building(s, o.at)?.1 {
            radius /= 2;
        }
        let (x, y, z) = o.at;
        s.state.vehicles.add_world_sound([x, y, z], radius, volume);
        let hour = world_age_hours(s) as i32;
        if hour != now.last_hour {
            set_toxic(s, o.at, true)?;
            an_hour(s, t, g, hour)?;
        }
    }
    if g.update_surrounding.get() {
        set_surrounding_electricity(s, g)?;
        g.update_surrounding.set(false);
    }
    Ok(())
}

/// `update` when the hour of the world changed
fn an_hour(s: &Js, t: &mut KahluaThread, g: &Generator, hour: i32) -> Result<(), Fail> {
    let o = &g.object;
    let client = super::new_game_player::client(s)?;
    let next = |n: i32| client.rand_standard.borrow_mut().next(n);
    let mut now = state(s, o)?;
    let elapsed_hours = hour - now.last_hour;
    let mut subtract_fuel = 0.0f32;
    let mut subtract_condition = 0;
    let lower_chance = script_numbers(s, o)?.0;
    let consumption = fuel_consumption(s)?;
    for _ in 0..elapsed_hours {
        subtract_fuel += (f64::from(now.total_power_using) * consumption) as f32;
        if next(lower_chance) == 0 {
            subtract_condition += next(2) + 1;
        }
        if now.fuel - subtract_fuel <= 0.0 || now.condition - subtract_condition <= 0 {
            break;
        }
    }
    now.fuel -= subtract_fuel;
    set_state(s, o, now)?;
    if now.fuel <= 0.0 {
        set_activated(s, t, g, false)?;
        now = state(s, o)?;
        now.fuel = 0.0;
    }
    now.condition -= subtract_condition;
    set_state(s, o, now)?;
    if now.condition <= 0 {
        set_activated(s, t, g, false)?;
        now = state(s, o)?;
        now.condition = 0;
        set_state(s, o, now)?;
    }
    let backfire = if now.condition <= 20 {
        next(5) == 0
    } else if now.condition <= 30 {
        next(10) == 0
    } else if now.condition <= 40 {
        next(15) == 0
    } else {
        false
    };
    if backfire {
        play_sound(s, g, "Backfire")?;
        let (x, y, z) = o.at;
        s.state.vehicles.add_world_sound([x, y, z], 40, 60);
    }
    if now.condition <= 20 {
        let fire = next(10) == 0;
        if fire || next(20) == 0 {
            if fire {
                super::fire::start_fire(s, t, o.at, true, 1000, 0)?;
            } else {
                super::fire::explode(s, t, o.at, 100_000)?;
            }
            // the burning of the square may have taken the generator away
            if state(s, o).is_err() {
                return Ok(());
            }
            now.condition = 0;
            set_state(s, o, now)?;
            set_activated(s, t, g, false)?;
        }
    }
    let mut now = state(s, o)?;
    now.last_hour = hour;
    set_state(s, o, now)
}

// ---- the frame and the chunks ----

/// `update` of every generator in the world. One off its square leaves (removeFromWorld).
pub(super) fn update_all(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    let all = s.state.generators.all.borrow().clone();
    let mut first = Ok(());
    for g in all {
        if state(s, &g.object).is_err() {
            remove_from_world(&s.state, &g);
        } else if let Err(e) = update(s, t, &g) {
            first = first.and(Err(e));
        }
    }
    first
}

/// zombie.iso.objects.IsoGenerator.removeFromWorld
fn remove_from_world(state: &super::exposed_methods::State, g: &Rc<Generator>) {
    stop_all_sounds(state, g);
    g.emitter.set(None);
    state
        .generators
        .all
        .borrow_mut()
        .retain(|o| !Rc::ptr_eq(o, g));
}

/// The generators of a chunk that is gone or replaced leave.
pub(super) fn chunk_gone(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) {
    let all = state.generators.all.borrow().clone();
    for g in all {
        if (g.object.at.0.div_euclid(8), g.object.at.1.div_euclid(8)) == (wx, wy) {
            remove_from_world(state, &g);
        }
    }
}

/// zombie.iso.objects.IsoGenerator.chunkLoaded, after the addToWorld of the chunk's own (`found`)
pub(super) fn chunk_loaded(
    s: &Js,
    (wx, wy): (i32, i32),
    found: &[(At, usize)],
) -> Result<(), Fail> {
    for (at, index) in found {
        if let Object::Userdata(u) = object_at(s, *at, Some(*index))? {
            // load: `updateSurrounding = true`
            generator_of(s, map_object(&u)?)?
                .update_surrounding
                .set(true);
        }
    }
    let r = range(s)?;
    let n = r.radius / 8 + 1;
    let near = move || (-n..=n).flat_map(move |dy| (-n..=n).map(move |dx| (wx + dx, wy + dy)));
    // IsoChunk.checkForMissingGenerators
    let mut missing = Vec::new();
    {
        let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
        let mut grid = grid.borrow_mut();
        let mut places = Vec::new();
        for (x, y) in near() {
            if let Some(chunk) = grid.chunk_mut(x * 8, y * 8) {
                places.extend(chunk.generator_positions());
            }
        }
        places.sort_unstable();
        places.dedup();
        for at in places {
            let Some(q) = grid.square_mut(at) else {
                continue;
            };
            let on = q.objects.iter().any(|o| {
                matches!(o.save.as_ref().map(|v| &v.class), Some(ClassSave::Generator(g)) if g.activated)
            });
            if !on {
                missing.push(at);
            }
        }
        for at in &missing {
            for (x, y) in near() {
                if let Some(chunk) = grid.chunk_mut(x * 8, y * 8) {
                    chunk.set_generator_pos(*at, false);
                }
            }
        }
    }
    for at in missing {
        request(
            s,
            WorldRequest::GeneratorPower {
                at,
                on: false,
                range: r,
            },
        );
    }
    for g in s.state.generators.all.borrow().iter() {
        if r.touches_chunk(g.object.at, (wx, wy)) {
            g.update_surrounding.set(true);
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoGenerator.updateGenerator
pub(super) fn update_generator(s: &JavaStatics, (x, y, _): At) -> Result<(), Fail> {
    let r = range(s)?;
    for g in s.state.generators.all.borrow().iter() {
        let at = g.object.at;
        if r.reaches(at, (x, y, at.2)) {
            g.update_surrounding.set(true);
        }
    }
    Ok(())
}

/// `new IsoGenerator(InventoryItem, IsoCell, IsoGridSquare)`, which puts it on the square (AddSpecialObject).
pub(super) fn new_generator(
    s: &Js,
    item: &Value,
    q: &GridSquareObject,
) -> Result<Rc<MapObjectObject>, Fail> {
    let sprite = super::container_items::with_script_and_all(s, item, |_, i, _| {
        crate::zombie::inventory::item_picker_roll::script_str(i, "worldObjectSprite")
            .map(str::to_string)
    })?
    .ok_or_else(npe)?;
    // setInfoFromItem
    super::exposed_inventory_item::flush_mod_data(s)?;
    let (condition, full_type, fuel) = read_item(item, |i| {
        let number = |v: &LuaValue| match v {
            LuaValue::Number(v) => Some(*v as f32),
            _ => None,
        };
        let entries = i.table.iter().flat_map(|t| t.entries.iter());
        let is = |k: &LuaValue| matches!(k, LuaValue::String(k) if k == "fuel");
        let fuel = entries.filter(|(k, _)| is(k)).find_map(|(_, v)| number(v));
        Ok((i.condition, i.full_type.to_string(), fuel))
    })?;
    let object = super::exposed_sprites::with_sprites(s, |t| {
        let sprite = t.sprites.get_sprite(&sprite);
        let mut o = IsoObject::new(ObjectKind::IsoGenerator, Some(sprite));
        let save = o.save.get_or_insert_default();
        save.sprite_id = t.sprites.sprite(sprite).id;
        save.mod_data = Some(
            crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable {
                entries: vec![(
                    LuaValue::String("generatorFullType".into()),
                    LuaValue::String(full_type),
                )],
            },
        );
        save.class = ClassSave::Generator(GeneratorSave {
            fuel: fuel.unwrap_or(0.0),
            condition,
            ..GeneratorSave::default()
        });
        Ok(o)
    })?;
    let o = MapObjectObject::loose((q.x, q.y, q.z), CLASS);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    let u: Value = o.clone();
    super::building::add_object(s, q, &u, -1, true)?;
    // addToWorld
    generator_of(s, &o)?;
    Ok(o)
}

/// zombie.Lua.MapObjects.newGridSquare, for the generators the map or its loot places (MOGenerator.lua): the plain
/// objects of the chunk with one of their sprites are handed to the functions of `OnNewWithSprite`.
///
/// shortcut: the original runs every registered sprite when the chunk is new; the session does not know that a chunk it
/// reads is new, so only the generators, whose function leaves an IsoGenerator behind and cannot run twice. The other
/// MapObjects files need `doLoadGridsquare` in the session.
pub(super) fn new_grid_squares(
    s: &Js,
    t: &mut KahluaThread,
    (wx, wy): (i32, i32),
) -> Result<(), Fail> {
    let found: Vec<(At, usize, String)> = with_tables(s, |g, tables| {
        let mut found = Vec::new();
        for z in -32..32 {
            for (x, y) in (0..64).map(|i| (wx * 8 + i % 8, wy * 8 + i / 8)) {
                let Some(q) = g.get_grid_square(x, y, z) else {
                    continue;
                };
                for (i, o) in q.objects.iter().enumerate() {
                    if !matches!(o.kind, ObjectKind::IsoObject) {
                        continue;
                    }
                    let name = o
                        .sprite
                        .and_then(|r| tables.sprites.sprite(r).name.as_deref());
                    if let Some(name) = name.filter(|n| is_generator_sprite(n)) {
                        found.push(((x, y, z), i, name.to_string()));
                    }
                }
            }
        }
        Ok(found)
    })?;
    for (at, index, name) in found {
        let functions = match s.state.map_objects.borrow().on_new.get(&name) {
            Some(c) => c.functions.clone(),
            None => continue,
        };
        let obj = object_at(s, at, Some(index))?;
        for f in functions {
            let r = t
                .pcall_args(&f, std::slice::from_ref(&obj))
                .map_err(Fail::Lua)?;
            if !matches!(r.first(), Some(Object::Boolean(true))) {
                let why = r.get(1).map(Object::java_to_string).unwrap_or_default();
                return Err(Fail::Lua(
                    crate::se::krka::kahlua::vm::object::Throwable::runtime(why),
                ));
            }
            // the function replaced the object
            let now = object_at(s, at, Some(index))?;
            if !matches!((&now, &obj), (Object::Userdata(a), Object::Userdata(b)) if Rc::ptr_eq(a, b))
            {
                break;
            }
        }
    }
    Ok(())
}

fn is_generator_sprite(name: &str) -> bool {
    name.strip_prefix("appliances_misc_01_")
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| n < 16)
}

// ---- what Lua calls ----

/// Static methods of IsoGenerator.
pub(super) fn static_method(name: &str) -> Option<Imp> {
    Some(match name {
        "new" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let item = super::exposed_inventory_item::item_arg(cf, 0)?;
            let Object::Userdata(q) = cf.get(2) else {
                return Err(npe());
            };
            let q = q
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            let o = new_generator(s, &item, q)?;
            ret(cf, Object::Userdata(o))
        },
        "updateGenerator" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            if let Object::Userdata(q) = cf.get(0) {
                let q = q
                    .as_any()
                    .downcast_ref::<GridSquareObject>()
                    .ok_or_else(npe)?;
                update_generator(s, (q.x, q.y, q.z))?;
            }
            Ok(0)
        },
        "updateSurroundingNow" => |s, _, _, n| {
            want_args(n, false, 0)?;
            let all = s.state.generators.all.borrow().clone();
            for g in all {
                if g.update_surrounding.replace(false) {
                    set_surrounding_electricity(s, &g)?;
                }
            }
            Ok(0)
        },
        "isPoweringSquare" => |s, _, cf, n| {
            want_args(n, false, 6)?;
            let v: Vec<i32> = (0..6).map(|i| int_arg(cf, i)).collect::<Result<_, _>>()?;
            let b = range(s)?.powers((v[0], v[1], v[2]), (v[3], v[4], v[5]));
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

/// Methods of an IsoGenerator.
pub(super) fn generator_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$s:ident, $o:ident, $v:ident| $body:expr) => {
            |$s, _, cf, n| {
                want_args(n, true, 0)?;
                let u = receiver(cf)?;
                let $o = map_object(&u)?;
                let $v = state($s, $o)?;
                let r = $body;
                $ret(cf, r)
            }
        };
    }
    macro_rules! set {
        ($arg:ident, |$v:ident, $a:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 1)?;
                let $a = $arg(cf, 1)?;
                let u = receiver(cf)?;
                let o = map_object(&u)?;
                let mut $v = state(s, o)?;
                $body;
                set_state(s, o, $v)?;
                Ok(0)
            }
        };
    }
    Some(match name {
        "getFuel" => get!(ret_float, |_s, _o, v| v.fuel),
        "getFuelPercentage" => get!(ret_float, |_s, _o, v| v.fuel / 10.0f32 * 100.0f32),
        "getMaxFuel" => get!(ret_float, |_s, _o, _v| 10.0f32),
        "isActivated" => get!(ret_bool, |_s, _o, v| v.activated),
        "isConnected" => get!(ret_bool, |_s, _o, v| v.connected),
        "getCondition" => get!(ret_int, |_s, _o, v| v.condition),
        "setFuel" => set!(float_arg, |v, a| v.fuel = 0.0f32.max(a.min(10.0))),
        "setCondition" => set!(int_arg, |v, a| v.condition = 0.max(a.min(100))),
        "setConnected" => set!(bool_arg, |v, a| v.connected = a),
        "setTotalPowerUsing" => set!(float_arg, |v, a| v.total_power_using = a),
        "setActivated" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            let g = generator_of(s, map_object(&receiver(cf)?)?)?;
            set_activated(s, t, &g, b)?;
            Ok(0)
        },
        "failToStart" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let g = generator_of(s, map_object(&receiver(cf)?)?)?;
            play_sound(s, &g, "FailedToStart")?;
            Ok(0)
        },
        // sync(): only a client or a server sends it
        "sync" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            Ok(0)
        },
        // IsoGenerator.remove: square.transmitRemoveItemFromSquare(this)
        "remove" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let at = map_object(&u)?.at;
            let q = super::exposed_player::square_object(&s.state, at.0, at.1, at.2);
            let q = q
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            super::floor_items::transmit_remove_from(s, t, q, &u)?;
            Ok(0)
        },
        "getGeneratorItemType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let ty = item_type(s, map_object(&receiver(cf)?)?)?;
            ret_str(cf, Some(&ty))
        },
        "getSoundPrefix" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = sound_prefix(s, map_object(&receiver(cf)?)?)?;
            ret_str(cf, Some(&v))
        },
        "getItemsPowered" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let g = generator_of(s, map_object(&receiver(cf)?)?)?;
            let all = g.items_powered.borrow();
            let mut all: Vec<String> = all.iter().map(|(k, v)| format!("{k}{v}")).collect();
            // String.compareToIgnoreCase, a stable sort
            all.sort_by_key(|v| v.to_lowercase().encode_utf16().collect::<Vec<_>>());
            ret(cf, super::exposed_creation::string_list(all))
        },
        "getTotalPowerUsing" => get!(ret_float, |s, o, _v| total_power(s, o)? as f32),
        "getTotalPowerUsingString" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = decimal(total_power(s, map_object(&receiver(cf)?)?)?);
            ret_str(cf, Some(&format!("{v} L/h")))
        },
        "getBasePowerConsumption" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            let v = f64::from(0.02f32) * fuel_consumption(s)?;
            ret(cf, Object::Number(v))
        },
        "getBasePowerConsumptionString" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            let v = decimal(f64::from(0.02f32) * fuel_consumption(s)?);
            ret_str(cf, Some(&format!("{v} L/h")))
        },
        "getMinAffectedLevel" => get!(ret_int, |s, o, _v| range(s)?.levels(o.at.2).0),
        "getMaxAffectedLevel" => get!(ret_int, |s, o, _v| range(s)?.levels(o.at.2).1),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the sprites of MOGenerator.lua
    #[test]
    fn generator_sprites() {
        assert!(is_generator_sprite("appliances_misc_01_0"));
        assert!(is_generator_sprite("appliances_misc_01_15"));
        assert!(!is_generator_sprite("appliances_misc_01_16"));
        assert!(!is_generator_sprite("appliances_cooking_01_0"));
    }

    /// DecimalFormat("#.####") of the values its window shows
    #[test]
    fn litres_an_hour() {
        assert_eq!(decimal(0.002), "0.002");
        assert_eq!(decimal(f64::from(0.02f32) * 0.1), "0.002");
        assert_eq!(decimal(0.13), "0.13");
        assert_eq!(decimal(1.0), "1");
        assert_eq!(decimal(0.0), "0");
    }

    /// IsoGenerator.isPoweringSquare with the default options
    #[test]
    fn reach() {
        let r = GeneratorRange {
            radius: 20,
            vertical: 3,
        };
        assert!(r.powers((100, 100, 0), (120, 100, 0)));
        assert!(!r.powers((100, 100, 0), (120, 101, 0)));
        assert!(r.powers((100, 100, 0), (100, 100, 3)));
        assert!(!r.powers((100, 100, 0), (100, 100, 4)));
        assert!(r
            .chunks((100, 100, 0))
            .all(|c| r.touches_chunk((100, 100, 0), c)));
    }
}
