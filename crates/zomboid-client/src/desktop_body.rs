//! What the player's body (`live_body`) reads of the world around it, each step, on the game's clock.
use super::DesktopPlayer;
use std::rc::Rc;
use zomboid_engine::zombie::characters::iso_zombie::ZombieState;
use zomboid_engine::zombie::characters::live_body::BodyFacts;
use zomboid_engine::zombie::characters::player_controller::PlayerFrameTime;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::sandbox_options::Value;
use zomboid_scene::scene::Scene;
use zomboid_scene::sim::{GameClock, Zombie};

/// What this module keeps between steps.
#[derive(Default)]
pub(super) struct DesktopBody {
    /// `getHoursSurvived()` at the last step of the body; None before the first
    hours: Option<f64>,
    /// `IsoPlayer.lastSpotted`, the zombies of it by index, and `clearSpottedTimer`
    last_spotted: std::collections::HashSet<usize>,
    clear_spotted_timer: i32,
}

/// GameTime.getMultiplier of an update that moved the survived hours by `hours`: the inverse of
/// `GameTime.update`'s `1 / minutesPerDay / 60 * getMultiplier() / 2`.
fn owed_multiplier(hours: f64, minutes_per_day: f32) -> f32 {
    (hours * f64::from(minutes_per_day) * 60.0 * 2.0) as f32
}

impl DesktopPlayer {
    /// The noise of the sneeze or cough that began in the last step (BodyDamage.TriggerSneezeCough) and its voice
    /// (IsoGameCharacter.DoSneezeText). NOT PORTED: the words over the head and the animation (`Ext`).
    pub(super) fn sneeze(&mut self) {
        let Some(sneeze) = self.controller.live_body().take_sneeze() else {
            return;
        };
        let p = &self.controller.player;
        if let (false, Some(world)) = (sneeze.muffled, self.combat.world.as_ref()) {
            let m = &p.base.moving;
            let at = [m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32];
            self.combat.sounds.add_player_sound(
                1,
                at,
                sneeze.radius,
                sneeze.volume,
                world.lore.hearing,
            );
        }
        let voice = match p.body_damage.sneeze_cough_active {
            1 => "SneezeHeavy",
            2 => "Cough",
            3 => "SneezeLight",
            4 => "MuffledCough",
            _ => return,
        };
        let descriptor = p.base.descriptor.as_ref();
        let prefix = descriptor.map_or("", |d| d.voice_prefix.as_str());
        crate::sound::with_player(|s, a| s.player_voice_sound(a, prefix, voice));
    }

    /// The world around the body for this step. The clock is the session's, which goes on at its own pace: the step takes
    /// all the time that passed since the last one, and None when none did. Without a session a step lasts `time`.
    /// NOT PORTED: the sounds that stress but a thump's (a falling tree, a car that hits something), puddles and mud.
    pub(super) fn body_facts(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        time: PlayerFrameTime,
        zombies: &[Zombie],
    ) -> Option<BodyFacts> {
        let minutes_per_day = 30.0 / time.delta_minutes_per_day;
        let mut toxic_air = false;
        let (climate, multiplier) = match crate::session_ui::world_time() {
            Some((_, t)) => {
                toxic_air = t.toxic_air;
                let last = self.body.hours.replace(t.hours_survived);
                let passed = t.hours_survived - last.unwrap_or(t.hours_survived);
                self.combat.hours_survived = t.hours_survived;
                (t.climate, owed_multiplier(passed, minutes_per_day))
            }
            None => {
                self.combat.hours_survived +=
                    f64::from(1.0 / minutes_per_day / 60.0 * time.multiplier / 2.0);
                let own = self.combat.climate.as_ref();
                let climate = own.map(|c| c.manager.clone()).unwrap_or_default();
                (Rc::new(climate), time.multiplier)
            }
        };
        if multiplier <= 0.0 {
            return None;
        }
        self.update_los(scene, zombies);
        let game_time = GameTime {
            minutes_per_day,
            fps_multiplier: multiplier / 0.8,
            ..Self::inventory_clock(clock)
        };
        let sandbox = self.assets.inventory_sandbox();
        let mut facts = BodyFacts::outdoors(game_time, 1.0 / time.real_seconds, climate);
        facts.hours_survived = self.combat.hours_survived;
        facts.hydro_power_on = self.combat.power_grid;
        facts.in_toxic_building = toxic_air;
        let p = &self.controller.player;
        let at = p.current_square?;
        facts.stress_from_sounds = self.combat.sounds.stress_from_sounds(at.0, at.1);
        facts.square = scene.body_square(at);
        facts.room_size = scene.room_area(at).map_or(-1, |a| a as i32);
        facts.in_building = scene.building_at(at).is_some();
        facts.in_trees = scene.player_terrain(at).is_some_and(|t| t.in_trees);
        let health_impact = matches!(
            sandbox.get("ZombieHealthImpact"),
            Some(Value::Boolean(true))
        );
        let squares = health_impact.then(|| {
            let live = zombies
                .iter()
                .filter(|z| !z.population_inactive && !z.combat_dead);
            live.map(|z| (z.x.floor() as i32, z.y.floor() as i32, z.z))
                .collect::<Vec<_>>()
        });
        facts.corpse_count = scene.corpse_count(at, squares.as_deref());
        Some(facts)
    }

    /// zombie.characters.IsoPlayer.updateLOS: the zombies in sight, near and new, that panic and calm the player, over
    /// the square visibility the scene drew last. NOT PORTED: the head square of a lying zombie, the darkness
    /// `TestIfSeen` weighs, the jump scare's sound and the return to normal speed.
    fn update_los(&mut self, scene: &Scene, zombies: &[Zombie]) {
        let p = &mut self.controller.player;
        let Some(at) = p.current_square else {
            return;
        };
        let range = crate::desktop_sight::detection_range(p);
        let (x, y) = (p.base.moving.x, p.base.moving.y);
        let vis = crate::session_ui::square_vis();
        let own_room = scene.room_at(at);
        let (mut visible, mut very_close, mut spotted) = (0, 0, Vec::new());
        // musicZombiesTargetingNearbyNotMoving and ...Moving
        let mut targeting = [0, 0];
        for (id, z) in zombies.iter().enumerate() {
            if z.population_inactive || z.combat_dead {
                continue;
            }
            let sq = (z.x.floor() as i32, z.y.floor() as i32, z.z);
            let bits = vis.as_ref().map_or(0, |f| f(sq.0, sq.1, sq.2));
            let dist = (z.x - x).hypot(z.y - y);
            let sees = bits & 2 != 0 || (bits & 4 != 0 && dist < range);
            if p.asleep || !sees {
                continue;
            }
            if z.z >= at.2 - 1 && dist < 7.0 && scene.room_at(sq) == own_room {
                visible += 1;
            }
            if dist < 3.0 {
                very_close += 1;
            }
            spotted.push(id);
            let actor = self.combat.actors.get(id).and_then(Option::as_ref);
            if let Some(a) = actor.filter(|a| a.sp.target && dist < 10.0) {
                let moving = matches!(
                    a.current_state,
                    Some(ZombieState::WalkToward | ZombieState::Lunge | ZombieState::PathFind)
                );
                targeting[usize::from(moving)] += 1;
            }
            let max_dist = if visible > 4 { 7.0 } else { 4.0 };
            if dist < max_dist && z.z == at.2 && !self.body.last_spotted.contains(&id) {
                visible += 2;
            }
        }
        p.stats.num_visible_zombies = visible;
        [
            p.stats.music_zombies_targeting_nearby_not_moving,
            p.stats.music_zombies_targeting_nearby_moving,
        ] = targeting;
        p.stats.last_very_close_zombies = very_close;
        // IsoZombie.postUpdateInternal: those after this player
        let actors = self.combat.actors.iter().flatten();
        p.stats.last_num_chasing_zombies = actors.filter(|a| a.sp.target).count() as i32;
        let none = spotted.is_empty();
        self.body.last_spotted.extend(spotted);
        if self.body.clear_spotted_timer <= 0 && none {
            self.body.last_spotted.clear();
            self.body.clear_spotted_timer = 1000;
        } else {
            self.body.clear_spotted_timer -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::owed_multiplier;
    use zomboid_engine::zombie::game_time::GameTime;

    /// A step owes what the session's `GameTime.update` added to the survived hours.
    #[test]
    fn owed_multiplier_undoes_the_clock() {
        let g = GameTime {
            multiplier: 40.0,
            minutes_per_day: 60.0,
            ..Default::default()
        };
        let hours = 1.0 / g.minutes_per_day / 60.0 * g.get_multiplier() / 2.0;
        let owed = owed_multiplier(f64::from(hours), 60.0);
        assert!((owed / g.get_multiplier() - 1.0).abs() < 1e-6, "{owed}");
    }
}
