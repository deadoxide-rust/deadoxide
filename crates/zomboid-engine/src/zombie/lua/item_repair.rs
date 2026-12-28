//! The repairs of the inventory menu: zombie.scripting.objects.Fixing over the session's items, and
//! zombie.inventory.FixingManager.
use std::rc::Rc;

use super::container_search::list_result;
use super::crafting::item_ops as ops;
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{hash, npe, ret, ret_float, ret_int, ret_str, want_args};
use super::exposed_player::{script_of, IsoPlayerObject};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::item_place::{
    add_item, hand, is_bag, item_of, loose_item, not_ported, read_item, remove, set_hand, values_of,
};
use super::item_uses::use_item;
use super::new_game_player::{client, create_item, perk_level};
use super::timed_action::play_sound;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::characters::skills::perk_factory::PerkFactory;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::firearm::ammo_item_key;
use crate::zombie::inventory::item_picker_roll::{script_bool, script_complex, script_str};
use crate::zombie::scripting::objects::fixing::{
    chance_of_fail, cond_repaired, Fixer, FixerSkill, Fixing,
};

const FIXING: &str = "zombie.scripting.objects.Fixing";
const FIXER: &str = "zombie.scripting.objects.Fixing$Fixer";
const SKILL: &str = "zombie.scripting.objects.Fixing$FixerSkill";
const MODULE: &str = "zombie.scripting.objects.ScriptModule";
const MANAGER: &str = "zombie.inventory.FixingManager";

type Value = Rc<dyn Userdata>;

macro_rules! object {
    ($(#[$doc:meta])* $name:ident($($field:ty),*) $class:ident) => {
        $(#[$doc])*
        struct $name($($field),*);
        impl Userdata for $name {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
object!(
    /// A Fixing of the script manager, by its place in `ScriptManager::fixings`
    FixingObject(usize) FIXING
);
object!(
    /// A Fixer: the fixing's, and its place there (None: the global item)
    FixerObject(usize, Option<usize>) FIXER
);
object!(FixerSkillObject(FixerSkill) SKILL);
object!(
    /// zombie.scripting.objects.ScriptModule, for its name
    ScriptModuleObject(String) MODULE
);

fn arg<T: 'static, R>(cf: &FrameRef, i: i32, f: impl FnOnce(&T) -> R) -> Result<R, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => u.as_any().downcast_ref::<T>().map(f).ok_or_else(npe),
        _ => Err(npe()),
    }
}

fn fixing(s: &Rc<JavaStatics>, at: usize) -> Result<Fixing, Fail> {
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    shared.scripts.fixings.get(at).cloned().ok_or_else(npe)
}

fn fixing_arg(s: &Rc<JavaStatics>, cf: &FrameRef, i: i32) -> Result<(usize, Fixing), Fail> {
    let at = arg(cf, i, |f: &FixingObject| f.0)?;
    Ok((at, fixing(s, at)?))
}

/// A Fixer argument and its place among its fixing's fixers (`getFixers().indexOf(fixer)`)
fn fixer_arg(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    i: i32,
) -> Result<(Fixer, usize, Option<usize>), Fail> {
    let (of, at) = arg(cf, i, |f: &FixerObject| (f.0, f.1))?;
    let mut fixing = fixing(s, of)?;
    let fixer = match at {
        Some(at) if at < fixing.fixers.len() => fixing.fixers.swap_remove(at),
        Some(_) => return Err(npe()),
        None => fixing.global_item.ok_or_else(npe)?,
    };
    Ok((fixer, of, at))
}

fn character(cf: &FrameRef, i: i32) -> Result<Rc<IsoPlayerObject>, Fail> {
    arg(cf, i, |p: &IsoPlayerObject| p.inventory.owner.upgrade())?.ok_or_else(npe)
}

fn inventory(p: &Rc<IsoPlayerObject>) -> Value {
    p.inventory.clone()
}

fn level(p: &IsoPlayerObject) -> impl Fn(&str) -> i32 + '_ {
    |skill| perk_level(p, PerkFactory::from_string(skill))
}

/// Fixing.countUses(InventoryItem)
fn uses(i: &InventoryItem) -> i32 {
    if i.item_type == ItemType::Drainable {
        i.uses
    } else {
        1
    }
}

/// Fixing.getRequiredFixerItems: the items of the inventory and its bags that make up the fixer's uses, and the uses
/// they have
fn required_items(
    c: &Value,
    fixer: &Fixer,
    broken: Option<&Value>,
    count: &mut i32,
    out: &mut Vec<Object>,
) -> Result<(), Fail> {
    let mut bags = Vec::new();
    for u in values_of(c)? {
        let taken = *count < fixer.number_of_use && !broken.is_some_and(|b| Rc::ptr_eq(b, &u));
        let own = read_item(&u, |i| {
            Ok(if i.full_type == fixer.fixer_name {
                uses(i)
            } else {
                0
            })
        })?;
        if taken && own > 0 {
            *count += own;
            out.push(Object::Userdata(u.clone()));
        }
        if is_bag(&u)? {
            bags.push(u);
        }
    }
    for bag in bags {
        let inner: Value = item_of(&bag)?.bag_container(&bag);
        required_items(&inner, fixer, broken, count, out)?;
    }
    Ok(())
}

fn item_or_nil(cf: &FrameRef, i: i32) -> Result<Option<Value>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        _ => item_arg(cf, i).map(Some),
    }
}

fn first_of(
    p: &Rc<IsoPlayerObject>,
    fixer: &Fixer,
    broken: Option<&Value>,
) -> Result<Object, Fail> {
    let (mut count, mut out) = (0, Vec::new());
    required_items(&inventory(p), fixer, broken, &mut count, &mut out)?;
    // `items.getFirst()` of an empty list (a fixer of no uses) throws in the original
    Ok(match count >= fixer.number_of_use {
        true => out.into_iter().next().ok_or_else(npe)?,
        false => Object::Nil,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        FIXING => fixing_method(name),
        FIXER => fixer_method(name),
        SKILL => Some(match name {
            "getSkillName" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = arg(cf, 0, |k: &FixerSkillObject| k.0.skill_name.clone())?;
                ret_str(cf, Some(&v))
            },
            "getSkillLevel" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = arg(cf, 0, |k: &FixerSkillObject| k.0.skill_lvl)?;
                ret_int(cf, v)
            },
            _ => return None,
        }),
        MODULE if name == "getName" => Some(|_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = arg(cf, 0, |m: &ScriptModuleObject| m.0.clone())?;
            ret_str(cf, Some(&v))
        }),
        _ => None,
    }
}

fn fixer_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getFixerName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&fixer_arg(s, cf, 0)?.0.fixer_name))
        },
        "getNumberOfUse" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, fixer_arg(s, cf, 0)?.0.number_of_use)
        },
        "getFixerSkills" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let skills = fixer_arg(s, cf, 0)?.0.skills;
            let of = |k: FixerSkill| Object::Userdata(Rc::new(FixerSkillObject(k)));
            ret(
                cf,
                skills.map_or(Object::Nil, |v| {
                    list_result(v.into_iter().map(of).collect())
                }),
            )
        },
        _ => return None,
    })
}

fn fixing_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&fixing_arg(s, cf, 0)?.1.name))
        },
        // BaseScriptObject.getModule
        "getModule" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let module = fixing_arg(s, cf, 0)?.1.base.module;
            ret(
                cf,
                module.map_or(Object::Nil, |m| {
                    Object::Userdata(Rc::new(ScriptModuleObject(m)))
                }),
            )
        },
        "getRequiredItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let list = fixing_arg(s, cf, 0)?.1.require;
            ret(
                cf,
                list.map_or(Object::Nil, |v| {
                    list_result(v.iter().map(|t| Object::str(t)).collect())
                }),
            )
        },
        "getFixers" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (at, f) = fixing_arg(s, cf, 0)?;
            let of = |i| Object::Userdata(Rc::new(FixerObject(at, Some(i))));
            ret(cf, list_result((0..f.fixers.len()).map(of).collect()))
        },
        "getGlobalItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (at, f) = fixing_arg(s, cf, 0)?;
            ret(
                cf,
                f.global_item.map_or(Object::Nil, |_| {
                    Object::Userdata(Rc::new(FixerObject(at, None)))
                }),
            )
        },
        "getConditionModifier" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, fixing_arg(s, cf, 0)?.1.condition_modifier)
        },
        "haveGlobalItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match fixing_arg(s, cf, 0)?.1.global_item {
                Some(g) => first_of(&character(cf, 1)?, &g, None)?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        "haveThisFixer" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            fixing_arg(s, cf, 0)?;
            let (fixer, broken) = (fixer_arg(s, cf, 2)?.0, item_or_nil(cf, 3)?);
            let v = first_of(&character(cf, 1)?, &fixer, broken.as_ref())?;
            ret(cf, v)
        },
        "countUses" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            fixing_arg(s, cf, 0)?;
            if matches!(cf.get(2), Object::Nil) {
                return ret_int(cf, 0);
            }
            let (fixer, broken) = (fixer_arg(s, cf, 2)?.0, item_or_nil(cf, 3)?);
            let c = inventory(&character(cf, 1)?);
            let (mut count, mut out) = (0, Vec::new());
            required_items(&c, &fixer, broken.as_ref(), &mut count, &mut out)?;
            ret_int(cf, count)
        },
        "getRequiredItems" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let own = fixing_arg(s, cf, 0)?.1;
            let (fixer, broken) = (fixer_arg(s, cf, 2)?.0, item_or_nil(cf, 3)?);
            let c = inventory(&character(cf, 1)?);
            let mut out = Vec::new();
            for f in std::iter::once(&fixer).chain(&own.global_item) {
                let mut count = 0;
                required_items(&c, f, broken.as_ref(), &mut count, &mut out)?;
                if count < f.number_of_use {
                    return ret(cf, Object::Nil);
                }
            }
            ret(cf, list_result(out))
        },
        // Fixing.usedInFixer(InventoryItem, IsoGameCharacter)
        "usedInFixer" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (at, f) = fixing_arg(s, cf, 0)?;
            let (item, p) = (item_arg(cf, 1)?, character(cf, 2)?);
            let (ty, drainable, left) = read_item(&item, |i| {
                let drainable = i.item_type == ItemType::Drainable;
                Ok((i.full_type.clone(), drainable, i.uses))
            })?;
            let full = drainable && super::item_uses::current_uses_float(s, &item)? >= 1.0;
            for (i, fixer) in f.fixers.iter().enumerate() {
                if fixer.fixer_name != ty {
                    continue;
                }
                let enough = if drainable {
                    full || left >= fixer.number_of_use
                } else {
                    count_type(&inventory(&p), &ty)? >= fixer.number_of_use
                };
                if enough {
                    return ret(cf, Object::Userdata(Rc::new(FixerObject(at, Some(i)))));
                }
            }
            ret(cf, Object::Nil)
        },
        _ => return None,
    })
}

/// ItemContainer.getCountTypeRecurse of a full type
fn count_type(c: &Value, full_type: &str) -> Result<i32, Fail> {
    let mut count = 0;
    for u in values_of(c)? {
        if read_item(&u, |i| {
            Ok(super::container_search::compare_type(full_type, i))
        })? {
            count += 1;
        }
        if is_bag(&u)? {
            let inner: Value = item_of(&u)?.bag_container(&u);
            count += count_type(&inner, full_type)?;
        }
    }
    Ok(count)
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != MANAGER {
        return None;
    }
    Some(match name {
        // FixingManager.getFixes: every fixing that names the item, in the script manager's order
        "getFixes" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let ty = read_item(&item_arg(cf, 0)?, |i| Ok(i.full_type.clone()))?;
            let client = client(s)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let mut out = Vec::new();
            for (i, f) in shared.scripts.fixings.iter().enumerate() {
                if f.require.as_ref().ok_or_else(npe)?.contains(&ty) {
                    out.push(Object::Userdata(Rc::new(FixingObject(i)) as Value));
                }
            }
            ret(cf, list_result(out))
        },
        "getChanceOfFail" => |s, _, cf, n| {
            want_args(n, false, 4)?;
            let repaired = read_item(&item_arg(cf, 0)?, |i| Ok(i.have_been_repaired))?;
            let (p, fixer) = (character(cf, 1)?, fixer_arg(s, cf, 3)?.0);
            let v = chance_of_fail(repaired, &fixer, level(&p));
            ret(cf, Object::Number(v))
        },
        "getCondRepaired" => |s, _, cf, n| {
            want_args(n, false, 4)?;
            let repaired = read_item(&item_arg(cf, 0)?, |i| Ok(i.have_been_repaired))?;
            let (p, (_, f), (fixer, _, at)) = (
                character(cf, 1)?,
                fixing_arg(s, cf, 2)?,
                fixer_arg(s, cf, 3)?,
            );
            let v = cond_repaired(repaired, &f, &fixer, at, level(&p));
            ret(cf, Object::Number(v))
        },
        "fixItem" => |s, t, cf, n| {
            want_args(n, false, 4)?;
            let (broken, p) = (item_arg(cf, 0)?, character(cf, 1)?);
            let ((_, f), (fixer, _, at)) = (fixing_arg(s, cf, 2)?, fixer_arg(s, cf, 3)?);
            fix_item(s, t, &broken, &p, &f, &fixer, at)?;
            ret(cf, Object::Userdata(broken))
        },
        "useFixer" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let (p, fixer) = (character(cf, 0)?, fixer_arg(s, cf, 1)?.0);
            use_fixer(s, t, &p, &fixer, item_or_nil(cf, 2)?.as_ref())?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.inventory.FixingManager.fixItem
fn fix_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    broken: &Value,
    p: &Rc<IsoPlayerObject>,
    fixing: &Fixing,
    fixer: &Fixer,
    at: Option<usize>,
) -> Result<(), Fail> {
    let client = client(s)?;
    let (repaired, condition, max) = read_item(broken, |i| {
        Ok((i.have_been_repaired, i.condition, i.condition_max))
    })?;
    let roll = client.rand_standard.borrow_mut().next(100);
    if f64::from(roll) >= chance_of_fail(repaired, fixer, level(p)) {
        // addXp
        for skill in fixer.skills.iter().flatten() {
            let exp = client.rand_standard.borrow_mut().next_range(3, 6);
            let perk = PerkFactory::from_string(&skill.skill_name);
            super::exposed_xp::add_xp(s, t, p, perk, exp as f32, true, false)?;
        }
        // after the XP, which may have raised the level
        let percent = cond_repaired(repaired, fixing, fixer, at, level(p));
        let new = f64::from(max - condition) * (percent / 100.0);
        let new = (new + 0.5).floor() as i32;
        let new = if new == 0 { 1 } else { new };
        ops::set_condition(s, t, broken, condition + new, false)?;
        ops::write(broken, |i| i.have_been_repaired = repaired + 1)?;
    } else if condition > 0 {
        ops::set_condition(s, t, broken, condition - 1, true)?;
        play_sound(s, p, "FixingItemFailed".into())?;
    }
    use_fixer(s, t, p, fixer, Some(broken))?;
    if let Some(global) = &fixing.global_item {
        use_fixer(s, t, p, global, Some(broken))?;
    }
    Ok(())
}

/// zombie.inventory.FixingManager.useFixer: only the items of the inventory itself are used, not those in its bags
fn use_fixer(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    fixer: &Fixer,
    broken: Option<&Value>,
) -> Result<(), Fail> {
    let c = inventory(p);
    let mut left = fixer.number_of_use;
    let mut j = 0i32;
    loop {
        let Some(item) = usize::try_from(j)
            .ok()
            .and_then(|j| values_of(&c).ok()?.get(j).cloned())
        else {
            break;
        };
        j += 1;
        if broken.is_some_and(|b| Rc::ptr_eq(b, &item)) {
            continue;
        }
        let (ty, drainable, weapon) = read_item(&item, |i| {
            Ok((
                i.full_type.clone(),
                i.item_type == ItemType::Drainable,
                matches!(i.kind, ItemKind::Weapon(_)),
            ))
        })?;
        if ty == fixer.fixer_name {
            if drainable {
                let short = ty.split_once('.').map_or(ty.as_str(), |v| v.1);
                if matches!(short, "DuctTape" | "Scotchtape") {
                    play_sound(s, p, "FixWithTape".into())?;
                }
                let count = read_item(&item, |i| Ok(i.uses))?.min(left);
                for _ in 0..count {
                    use_item(s, t, &item)?;
                    left -= 1;
                    if !values_of(&c)?.iter().any(|u| Rc::ptr_eq(u, &item)) {
                        j -= 1;
                        break;
                    }
                }
            } else {
                if weapon {
                    unload_weapon(s, t, p, &item)?;
                }
                remove(s, t, &c, &item)?;
                j -= 1;
                left -= 1;
            }
        }
        if left == 0 {
            break;
        }
    }
    Ok(())
}

/// The part of useFixer for a HandWeapon that is used up: out of the hands, its parts, magazine and rounds into the
/// inventory
fn unload_weapon(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    weapon: &Value,
) -> Result<(), Fail> {
    for primary in [false, true] {
        if hand(p, primary)?.is_some_and(|h| Rc::ptr_eq(&h, weapon)) {
            set_hand(s, t, p, primary, None)?;
        }
    }
    let c = inventory(p);
    for (part, _) in super::item_weapon_parts::parts(s, weapon)? {
        add_item(s, t, &c, &loose_item(part)?)?;
    }
    let (magazine, ammo, chamber) = {
        let client = client(s)?;
        let shared = client.shared.get().ok_or_else(npe)?;
        read_item(weapon, |i| {
            let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
            Ok((
                script_str(script, "magazineType").map(str::to_string),
                script_complex(script, "ammotype").map(str::to_string),
                script_bool(script, "haveChamber"),
            ))
        })?
    };
    let (rounds, clip, chambered) = read_item(weapon, |i| match &i.kind {
        ItemKind::Weapon(w) => Ok((i.current_ammo_count, w.contains_clip, w.round_chambered)),
        _ => Err(npe()),
    })?;
    let mut count = 0;
    match magazine.filter(|_| clip) {
        Some(ty) => {
            let mut item = create_item(s, t, &ty)?.ok_or_else(npe)?;
            item.current_ammo_count = rounds;
            add_item(s, t, &c, &loose_item(item)?)?;
        }
        None if rounds > 0 => count += rounds,
        None => {}
    }
    if chamber && chambered {
        count += 1;
    }
    for _ in 0..count {
        let ty = ammo.as_deref().and_then(ammo_item_key).ok_or_else(npe)?;
        let item = create_item(s, t, ty)?.ok_or_else(npe)?;
        add_item(s, t, &c, &loose_item(item)?)?;
    }
    Ok(())
}
