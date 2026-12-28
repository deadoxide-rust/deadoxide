//! zombie.CombatManager.processHit of a bullet: the zombie's reaction, its blood and the part of the body.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_hit::HitWeapon;
use super::iso_zombie_sp::SpRead;
use super::player_firearm_hit::{shot_direction, targeted_reaction, ShotDirection};
use crate::java::JavaRandom;
use crate::zombie::core::physics::ragdoll_controller::CombatDamage;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::vector2::Vector2;

/// RagdollBodyPart.BODYPART_COUNT.ordinal(): the bullet's target is not under the reticle
pub const BODYPART_COUNT: u8 = 11;

/// The shot that processHit takes from the wielder.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    /// BallisticsController.getCachedTargetedBodyPart of a camera target, else BODYPART_COUNT
    pub part: u8,
    /// IsoPlayer.calculateCritChance
    pub critical_chance: i32,
    /// getForwardDirection of the wielder
    pub forward: (f32, f32),
}

/// zombie.CombatManager.resolveHitReaction
fn resolve_hit_reaction<R: JavaRandom>(
    direction: ShotDirection,
    critical: bool,
    behind: bool,
    rand: &mut RandAbstract<R>,
) -> &'static str {
    use ShotDirection::{Left, North, Right, South};
    let left = direction == Left;
    let side = |l, r| if left { l } else { r };
    match direction {
        North if critical => "ShotHeadBwd",
        South if critical => {
            if rand.next(2) == 0 {
                "ShotHeadFwd"
            } else {
                "ShotHeadFwd02"
            }
        }
        North | South => {
            if behind {
                "ShotBellyStepBehind"
            } else if rand.next(2) == 0 {
                "ShotBelly"
            } else {
                "ShotBellyStep"
            }
        }
        Left | Right => {
            if critical && rand.next(4) == 0 {
                "ShotHeadBwd"
            } else if behind {
                match rand.next(3) {
                    0 => side("ShotChestL", "ShotChestR"),
                    1 => side("ShotLegL", "ShotLegR"),
                    _ => side("ShotShoulderStepL", "ShotShoulderStepR"),
                }
            } else {
                match rand.next(5) {
                    0 => side("ShotChestL", "ShotChestR"),
                    1 => side("ShotChestStepL", "ShotChestStepR"),
                    2 => side("ShotLegL", "ShotLegR"),
                    3 => side("ShotShoulderL", "ShotShoulderR"),
                    _ => side("ShotShoulderStepL", "ShotShoulderStepR"),
                }
            }
        }
    }
}

/// zombie.CombatManager.getBodyPart
fn body_part_of<R: JavaRandom>(
    reaction: &str,
    direction: ShotDirection,
    rand: &mut RandAbstract<R>,
) -> u8 {
    let left = direction == ShotDirection::Left;
    match reaction {
        "ShotHeadFwd" | "ShotHeadFwd02" | "ShotHeadBwd" => 2,
        "ShotBelly" | "ShotBellyStep" | "ShotBellyStepBehind" => 0,
        "ShotLegL" | "ShotLegR" => {
            let lower = rand.next(2) == 0;
            u8::from(lower) + if left { 3 } else { 5 }
        }
        "ShotShoulderL" | "ShotShoulderStepL" | "ShotShoulderR" | "ShotShoulderStepR" => {
            let lower = rand.next(2) == 0;
            u8::from(lower) + if left { 7 } else { 9 }
        }
        _ => 1,
    }
}

impl IsoZombie {
    /// zombie.CombatManager.attackCollisionCheck of a bullet up to applyRangeHitLocationDamage: where the bullet
    /// lands (RagdollBodyPart) and whether the hit is critical. `Hit` must follow (`hit_live_sp`).
    pub fn shot_location(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
        weapon: &HitWeapon,
        shot: Shot,
    ) -> Result<(u8, bool), String> {
        let spw = world.sp.clone().ok_or("a shot: no single-player world")?;
        let rd = SpRead::new(squares, &spw);
        let m = &self.character.moving;
        let mut to = Vector2::new(m.x - spw.player.x, m.y - spw.player.y);
        to.normalize();
        let mut f = self.character.forward_direction;
        f.normalize();
        let dot = to.x * f.x + to.y * f.y;
        self.sp.hit_from_behind = dot > 0.5;
        if self.current_state == Some(ZombieState::OnGround) {
            self.sp.reanimate_timer += world.rand.next(10) as f32;
        }
        if self.current_state == Some(ZombieState::GetUp) {
            self.sp.reanimate_timer = (world.rand.next(60) + 30) as f32;
        }
        let (part, critical) = self.process_shot(world, &rd, weapon, shot)?;
        if part == 2 {
            // applyRangeHitLocationDamage: Head, then Torso_Upper, UpperArm_L, UpperArm_R
            let degradation = spw.clothing_degradation;
            let outfit = &mut world.outfit_rng;
            self.add_blood(outfit, degradation, Some(8), true, true, true);
            for part in [6, 4, 5] {
                self.add_blood(outfit, degradation, Some(part), true, false, false);
            }
        }
        // isBehind
        self.sp.hit_from_behind = dot > 0.6;
        rd.check()?;
        Ok((part, critical))
    }

    /// zombie.CombatManager.processHit of a wielder whose `ZombieHitReaction` is Shot: RagdollBodyPart, isCriticalHit
    pub(crate) fn process_shot(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        weapon: &HitWeapon,
        shot: Shot,
    ) -> Result<(u8, bool), String> {
        // setUsePhysicHitReaction, RagdollSettingsManager.usePhysicHitReaction with the default settings
        let can_ragdoll = self.sp.anim_player.is_some() && self.can_ragdoll(rd);
        self.sp.use_physic_hit_reaction =
            can_ragdoll && world.rand.next_float(0.0, 100.0) <= 100.0 && weapon.ranged;
        let f = self.character.forward_direction;
        let (px, py) = shot.forward;
        let direction = shot_direction([px, py], [f.x, f.y], &mut world.rand);
        let critical = world.rand.next(100) < shot.critical_chance;
        self.sp.shot_critical = critical;
        let behind = self.sp.hit_from_behind;
        let aimed = shot.part != BODYPART_COUNT;
        let reaction = if aimed {
            targeted_reaction(shot.part, direction, behind, &mut world.rand)?
        } else {
            resolve_hit_reaction(direction, critical, behind, &mut world.rand)
        };
        self.apply_blood(world, rd, weapon, reaction, direction);
        self.sp.hit_reaction = if self.sp.eat.get().target.is_some() {
            let ctx = self.anim.as_ref().map(|a| &a.action_context);
            if self.sp_variable_boolean(ctx, "onknees", rd) {
                "OnKnees"
            } else {
                "Eating"
            }
        } else {
            reaction
        }
        .into();
        let part = if aimed {
            shot.part
        } else {
            body_part_of(&self.sp.hit_reaction, direction, &mut world.rand)
        };
        // createCombatData
        if self.sp.use_physic_hit_reaction && self.can_ragdoll(rd) {
            let p = &rd.world.player;
            self.sp.combat_damage = Some(CombatDamage {
                body_part: part as usize,
                source: weapon.ammo_type.clone(),
                from: [p.x, p.y, p.z],
            });
        }
        Ok((part, critical))
    }

    /// zombie.CombatManager.applyBlood; `target.isCriticalHit()` is a zombie's own flag, never set
    fn apply_blood(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        weapon: &HitWeapon,
        reaction: &str,
        direction: ShotDirection,
    ) {
        let left = direction == ShotDirection::Left;
        // BloodBodyPartType: Hand_L, Hand_R, ForeArm_L, ForeArm_R, UpperArm_L, UpperArm_R, Torso_Upper, Torso_Lower,
        // Head, Neck, Groin, UpperLeg_L, UpperLeg_R, LowerLeg_L, LowerLeg_R
        let (part, scratched, bitten) = match reaction {
            "ShotHeadFwd" | "ShotHeadFwd02" | "ShotHeadBwd" => (8, false, true),
            "ShotChest" | "ShotChestL" | "ShotChestR" | "ShotChestStepL" | "ShotChestStepR" => {
                (6, true, false)
            }
            "ShotBelly" | "ShotBellyStep" => (7, true, false),
            "ShotLegL" | "ShotLegR" => {
                let lower = world.rand.next(2) == 0;
                (if lower { 13 } else { 11 } + i32::from(!left), true, false)
            }
            "ShotShoulderL" | "ShotShoulderStepL" | "ShotShoulderR" | "ShotShoulderStepR" => {
                let lower = world.rand.next(2) == 0;
                (if lower { 2 } else { 4 } + i32::from(!left), true, false)
            }
            _ => {
                let blunt = weapon.is_of_category("blunt");
                if !blunt && weapon.is_of_category("unarmed") {
                    return;
                }
                (world.rand.next_range(4, 10), false, !blunt)
            }
        };
        self.add_blood(
            &mut world.outfit_rng,
            rd.world.clothing_degradation,
            Some(part as usize),
            scratched,
            bitten,
            true,
        );
    }
}
