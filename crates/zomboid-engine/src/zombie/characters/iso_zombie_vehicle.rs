//! A vehicle that hits the single-player zombie: the zombie's side of `BaseVehicle.hitCharacter`
//! (`IsoZombie.onHitByVehicle` and what it reaches). The vehicle's side is `lua/vehicles/pedestrians.rs`.
//!
//! NOT PORTED: the driver's kill count, a driver with a long blade in hand
//! (`isKilledBySlicingWeapon`). The splats and the giblets are only their random draws, as in `iso_zombie_kill`.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_kill::make_giblets;
use super::iso_zombie_sp::SpRead;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::vector2::Vector2;

/// What BaseVehicle.hitCharacter gives onHitByVehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleHit {
    /// The impact's speed; None: the vehicle touches the zombie without a hit (`hitCharacter` returned at once)
    pub speed: Option<f32>,
    pub dir: Vector2,
    /// `impactPosOnVehicle`
    pub at: Vector2,
    /// `!vehicle.isPersistentContact(zombie)`
    pub first_impact: bool,
    /// The vehicle has a driver, whom the zombie then targets
    pub driver: bool,
}

/// zombie.characters.IsoGameCharacter.isImpactFromBehind
fn is_impact_from_behind(forward: (f32, f32), dir: Vector2) -> bool {
    let len_sq = dir.x * dir.x + dir.y * dir.y;
    if len_sq < 1.0e-7 {
        return false;
    }
    // the original's `>= 0.999F && <= 0.999F`
    #[allow(clippy::float_cmp)]
    if len_sq == 0.999 {
        return forward.0 * dir.x + forward.1 * dir.y >= 0.5;
    }
    let len = f64::from(len_sq).sqrt() as f32;
    forward.0 * (dir.x / len) + forward.1 * (dir.y / len) >= 0.5
}

/// zombie.characters.IsoGameCharacter.calculateDamageFromVehicleImpact
fn damage_from_impact(speed: f32) -> f32 {
    let alpha = (speed - 2.0) / 18.0;
    if alpha < 0.0 {
        0.0
    } else {
        10.0 * pz_math::lerp_func_ease_out_quad(alpha)
    }
}

/// zombie.characters.IsoGameCharacter.calculateDamageFromVehicleRunOver
fn damage_from_run_over(speed: f32) -> f32 {
    let alpha = (speed - 0.2) / 9.8;
    if alpha < 0.0 {
        0.0
    } else {
        0.5 * pz_math::lerp_func_ease_out_quad(alpha)
    }
}

impl IsoZombie {
    /// The zombies' half of zombie.iso.BentFences.collapse: `trip` for those that stood before the fence
    pub fn fall_from_fence(&mut self, [x, y]: [f32; 2], trip: bool) {
        // zombie.characters.IsoGameCharacter.isObjectBehind
        let mut to = Vector2::new(self.character.moving.x - x, self.character.moving.y - y);
        let mut dir = self.character.forward_direction;
        to.normalize();
        dir.normalize();
        let behind = to.x * dir.x + to.y * dir.y > 0.6;
        if trip && behind {
            return;
        }
        self.on_floor = true;
        self.sp.fall_on_front = trip || behind;
        self.sp.hit_reaction = "Floor".into();
    }

    /// zombie.characters.IsoGameCharacter.determineHitDirEnum
    fn determine_hit_dir_enum(&self, hit_dir: Vector2) -> &'static str {
        let look = self.look_vector();
        let mut dir = hit_dir;
        dir.normalize();
        let dot = dir.x * look.x + dir.y * look.y;
        if dot < -0.5 {
            "FRONT"
        } else if dot > 0.5 {
            "BEHIND"
        } else if dir.x * look.y - dir.y * look.x > 0.0 {
            "RIGHT"
        } else {
            "LEFT"
        }
    }

    /// zombie.characters.IsoZombie.isGettingUp
    pub fn is_getting_up(&self) -> bool {
        self.current_state == Some(ZombieState::GetUp)
    }

    /// zombie.characters.IsoGameCharacter.isUnderVehicle
    pub(crate) fn is_under_vehicle(&self, rd: &SpRead) -> bool {
        rd.world.vehicles.iter().any(|v| {
            let z = self.character.moving.z - v.z;
            (-0.5..=0.3).contains(&z) && v.touches(self.sp.next_x, self.sp.next_y, 0.3)
        })
    }

    /// The `vehicle4testCollision` part of zombie.characters.IsoZombie.updateInternal
    pub(crate) fn update_vehicle_collision(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        self.update_ragdoll_vehicle_collision();
        let hit = self.sp.vehicle_hit.take();
        if let Some(VehicleHit {
            speed: Some(speed), ..
        }) = hit
        {
            self.on_hit_by_vehicle(world, rd, speed, hit.as_ref().ok_or("no hit")?)?;
        }
        self.sp.vehicle_collision = hit.is_some();
        Ok(())
    }

    /// zombie.characters.IsoZombie.onHitByVehicle, IsoGameCharacter.onHitByVehicle
    fn on_hit_by_vehicle(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        speed: f32,
        hit: &VehicleHit,
    ) -> Result<(), String> {
        if (self.is_prone() || self.is_getting_up())
            && self.is_fake_dead(world.lore.disable_fake_dead, rd)
        {
            self.set_fake_dead(&mut world.rand, rd, false);
        }
        // IsoZombie.onHitByVehicleDriver
        if hit.driver {
            self.sp.target = true;
        }
        // shouldBePushedBackByVehicleHit
        if !self.is_prone() && !self.is_getting_up() && !self.is_ragdoll_simulation_active(rd) {
            // PZMath.isNullOrZero
            if hit.at.x != 0.0 || hit.at.y != 0.0 {
                self.slide_away_to_collision_pos(hit.at.x, hit.at.y, false);
            }
            self.slide_away_from_walls(rd, 0.25, false)?;
        }
        let f = self.character.forward_direction;
        self.sp.hit_dir = hit.dir;
        self.sp.hit_dir_enum = self.determine_hit_dir_enum(hit.dir);
        self.sp.hit_from_behind = is_impact_from_behind((f.x, f.y), hit.dir);
        self.sp.hit_force = speed * 0.15;
        self.sp.vehicle_collision = true;
        self.on_hit_by_vehicle_apply_damage(world, rd, speed, hit)?;
        if !self.is_prone() && !self.is_getting_up() {
            self.post_hit_by_vehicle_update_stance(world, speed);
        } else {
            self.sp.hit_reaction = "Floor".into();
        }
        Ok(())
    }

    /// zombie.characters.IsoGameCharacter.onHitByVehicleApplyDamage
    fn on_hit_by_vehicle_apply_damage(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        speed: f32,
        hit: &VehicleHit,
    ) -> Result<(), String> {
        if self.is_dead() {
            return Ok(());
        }
        let crushed = self.is_prone();
        let from_impact = if crushed {
            damage_from_run_over(speed)
        } else {
            damage_from_impact(speed)
        };
        let damage = if crushed && !hit.first_impact {
            from_impact * 0.2 * world.multiplier
        } else if hit.first_impact {
            from_impact
        } else {
            0.0
        };
        if pz_math::equal_default(damage, 0.0) {
            return Ok(());
        }
        // applyDamageFromVehicleHit
        if damage > 0.05 {
            self.add_blood_from_vehicle_impact(world, rd, speed)?;
        }
        self.character.health -= damage;
        if self.character.health < 0.0 {
            self.character.health = 0.0;
        }
        if self.is_dead() {
            // `attackedBy != null`: onHitByVehicleDriver has set the driver
            self.sp.counted_kill = hit.driver;
            self.kill(world, rd, None)?;
        }
        Ok(())
    }

    /// zombie.characters.IsoZombie.addBloodFromVehicleImpact
    fn add_blood_from_vehicle_impact(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        speed: f32,
    ) -> Result<(), String> {
        if world.rand.next(10) as f32 > speed {
            return Ok(());
        }
        let level = rd.world.blood_level;
        if level <= 1 {
            return Ok(());
        }
        let mut spn = world.rand.next_range(4, 10);
        if spn < 1 {
            spn = 1;
        }
        match level {
            2 => spn /= 2,
            4 => spn *= 2,
            5 => spn *= 5,
            _ => {}
        }
        for _ in 0..spn {
            self.splat_blood(world, rd, 2, 0.3)?;
        }
        self.splat_blood_floor_big(world);
        self.play_blood_splatter_sound(world, rd)?;
        let m = &self.character.moving;
        let at = [m.x, m.y, m.z + 0.6];
        let hit = self.sp.hit_dir;
        let thrown = |by: f32| [hit.x * by, hit.y * by];
        make_giblets(world, at, thrown(1.5));
        let (rand, rand2, repeat) = match level {
            2 => (5, 2, 1),
            4 => (2, 0, 3),
            5 => (0, 0, 10),
            _ => (3, 0, 1),
        };
        for _ in 0..repeat {
            // the last one is the eye
            for (chance, by) in [
                (rand, 1.5),
                (rand, 1.8),
                (rand, 1.9),
                (rand2, 3.9),
                (rand2, 3.8),
                (6, 0.8),
            ] {
                if world.rand.next(chance) == 0 {
                    make_giblets(world, at, thrown(by));
                }
            }
        }
        Ok(())
    }

    /// zombie.characters.IsoZombie.postHitByVehicleUpdateStance (speed, true) of a zombie on its feet
    fn post_hit_by_vehicle_update_stance(&mut self, world: &mut ZombieWorld, speed: f32) {
        use pz_math::{clamp, lerp, lerp_func_ease_in_quad, lerp_func_ease_out_quad};
        // `alpha > 1.0F || Rand.Next(100) <= rand`
        let mut roll = |alpha: f32, of_100: i32| alpha > 1.0 || world.rand.next(100) <= of_100;
        let mut unbalanced = self.sp.unbalanced_level;
        let alpha = clamp(unbalanced, 0.0, 1.0);
        let to_stagger = lerp(2.0, 0.1, alpha);
        let (to_knock, max_knock) = (lerp(5.0, 0.1, alpha), lerp(25.0, 15.0, alpha));
        let to_crawl = if self.is_prone() { 6.75f32 } else { 2.0 };
        if !self.sp.stagger_back {
            if speed > to_stagger {
                self.sp.stagger_back = true;
            } else {
                let a = speed / to_stagger;
                if roll(a, (lerp_func_ease_out_quad(a) * 100.0) as i32) {
                    self.sp.stagger_back = true;
                }
            }
        }
        if self.sp.stagger_back {
            unbalanced = lerp(unbalanced, 1.0, 0.35 * world.multiplier);
            unbalanced = clamp(unbalanced, 0.35, 1.0);
        }
        if !self.sp.knocked_down && speed > to_knock {
            let by = lerp(1.0, 10.0, unbalanced);
            let a = by * (speed - to_knock) / (max_knock - to_knock);
            if roll(a, (lerp_func_ease_in_quad(a) * 100.0) as i32) {
                self.sp.knocked_down = true;
            }
        }
        if !self.sp.become_crawler && self.sp.knocked_down && speed > to_crawl {
            let a = (speed - to_crawl) / (20.5 - to_crawl);
            if roll(a, (lerp_func_ease_out_quad(a) * 100.0) as i32) {
                self.sp.become_crawler = true;
            }
        }
        self.sp.unbalanced_level = unbalanced;
    }

    /// The end of zombie.characters.IsoZombie.postUpdateInternal: the zombie finds its balance again
    pub(crate) fn regain_balance(&mut self, multiplier: f32) {
        if self.sp.unbalanced_level > 0.0 {
            let alpha = pz_math::lerp_func_ease_out_quad(0.5 * multiplier);
            let v = pz_math::lerp(self.sp.unbalanced_level, 0.0, alpha);
            self.sp.unbalanced_level = pz_math::clamp(v, 0.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ends of the original's two curves (IsoGameCharacter 12823, 12832).
    #[test]
    fn the_damage_grows_with_the_square_of_the_speed() {
        assert_eq!(damage_from_impact(1.9), 0.0);
        assert_eq!(damage_from_impact(11.0), 2.5);
        assert_eq!(damage_from_impact(20.0), 10.0);
        assert_eq!(damage_from_run_over(0.1), 0.0);
        assert_eq!(damage_from_run_over(10.0), 0.5);
    }

    #[test]
    fn a_push_along_the_look_comes_from_behind() {
        assert!(is_impact_from_behind((1.0, 0.0), Vector2::new(3.0, 0.5)));
        assert!(!is_impact_from_behind((1.0, 0.0), Vector2::new(-3.0, 0.5)));
        assert!(!is_impact_from_behind((1.0, 0.0), Vector2::new(0.0, 0.0)));
    }
}
