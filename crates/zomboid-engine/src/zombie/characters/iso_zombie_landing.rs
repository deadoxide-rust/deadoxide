//! A zombie that falls from a height and one that pretends to be dead: `IsoGameCharacter.updateFalling` / `DoLand`,
//! `IsoZombie.handleLandingImpact`, `ZombieFallingState`, `FakeDeadZombieState` and `FakeDeadAttackState`.
//!
//! NOT PORTED: `helmetFall` (a hat that comes off; no hit of this port drops one either), so a zombie that wears one
//! misses its `Rand.Next(100)`.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::{play_sound_impl, SpRead};
use super::player_gravity::update_falling;
use super::player_landing::{iso_impact_speed_from_height, FallDamage};
use crate::java::{self, Random};
use crate::zombie::ai::states::attack_state::{Bite, ZombieAttackContact};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::AnimEvent;
use crate::zombie::iso::floor_blood::Spill;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::vector2::Vector2;

/// What a zombie keeps of its fall and of its fake death.
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    /// IsoGameCharacter `lastFallSpeed`, `falling`, `fallTime`, `isOnGround`, `fallDamage`
    pub last_fall_speed: f32,
    pub falling: bool,
    pub fall_time: f32,
    pub is_on_ground: bool,
    pub damage: FallDamage,
    /// IsoZombie `fakeDead`, `crawlerType`
    pub fake_dead: bool,
    pub crawler_type: i32,
    /// `getAlpha` that a fake death gave: 1 while it lasts, then it fades (the host knows how visible the others are)
    pub alpha: f32,
    /// `player.getStats().add(PANIC, ...)` of a fake dead zombie that wakes, for the host's player
    pub scared_player: bool,
}

impl Default for Landing {
    fn default() -> Self {
        Self {
            last_fall_speed: 0.0,
            falling: false,
            fall_time: 0.0,
            is_on_ground: true,
            damage: FallDamage::default(),
            fake_dead: false,
            crawler_type: 0,
            alpha: 0.0,
            scared_player: false,
        }
    }
}

impl IsoZombie {
    /// `setZ`, `setCurrentSquareFromPosition`: put at that height
    pub fn drop_from(
        &mut self,
        z: f32,
        squares: &dyn crate::zombie::iso::iso_grid_square::GetSquare,
    ) {
        self.set_z(z);
        let m = &self.character.moving;
        let at = [m.x, m.y, m.z].map(pz_math::fastfloor);
        self.sp.current = std::iter::once(at[2])
            .chain((0..=at[2]).rev())
            .find(|n| squares.get_grid_square(at[0], at[1], *n).is_some())
            .map(|n| (at[0], at[1], n));
    }

    /// zombie.characters.IsoGameCharacter.isFalling
    pub fn is_falling(&self, rd: &SpRead) -> bool {
        let l = &self.sp.landing;
        (l.falling || l.last_fall_speed > iso_impact_speed_from_height(0.35))
            && self.character.moving.z > self.min_floor_z(rd) as f32
    }

    /// IsoGameCharacter.getMinFloorZ (`getChunk()`: the current square's)
    fn min_floor_z(&self, rd: &SpRead) -> i32 {
        self.sp
            .current
            .map_or(0, |(x, y, _)| rd.squares.chunk_min_level(x, y))
    }

    /// IsoGameCharacter.shouldBeFalling: a zombie sits in no vehicle and climbs no wall; a held corpse falls only while
    /// it is thrown over a fence or out of a window
    pub(crate) fn should_be_falling(&self) -> bool {
        !self.sp.ragdoll_fall
            && !matches!(
                self.current_state,
                Some(ZombieState::ClimbFence | ZombieState::ClimbWindow)
            )
            && self.held_by().is_none_or(|g| g.other.throwing)
    }

    /// The grapple of a corpse that is being held
    pub(crate) fn held_by(&self) -> Option<&super::grapple::Grapple> {
        let g = &self.sp.dragged.as_ref()?.grapple;
        g.being_grappled.then_some(g)
    }

    /// IsoGameCharacter.shouldSnapZToCurrentSquare
    pub(crate) fn should_snap_z_to_current_square(&self, rd: &SpRead) -> bool {
        self.sp.landing.is_on_ground
            && !self.is_falling(rd)
            && !self.should_be_falling()
            && !self.is_ragdoll()
    }

    /// zombie.characters.IsoGameCharacter.getHeightAboveFloor
    pub(super) fn height_above_floor(&self, rd: &SpRead) -> f32 {
        let Some(cur) = self.move_current(rd) else {
            return 1.0;
        };
        let m = &self.character.moving;
        let alias = &rd.world.alias;
        let (dx, dy) = (
            m.x - pz_math::fastfloor(m.x) as f32,
            m.y - pz_math::fastfloor(m.y) as f32,
        );
        if cur.has_stairs() {
            let apparent = cur.get_apparent_z(alias, dx, dy, true);
            if m.z >= apparent {
                return m.z - apparent;
            }
        }
        if cur.has_sloped_surface(alias) {
            let apparent = cur.get_apparent_z(alias, dx, dy, true);
            if m.z >= apparent {
                return m.z - apparent;
            }
        }
        let min = rd.squares.chunk_min_level(cur.x, cur.y);
        if cur.treat_as_solid_floor(alias) || cur.z == min {
            return m.z - cur.z as f32;
        }
        for i in (min..=cur.z).rev() {
            let Some(below) = rd.squares.get_grid_square(cur.x, cur.y, i) else {
                continue;
            };
            if below.has_stairs() || below.has_sloped_surface(alias) {
                return m.z - below.get_apparent_z(alias, dx, dy, true);
            }
            if below.treat_as_solid_floor(alias) {
                return m.z - below.z as f32;
            }
        }
        1.0
    }

    /// zombie.characters.IsoGameCharacter.updateFalling and DoLand
    pub(crate) fn update_falling(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let falls = self.should_be_falling();
        let height = if falls {
            self.height_above_floor(rd)
        } else {
            0.0
        };
        let step = update_falling(
            self.character.moving.z,
            self.sp.landing.last_fall_speed,
            height,
            world.time_delta(),
            falls,
        )?;
        self.set_z(step.z);
        if let Some(speed) = step.impact {
            // DoLand (neither climbing nor a ragdoll's fall: `shouldBeFalling`), while the fall is still on
            let damage = FallDamage::from_speed(speed);
            if damage.is_fall() {
                self.sp.landing.damage = damage;
                self.handle_landing_impact(world, rd, damage)?;
            }
        }
        let l = &mut self.sp.landing;
        l.last_fall_speed = step.speed;
        l.fall_time = step.fall_time;
        l.falling = step.falling;
        l.is_on_ground = step.on_ground;
        Ok(())
    }

    /// IsoGameCharacter.playSound / playVocals
    fn land_sound(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        file: &str,
    ) -> Result<(), String> {
        self.note_sound(Some(file));
        play_sound_impl(rd.world.game_sounds.as_ref(), Some(file), &mut world.rand)
    }

    /// zombie.characters.IsoGameCharacter.splatBloodFloorBig
    pub(super) fn splat_blood_floor_big(&self, world: &mut ZombieWorld) {
        if self.sp.current.is_some() {
            let kind = world.rand.next(20);
            let m = &self.character.moving;
            world.floor_blood.push(Spill {
                at: [m.x, m.y, m.z],
                kind,
            });
        }
    }

    /// zombie.characters.IsoZombie.handleLandingImpact
    fn handle_landing_impact(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        fall: FallDamage,
    ) -> Result<(), String> {
        if !fall.damaging {
            return Ok(());
        }
        self.sp.hit_dir = Vector2::new(0.0, 0.0);
        // IsoZombie.playHurtSound: only the parameter of its voice
        self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Hit;
        let alpha = fall.impact_iso_speed / iso_impact_speed_from_height(20.0);
        let adjust = alpha * world.rand.next_float(-0.25, 0.25);
        let impact = pz_math::lerp_func_ease_out_quad(1.05 * alpha);
        let damage = (impact + adjust) * world.lore.zombies_fall_damage;
        self.character.health -= damage;
        if self.character.health < 0.0 {
            self.character.health = 0.0;
        }
        if !fall.is_more_than_light() {
            return self.land_sound(world, rd, "LandLight");
        }
        if fall.is_more_than_hard() && world.rand.next_float(0.0, 1.0) < damage {
            if !self.is_dead() {
                self.sp.become_crawler = true;
                self.sp.can_walk = false;
                self.sp.landing.crawler_type = 1;
            }
            self.sp.fall_on_front = true;
            self.land_sound(world, rd, "FirstAidFracture")?;
            self.splat_blood_floor_big(world);
        }
        if !self.is_dead() && !self.sp.become_crawler && world.rand.next_float(0.0, 1.0) > 0.5 {
            self.set_fake_dead(&mut world.rand, rd, true);
            self.sp.fall_on_front = true;
        }
        self.splat_blood_floor_big(world);
        self.land_sound(world, rd, "LandHeavy")
    }

    /// zombie.characters.IsoZombie.updateAlpha; of the others only the fade to a target of 0
    pub(crate) fn update_alpha(&mut self, world: &ZombieWorld, rd: &SpRead) {
        if self.is_fake_dead(world.lore.disable_fake_dead, rd) {
            self.sp.landing.alpha = 1.0;
        } else {
            let step = world.multiplier * 0.28;
            self.sp.landing.alpha = (self.sp.landing.alpha - step / 14.0).max(0.0);
        }
    }

    /// zombie.characters.IsoZombie.isFakeDead
    pub fn is_fake_dead(&mut self, disable_fake_dead: i32, rd: &SpRead) -> bool {
        if disable_fake_dead == 3 || self.move_current(rd).is_some_and(|s| s.has_stairs()) {
            self.sp.landing.fake_dead = false;
        }
        self.sp.landing.fake_dead
    }

    /// zombie.characters.IsoZombie.setFakeDead
    pub fn set_fake_dead(&mut self, rand: &mut RandAbstract<Random>, rd: &SpRead, fake: bool) {
        if self.move_current(rd).is_some_and(|s| s.has_stairs()) {
            self.sp.landing.fake_dead = false;
            return;
        }
        if fake && rand.next(2) == 0 {
            self.sp.landing.crawler_type = 2;
        }
        self.sp.landing.fake_dead = fake;
    }

    /// zombie.ai.states.ZombieFallingState.exit
    pub(crate) fn falling_exit(&mut self) -> Result<(), String> {
        self.sp_clear_variable("bLandAnimFinished")?;
        self.sp.landing.damage.reset();
        Ok(())
    }

    /// zombie.ai.states.FakeDeadZombieState.enter
    pub(crate) fn fake_dead_enter(&mut self, world: &mut ZombieWorld, rd: &SpRead) {
        self.set_fake_dead(&mut world.rand, rd, true);
        self.on_floor = true;
    }

    /// zombie.ai.states.FakeDeadZombieState.execute
    pub(crate) fn fake_dead_execute(&mut self, world: &mut ZombieWorld) -> Result<(), String> {
        if self.is_dead() {
            self.become_corpse(world)?;
        }
        Ok(())
    }

    /// zombie.ai.states.FakeDeadAttackState.enter
    pub(crate) fn fake_dead_attack_enter(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let to = self.sp.vector_to_target;
        self.character
            .set_forward_iso_direction(IsoDirections::from_angle_xy(to.x, to.y))?;
        self.set_fake_dead(&mut world.rand, rd, false);
        let voice = self
            .character
            .descriptor
            .as_ref()
            .map_or("", |d| d.voice_prefix.as_str());
        let attack = format!("{voice}Attack");
        self.land_sound(world, rd, &attack)?;
        self.sp.landing.scared_player = self.sp.target;
        Ok(())
    }

    /// zombie.characters.IsoZombie.isTargetInCone
    fn is_target_in_cone(&self, rd: &SpRead, dist: f32, dot: f32) -> bool {
        if !self.sp.target {
            return false;
        }
        let (m, p) = (&self.character.moving, &rd.world.player);
        let mut to = Vector2::new(p.x - m.x, p.y - m.y);
        let length = to.get_length();
        if length == 0.0 {
            return true;
        }
        if length > dist {
            return false;
        }
        to.normalize();
        let facing = self.character.forward_iso_direction().to_vector();
        to.x * facing.0 + to.y * facing.1 >= dot
    }

    /// zombie.ai.states.FakeDeadAttackState.animEvent
    pub(crate) fn fake_dead_attack_anim_event(
        &mut self,
        rand: &mut RandAbstract<Random>,
        bite: Option<&mut Bite>,
        rd: &SpRead,
        event: &AnimEvent,
    ) -> Result<(), String> {
        let name = event.event_name.as_deref().unwrap_or_default();
        if java::equals_ignore_case(name, "AttackCollisionCheck")
            && !self.is_dead()
            && self.is_target_in_cone(rd, 1.5, 0.9)
        {
            if self.sp.live_player_attack_contacts {
                let m = &self.character.moving;
                self.sp.player_attack_contacts.push(ZombieAttackContact {
                    position: [m.x, m.y, m.z],
                    crawling: self.crawling,
                    inactive: self.inactive,
                    reaction: String::new(),
                    fake_dead: true,
                });
            } else {
                let bite = bite.ok_or(
                    "FakeDeadAttackState.animEvent: AttackCollisionCheck outside an update",
                )?;
                self.bite_player(rand, bite, rd, "")?;
            }
        }
        if java::equals_ignore_case(name, "ActiveAnimFinishing") {
            self.crawling = true;
        }
        Ok(())
    }
}
