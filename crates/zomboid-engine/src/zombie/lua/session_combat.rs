//! The weapon between the session's player, who owns the item, and the simulated player, who fights with a copy
//! (`characters::held_items`): what the hands hold goes there, and what the fight did comes back to the events of the
//! game's Lua (the ammunition is ISReloadWeaponAction.onShoot's) and to the item's wear.
use super::crafting::item_ops::damage_check;
use super::exposed_doors::WorldRequest;
use super::exposed_methods::npe;
use super::exposed_player::{object, IsoPlayerObject};
use super::exposer::{Fail, JavaStatics};
use super::item_place::{hand, read_item, remove_from_hands};
use super::item_tooltip::Attributes;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::lua_closure::LuaClosure;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::characters::held_items::{CombatEvent, CombatNews, HeldHands, HeldItem};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use std::cell::RefCell;
use std::rc::Rc;

fn held(i: &InventoryItem) -> HeldItem {
    let a = Attributes::of(i);
    HeldItem {
        id: i.id,
        full_type: i.full_type.clone(),
        condition: i.condition,
        condition_max: i.condition_max,
        current_ammo_count: i.current_ammo_count,
        sharpness: a.sharpness.map(|_| a.sharpness(i)),
        head: a.head_condition.map(|c| (c, a.head_condition_max(i))),
        weapon: match &i.kind {
            ItemKind::Weapon(w) => Some(w.clone()),
            _ => None,
        },
    }
}

/// What the player's hands hold now; an item that cannot be read leaves its hand empty.
pub(super) fn held_hands(p: &Rc<IsoPlayerObject>) -> HeldHands {
    [true, false].map(|primary| {
        let item = hand(p, primary).ok().flatten()?;
        read_item(&item, |i| Ok(held(i))).ok()
    })
}

/// The results of a trigger: what its callbacks failed with
fn failures(
    name: &str,
    results: Vec<(Rc<LuaClosure>, Vec<Object>)>,
    errors: &RefCell<Vec<String>>,
) {
    for (_, r) in results {
        if !matches!(r.first(), Some(Object::Boolean(true))) {
            let text = |i: usize| r.get(i).map(Object::java_to_string).unwrap_or_default();
            errors
                .borrow_mut()
                .push(format!("{name}: {}\n{}", text(1), text(2)));
        }
    }
}

/// The events and the wear of what the simulated player did with the weapon since the last frame; answers what the
/// callbacks failed with.
pub(super) fn follow_combat(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    news: &[CombatNews],
) -> Result<Vec<String>, Fail> {
    let errors = RefCell::default();
    let last = news.last().map_or(0, |n| n.number);
    // a new character counts from 1 again
    let heard = p.combat_news.replace(last);
    let heard = if last < heard { 0 } else { heard };
    for n in news.iter().filter(|n| n.number > heard) {
        let Some(item) = hand(p, true)? else { continue };
        // the hand changed meanwhile
        if read_item(&item, |i| Ok(i.id != n.item))? {
            continue;
        }
        let weapon = Object::Userdata(item.clone());
        let event = |t: &mut KahluaThread, name: &str| -> Result<(), Fail> {
            let env = s.env.upgrade().ok_or_else(npe)?;
            let done = s
                .events
                .trigger_event(name, &env, t, &[object(p), weapon.clone()]);
            failures(name, done.map_err(Fail::Lua)?, &errors);
            Ok(())
        };
        // LuaHookManager.TriggerHook: whether anyone listens
        let hook = |t: &mut KahluaThread, name: &str, args: &[Object]| -> Result<bool, Fail> {
            let hooks = s.state.hooks.borrow().clone();
            let Some(hook) = hooks.and_then(|h| h.get(name)) else {
                return Ok(false);
            };
            failures(name, hook.trigger(t, args).map_err(Fail::Lua)?, &errors);
            Ok(true)
        };
        match n.event {
            CombatEvent::Attack(charge) => {
                let args = [object(p), Object::Number(charge.into()), weapon.clone()];
                if !hook(t, "Attack", &args)? {
                    s.state
                        .world_requests
                        .borrow_mut()
                        .push(WorldRequest::Attack);
                }
            }
            CombatEvent::Swing => {
                event(t, "OnWeaponSwing")?;
                // NOT PORTED: a listener takes the attack back (none in the game's scripts)
                hook(t, "WeaponSwing", &[object(p), weapon.clone()])?;
            }
            CombatEvent::HitPoint => event(t, "OnWeaponSwingHitPoint")?,
            CombatEvent::MeleeWear => {
                damage_check(s, t, &item, 0, 1.0, true, true)?;
            }
            CombatEvent::FirearmWear => {
                damage_check(s, t, &item, 0, 1.0, false, true)?;
            }
            CombatEvent::Finished => {
                if read_item(&item, |i| Ok(i.condition <= 0))? {
                    remove_from_hands(s, t, p, &item)?;
                }
                event(t, "OnPlayerAttackFinished")?;
            }
        }
    }
    Ok(errors.into_inner())
}
