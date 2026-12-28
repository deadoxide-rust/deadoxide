//! zombie.iso.objects.IsoTrap.explosion and smoke: whom a device's blast meets. The player's wounds are dealt here; the
//! zombies are the scene's, which takes the blasts and gives them `IsoZombie::explode_sp`.
//! The player's reaction is `PlayerController::request_blast_reaction`, called by the client.
//! NOT PORTED: the burns of an animal (only their draws: animals have no body parts here), the events and the sound of the
//! wielder in IsoGameCharacter.Hit.
use std::rc::Rc;

use super::animals::{on_all, with_live};
use super::exposed_methods::npe;
use super::exposed_player::{has_trait, IsoPlayerObject};
use super::exposer::{Fail, JavaStatics};
use super::iso_trap::Traps;
use super::item_place::not_ported;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::zombie::characters::animals::live::ground::Who;
use crate::zombie::characters::body_damage::body_part::BodySandbox;
use crate::zombie::characters::body_damage::body_part_type as bpt;
use crate::zombie::characters::iso_zombie_hit::HitWeapon;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::chunk_save::TrapSave;

type Js = Rc<JavaStatics>;
type At = (i32, i32, i32);

/// What a device does to a square's moving objects.
#[derive(Clone, Debug)]
pub enum BlastKind {
    /// IsoTrap.explosion
    Hit {
        weapon: Rc<HitWeapon>,
        power: i32,
        extra_damage: f32,
        /// weapon.getAttackTargetSquare; `None`: a device read from the save, which nobody threw or placed
        from: Option<[f32; 3]>,
    },
    /// IsoTrap.smoke
    Smoke,
}

/// A square of a blast, for the scene's zombies.
#[derive(Clone, Debug)]
pub struct Blast {
    pub at: At,
    pub kind: BlastKind,
}

/// The weapon of the blast and the damage the player's wound draws between.
pub(super) struct BlastWeapon {
    pub weapon: Rc<HitWeapon>,
    pub damage: (f32, f32),
    pub from: Option<[f32; 3]>,
}

/// zombie.iso.objects.IsoTrap.explosion
pub(super) fn explosion(
    s: &Js,
    t: &mut KahluaThread,
    traps: &Traps,
    at: At,
    v: &TrapSave,
    w: &BlastWeapon,
) -> Result<(), Fail> {
    traps.blasts.borrow_mut().push(Blast {
        at,
        kind: BlastKind::Hit {
            weapon: Rc::clone(&w.weapon),
            power: v.explosion_power,
            extra_damage: v.extra_damage,
            from: w.from,
        },
    });
    hit_animals(s, t, at, v, w.from.is_some())?;
    super::iso_trap::with_player_on(s, at, |p| {
        // moving.Hit: IsoPlayer.hitConsequences leaves the damage unused, but it is drawn
        let power = v.explosion_power.min(100) as f32;
        {
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let rand = &mut *client.rand_standard.borrow_mut();
            let _ = rand.next_float(power / 20.0, power / 20.0 * 2.0);
        }
        damage_from_weapon(s, t, p, w)?;
        // processInstantExplosion: RagdollSettingsManager.usePhysicHitReaction draws for the player too
        {
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let _ = client.rand_standard.borrow_mut().next_float(0.0, 100.0);
        }
        if v.fire_starting_chance > 0 {
            super::fire::burn_parts(s, t, p, v.fire_starting_chance)?;
        }
        Ok(())
    })
}

/// The part of IsoTrap.explosion for the animals on the square. `thrown`: a player did it (`getAttacker`), else
/// `getFakeZombieForHit` did.
fn hit_animals(
    s: &Js,
    t: &mut KahluaThread,
    at: At,
    v: &TrapSave,
    thrown: bool,
) -> Result<(), Fail> {
    let here = |(key, a): (_, &crate::zombie::characters::animals::live::LiveAnimal)| {
        (a.current == Some(at) && a.exists()).then_some(key)
    };
    let hit: Vec<_> = on_all(s, |live| live.iter().filter_map(here).collect())?;
    if hit.is_empty() {
        return Ok(());
    }
    let wielder = if thrown {
        Who::Player(0)
    } else {
        // no such zombie: it has no perks
        Who::Zombie(u32::MAX)
    };
    let power = v.explosion_power.min(100) as f32;
    with_live(s, t, |live, cx| {
        for key in hit {
            let damage = cx.rand.next_float(power / 20.0, power / 20.0 * 2.0) + v.extra_damage;
            live.hit_consequences(key, Some(wielder), false, damage, cx)?;
            if v.fire_starting_chance > 0 {
                for _ in 0..bpt::MAX {
                    let _ = cx.rand.next(100);
                }
            }
        }
        Ok(())
    })
}

/// zombie.characters.BodyDamage.BodyDamage.DamageFromWeapon(weapon, -1), with applyDamageFromWeapon
fn damage_from_weapon(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    w: &BlastWeapon,
) -> Result<(), Fail> {
    let sandbox = {
        let options = super::exposed_methods::sandbox_options_instance(s, t)?;
        let options = options.0.borrow();
        let get = |name: &str| options.get_int(name).ok_or_else(npe);
        BodySandbox {
            transmission: get("ZombieLore.Transmission")?,
            mortality: get("ZombieLore.Mortality")?,
            injury_severity: get("InjurySeverity")?,
        }
    };
    let healer = (has_trait(p, &["fasthealer"]), has_trait(p, &["slowhealer"]));
    let blunt = w.weapon.is_of_category("blunt") || w.weapon.is_of_category("smallblunt");
    let bullet = !blunt && w.weapon.ranged;
    if bullet {
        return Err(not_ported("BodyDamage.DamageFromWeapon of a firearm"));
    }
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let next = |n: i32| client.rand_standard.borrow_mut().next(n);
    let part = {
        let mut rand = client.rand_standard.borrow_mut();
        rand.next_range(bpt::HAND_L as i32, bpt::MAX as i32) as usize
    };
    let defense = super::exposed_body::body_part_clothing_defense(s, p, part, !blunt, false)?;
    if (next(100) as f32) < defense {
        super::item_garment::add_hole_from_zombie_attacks(s, t, p, part)?;
        return super::item_garment::play_weapon_hit_armour_sound(s, p, part);
    }
    super::item_garment::add_hole(s, t, p, part)?;
    // splatBloodFloorBig
    let at = {
        let m = &p.player.borrow().character.moving;
        [m.x, m.y, m.z]
    };
    for _ in 0..3 {
        let kind = next(20);
        super::floor_blood::spill(s, at, kind);
    }
    let standard = &client.rand_standard;
    let rand = &mut *standard.borrow_mut();
    let severity = sandbox.injury_severity;
    let mut player = p.player.borrow_mut();
    let character = &mut player.character;
    let body = &mut character.body_damage;
    let modifier = bpt::get_pain_modifyer(part as i32);
    let b = body.body_parts.get_mut(part).ok_or_else(npe)?;
    #[derive(Clone, Copy)]
    enum Wound {
        Deep,
        Cut,
        Scratch,
    }
    let wound = if !blunt {
        if rand.next_bool(6) {
            Wound::Deep
        } else if rand.next_bool(3) {
            Wound::Cut
        } else {
            Wound::Scratch
        }
    } else if rand.next_bool(4) {
        Wound::Cut
    } else {
        Wound::Scratch
    };
    let mut deal = |rand: &mut RandAbstract<CellularAutomatonRng>| match wound {
        Wound::Deep => b.generate_deep_wound(rand, healer.0, healer.1, severity),
        Wound::Cut => b.set_cut(true, true, rand, healer, sandbox),
        Wound::Scratch => b.set_scratched_with_rand(true, true, rand, healer, sandbox),
    };
    deal(rand);
    let mut damage = rand.next_float(w.damage.0, w.damage.1) * 15.0;
    if part == bpt::HEAD || part == bpt::NECK {
        damage *= 4.0;
    }
    if part == bpt::TORSO_UPPER {
        damage *= 2.0;
    }
    // applyDamageFromWeapon deals the same wound once more
    deal(rand);
    b.reduce_health(damage);
    let pain = if blunt {
        body.initial_thump_pain
    } else {
        body.initial_scratch_pain
    } * modifier;
    character.stats.add(CharacterStat::Pain, pain);
    drop(player);
    super::item_garment::play_weapon_hit_armour_sound(s, p, part)
}
