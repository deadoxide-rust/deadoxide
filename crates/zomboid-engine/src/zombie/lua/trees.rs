//! zombie.iso.objects.IsoTree as ISChopTreeAction calls it: an axe's hit, the fall of the tree, and what the work costs
//! the character (IsoGameCharacter.addCombatMuscleStrain).
//!
//! The fall itself (`toppleTree`, `dropWood`, the stump) is in `vehicles/object_hits.rs`, which a vehicle shares.
//! NOT PORTED: a swing of the weapon outside the action (CombatManager.processTreeHit) and the outline of the trees
//! around the cursor (checkChopTreeIndicators).
use std::rc::Rc;

use super::crafting::item_ops as ops;
use super::exposed_doors::{map_object, on, receiver};
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{float_arg, int_arg, npe, ret_bool, ret_float, ret_int, want_args};
use super::exposed_player::{has_trait, player_receiver, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::hand;
use super::new_game_player::{client, perk_level};
use super::sound_host::want_one_of;
use super::vehicles::{object_hits, Cx};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_complex, script_float, script_str,
};
use crate::zombie::iso::iso_object::{IsoTree, ObjectKind};
use crate::zombie::iso::objects::object_render_effects::RenderEffectType;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

type Held = Rc<dyn Userdata>;

const TREE: &str = "zombie.iso.objects.IsoTree";

fn tree<R>(s: &JavaStatics, u: &Held, f: impl FnOnce(&IsoTree) -> R) -> Result<R, Fail> {
    on(s, map_object(u)?, |_, o, _, _| match &o.kind {
        ObjectKind::IsoTree(t) => Ok(f(t)),
        _ => Err(npe()),
    })
}

fn set_damage(s: &JavaStatics, u: &Held, damage: i32) -> Result<(), Fail> {
    super::building::change(s, map_object(u)?, |o| match &mut o.kind {
        ObjectKind::IsoTree(t) => {
            t.damage = damage;
            Ok(())
        }
        _ => Err(npe()),
    })
}

/// HandWeapon.isOfWeaponCategory of the categories of the script, by their lower case names
fn of_category(categories: &str, category: &str) -> bool {
    categories.split(';').any(|c| {
        crate::java::trim(c)
            .to_ascii_lowercase()
            .trim_start_matches("base:")
            == category
    })
}

fn categories(s: &Rc<JavaStatics>, weapon: &Held) -> Result<String, Fail> {
    ops::script(s, weapon, |_, i| {
        script_complex(i, "categories").unwrap_or("").to_owned()
    })
}

/// zombie.iso.objects.IsoTree.WeaponHitEffects, of the player
fn weapon_hit_effects(
    cx: &mut Cx,
    u: &Held,
    p: &IsoPlayerObject,
    weapon: &Held,
) -> Result<(), Fail> {
    if let Some(h) = cx.s.state.audio.borrow().as_ref() {
        h.player.borrow_mut().melee_hit_surface =
            crate::zombie::audio::player_sounds::melee_hit_surface("Tree");
    }
    let sound = ops::script(cx.s, weapon, |_, i| {
        script_str(i, "zombieHitSound").map(str::to_owned)
    })?;
    super::timed_action::play_sound(cx.s, p, sound.unwrap_or_default())?;
    let o = map_object(u)?;
    let at = o.at;
    cx.world().add_world_sound([at.0, at.1, at.2], 20, 20);
    super::fishing::world_sound(cx.s, cx.t, at, (20, 20), Object::Nil)?;
    let shudder = super::exposed_doors::WorldRequest::RenderEffect {
        at,
        index: o.index.get(),
        kind: RenderEffectType::HitTreeShudder,
    };
    cx.s.state.world_requests.borrow_mut().push(shudder);
    Ok(())
}

/// zombie.iso.objects.IsoTree.WeaponHit, of the player
fn weapon_hit(cx: &mut Cx, u: &Held, p: &Rc<IsoPlayerObject>, weapon: &Held) -> Result<(), Fail> {
    let skill = ops::weapon_level(cx.s, p)?;
    let multiplier = if ops::item_has_tag(cx.s, weapon, "base:choptree")? {
        2.0
    } else {
        1.0
    };
    ops::damage_check(cx.s, cx.t, weapon, skill, multiplier, true, true)?;
    weapon_hit_effects(cx, u, p, weapon)?;
    let mut dmg = super::window_items::tree_damage(cx.s, weapon)? as f32;
    if has_trait(p, &["base:axeman"]) && of_category(&categories(cx.s, weapon)?, "axe") {
        dmg *= 1.5;
    }
    let damage = (tree(cx.s, u, |t| t.damage)? as f32 - dmg) as i32;
    set_damage(cx.s, u, damage)?;
    if damage <= 0 {
        object_hits::topple_tree(cx, u, Some(p))?;
    }
    Ok(())
}

/// zombie.inventory.types.HandWeapon.getPerk
fn weapon_perk(categories: &str, ranged: bool) -> &'static str {
    [
        ("axe", "Axe"),
        ("longblade", "LongBlade"),
        ("spear", "Spear"),
        ("smallblade", "SmallBlade"),
        ("smallblunt", "SmallBlunt"),
    ]
    .iter()
    .find(|(c, _)| of_category(categories, c))
    .map_or(if ranged { "Aiming" } else { "Blunt" }, |(_, perk)| perk)
}

/// zombie.characters.IsoGameCharacter.addArmMuscleStrain / addLeftArmMuscleStrain: hand, forearm and upper arm
fn add_arm_strain(p: &IsoPlayerObject, parts: [usize; 3], pain: f32, factor: f64) {
    add_strain(p, &parts, pain, factor);
}

/// zombie.characters.IsoGameCharacter.addArmMuscleStrain, addBackMuscleStrain, ...: the same of any `parts`
pub(super) fn add_strain(p: &IsoPlayerObject, parts: &[usize], mut pain: f32, factor: f64) {
    if factor > 0.0 {
        pain *= 2.5;
        pain = (f64::from(pain) * factor) as f32;
        let player = &mut *p.player.borrow_mut();
        for &i in parts {
            let part = &mut player.character.body_damage.body_parts[i];
            part.set_stiffness(part.stiffness + pain);
        }
    }
}

const RIGHT_ARM: [usize; 3] = [1, 3, 5];
const LEFT_ARM: [usize; 3] = [0, 2, 4];

/// zombie.characters.IsoGameCharacter.addCombatMuscleStrain(InventoryItem, int, float): what a script asks for, so never
/// while the character shoves or stomps.
/// NOT PORTED here: a firearm's recoil (`desktop_firearm.rs` has its own shots)
fn add_combat_muscle_strain(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    item: Option<&Held>,
    mut hit_count: i32,
    mut multiplier: f32,
) -> Result<(), Fail> {
    let is_weapon = |u: &Held| {
        super::item_place::read_item(u, |i| {
            Ok(matches!(
                i.kind,
                crate::zombie::inventory::inventory_item::ItemKind::Weapon(_)
            ))
        })
    };
    let ranged = |u: &Held| ops::script(s, u, |_, i| script_bool(i, "ranged"));
    let weapon = match item {
        Some(u) if is_weapon(u)? => Some(u),
        _ => None,
    };
    if let Some(u) = weapon {
        if ops::script(s, u, |_, i| script_bool(i, "isAimedFirearm"))? {
            return Err(super::item_place::not_ported(
                "addCombatMuscleStrain of a firearm",
            ));
        }
    }
    // isActuallyAttackingWithMeleeWeapon: `useHandWeapon` is the weapon in the hand
    let (primary, secondary) = (hand(p, true)?, hand(p, false)?);
    let melee = match &primary {
        Some(u) => is_weapon(u)? && !ranged(u)?,
        None => false,
    };
    let Some(item) = item.filter(|_| melee) else {
        return Ok(());
    };
    let factor = Cx { s, t: thread }.sandbox_double("MuscleStrainFactor")?;
    if factor <= 0.0 {
        return Ok(());
    }
    let weight = weight(s, item)?;
    let strength_mod = (15 - perk_level(p, "Strength")) as f32 / 10.0;
    let Some(weapon) = weapon else {
        let mut val = weight * 0.15 * 0.3 * 4.0;
        val *= strength_mod;
        val = (f64::from(val) * 0.65) as f32;
        add_arm_strain(p, RIGHT_ARM, val, factor);
        return Ok(());
    };
    let (use_endurance, mut two_handed, endurance_mod, strain_modifier) =
        ops::script(s, weapon, |_, i| {
            (
                script_bool(i, "useEndurance"),
                script_bool(i, "twoHandWeapon"),
                script_float(i, "enduranceMod"),
                script_float(i, "strainModifier"),
            )
        })?;
    if !use_endurance || ranged(weapon)? {
        return Ok(());
    }
    if hit_count <= 0 {
        hit_count = 1;
    }
    if multiplier <= 0.0 {
        multiplier = 1.0;
    }
    let held = |h: &Option<Held>| h.as_ref().is_some_and(|h| Rc::ptr_eq(h, weapon));
    let mut endurance_two_hands_weapon_modifier = 0.0;
    if two_handed && (!held(&primary) || !held(&secondary)) {
        endurance_two_hands_weapon_modifier = weight / 1.5 / 10.0;
        two_handed = false;
    }
    let mut val = (weight * 0.15 * endurance_mod * 0.3 + endurance_two_hands_weapon_modifier) * 4.0;
    val *= 1.0 * (hit_count + 1) as f32;
    val *= strength_mod;
    // HandWeapon.muscleStrainMod
    let skill = perk_level(p, weapon_perk(&categories(s, weapon)?, false));
    val *= (1.0 - skill as f32 * 0.075) * strain_modifier;
    val *= multiplier;
    if two_handed {
        val *= 0.5;
    }
    val = (f64::from(val) * 0.65) as f32;
    add_arm_strain(p, RIGHT_ARM, val, factor);
    if two_handed {
        add_arm_strain(p, LEFT_ARM, val, factor);
    }
    Ok(())
}

/// InventoryItem.getWeight
fn weight(s: &Rc<JavaStatics>, u: &Held) -> Result<f32, Fail> {
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    super::item_place::read_item(u, |i| {
        super::exposed_player::weight(&shared.scripts, i)
            .map_err(|e| super::item_place::not_ported(&e))
    })
}

fn tree_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        (|$t:ident| $v:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let v = tree(s, &receiver(cf)?, |$t| $v)?;
                ret_int(cf, v)
            }
        };
    }
    Some(match name {
        "getHealth" => get!(|t| t.damage),
        "getSize" => get!(|t| t.size),
        "getLogYield" => get!(|t| t.log_yield),
        "getMaxHealth" => get!(|t| ((t.log_yield - 1) * 80).max(40)),
        "setHealth" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set_damage(s, &receiver(cf)?, v.max(0))?;
            Ok(0)
        },
        "WeaponHitEffects" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            weapon_hit_effects(&mut Cx { s, t }, &u, &p, &item_arg(cf, 2)?)?;
            Ok(0)
        },
        "WeaponHit" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            weapon_hit(&mut Cx { s, t }, &u, &p, &item_arg(cf, 2)?)?;
            Ok(0)
        },
        // toppleTree(), toppleTree(owner)
        "toppleTree" => |s, t, cf, n| {
            let u = receiver(cf)?;
            let p = if want_one_of(n, &[0, 1])? == 1 && !matches!(cf.get(1), Object::Nil) {
                Some(super::timed_action::character_arg(cf, 1)?)
            } else {
                None
            };
            object_hits::topple_tree(&mut Cx { s, t }, &u, p.as_ref())?;
            Ok(0)
        },
        _ => return None,
    })
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.isEnduranceSufficientForAction: Moodles.isMaxMoodleLevel is level 4
        "isEnduranceSufficientForAction" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let level = (p.moodles.borrow().as_ref())
                .map_or(0, |m| m.get_moodle_level(MoodleType::Endurance));
            ret_bool(cf, level != 4)
        },
        // IsoGameCharacter.getFatigueMod
        "getFatigueMod" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let level = perk_level(&*player_receiver(cf)?, "Fitness");
            const MODS: [f32; 10] = [0.95, 0.92, 0.89, 0.87, 0.85, 0.83, 0.81, 0.79, 0.77, 0.75];
            let v = usize::try_from(level - 1).ok().and_then(|i| MODS.get(i));
            ret_float(cf, v.copied().unwrap_or(1.0))
        },
        // addCombatMuscleStrain(item), (item, hitCount), (item, hitCount, multiplier)
        "addCombatMuscleStrain" => |s, t, cf, n| {
            let got = want_one_of(n, &[1, 2, 3])?;
            let p = player_receiver(cf)?;
            let item = match cf.get(1) {
                Object::Nil => None,
                _ => Some(item_arg(cf, 1)?),
            };
            let hits = if got > 1 { int_arg(cf, 2)? } else { 1 };
            let multiplier = if got > 2 { float_arg(cf, 3)? } else { 1.0 };
            add_combat_muscle_strain(s, t, &p, item.as_ref(), hits, multiplier)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        TREE => tree_method(name),
        "zombie.characters.IsoPlayer" => player_method(name),
        _ => None,
    }
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    // IsoTree.setChopTreeCursorLocation. PLACEHOLDER: nothing (the outlines around the cursor are not drawn)
    (class == TREE && name == "setChopTreeCursorLocation").then_some(|_, _, cf, n| {
        want_args(n, false, 4)?;
        for i in 0..4 {
            int_arg(cf, i)?;
        }
        Ok(0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HandWeapon.getPerk, read off the Java
    #[test]
    fn the_first_category_in_the_java_order_names_the_perk() {
        assert_eq!(weapon_perk("base:blunt;base:Axe", false), "Axe");
        assert_eq!(weapon_perk("base:improvised", false), "Blunt");
        assert_eq!(weapon_perk("", true), "Aiming");
        assert!(!of_category("base:longblade", "blade"));
    }
}
