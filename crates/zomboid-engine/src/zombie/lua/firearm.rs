//! What reloading, racking and the hotbar ask of a gun and the player who holds it: jams, spent rounds, the fire mode,
//! the reload speed variable, the equipped weight. The shot itself is the world scene's.
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::exposed_doors::WorldRequest;
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret_bool, ret_float, ret_int, ret_str, string_arg,
    string_arg_nn, want_args,
};
use super::exposed_player::IsoPlayerObject;
use super::exposed_player::{actual_weight, contents_weight, has_trait, player_receiver};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{not_ported, read_item};
use super::item_state::set_weapon;
use super::new_game_player::perk_level;
use super::timed_action::{character_arg, play_sound};
use crate::se::krka::kahlua::vm::object::Userdata;
use crate::zombie::core::math::pz_math;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::hand_weapon::HandWeaponSave;
use crate::zombie::sandbox_options::Value;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

const WEAPON: &str = "zombie.inventory.types.HandWeapon";

fn weapon<R>(u: &Rc<dyn Userdata>, f: impl FnOnce(&HandWeaponSave) -> R) -> Result<R, Fail> {
    read_item(u, |i| match &i.kind {
        ItemKind::Weapon(w) => Ok(f(w)),
        _ => Err(npe()),
    })
}

/// `Rand.Next(0.0F, 1.0F)`
fn roll(s: &JavaStatics) -> Result<f32, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let v = client.rand_standard.borrow_mut().next_float(0.0, 1.0);
    Ok(v)
}

/// zombie.inventory.types.HandWeapon.checkJam: the chance out of 1, or None for a gun that never jams here
fn jam_chance(
    gun_chance: f32,
    multiplier: f64,
    condition: [i32; 2],
    skills: [i32; 2],
    limp: bool,
) -> Option<f32> {
    let chance = (f64::from(gun_chance) * multiplier) as f32;
    if chance == 0.0 {
        return None;
    }
    let ([condition, max], [aiming, strength]) = (condition, skills);
    let limp = limp && (aiming < 3 && strength < 5 || aiming < 5 && strength < 3);
    let modifier = 8.0f32 * (condition as f32 / max as f32);
    Some((chance + if limp { 0.5f32 } else { 0.0 } + (max - condition) as f32 / modifier) * 0.01f32)
}

/// zombie.inventory.types.HandWeapon.checkUnJam: the chance out of 1 that the round comes out
fn unjam_chance(condition: [i32; 2], aiming: i32, moodles: i32, traits: [bool; 2]) -> f32 {
    let [condition, max] = condition;
    let modifier = 8.0f32 * (condition as f32 / max as f32);
    let mut chance = 8.0f32 - aiming as f32 * 0.5f32 + (moodles * 3) as f32;
    chance -= if traits[0] { 2.0 } else { 0.0 };
    chance += if traits[1] { 2.0 } else { 0.0 };
    chance = pz_math::max(chance, 1.0);
    1.0f32 - (chance + (max - condition) as f32 / modifier) * 0.01f32
}

fn moodles(p: &IsoPlayerObject) -> i32 {
    let m = p.moodles.borrow();
    let level = |t| m.as_ref().map_or(0, |m| m.get_moodle_level(t));
    level(MoodleType::Panic) + level(MoodleType::Stress) + level(MoodleType::Drunk)
}

fn weapon_method(name: &str) -> Option<Imp> {
    Some(match name {
        "checkJam" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let (u, racking) = (item_arg(cf, 0)?, bool_arg(cf, 2)?);
            let p = character_arg(cf, 1)?;
            let options = super::exposed_methods::sandbox_options_instance(s, t)?;
            let multiplier = match options.0.borrow().get("FirearmJamMultiplier") {
                Some(Value::Double(v)) => *v,
                _ => return Err(npe()),
            };
            let max =
                super::crafting::item_ops::script(s, &u, |_, i| script_int(i, "conditionMax"))?;
            let (gun, by_hand, condition) = with_script_and_all(s, &u, |item, i, _| {
                (
                    script_float(i, "jamGunChance"),
                    script_bool(i, "manuallyRemoveSpentRounds"),
                    item.condition,
                )
            })?;
            let skills = [perk_level(&p, "Aiming"), perk_level(&p, "Strength")];
            let limp = !racking && !by_hand;
            let Some(chance) = jam_chance(gun, multiplier, [condition, max], skills, limp) else {
                return ret_bool(cf, false);
            };
            if roll(s)? < chance {
                set_weapon(cf, |w| w.is_jammed = true)?;
            }
            ret_bool(cf, weapon(&u, |w| w.is_jammed)?)
        },
        "checkUnJam" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = item_arg(cf, 0)?;
            let p = character_arg(cf, 1)?;
            let max =
                super::crafting::item_ops::script(s, &u, |_, i| script_int(i, "conditionMax"))?;
            let (condition, shell) = with_script_and_all(s, &u, |item, i, _| {
                (
                    item.condition,
                    script_str(i, "shellFallSound").map(str::to_string),
                )
            })?;
            let traits = [has_trait(&p, &["dextrous"]), has_trait(&p, &["allthumbs"])];
            let aiming = perk_level(&p, "Aiming");
            let chance = unjam_chance([condition, max], aiming, moodles(&p), traits);
            if roll(s)? < chance {
                set_weapon(cf, |w| w.is_jammed = false)?;
                if let Some(sound) = shell {
                    play_sound(s, &p, sound)?;
                }
            }
            ret_bool(cf, weapon(&u, |w| w.is_jammed)?)
        },
        "isSpentRoundChambered" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, weapon(&item_arg(cf, 0)?, |w| w.spent_round_chambered)?)
        },
        "setSpentRoundChambered" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            set_weapon(cf, |w| w.spent_round_chambered = v)
        },
        "getSpentRoundCount" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, weapon(&item_arg(cf, 0)?, |w| w.spent_round_count)?)
        },
        "setSpentRoundCount" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            let u = item_arg(cf, 0)?;
            let max = with_script_and_all(s, &u, |_, i, _| script_int(i, "maxAmmo"))?;
            set_weapon(cf, |w| w.spent_round_count = pz_math::clamp_i32(v, 0, max))
        },
        "cycleFireMode" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let own = weapon(&u, |w| w.fire_mode.clone())?;
            let mode = match own {
                Some(m) => Some(m),
                None => with_script_and_all(s, &u, |_, i, _| {
                    script_str(i, "fireMode").map(str::to_string)
                })?,
            };
            let modes = super::item_fields::fire_modes(s, &u)?;
            let next = match (&mode, modes) {
                (Some(m), Some(all)) if all.len() > 1 => {
                    // indexOf gives -1 for a mode that is not listed
                    let next = all.iter().position(|v| v == m).map_or(0, |i| i + 1);
                    Some(all[next % all.len()].clone())
                }
                _ => return ret_str(cf, mode.as_deref()),
            };
            set_weapon(cf, |w| w.fire_mode.clone_from(&next))?;
            ret_str(cf, next.as_deref())
        },
        _ => return None,
    })
}

fn request(s: &JavaStatics, r: WorldRequest) {
    s.state.world_requests.borrow_mut().push(r);
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IAnimationVariableSource.getVariableFloat(String, float)
        "getVariableFloat" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (p, key, default) = (
                player_receiver(cf)?,
                string_arg_nn(cf, 1)?,
                float_arg(cf, 2)?,
            );
            let v = super::timed_action::variable(&p, &key, |v| v.get_value_float());
            ret_float(cf, v.unwrap_or(default))
        },
        // IsoGameCharacter.get/setAimingDelay: the scene's shot keeps the delay and counts it down
        "getAimingDelay" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, player_receiver(cf)?.actions.aiming_delay.get())
        },
        "setAimingDelay" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            player_receiver(cf)?.actions.aiming_delay.set(v);
            let r = WorldRequest::AimingDelay(v);
            s.state.world_requests.borrow_mut().push(r);
            Ok(0)
        },
        // IsoPlayer.DoAttack: pressedAttack is the scene's; both answers of the original are false
        "DoAttack" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            player_receiver(cf)?;
            float_arg(cf, 1)?;
            if n == 3 {
                // NOT PORTED: setClickSound, which nothing in the game's scripts passes
                string_arg(cf, 2)?;
            }
            request(s, WorldRequest::Attack);
            ret_bool(cf, false)
        },
        "isAttackStarted" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, player_receiver(cf)?.actions.attack.get().0)
        },
        // IsoLivingCharacter.isDoShove
        "isDoShove" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, player_receiver(cf)?.actions.attack.get().1)
        },
        // IsoPlayer.isAuthorizeMeleeAction: only the tutorial takes it away, and its setter is not exposed here
        "isAuthorizeMeleeAction" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, true)
        },
        // IsoGameCharacter.setRangedWeaponEmpty
        "setRangedWeaponEmpty" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            request(s, WorldRequest::RangedWeaponEmpty(bool_arg(cf, 1)?));
            Ok(0)
        },
        // IsoPlayer.addWorldSoundUnlessInvisible: isGhostMode and isInvisible are cheats, never on here
        "addWorldSoundUnlessInvisible" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            player_receiver(cf)?;
            let (radius, volume) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            bool_arg(cf, 3)?;
            request(s, WorldRequest::WorldSound { radius, volume });
            Ok(0)
        },
        // IsoPlayer.startAttackLoopSound
        "startAttackLoopSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let name = string_arg_nn(cf, 1)?;
            let audio = s.state.audio.borrow().clone();
            if let Some(h) = &audio {
                h.player
                    .borrow_mut()
                    .stop_attack_loop(&mut h.system.borrow_mut());
            }
            let Some(gun) = super::item_place::hand(&p, true)? else {
                return Ok(0);
            };
            if !read_item(&gun, |i| Ok(matches!(i.kind, ItemKind::Weapon(_))))? {
                return Ok(0);
            }
            // isUnlimitedAmmo is a cheat
            let aimed = with_script_and_all(s, &gun, |_, i, _| script_bool(i, "isAimedFirearm"))?;
            let ammo = read_item(&gun, |i| Ok(i.current_ammo_count))?;
            if aimed && ammo != 0 && !weapon(&gun, |w| w.is_jammed)? {
                if let Some(h) = &audio {
                    let m = &p.player.borrow().character.moving;
                    h.player.borrow_mut().start_attack_loop_at(
                        &mut h.system.borrow_mut(),
                        &name,
                        (m.x, m.y, m.z),
                    );
                }
            }
            Ok(0)
        },
        // IsoGameCharacter.isUnlimitedCarry: a cheat, which PlayerCheats.isSet allows only with Core.debug
        "isUnlimitedCarry" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == WEAPON {
        if let Some(f) = weapon_method(name) {
            return Some(f);
        }
    }
    if name == "getEquippedWeight" && class.starts_with("zombie.inventory.") {
        // InventoryItem.getEquippedWeight and InventoryContainer's
        return Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let shared = client
                .shared
                .get()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let globals = s.state.zomboid_globals.borrow();
            let multiplier = globals.field("equippedOrWornEncumbranceMultiplier") as f32;
            let w = read_item(&item_arg(cf, 0)?, |i| {
                let own = actual_weight(&shared.scripts, i).map_err(|e| not_ported(&e))?;
                let inside = contents_weight(&shared.scripts, i).map_err(|e| not_ported(&e))?;
                let ItemKind::Container(bag) = &i.kind else {
                    return Ok((own + inside) * multiplier);
                };
                let mut reduction = 1.0f32;
                if bag.weight_reduction > 0 {
                    reduction = 1.0f32 - bag.weight_reduction as f32 / 100.0f32;
                }
                Ok(own * multiplier + inside * reduction)
            })?;
            ret_float(cf, w)
        });
    }
    if class == "zombie.characters.IsoPlayer" {
        return player_method(name);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worn_gun_jams_more_and_a_good_one_with_no_multiplier_never() {
        assert_eq!(jam_chance(1.0, 0.0, [10, 10], [0, 0], true), None);
        let new = jam_chance(1.0, 1.0, [10, 10], [5, 5], true).expect("may jam");
        assert!((new - 0.01).abs() < 1e-6);
        // half worn: 5 / (8 * 0.5) more; a weak hand: 0.5 more
        let worn = jam_chance(1.0, 1.0, [5, 10], [2, 4], true).expect("may jam");
        assert!((worn - 0.0275).abs() < 1e-6);
    }

    #[test]
    fn unjamming_never_goes_over_99_in_100() {
        assert!((unjam_chance([10, 10], 10, 0, [true, false]) - 0.99).abs() < 1e-6);
        // 8 + 3 * 2 + 2 = 16
        assert!((unjam_chance([10, 10], 0, 2, [false, true]) - 0.84).abs() < 1e-6);
    }
}
