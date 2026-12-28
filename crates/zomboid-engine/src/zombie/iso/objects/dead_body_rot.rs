//! zombie.iso.objects.IsoDeadBody.updateBodies for the corpses of people: how they rot, and when one that plays dead wakes;
//! IsoDeadBody.update, for the corpse of an infected player.
//!
//! NOT PORTED: the maggots of updateRotting, in the corpse's container and on the ground.
use super::iso_dead_body::IsoDeadBody;
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// What updateBodies reads of a corpse
#[derive(Clone, Debug)]
pub struct Resting {
    pub place: [f32; 4],
    pub death_time: f32,
    pub stage: i32,
    pub stage_at_death: i32,
    pub was_zombie: bool,
    pub skeleton: bool,
    pub fake_dead: bool,
    pub crawling: bool,
    /// The world's age in hours at which it stands up, above 0
    pub reanimate_time: f32,
}

/// A corpse updateRotting changed, as it is now
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aged {
    pub stage: i32,
    /// `skinTextureIndex` of one that became a skeleton: it has no hair, clothes or items any more
    pub skeleton: Option<i32>,
    pub fake_dead: bool,
    pub crawling: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    Same,
    Aged(Aged),
    /// Older than HoursForCorpseRemoval
    Gone,
}

impl Resting {
    /// None: the corpse of an animal, whose rot is `animals::corpse::update_bodies`
    pub fn of(body: &IsoDeadBody) -> Option<Resting> {
        body.animal.is_none().then(|| Resting {
            place: body.place(),
            death_time: body.death_time,
            stage: body.human_visual.zombie_rot_stage,
            stage_at_death: body.zombie_rot_stage_at_death,
            was_zombie: body.was_zombie,
            skeleton: body.was_skeleton,
            fake_dead: body.fake_dead,
            crawling: body.crawling,
            reanimate_time: body.reanimate_time,
        })
    }

    pub fn square(&self) -> (i32, i32, i32) {
        let [x, y, z, _] = self.place.map(|v| v.floor() as i32);
        (x, y, z)
    }

    /// zombie.iso.objects.IsoDeadBody.update
    pub fn reanimates(&self, world_age: f32) -> bool {
        self.reanimate_time > 0.0 && self.reanimate_time <= world_age
    }

    /// zombie.iso.objects.IsoDeadBody.updateFakeDead, with isFakeDead, getFakeDeadWakeupHours and isPlayerNearby. `player`: where
    /// a player stands who is alive, on foot and can be seen. `disable`: the option ZombieLore.DisableFakeDead. `sees`:
    /// `IsoGridSquare.isCanSee` of the corpse's square.
    pub fn wakes(
        &self,
        world_age: f64,
        player: Option<[f32; 2]>,
        disable: i32,
        sees: impl FnOnce() -> bool,
    ) -> bool {
        if !self.fake_dead || self.skeleton || disable == 3 {
            return false;
        }
        if f64::from(self.death_time + 0.5) > world_age {
            return false;
        }
        let Some([x, y]) = player else {
            return false;
        };
        let (dx, dy) = (x - self.place[0], y - self.place[1]);
        let dist = dx * dx + dy * dy;
        #[allow(clippy::neg_cmp_op_on_partial_ord)] // a NaN distance passes, as in the original
        let near = !(dist < 4.0) && !(dist > 16.0);
        near && sees()
    }

    /// The rest of updateBodies for a corpse that did not wake, with updateRotting. `removal`: the option
    /// HoursForCorpseRemoval, above 0. A corpse that was no zombie stays as it is (RemovePlayerCorpsesOnCorpseRemoval, an
    /// option of servers, is false).
    pub fn rot<R: JavaRandom>(
        &self,
        world_age: f32,
        removal: f32,
        disable: i32,
        rand: &mut RandAbstract<R>,
    ) -> Fate {
        if !self.was_zombie {
            return Fate::Same;
        }
        let per_stage = removal / 3.0;
        // `deathTime > worldAge`: it died now
        let age = world_age - self.death_time.min(world_age);
        let mut fate = Fate::Same;
        let mut skeleton = self.skeleton;
        if !self.skeleton {
            let stages = (age / per_stage) as i32;
            let mut stage = self.stage_at_death + stages;
            if stages < 3 {
                stage = stage.clamp(1, 3);
            }
            let mut now = Aged {
                stage: self.stage,
                skeleton: None,
                fake_dead: self.fake_dead,
                crawling: self.crawling,
            };
            if stage <= 3 && stage != self.stage {
                now.stage = stage;
                if rand.next(100) == 0 && disable == 2 {
                    now.fake_dead = true;
                    if rand.next(5) == 0 {
                        now.crawling = true;
                    }
                }
                fate = Fate::Aged(now);
            } else if stages == 3 && rand.next_bool(7) {
                now.skeleton = Some(rand.next_range(1, 3));
                skeleton = true;
                fate = Fate::Aged(now);
            }
        }
        if age < removal + if skeleton { per_stage } else { 0.0 } {
            fate
        } else {
            Fate::Gone
        }
    }
}

impl IsoDeadBody {
    /// What updateRotting set, but for the emptied container
    pub fn age(&mut self, now: &Aged) {
        let v = &mut self.human_visual;
        v.zombie_rot_stage = now.stage;
        // HumanVisual.getSkinTexture picks the picture by the stage
        if let Some(name) = &mut v.skin_texture_name {
            if let Some(i) = name.rfind("_level") {
                name.truncate(i);
                *name = format!("{name}_level{}", now.stage);
            }
        }
        self.fake_dead = now.fake_dead;
        self.crawling = now.crawling;
        if let Some(skin) = now.skeleton {
            v.beard_model = Some(String::new());
            v.hair_model = Some(String::new());
            v.skin_texture = skin;
            self.was_skeleton = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::Random;

    fn body() -> Resting {
        Resting {
            place: [10.5, 10.5, 0.0, 0.0],
            death_time: 100.0,
            stage: 1,
            stage_at_death: 1,
            was_zombie: true,
            skeleton: false,
            fake_dead: true,
            crawling: false,
            reanimate_time: -1.0,
        }
    }

    #[test]
    fn a_corpse_that_plays_dead_wakes_for_a_player_two_to_four_squares_away() {
        let wakes = |hours, x, sees| body().wakes(hours, Some([x, 10.5]), 1, || sees);
        assert!(wakes(100.5, 13.5, true));
        assert!(!wakes(100.4, 13.5, true), "too soon after its death");
        assert!(!wakes(101.0, 11.5, true), "too near");
        assert!(!wakes(101.0, 15.0, true), "too far");
        assert!(!wakes(101.0, 13.5, false), "not in sight");
        assert!(!body().wakes(101.0, Some([13.5, 10.5]), 3, || true));
    }

    #[test]
    fn a_corpse_rots_a_stage_each_third_of_the_time_it_has() {
        let mut rand = RandAbstract::new(Random::new(1));
        let mut at = |hours: f32| body().rot(100.0 + hours, 216.0, 1, &mut rand);
        assert_eq!(at(10.0), Fate::Same);
        assert!(matches!(at(80.0), Fate::Aged(a) if a.stage == 2));
        assert!(matches!(at(150.0), Fate::Aged(a) if a.stage == 3));
        assert_eq!(at(500.0), Fate::Gone);
    }
}
