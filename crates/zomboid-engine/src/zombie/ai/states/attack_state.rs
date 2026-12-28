//! zombie.ai.states.AttackState
use crate::java::{self, Random};
use crate::zombie::characters::action::action_context::ActionContext;
use crate::zombie::characters::iso_player_combat::PlayerCombat;
use crate::zombie::characters::iso_zombie::{IsoZombie, ZombieWorld};
use crate::zombie::characters::iso_zombie_eat::EatTarget;
use crate::zombie::characters::iso_zombie_sp::{SpRead, Sq};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::AnimEvent;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::iso::iso_grid_square::{line_clear, TestResults};
use crate::zombie::iso::vector2::Vector2;

/// Actual animation contact, before the original target-side admission and injury draws.
#[derive(Clone, Debug)]
pub struct ZombieAttackContact {
    pub position: [f32; 3],
    pub crawling: bool,
    pub inactive: bool,
    pub reaction: String,
    /// FakeDeadAttackState's bite: `AddRandomDamageFromZombie(zombie, null, -1)` and nothing else
    pub fake_dead: bool,
}

/// What the bite of an animation event needs of the world, beside the zombie and `Rand`.
pub(crate) struct Bite<'a> {
    pub outfit: &'a mut OutfitRng,
    /// the player's body; `None` when the world was made without it
    pub combat: Option<&'a mut PlayerCombat>,
    /// `SandboxOptions.instance.lore.strength.getValue()`
    pub strength: i32,
}

const NO_BODY: &str = "AttackState: the player stand-in has no body";

/// zombie.ai.states.AttackState.execute: a sprinter slows its target on start/success.
pub fn apply_sprinter_attack_slow(factor: &mut f32, timer: &mut f32, multiplier: f32) {
    if *factor <= 0.0 {
        *timer = 30.0;
    }
    *timer += multiplier;
    if *timer > 60.0 {
        *timer = 60.0;
    }
    *factor += 0.03f32;
    if *factor >= 0.5 {
        *factor = 0.5;
    }
}

impl IsoZombie {
    pub fn enable_live_player_attack_contacts(&mut self) {
        self.sp.live_player_attack_contacts = true;
    }
    pub fn take_player_attack_contacts(&mut self) -> Vec<ZombieAttackContact> {
        std::mem::take(&mut self.sp.player_attack_contacts)
    }
    /// The hands that reached the player in a lunge over a fence or through a window (`attackFromWindowsLunge`)
    pub fn take_player_lunge_contacts(&mut self) -> Vec<ZombieAttackContact> {
        std::mem::take(&mut self.sp.player_lunge_contacts)
    }
    pub fn take_player_defense_contacts(&mut self) -> Vec<ZombieAttackContact> {
        std::mem::take(&mut self.sp.player_defense_contacts)
    }
    pub fn take_live_attack_slow_updates(&mut self) -> u32 {
        std::mem::take(&mut self.sp.live_attack_slow_updates)
    }
    /// zombie.ai.states.AttackState.enter: `AttackOutcome` "start", `AttackDidDamage` and `ZombieBiteDone` cleared, the
    /// target's defence not yet tested.
    pub(crate) fn attack_enter(&mut self) -> Result<(), String> {
        self.sp.attack_defence_tested = false;
        self.sp.attack_outcome = "start".to_string();
        self.sp.skip_test_defence = false;
        self.sp_clear_variable("AttackDidDamage")?;
        self.sp_clear_variable("ZombieBiteDone")
    }

    /// zombie.ai.states.AttackState.execute for a player target, including the sprinter slow factor.
    pub(crate) fn attack_execute(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        // `targetChar.getVariableString("ZombieHitReaction")` is "" for the stand-in, never "Chainsaw"
        let (b_attack, hit_reaction, player_hit_reaction) = {
            let ctx = self.anim.as_ref().map(|a| &a.action_context);
            (
                self.sp_variable_boolean(ctx, "bAttack", rd),
                self.sp_variable_string(ctx, "targethitreaction", rd),
                self.sp_variable_string(ctx, "PlayerHitReaction", rd),
            )
        };
        let mut outcome = self.sp.attack_outcome.clone();
        if outcome == "success"
            && b_attack
            && hit_reaction
                .as_deref()
                .is_some_and(|h| java::equals_ignore_case(h, "EndDeath"))
        {
            outcome = "enddeath".to_string();
            self.sp.attack_outcome = outcome.clone();
        }
        // "interrupted" needs `getVariableString("ZombieBiteDone") == null`: never null (the original returns ""
        // without a slot)
        if !self.sp.target || rd.world.player.dead.get() {
            self.sp.target_seen_time = 10.0;
        }
        let phr = player_hit_reaction.unwrap_or_default();
        if self.sp.target
            && !self.sp.attack_defence_tested
            && outcome != "started"
            && !phr.is_empty()
        {
            self.sp.attack_defence_tested = true;
            if self.sp.live_player_attack_contacts {
                self.sp.skip_test_defence = true;
                let m = &self.character.moving;
                self.sp.player_defense_contacts.push(ZombieAttackContact {
                    position: [m.x, m.y, m.z],
                    crawling: self.crawling,
                    inactive: self.inactive,
                    reaction: phr,
                    fake_dead: false,
                });
            } else {
                let p = &rd.world.player;
                let (px, py, pz) = (p.x, p.y, p.z);
                let (zx, zy) = (self.character.moving.x, self.character.moving.y);
                let crawling = self.crawling;
                let surrounding =
                    self.surrounding_attacking(&rd.world.attackers, px, py, pz, false);
                let strength = world.lore.strength;
                let combat = world.player_combat.as_deref_mut().ok_or(NO_BODY)?;
                let side = combat.test_dot_side(px, py, zx, zy);
                combat.with_rand(&mut world.rand, |c| {
                    c.test_defense(side, crawling, surrounding, strength, &phr)
                });
            }
        }
        // setShootable(true)
        if self.sp.target && !self.crawling {
            if outcome != "fail" && outcome != "interrupted" {
                self.face_this_object_player(rd)?;
            }
            self.sp_set_bool("bOnFloor", false)?;
        }
        if self.sp.target && self.speed_type == 1 && (outcome == "start" || outcome == "success") {
            // the target is the stand-in player (`IsoGameCharacter` fields; `GameServer.server` is false)
            let multiplier = world.multiplier;
            if self.sp.live_player_attack_contacts {
                self.sp.live_attack_slow_updates += 1;
            } else {
                let combat = world.player_combat.as_deref_mut().ok_or(NO_BODY)?;
                apply_sprinter_attack_slow(
                    &mut combat.slow_factor,
                    &mut combat.slow_timer,
                    multiplier,
                );
            }
        }
        // target.setTimeSinceZombieAttack(0), setLastTargettedBy(this): the stand-in's fields, not read
        if !self.crawling {
            self.sp_set_string("AttackType", "bite")?;
        }
        Ok(())
    }

    /// IsoGameCharacter.faceThisObject(player) = faceThisObjectAlt: the direction to the player's position when it is
    /// not on the zombie, then the animation player's `updateForwardDirection` (the player is made if there is none).
    pub(crate) fn face_this_object_player(&mut self, rd: &SpRead) -> Result<(), String> {
        self.face_position(rd.world.player.x, rd.world.player.y)
    }

    /// IsoGameCharacter.faceThisObject of an object at `(x, y)`.
    pub(crate) fn face_position(&mut self, x: f32, y: f32) -> Result<(), String> {
        let (mx, my) = (self.character.moving.x, self.character.moving.y);
        let tempo = Vector2::new(x - mx, y - my);
        if tempo.get_length() > 0.0 {
            self.character.set_forward_direction(tempo.x, tempo.y)?;
        }
        self.sp_ensure_anim_player();
        self.sp_update_player_forward();
        Ok(())
    }

    /// zombie.ai.states.AttackState.exit: `AttackOutcome`, `AttackType`, `PlayerHitReaction` cleared, the state machine
    /// unlocked, `allowRepathDelay` 0 (a target on the floor would become the body to eat: the stand-in never is).
    pub(crate) fn attack_exit(&mut self) -> Result<(), String> {
        self.sp_clear_variable("AttackOutcome")?;
        self.sp_clear_variable("AttackType")?;
        self.sp_clear_variable("PlayerHitReaction")?;
        self.allow_repath_delay = 0.0;
        Ok(())
    }

    /// zombie.ai.states.AttackState.animEvent: `SetAttackOutcome`, the bite's `AttackCollisionCheck` and `EatBody`.
    pub(crate) fn attack_anim_event(
        &mut self,
        ctx: &ActionContext,
        rand: &mut RandAbstract<Random>,
        bite: Option<&mut Bite>,
        rd: &SpRead,
        event: &AnimEvent,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref() else {
            return Ok(());
        };
        if java::equals_ignore_case(name, "SetAttackOutcome") {
            self.sp.attack_outcome = if self.sp_variable_boolean(Some(ctx), "bAttack", rd) {
                "success"
            } else {
                "fail"
            }
            .to_string();
        }
        // `!isNoTeeth()`: only Lua takes a zombie's teeth
        if java::equals_ignore_case(name, "AttackCollisionCheck") && self.sp.target {
            // setHitFromBehind: the stand-in's field, not read. A player in front that does not aim at the floor and
            // has an `AttackType` of its own blocks the bite: the stand-in has none. No "KnifeDeath" reaction.
            let reaction = self
                .sp_variable_string(Some(ctx), "PlayerHitReaction", rd)
                .unwrap_or_default();
            if self.sp.live_player_attack_contacts {
                let m = &self.character.moving;
                self.sp.player_attack_contacts.push(ZombieAttackContact {
                    position: [m.x, m.y, m.z],
                    crawling: self.crawling,
                    inactive: self.inactive,
                    reaction,
                    fake_dead: false,
                });
            } else {
                let bite =
                    bite.ok_or("AttackState.animEvent: AttackCollisionCheck outside an update")?;
                self.trigger_player_reaction(rand, bite, rd, &reaction)?;
            }
            let p = &rd.world.player;
            let mut dir =
                Vector2::new(self.character.moving.x - p.x, self.character.moving.y - p.y);
            dir.normalize();
            self.sp.hit_dir = dir;
        }
        if java::equals_ignore_case(name, "EatBody") {
            self.sp_set_bool("EatingStarted", true)?;
            let target = self.sp.target.then_some(EatTarget::Player);
            self.set_eat_body_target(rand, target, true);
            self.sp.target = false;
        }
        if java::equals_ignore_case(name, "SetState") {
            self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Attack;
        }
        Ok(())
    }

    /// zombie.ai.states.AttackState.triggerPlayerReaction for the player target.
    fn trigger_player_reaction(
        &mut self,
        rand: &mut RandAbstract<Random>,
        bite: &mut Bite,
        rd: &SpRead,
        hit_reaction: &str,
    ) -> Result<(), String> {
        let p = &rd.world.player;
        let (px, py, pz) = (p.x, p.y, p.z);
        let m = &self.character.moving;
        let (zx, zy, zz) = (m.x, m.y, m.z);
        // IsoMovingObject.DistTo: the Manhattan distance. (A fake dead zombie is never in this state.)
        let distance = (px - zx).abs() + (py - zy).abs();
        if distance > 1.0 && !self.crawling {
            return Ok(());
        }
        if self.crawling && distance > 1.3 {
            return Ok(());
        }
        let combat = bite.combat.as_deref_mut().ok_or(NO_BODY)?;
        let dead = p.dead.get();
        // the stand-in is never on the floor
        if dead && combat.hit_reaction != "EndDeath" {
            self.set_eat_body_target(rand, Some(EatTarget::Player), true);
            return Ok(());
        }
        if dead {
            return Ok(());
        }
        // setHitFromBehind(isBehind): not read
        let side = combat.test_dot_side(px, py, zx, zy);
        let mut reaction = hit_reaction.to_string();
        if side == crate::zombie::characters::iso_player_combat::Side::Right {
            reaction.push_str("LEFT");
        }
        if side == crate::zombie::characters::iso_player_combat::Side::Left {
            reaction.push_str("RIGHT");
        }
        // `isDoShove()` is false: neither shove test applies
        if (zz - pz).abs() >= 0.2 {
            return Ok(());
        }
        let squares = rd.squares;
        let sight = line_clear(
            &rd.world.sprites,
            &rd.world.alias,
            &Sq(squares),
            pz_math::fastfloor(zx),
            pz_math::fastfloor(zy),
            pz_math::fastfloor(zz),
            pz_math::fastfloor(px),
            pz_math::fastfloor(py),
            pz_math::fastfloor(pz),
            false,
            10000,
            false,
        );
        if matches!(
            sight,
            TestResults::Blocked | TestResults::ClearThroughClosedDoor
        ) {
            return Ok(());
        }
        let player_square = Self::sp_square(squares, px, py, pz)
            .ok_or("AttackState.triggerPlayerReaction: the player has no square")?;
        if let Some(current) = Self::sp_square(squares, zx, zy, zz) {
            if player_square.is_something_to(current, &Sq(squares)) {
                return Ok(());
            }
        }
        // setAttackedBy(zombie): the stand-in's field, not read
        let did = self.bite_player(rand, bite, rd, &reaction)?;
        self.sp_set_bool("AttackDidDamage", did)?;
        let combat = bite.combat.as_deref_mut().ok_or(NO_BODY)?;
        combat.with_rand(rand, |c| -> Result<(), String> {
            c.body.update_body()?;
            for part in std::mem::take(&mut c.body.ch.bleed_blood) {
                c.add_blood(bite.outfit, part, false, false, true);
            }
            Ok(())
        })?;
        if combat.is_dead() {
            combat.body.ch.health = 0.0;
            p.dead.set(true);
            self.set_eat_body_target(rand, Some(EatTarget::Player), true);
            self.sp.target = false;
        }
        Ok(())
    }

    /// zombie.characters.BodyDamage.BodyDamage.AddRandomDamageFromZombie(this, hitReaction, -1) of the player
    pub(crate) fn bite_player(
        &mut self,
        rand: &mut RandAbstract<Random>,
        bite: &mut Bite,
        rd: &SpRead,
        reaction: &str,
    ) -> Result<bool, String> {
        let p = &rd.world.player;
        let (px, py, pz) = (p.x, p.y, p.z);
        let (zx, zy) = (self.character.moving.x, self.character.moving.y);
        let combat = bite.combat.as_deref_mut().ok_or(NO_BODY)?;
        let side = combat.test_dot_side(px, py, zx, zy);
        let surrounding = self.surrounding_attacking(&rd.world.attackers, px, py, pz, false);
        // `ZombieLore.ZombiesCrawlersDragDown`
        let crawlers = combat
            .body
            .world
            .sandbox_bool("ZombieLore.ZombiesCrawlersDragDown");
        let drag_down = self.surrounding_attacking(&rd.world.attackers, px, py, pz, crawlers);
        let strength = bite.strength;
        let outfit = &mut *bite.outfit;
        combat.with_rand(rand, |c| -> Result<bool, String> {
            c.add_random_damage_from_zombie(
                self,
                outfit,
                strength,
                reaction,
                side,
                surrounding,
                drag_down,
            )
        })
    }
}
