//! `IsoDeadBody.updateBodies` and `update` of the resident corpses of people (`dead_body_rot`), and `IsoDeadBody.reanimate` of
//! one that played dead or was an infected player.
//!
//! NOT PORTED: the sound of one that wakes (`ParameterZombieState.State.Reanimate`), its attached items; one that
//! was a player does not go to `reanimated.bin`, nor does the camera follow it. The original looks at every corpse each tick, here
//! each tick only at those that may wake, at the others once a game minute. In the original an animal's corpse makes the
//! people after it in the same list rot at a fourth, not a third, of HoursForCorpseRemoval a stage (it changes the shared
//! variable); that order is not known here.
use super::*;
use zomboid_engine::zombie::inventory::inventory_item::InventoryItem;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::objects::dead_body_rot::Fate;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
use zomboid_scene::sim::GameClock;

#[derive(Default)]
pub(super) struct Waking {
    /// The game minute the corpses rotted last
    minute: i64,
    /// The corpses that woke and wait to become zombies
    awake: Vec<IsoDeadBody>,
}

impl DesktopPlayer {
    /// zombie.iso.objects.IsoDeadBody.updateBodies
    pub(super) fn update_bodies(&mut self, scene: &Scene, hours: f64) {
        let sandbox = self.assets.inventory_sandbox();
        let removal = match sandbox.get("HoursForCorpseRemoval") {
            Some(Value::Double(v)) => *v as f32,
            _ => 0.0,
        };
        let disable = sandbox.get_int("ZombieLore.DisableFakeDead").unwrap_or(1);
        let minute = (hours * 60.0) as i64;
        let rots = std::mem::replace(&mut self.combat.waking.minute, minute) != minute;
        let at = self.collision.position();
        let seen = self.vehicle.is_none() && !self.controller.player.is_dead();
        let player = seen.then_some([at.x, at.y]);
        let Some(world) = self.combat.world.as_mut() else {
            return;
        };
        let mut lights = None;
        let mut asked = Vec::new();
        let awake = &mut self.combat.waking.awake;
        self.combat.eatable.resting(|c| {
            let risen = c.reanimates(hours as f32);
            if !risen && (removal <= 0.0 || !rots && !c.fake_dead) {
                return true;
            }
            let square = c.square();
            let sees = || {
                let lights = lights.get_or_insert_with(crate::session_ui::square_vis);
                let vis = |f: &mut _| -> bool {
                    let f: &mut zomboid_engine::zombie::lua::exposed_methods::SquareVis = f;
                    f(square.0, square.1, square.2) & 2 != 0
                };
                lights.as_mut().is_some_and(vis)
            };
            let place = c.place;
            let gone = WorldRequest::RemoveCorpse { at: square, place };
            if risen || c.wakes(hours, player, disable, sees) {
                let key = (square.0.div_euclid(8), square.1.div_euclid(8));
                let body = scene.corpses(key).find(|b| b.place() == place);
                awake.extend(body.cloned());
                asked.push(gone);
                return false;
            }
            if !rots {
                return true;
            }
            match c.rot(hours as f32, removal, disable, &mut world.rand) {
                Fate::Same => true,
                Fate::Gone => {
                    asked.push(gone);
                    false
                }
                Fate::Aged(now) => {
                    c.stage = now.stage;
                    c.fake_dead = now.fake_dead;
                    c.crawling = now.crawling;
                    c.skeleton |= now.skeleton.is_some();
                    let at = square;
                    asked.push(WorldRequest::AgeCorpse { at, place, now });
                    true
                }
            }
        });
        if !asked.is_empty() {
            crate::session_ui::push_world_requests(asked);
        }
    }

    /// The slots of the zombies that were corpses until now
    pub(crate) fn wake_corpses(
        &mut self,
        scene: &Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
    ) -> Result<Vec<usize>, String> {
        let grabbed = self.grab_corpse(scene, zombies, clock);
        if self.combat.waking.awake.is_empty() {
            return Ok(grabbed.into_iter().collect());
        }
        self.sync_combat_world(scene, false);
        let hours = Self::inventory_clock(clock).get_world_age_hours();
        let mut slots: Vec<usize> = grabbed.into_iter().collect();
        for body in std::mem::take(&mut self.combat.waking.awake) {
            let at = body.place();
            let mut still = body.clone();
            let actor = self.reanimate(scene, zombies, body, hours);
            match actor.and_then(|a| self.insert_population_actor(zombies, a)) {
                Ok(slot) => slots.push(slot),
                Err(e) => {
                    log::warn!("the corpse at {at:?} did not wake: {e}");
                    // it goes back, with what it carries
                    (still.fake_dead, still.reanimate_time) = (false, -1.0);
                    let at = [at[0], at[1], at[2]].map(|v| v.floor() as i32);
                    crate::session_ui::push_world_requests(vec![WorldRequest::AddCorpse {
                        at: (at[0], at[1], at[2]),
                        body: Box::new(still),
                    }]);
                }
            }
        }
        Ok(slots)
    }

    /// zombie.iso.objects.IsoDeadBody.reanimate
    pub(super) fn reanimate(
        &mut self,
        scene: &Scene,
        zombies: &[Zombie],
        mut body: IsoDeadBody,
        hours: f64,
    ) -> Result<IsoZombie, String> {
        let [x, y, z, angle] = body.place();
        let at = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let dir = IsoDirections::from_index(body.moving.dir);
        let look = (Some(body.female), None);
        let mut actor = self.story_actor(scene, zombies, at, dir, look, hours)?;
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        let outfits = self.combat.outfits.as_mut().ok_or("no outfits")?;
        actor.character.human_visual = body.human_visual.clone();
        // a survivor's skin becomes a zombie's
        let days = (hours / 24.0) as i32;
        crate::desktop_zombies::initialize_body_skin(&mut actor, world, days);
        // the clothes it still has on; the rest of what it carries is there when it dies again
        let mut container = body.container.take().unwrap_or_default();
        let mut worn = Vec::new();
        for (location, i) in &body.worn_items {
            let i = usize::try_from(*i).unwrap_or(usize::MAX);
            let visual = container.items.get(i).and_then(|i| i.visual.as_ref());
            if let Some(g) = visual.and_then(|v| outfits.garment_of(v, location)) {
                worn.push((i, g));
            }
        }
        let carried = |(i, item): (usize, InventoryItem)| {
            let on = worn.iter().any(|(w, _)| *w == i);
            (!on).then_some(item)
        };
        let items = std::mem::take(&mut container.items).into_iter();
        actor.sp.items_to_spawn_at_death = items.enumerate().filter_map(carried).collect();
        actor.sp.explored = container.explored || !body.fake_dead;
        if let Some(o) = actor.sp.live_outfit.as_mut() {
            o.persistent_id = body.persistent_outfit_id;
            o.name = body.outfit.unwrap_or_default();
            o.garments = worn.into_iter().map(|(_, g)| g).collect();
        }
        actor.place(x, y, z);
        let forward = [angle.cos(), angle.sin()];
        actor
            .character
            .set_forward_direction(forward[0], forward[1])?;
        actor
            .sp
            .anim_player
            .get_or_insert_with(Default::default)
            .set_target_and_current_direction(forward[0], forward[1]);
        actor.on_floor = true;
        actor.crawling = body.crawling;
        actor.sp.can_walk = !body.crawling;
        actor.walk_variant = "ZombieWalk".into();
        actor.do_zombie_stats(world)?;
        actor.sp.fall_on_front = body.fall_on_front;
        let toughness = self.assets.inventory_sandbox();
        let base = match toughness.get_int("ZombieLore.Toughness") {
            Some(1) => Some(3.5),
            Some(2) => Some(1.8),
            Some(3) => Some(0.5),
            _ => None,
        };
        if let Some(base) = base {
            actor.character.health = base + world.rand.next_float(0.0, 0.3);
        }
        actor.sp.reanimate = body.crawling;
        actor.sp.reanimate_timer = 0.0;
        Ok(actor)
    }
}
