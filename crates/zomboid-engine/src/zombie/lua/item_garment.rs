//! What the garment, protection, clock and loot windows ask of a worn or carried item: the holes, the patches and the
//! look of a Clothing, and the alarm of an AlarmClock.
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::container_search::list_result;
use super::crafting::item_ops as ops;
use super::exposed_boot::{ImmutableColorObject, MenuClothingAssetObject, MenuItemVisualObject};
use super::exposed_inventory_item::{blood_parts, item_arg};
use super::exposed_methods::{
    bool_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, want_args,
};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::item_place::{not_ported, read_item};
use super::item_tooltip::defence;
use super::new_game_player::perk_level;
use super::world_object::{part_arg, part_byte, BLOOD_PART, BLOOD_PARTS};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{script_float, script_str};
use crate::zombie::inventory::types::alarm_clock::AlarmClockSave;
use crate::zombie::inventory::types::clothing::{ClothingPatch, ClothingSave};
use crate::zombie::scripting::item::{Item as ScriptItem, Value as ItemValue};

const PATCH: &str = "zombie.inventory.types.Clothing$ClothingPatch";
const VISUAL: &str = "zombie.core.skinnedmodel.visual.ItemVisual";
const NECK: usize = 9;

type Value = Rc<dyn Userdata>;
type Parts = Option<[i8; 18]>;

/// zombie.inventory.types.Clothing.ClothingPatch as a Lua value (the windows only read it)
struct ClothingPatchObject(ClothingPatch);
impl Userdata for ClothingPatchObject {
    fn class(&self) -> &'static JavaClass {
        class_named(PATCH)
    }
    fn java_to_string(&self) -> String {
        format!("{PATCH}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// InventoryItem.getVisual(): the look of an item of the session, read and written where the item keeps it.
/// Unlike the original's one object per item, each call makes a new value (Lua compares none of them).
struct LiveVisualObject(Value);
impl Userdata for LiveVisualObject {
    fn class(&self) -> &'static JavaClass {
        class_named(VISUAL)
    }
    fn java_to_string(&self) -> String {
        format!("{VISUAL}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.inventory.types.Clothing.ClothingPatchFabricType: `index` and `type`, `maxScratchDef`, `maxBiteDef`
const FABRICS: [(i32, &str, i32, i32); 3] = [
    (1, "Cotton", 5, 0),
    (2, "Denim", 10, 5),
    (3, "Leather", 20, 10),
];

/// zombie.inventory.types.Clothing.ClothingPatch(int, int, boolean)
fn new_patch(tailor_lvl: i32, fabric: usize, has_hole: bool) -> ClothingPatch {
    let (index, _, max_scratch, max_bite) = FABRICS[fabric];
    let of = |max: i32| 1.0f32.max(max as f32 * (tailor_lvl as f32 / 10.0f32)) as i32;
    ClothingPatch {
        tailor_lvl,
        fabric_type: index,
        scratch_defense: of(max_scratch),
        bite_defense: if max_bite > 0 { of(max_bite) } else { 0 },
        has_hole,
        condition_gain: 0,
    }
}

fn clothing(i: &InventoryItem) -> Result<&ClothingSave, Fail> {
    match &i.kind {
        ItemKind::Clothing(c, _) => Ok(c),
        _ => Err(npe()),
    }
}

fn alarm(i: &InventoryItem) -> Result<&AlarmClockSave, Fail> {
    match &i.kind {
        ItemKind::AlarmClock(a) | ItemKind::Clothing(_, Some(a)) => Ok(a),
        _ => Err(npe()),
    }
}

fn set_alarm(cf: &FrameRef, f: impl FnOnce(&mut AlarmClockSave)) -> Ret {
    super::item_state::set(cf, |i| match &mut i.kind {
        ItemKind::AlarmClock(a) | ItemKind::Clothing(_, Some(a)) => {
            f(a);
            Ok(())
        }
        _ => Err(npe()),
    })
}

/// ItemVisual.getHole
fn hole(i: &InventoryItem, part: usize) -> f32 {
    part_byte(i.visual.as_ref().and_then(|v| v.holes.as_ref()), part)
}

fn holes_number(v: &ItemVisual) -> i32 {
    v.holes
        .as_ref()
        .map_or(0, |h| h.iter().filter(|b| **b != 0).count() as i32)
}

fn set_part(bytes: &mut Parts, part: usize) {
    bytes.get_or_insert([0; 18])[part] = -1;
}

fn clear_part(bytes: &mut Parts, part: usize) {
    if let Some(b) = bytes {
        b[part] = 0;
    }
}

/// ItemVisual.copyDirt, copyBlood, copyHoles and each of copyPatches' three
fn copy_parts(to: &mut Parts, from: &Parts) {
    match (from, to) {
        (Some(from), to) => *to = Some(*from),
        (None, Some(to)) => to.fill(0),
        (None, None) => {}
    }
}

/// zombie.inventory.types.Clothing.getCondLossPerHole; an item that covers no part divides by 0
fn cond_loss_per_hole(i: &InventoryItem, script: &ScriptItem) -> Result<f32, Fail> {
    let parts = blood_parts(script)?.unwrap_or_default().len() as i32;
    let v = i
        .condition_max
        .checked_div(parts)
        .ok_or_else(|| not_ported("java.lang.ArithmeticException: / by zero"))?;
    Ok(v.max(1) as f32)
}

fn fabric_type(script: &ScriptItem) -> Option<&str> {
    script_str(script, "fabricType")
}

/// zombie.inventory.types.Clothing.removePatch
fn remove_patch(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Value,
    part: usize,
) -> Result<(), Fail> {
    let key = part as i32;
    let found = read_item(u, |i| {
        let patches = clothing(i)?.patches.as_ref();
        Ok(patches.map(|m| (m.get(&key).cloned(), i.condition)))
    })?;
    let Some((patch, condition)) = found else {
        return Ok(());
    };
    write_visual(u, |v| {
        clear_part(&mut v.basic_patches, part);
        clear_part(&mut v.denim_patches, part);
        clear_part(&mut v.leather_patches, part);
    })?;
    if let Some(patch) = patch.filter(|p| p.has_hole) {
        write_visual(u, |v| set_part(&mut v.holes, part))?;
        ops::set_condition(s, t, u, condition - patch.condition_gain, false)?;
    }
    ops::write(u, |i| {
        if let ItemKind::Clothing(c, _) = &mut i.kind {
            c.patches.as_mut().and_then(|m| m.remove(&key));
        }
    })
}

/// The worn items with a visual, the outermost first (IsoGameCharacter.getItemVisuals read backwards)
fn worn_visuals(p: &Rc<IsoPlayerObject>) -> Result<Vec<Value>, Fail> {
    let worn: Vec<usize> = {
        let player = p.player.borrow();
        player.worn_items.iter().rev().map(|(_, i)| *i).collect()
    };
    let mut out = Vec::with_capacity(worn.len());
    for saved in worn {
        if let Object::Userdata(u) = super::exposed_inventory_item::saved_item_object(p, saved)? {
            if read_item(&u, |i| Ok(i.visual.is_some()))? {
                out.push(u);
            }
        }
    }
    Ok(out)
}

/// zombie.characters.IsoGameCharacter.addHole(BloodBodyPartType), zombie.characterTextures.BloodClothingType.addHole of
/// one layer: whether a garment got a hole
pub(super) fn add_hole(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    part: usize,
) -> Result<bool, Fail> {
    let mut hit = None;
    for u in worn_visuals(p)? {
        let found = with_script_and_all(s, &u, |i, script, _| {
            let covers = blood_parts(script)?.is_some_and(|parts| parts.contains(&part));
            if i.broken == Some(true) || !covers || hole(i, part) != 0.0 {
                return Ok::<_, Fail>(None);
            }
            let garment = matches!(i.kind, ItemKind::Clothing(..));
            let can = !matches!(script.get("canHaveHoles"), Some(ItemValue::Bool(false)));
            let loss = if garment {
                cond_loss_per_hole(i, script)?
            } else {
                0.0
            };
            Ok(Some((garment, can, loss)))
        })??;
        if let Some(found) = found {
            hit = Some((u, found));
            break;
        }
    }
    let mut added = false;
    match hit {
        Some((u, (true, true, loss))) => {
            write_visual(&u, |v| set_part(&mut v.holes, part))?;
            remove_patch(s, t, &u, part)?;
            let condition = read_item(&u, |i| Ok(i.condition))?;
            ops::set_condition(s, t, &u, (condition as f32 - loss) as i32, false)?;
            added = true;
        }
        Some((u, (true, false, _))) => {
            if ops::next_bool(s, ops::condition_lower_chance(s, &u)?)? {
                let condition = read_item(&u, |i| Ok(i.condition))?;
                ops::set_condition(s, t, &u, condition - 1, false)?;
            }
        }
        Some((u, (false, true, _))) => {
            write_visual(&u, |v| set_part(&mut v.holes, part))?;
            added = true;
        }
        Some((_, (false, false, _))) => {}
        None => p.player.borrow_mut().character.visual.holes[part] = -1,
    }
    let env = s.env.upgrade().ok_or_else(npe)?;
    let player = super::exposed_player::object(p);
    s.events
        .trigger_event("OnClothingUpdated", &env, t, &[player])
        .map_err(Fail::Lua)?;
    Ok(added)
}

/// The outermost worn item with a visual whose blood parts have `part` and that `passes`
fn worn_on(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    part: usize,
    passes: impl Fn(&ItemVisual) -> bool,
) -> Result<Option<Value>, Fail> {
    for u in worn_visuals(p)? {
        let on = with_script_and_all(s, &u, |i, script, _| {
            let covers = blood_parts(script)?.is_some_and(|parts| parts.contains(&part));
            Ok::<_, Fail>(covers && i.visual.as_ref().is_some_and(&passes))
        })??;
        if on {
            return Ok(Some(u));
        }
    }
    Ok(None)
}

/// zombie.characterTextures.BloodClothingType.addBasicPatch
pub(super) fn add_basic_patch(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    part: usize,
) -> Result<(), Fail> {
    let bare = |v: &ItemVisual| part_byte(v.basic_patches.as_ref(), part) == 0.0;
    if let Some(u) = worn_on(s, p, part, bare)? {
        write_visual(&u, |v| {
            clear_part(&mut v.holes, part);
            set_part(&mut v.basic_patches, part);
        })?;
    }
    Ok(())
}

/// `setDirt(part, getDirt(part) + intensity)`, then BloodClothingType.calcTotalDirtLevel of a Clothing
fn soil(s: &Rc<JavaStatics>, u: &Value, part: usize, intensity: f32) -> Result<f32, Fail> {
    let dirt = write_visual(u, |v| {
        let now = part_byte(v.dirt.as_ref(), part) + intensity;
        set_part_byte(&mut v.dirt, part, now);
        v.dirt
    })?;
    let parts = with_script_and_all(s, u, |_, script, _| blood_parts(script))??;
    ops::write(u, |i| {
        if let ItemKind::Clothing(c, _) = &mut i.kind {
            let parts = parts.unwrap_or_default();
            let total: f32 = (parts.iter())
                .map(|&p| part_byte(dirt.as_ref(), p) * 100.0f32)
                .sum();
            c.dirtyness = Some(if parts.is_empty() {
                0.0
            } else {
                total / parts.len() as f32
            });
        }
    })?;
    Ok(part_byte(dirt.as_ref(), part))
}

/// zombie.characterTextures.BloodClothingType.addDirt(part, humanVisual, itemVisuals, allLayers)
pub(super) fn add_dirt(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    part: usize,
    all_layers: bool,
) -> Result<(), Fail> {
    let degradation = super::appliances::sandbox_int(s, "ClothingDegradation")?;
    let intensity = {
        let mut rng = s.state.outfit_rng.borrow_mut();
        match degradation {
            2 => rng.next_float(0.001, 0.01),
            3 => rng.next_float(0.05, 0.1),
            4 => rng.next_float(0.01, 0.05),
            _ => 0.0,
        }
    };
    let whole = |v: &ItemVisual| part_byte(v.holes.as_ref(), part) == 0.0;
    // HumanVisual.setDirt(part, getDirt(part) + 0.05)
    let skin = || {
        let bytes = &mut p.player.borrow_mut().character.visual.dirt;
        let now = f32::from(bytes[part] as u8) / 255.0f32 + 0.05f32;
        bytes[part] = (now.clamp(0.0, 1.0) * 255.0f32) as i32 as i8;
        f32::from(bytes[part] as u8) / 255.0f32
    };
    if !all_layers {
        match worn_on(s, p, part, whole)? {
            Some(u) if intensity > 0.0 => {
                soil(s, &u, part, intensity)?;
            }
            Some(_) => {}
            None => {
                skin();
            }
        }
        return Ok(());
    }
    let mut current = skin();
    let stops = |v: f32| ops::next_bool(s, ((v * 100.0f32) as i32 - 100).abs());
    if stops(current)? {
        return Ok(());
    }
    for u in worn_visuals(p)?.into_iter().rev() {
        let on = with_script_and_all(s, &u, |i, script, _| {
            let covers = blood_parts(script)?.is_some_and(|parts| parts.contains(&part));
            Ok::<_, Fail>(covers && i.visual.as_ref().is_some_and(whole))
        })??;
        if !on {
            continue;
        }
        if intensity > 0.0 {
            current = soil(s, &u, part, intensity)?;
        }
        if stops(current)? {
            break;
        }
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.addHoleFromZombieAttacks(part, false)
pub(super) fn add_hole_from_zombie_attacks(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    part: usize,
) -> Result<bool, Fail> {
    let mut defense = 0.0;
    for u in worn_visuals(p)? {
        let found = with_script_and_all(s, &u, |i, script, _| {
            if !blood_parts(script)?.is_some_and(|parts| parts.contains(&part)) {
                return Ok::<_, Fail>(None);
            }
            if !matches!(i.kind, ItemKind::Clothing(..)) {
                return Ok(Some(0.0));
            }
            let of_part = def_for_part(i, script, part, true, false)?;
            Ok(Some(30.0f32.max(100.0 - of_part / 1.5)))
        })??;
        if let Some(d) = found {
            defense = d;
            break;
        }
    }
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let roll = client.rand_standard.borrow_mut().next(100);
    if roll as f32 >= defense {
        return Ok(false);
    }
    if add_hole(s, t, p, part)? {
        super::timed_action::play_sound(s, p, "ZombieRipClothing".into())?;
    }
    Ok(true)
}

/// zombie.characters.IsoGameCharacter.playWeaponHitArmourSound of no bullet
pub(super) fn play_weapon_hit_armour_sound(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    part: usize,
) -> Result<(), Fail> {
    for u in worn_visuals(p)? {
        let sound = with_script_and_all(s, &u, |_, script, _| {
            let covers = blood_parts(script)?.is_some_and(|parts| parts.contains(&part));
            let sound = script_str(script, "weaponHitArmourSound").filter(|v| !v.is_empty());
            Ok::<_, Fail>(sound.filter(|_| covers).map(str::to_string))
        })??;
        if let Some(sound) = sound {
            return super::timed_action::play_sound(s, p, sound).map(drop);
        }
    }
    Ok(())
}

/// zombie.inventory.types.Clothing.canFullyRestore
fn can_fully_restore(
    s: &Rc<JavaStatics>,
    u: &Value,
    chr: &IsoPlayerObject,
    part: usize,
    fabric: &Value,
) -> Result<bool, Fail> {
    if perk_level(chr, "Tailoring") <= 7 {
        return Ok(false);
    }
    let other = with_script_and_all(s, fabric, |_, i, _| fabric_type(i).map(str::to_string))?;
    let other = other.ok_or_else(npe)?;
    with_script_and_all(s, u, |i, script, _| {
        fabric_type(script) == Some(other.as_str()) && hole(i, part) > 0.0
    })
}

/// zombie.inventory.types.Clothing.getDefForPart
fn def_for_part(
    i: &InventoryItem,
    script: &ScriptItem,
    part: usize,
    bite: bool,
    bullet: bool,
) -> Result<f32, Fail> {
    if hole(i, part) > 0.0 {
        return Ok(0.0);
    }
    let mut defense = defence(i, script, "scratchdefense");
    if bite {
        defense = defence(i, script, "bitedefense");
    }
    if bullet {
        defense = defence(i, script, "bulletdefense");
    }
    let neck = script_float(script, "neckProtectionModifier");
    if part == NECK && neck < 1.0 {
        defense *= neck;
    }
    let patches = clothing(i)?.patches.as_ref();
    if let Some(patch) = patches.and_then(|m| m.get(&(part as i32))) {
        let mut patch_defense = patch.scratch_defense;
        if bite {
            patch_defense = patch.bite_defense;
        }
        if bullet {
            patch_defense = patch.bite_defense;
        }
        if !patch.has_hole {
            defense += patch_defense as f32;
        } else {
            defense = patch_defense as f32;
        }
    }
    Ok(defense)
}

fn character_arg(cf: &FrameRef, i: i32) -> Result<Rc<IsoPlayerObject>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .and_then(|p| p.inventory.owner.upgrade())
            .ok_or_else(npe),
        _ => Err(npe()),
    }
}

/// The mod data's `usedDelta` of a Clothing (its filter's or tank's charge), None before it is first read
fn used_delta(i: &InventoryItem) -> Option<f64> {
    let table = i.table.as_ref()?;
    table.entries.iter().find_map(|(k, v)| match (k, v) {
        (LuaValue::String(k), LuaValue::Number(v)) if k == "usedDelta" => Some(*v),
        _ => None,
    })
}

/// zombie.inventory.types.Clothing.setUsedDelta
pub(super) fn set_used_delta(u: &Value, v: f32) -> Result<(), Fail> {
    let v = if v < 0.0 { 0.0f32 } else { v };
    ops::write(u, |i| {
        ops::set_mod_data(
            i,
            LuaValue::String("usedDelta".into()),
            LuaValue::Number(f64::from(v)),
        );
    })
}

/// A value of the receiver's Clothing part.
macro_rules! garment {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                clothing(i)?;
                Ok::<_, Fail>($f(i, script))
            })??;
            $ret(cf, v)
        }
    };
}

/// A value of the receiver's alarm.
macro_rules! clock {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok($f(alarm(i)?)))?;
            $ret(cf, v)
        }
    };
}

/// The methods of InventoryItem, Clothing, AlarmClock and AlarmClockClothing. `class` is the simple class name.
pub(super) fn item_method(class: &str, name: &str) -> Option<Imp> {
    let clothes = matches!(class, "Clothing" | "AlarmClockClothing");
    let clocks = matches!(class, "AlarmClock" | "AlarmClockClothing");
    if clocks {
        if let Some(f) = alarm_method(name) {
            return Some(f);
        }
    }
    if clothes {
        if let Some(f) = clothing_method(name) {
            return Some(f);
        }
    }
    Some(match name {
        // InventoryItem.getBlood, getDirt, setBlood, setDirt: the visual's; nothing without one
        "getBlood" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok(i.visual
                    .as_ref()
                    .map_or(0.0, |v| part_byte(v.blood.as_ref(), part)))
            })?;
            ret_float(cf, v)
        },
        "getDirt" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok(i.visual
                    .as_ref()
                    .map_or(0.0, |v| part_byte(v.dirt.as_ref(), part)))
            })?;
            ret_float(cf, v)
        },
        "setBlood" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let part = part_arg(cf, 1)?;
            let v = super::exposed_methods::float_arg(cf, 2)?;
            ops::write(&item_arg(cf, 0)?, |i| {
                if let Some(visual) = &mut i.visual {
                    set_part_byte(&mut visual.blood, part, v);
                }
            })?;
            Ok(0)
        },
        "setDirt" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let part = part_arg(cf, 1)?;
            let v = super::exposed_methods::float_arg(cf, 2)?;
            ops::write(&item_arg(cf, 0)?, |i| {
                if let Some(visual) = &mut i.visual {
                    set_part_byte(&mut visual.dirt, part, v);
                }
            })?;
            Ok(0)
        },
        // InventoryItem.getVisual: null without a ClothingItem asset
        "getVisual" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let has = read_item(&u, |i| Ok(i.visual.is_some()))?;
            ret(
                cf,
                if has {
                    Object::Userdata(Rc::new(LiveVisualObject(u)))
                } else {
                    Object::Nil
                },
            )
        },
        // InventoryItem.getClothingItem
        "getClothingItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            clothing_item(s, cf, &item_arg(cf, 0)?)
        },
        _ => return None,
    })
}

/// zombie.inventory.InventoryItem.getClothingItem: the script's asset. NOT PORTED: the asset of an alternate model
/// name (LeftHand, RightHand, WithoutDrainable)
fn clothing_item(s: &Rc<JavaStatics>, cf: &FrameRef, u: &Value) -> Ret {
    let full_type = read_item(u, |i| Ok(i.visual.is_some().then(|| i.full_type.clone())))?;
    let Some(full_type) = full_type else {
        return ret(cf, Object::Nil);
    };
    super::exposed_boot::load_clothing_assets(s)?;
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let assets = s.state.menu_clothing_assets.borrow();
    let index = shared.item_by_full_type.get(&full_type);
    let asset = index.and_then(|at| assets.as_ref()?.0.get(*at)?.clone());
    drop(assets);
    ret(
        cf,
        asset.map_or(Object::Nil, |a| {
            Object::Userdata(Rc::new(MenuClothingAssetObject(a)))
        }),
    )
}

fn clothing_method(name: &str) -> Option<Imp> {
    Some(match name {
        // Clothing.getPatchType(BloodBodyPartType)
        "getPatchType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)? as i32;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok(clothing(i)?
                    .patches
                    .as_ref()
                    .and_then(|m| m.get(&part).cloned()))
            })?;
            ret(
                cf,
                v.map_or(Object::Nil, |p| {
                    Object::Userdata(Rc::new(ClothingPatchObject(p)))
                }),
            )
        },
        // Clothing.getCoveredParts: BloodClothingType.getCoveredParts(the script's BloodLocation)
        "getCoveredParts" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let parts =
                with_script_and_all(s, &item_arg(cf, 0)?, |_, script, _| blood_parts(script))??;
            let parts = parts.unwrap_or_default();
            let of = |p: &usize| s.field(BLOOD_PART, BLOOD_PARTS[*p]);
            ret(cf, list_result(parts.iter().map(of).collect()))
        },
        "getScratchDefense" => {
            garment!(ret_float, |i, script| defence(i, script, "scratchdefense"))
        }
        "getBiteDefense" => garment!(ret_float, |i, script| defence(i, script, "bitedefense")),
        "getBulletDefense" => garment!(ret_float, |i, script| defence(i, script, "bulletdefense")),
        "getCombatSpeedModifier" => garment!(ret_float, |_, script| script_float(
            script,
            "combatSpeedModifier"
        )),
        "getHolesNumber" => garment!(ret_int, |i: &InventoryItem, _| i
            .visual
            .as_ref()
            .map_or(0, holes_number)),
        "getPatchesNumber" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok(clothing(i)?.patches.as_ref().map_or(0, |m| m.len() as i32))
            })?;
            ret_int(cf, v)
        },
        "getCondLossPerHole" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                cond_loss_per_hole(i, script)
            })??;
            ret_float(cf, v)
        },
        // Clothing.getBloodlevelForPart: getVisual().getBlood(part)
        "getBloodlevelForPart" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                let v = i.visual.as_ref().ok_or_else(npe)?;
                Ok(part_byte(v.blood.as_ref(), part))
            })?;
            ret_float(cf, v)
        },
        "getBloodlevel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, super::transfer::blood_level)?;
            ret_float(cf, v)
        },
        "getWetness" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok(clothing(i)?.wetness))?;
            ret_float(cf, v)
        },
        "getDirtiness" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok(clothing(i)?.dirtyness.unwrap_or(0.0))
            })?;
            ret_float(cf, v)
        },
        // Clothing.getDefForPart(BloodBodyPartType, boolean bite, boolean bullet)
        "getDefForPart" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (part, bite, bullet) = (part_arg(cf, 1)?, bool_arg(cf, 2)?, bool_arg(cf, 3)?);
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                def_for_part(i, script, part, bite, bullet)
            })??;
            ret_float(cf, v)
        },
        "canFullyRestore" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (chr, part) = (character_arg(cf, 1)?, part_arg(cf, 2)?);
            let b = can_fully_restore(s, &item_arg(cf, 0)?, &chr, part, &item_arg(cf, 3)?)?;
            ret_bool(cf, b)
        },
        // Clothing.addPatch(IsoGameCharacter, BloodBodyPartType, InventoryItem); the packets are a server's
        "addPatch" => |s, t, cf, n| {
            want_args(n, true, 3)?;
            let u = item_arg(cf, 0)?;
            let (chr, part, fabric) = (character_arg(cf, 1)?, part_arg(cf, 2)?, item_arg(cf, 3)?);
            let kind = with_script_and_all(s, &fabric, |_, i, _| {
                FABRICS.iter().position(|f| Some(f.1) == fabric_type(i))
            })?;
            let (condition, loss, open) = with_script_and_all(s, &u, |i, script, _| {
                Ok::<_, Fail>((
                    i.condition as f32,
                    cond_loss_per_hole(i, script)?,
                    hole(i, part) > 0.0,
                ))
            })??;
            if can_fully_restore(s, &u, &chr, part, &fabric)? {
                write_visual(&u, |v| clear_part(&mut v.holes, part))?;
                ops::set_condition(s, t, &u, (condition + loss) as i32, false)?;
                return Ok(0);
            }
            write_visual(&u, |v| {
                let bytes = match kind {
                    Some(0) => &mut v.basic_patches,
                    Some(1) => &mut v.denim_patches,
                    _ => &mut v.leather_patches,
                };
                set_part(bytes, part);
            })?;
            let tailor_lvl = 1.max(perk_level(&chr, "Tailoring"));
            let mut gain = loss;
            if tailor_lvl < 3 {
                gain -= 2.0;
            } else if tailor_lvl < 6 {
                gain -= 1.0;
            }
            // a fabric that is none of the three throws here in the original
            let mut patch = new_patch(tailor_lvl, kind.ok_or_else(npe)?, open);
            if open {
                gain = 1.0f32.max(gain);
                ops::set_condition(s, t, &u, (condition + gain) as i32, false)?;
                patch.condition_gain = gain as i32;
            }
            ops::write(&u, |i| {
                if let ItemKind::Clothing(c, _) = &mut i.kind {
                    c.patches
                        .get_or_insert_with(Default::default)
                        .insert(part as i32, patch);
                }
            })?;
            write_visual(&u, |v| clear_part(&mut v.holes, part))?;
            Ok(0)
        },
        // Clothing.removePatch(BloodBodyPartType)
        "removePatch" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            remove_patch(s, t, &item_arg(cf, 0)?, part_arg(cf, 1)?)?;
            Ok(0)
        },
        // Clothing.copyPatchesTo(Clothing). The original shares the one map between the two; here each has its own
        "copyPatchesTo" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let patches = read_item(&item_arg(cf, 0)?, |i| Ok(clothing(i)?.patches.clone()))?;
            ops::write(&item_arg(cf, 1)?, |i| {
                if let ItemKind::Clothing(c, _) = &mut i.kind {
                    c.patches = patches;
                }
            })?;
            Ok(0)
        },
        // Clothing.setFilterType: the improvised mask also changes its icon
        "setFilterType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::string_arg(cf, 1)?.ok_or_else(npe)?;
            ops::write(&item_arg(cf, 0)?, |i| {
                ops::set_mod_data(
                    i,
                    LuaValue::String("filterType".into()),
                    LuaValue::String(v),
                );
                if i.full_type == "Base.Hat_ImprovisedGasMask" {
                    ops::set_mod_data(
                        i,
                        LuaValue::String("customInventoryIcon".into()),
                        LuaValue::String("Item_GasMask_Crafted_Filtre".into()),
                    );
                }
            })?;
            Ok(0)
        },
        // Clothing.setDirtiness: `PZMath.clamp(delta, 0.0F, 100.0F)`
        "setDirtiness" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            ops::write(&item_arg(cf, 0)?, |i| {
                if let ItemKind::Clothing(c, _) = &mut i.kind {
                    c.dirtyness = Some(v.clamp(0.0, 100.0));
                }
            })?;
            Ok(0)
        },
        // Clothing.setWetness: `PZMath.clamp(percent, 0.0F, 100.0F)`
        "setWetness" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            ops::write(&item_arg(cf, 0)?, |i| {
                if let ItemKind::Clothing(c, _) = &mut i.kind {
                    c.wetness = v.clamp(0.0, 100.0);
                }
            })?;
            Ok(0)
        },
        // Clothing.getUsedDelta: the mod data's, which is set to 0 when it has none
        "getUsedDelta" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let v = read_item(&u, |i| Ok(used_delta(i)))?;
            if v.is_none() {
                set_used_delta(&u, 0.0)?;
            }
            ret_float(cf, v.unwrap_or(0.0) as f32)
        },
        _ => return None,
    })
}

/// The methods an AlarmClock and an AlarmClockClothing share; the ringing is `appliances::update_alarm`.
fn alarm_method(name: &str) -> Option<Imp> {
    /// stopRinging: `forceDontRing = GameTime.instance.getMinutes() / 10 * 10`
    fn stop(s: &Rc<JavaStatics>, a: &mut AlarmClockSave) {
        a.ring_since = -1.0;
        super::exposed_game_time::with_game_time(s, |g| {
            a.force_dont_ring = g.get_minutes() / 10 * 10;
        });
    }
    Some(match name {
        "isAlarmSet" => clock!(ret_bool, |a: &AlarmClockSave| a.alarm_set),
        "getHour" => clock!(ret_int, |a: &AlarmClockSave| a.alarm_hour),
        "getMinute" => clock!(ret_int, |a: &AlarmClockSave| a.alarm_minutes),
        "isRinging" => clock!(ret_bool, |a: &AlarmClockSave| a.ring_since >= 0.0),
        // `isDigital`: false when the name an AlarmClock was made with (the script's display name), or the full type
        // of an AlarmClockClothing, has "Classic"
        "isDigital" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let classic = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                if i.item_type == ItemType::AlarmClock {
                    script_str(script, "displayName").is_some_and(|v| v.contains("Classic"))
                } else {
                    i.full_type.contains("Classic")
                }
            })?;
            ret_bool(cf, !classic)
        },
        "stopRinging" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            set_alarm(cf, |a| stop(s, a))
        },
        "setAlarmSet" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let done = set_alarm(cf, |a| {
                stop(s, a);
                a.alarm_set = v;
            })?;
            if v {
                super::appliances::add_to_process_items(s, &item_arg(cf, 0)?)?;
            }
            Ok(done)
        },
        "setHour" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set_alarm(cf, |a| {
                a.alarm_hour = v;
                a.force_dont_ring = -1;
            })
        },
        "setMinute" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set_alarm(cf, |a| {
                a.alarm_minutes = v;
                a.force_dont_ring = -1;
            })
        },
        // syncAlarmClock and syncStopRinging: packets, nothing in singleplayer
        "syncAlarmClock" | "syncStopRinging" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn write_visual<R>(u: &Value, f: impl FnOnce(&mut ItemVisual) -> R) -> Result<R, Fail> {
    ops::write(u, |i| i.visual.as_mut().map(f))?.ok_or_else(npe)
}

/// The ItemVisual at argument `i`: one of an item of the session, or of an item instanceItem made.
fn visual<R>(cf: &FrameRef, i: i32, f: impl FnOnce(&mut ItemVisual) -> R) -> Result<R, Fail> {
    let Object::Userdata(u) = cf.get(i) else {
        return Err(npe());
    };
    let any = u.as_any();
    if let Some(v) = any.downcast_ref::<LiveVisualObject>() {
        return write_visual(&v.0, f);
    }
    let v = any.downcast_ref::<MenuItemVisualObject>().ok_or_else(npe)?;
    let r = f(&mut v.visual.borrow_mut());
    Ok(r)
}

fn asset_arg(cf: &FrameRef, i: i32) -> Result<(bool, Option<String>), Fail> {
    let Object::Userdata(u) = cf.get(i) else {
        return Err(npe());
    };
    let a = u
        .as_any()
        .downcast_ref::<MenuClothingAssetObject>()
        .ok_or_else(npe)?;
    Ok((a.0.allow_random_tint, a.0.decal_group.clone()))
}

fn color(c: [f32; 3]) -> Object {
    Object::Userdata(Rc::new(ImmutableColorObject(ImmutableColor {
        r: c[0],
        g: c[1],
        b: c[2],
        a: 1.0,
    })))
}

/// zombie.core.skinnedmodel.visual.ItemVisual and Clothing.ClothingPatch
pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        PATCH => patch_method(name),
        VISUAL => visual_method(name),
        _ => None,
    }
}

fn patch(cf: &FrameRef) -> Result<ClothingPatch, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<ClothingPatchObject>()
            .map(|p| p.0.clone())
            .ok_or_else(npe),
        _ => Err(npe()),
    }
}

fn patch_method(name: &str) -> Option<Imp> {
    Some(match name {
        // ClothingPatch.getFabricTypeName: getText("IGUI_FabricType_" + fabricType)
        "getFabricTypeName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let key = format!("IGUI_FabricType_{}", patch(cf)?.fabric_type);
            let v = super::exposed_methods::translator_get_text(s, &key, &[])?;
            ret_str(cf, Some(&v))
        },
        "getScratchDefense" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, patch(cf)?.scratch_defense)
        },
        "getBiteDefense" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, patch(cf)?.bite_defense)
        },
        "getFabricType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, patch(cf)?.fabric_type)
        },
        _ => return None,
    })
}

/// ItemVisual.setBlood / setDirt: `(byte)(Math.max(0, Math.min(1, amount)) * 255)`, the array made on first use
pub(super) fn set_part_byte(bytes: &mut Option<[i8; 18]>, part: usize, amount: f32) {
    let all = bytes.get_or_insert([0; 18]);
    all[part] = (amount.clamp(0.0, 1.0) * 255.0) as u8 as i8;
}

fn visual_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getHole" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)?;
            let v = visual(cf, 0, |v| part_byte(v.holes.as_ref(), part))?;
            ret_float(cf, v)
        },
        "getBlood" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)?;
            let v = visual(cf, 0, |v| part_byte(v.blood.as_ref(), part))?;
            ret_float(cf, v)
        },
        "getDirt" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let part = part_arg(cf, 1)?;
            let v = visual(cf, 0, |v| part_byte(v.dirt.as_ref(), part))?;
            ret_float(cf, v)
        },
        "getHolesNumber" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = visual(cf, 0, |v| holes_number(v))?;
            ret_int(cf, v)
        },
        "getBaseTexture" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = visual(cf, 0, |v| v.base_texture)?;
            ret_int(cf, v)
        },
        "setBaseTexture" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let to = int_arg(cf, 1)?;
            visual(cf, 0, |v| v.base_texture = to)?;
            Ok(0)
        },
        "getTextureChoice" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = visual(cf, 0, |v| v.texture_choice)?;
            ret_int(cf, v)
        },
        "setTextureChoice" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let to = int_arg(cf, 1)?;
            visual(cf, 0, |v| v.texture_choice = to)?;
            Ok(0)
        },
        // ItemVisual.getTint([ClothingItem]). PLACEHOLDER: a garment without a tint is white where the original draws
        // one from OutfitRNG (a loaded or made garment always has its tint)
        "getTint" => |s, _, cf, n| {
            let byte = |t: [i32; 3]| t.map(|c| c as f32 / 255.0f32);
            if n != 2 {
                want_args(n, true, 0)?;
                let v = visual(cf, 0, |v| v.tint)?;
                return ret(cf, v.map_or(Object::Nil, |t| color(byte(t))));
            }
            let (random, _) = asset_arg(cf, 1)?;
            if let Object::Userdata(u) = cf.get(0) {
                if let Some(v) = u.as_any().downcast_ref::<LiveVisualObject>() {
                    if read_item(&v.0, |i| Ok(i.custom_color))? {
                        let c = super::item_state::item_colour(s, &v.0)?;
                        return ret(cf, color(c));
                    }
                }
            }
            let tint = visual(cf, 0, |v| {
                if !random {
                    v.tint = Some([255; 3]);
                }
                *v.tint.get_or_insert([255; 3])
            })?;
            ret(cf, color(byte(tint)))
        },
        "setTint" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let tint = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(u) => {
                    let c = u
                        .as_any()
                        .downcast_ref::<ImmutableColorObject>()
                        .ok_or_else(npe)?
                        .0;
                    Some([c.r, c.g, c.b].map(|v| (v * 255.0f32) as i32))
                }
                _ => return Err(npe()),
            };
            visual(cf, 0, |v| v.tint = tint)?;
            Ok(0)
        },
        // ItemVisual.getDecal(ClothingItem): null without a decal group. PLACEHOLDER: a garment of a group that has no
        // decal yet stays without one where the original draws one
        "getDecal" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (_, group) = asset_arg(cf, 1)?;
            let v = visual(cf, 0, |v| {
                if group.as_deref().is_none_or(|g| g.trim().is_empty()) {
                    v.decal = None;
                }
                v.decal.clone()
            })?;
            ret_str(cf, v.as_deref())
        },
        "setDecal" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let to = string_arg(cf, 1)?;
            visual(cf, 0, |v| v.decal = to)?;
            Ok(0)
        },
        "copyDirt" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let from = visual(cf, 1, |v| v.dirt)?;
            visual(cf, 0, |v| copy_parts(&mut v.dirt, &from))?;
            Ok(0)
        },
        "copyBlood" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let from = visual(cf, 1, |v| v.blood)?;
            visual(cf, 0, |v| copy_parts(&mut v.blood, &from))?;
            Ok(0)
        },
        "copyHoles" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let from = visual(cf, 1, |v| v.holes)?;
            visual(cf, 0, |v| copy_parts(&mut v.holes, &from))?;
            Ok(0)
        },
        "copyPatches" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (basic, denim, leather) = visual(cf, 1, |v| {
                (v.basic_patches, v.denim_patches, v.leather_patches)
            })?;
            visual(cf, 0, |v| {
                copy_parts(&mut v.basic_patches, &basic);
                copy_parts(&mut v.denim_patches, &denim);
                copy_parts(&mut v.leather_patches, &leather);
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clothing.ClothingPatch(int, int, boolean): `(int) Math.max(1, max * (level / 10))`, no bite defense for cotton
    #[test]
    fn patch_defenses() {
        let of = |level, fabric| {
            let p = new_patch(level, fabric, false);
            (p.fabric_type, p.scratch_defense, p.bite_defense)
        };
        assert_eq!(of(1, 0), (1, 1, 0));
        assert_eq!(of(5, 1), (2, 5, 2));
        assert_eq!(of(10, 2), (3, 20, 10));
    }

    #[test]
    fn copying_nothing_clears() {
        let mut to = Some([3i8; 18]);
        copy_parts(&mut to, &None);
        assert_eq!(to, Some([0; 18]));
        let mut none = None;
        copy_parts(&mut none, &None);
        assert_eq!(none, None);
    }
}
