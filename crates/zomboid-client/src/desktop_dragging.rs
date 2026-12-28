//! The player and the corpse it drags: IsoDeadBody.Grappled makes the corpse a zombie again only to be dragged, and each
//! tick one side is told what the other did (`grapple::Grapple`).
//!
//! NOT PORTED: the attached items; a corpse in the save while it is held
//! comes back as a zombie that only stands (the original saves it so too).
use super::*;
use zomboid_engine::zombie::characters::grapple::{Dragged, Party, Throw};
use zomboid_engine::zombie::characters::iso_zombie_sp::SpRead;
use zomboid_engine::zombie::characters::iso_zombie_thump::ThumpTarget;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_engine::zombie::lua::exposed_doors::{ThrowTo, WorldRequest};
use zomboid_scene::sim::{GameClock, TICK_HZ};

#[derive(Default)]
pub(super) struct Dragging {
    /// The corpse a script asked to pick up: its `place` and the shared grapple type
    asked: Option<([f32; 4], String)>,
    /// The same of a corpse that was an item
    item: Option<(IsoDeadBody, String)>,
    /// The slot of the zombie that is the held corpse
    slot: Option<usize>,
    /// The interact key went down (since the last tick; while a corpse was dragged)
    key: [bool; 2],
    /// CharacterInputComponent's key of the throw
    throw: zomboid_engine::zombie::characters::player_context::ContextKey,
}

impl DesktopPlayer {
    /// IsoGameCharacter.pickUpCorpse; the corpse stands up with those that wake
    pub(crate) fn ask_corpse(&mut self, place: [f32; 4], kind: String) {
        self.combat.dragging.asked = Some((place, kind));
    }

    /// IsoGameCharacter.pickUpCorpseItem, its body made
    pub(crate) fn ask_corpse_item(&mut self, body: IsoDeadBody, kind: String) {
        self.combat.dragging.item = Some((body, kind));
    }

    /// IsoGameCharacter.throwGrappledTargetOutWindow, throwGrappledOverFence and throwGrappledIntoInventory, once their
    /// tests passed
    pub(crate) fn throw_corpse(&mut self, scene: &Scene, to: ThrowTo) -> Result<(), String> {
        let g = self.controller.grapple();
        let Some(slot) = self.combat.dragging.slot.filter(|_| g.grappling) else {
            return Ok(());
        };
        self.sync_combat_world(scene, false);
        let p = self.collision.position();
        let start = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        let st = scene.state.as_ref().ok_or("no scene for the corpse")?;
        let world = self.combat.world.as_ref().and_then(|w| w.sp.as_ref());
        let world = world.ok_or("no combat world")?;
        let actor = self.combat.actors.get_mut(slot).and_then(Option::as_mut);
        let actor = actor.ok_or("the held corpse is gone")?;
        let mut slide = None;
        let (forward, how) = match to {
            ThrowTo::Fence(d) => {
                actor.throw_over_fence(start, d);
                let back = d.rot180();
                ([back.dx() as f32, back.dy() as f32], Throw::OverFence)
            }
            ThrowTo::Window { at, index, north } => {
                let (x, y, z) = at;
                let window = ThumpTarget { x, y, z, index };
                actor.throw_out_window(&SpRead::new(st, world), window, north)?;
                // slideCharacterToWindowOpening, one step
                let step = |from: f32, to: f32| from + (to - from).clamp(-0.05, 0.05);
                let away = if north {
                    slide = Some([step(p.x, x as f32 + 0.5), p.y]);
                    [0.0, if (y as f32) < p.y { 1.0 } else { -1.0 }]
                } else {
                    slide = Some([p.x, step(p.y, y as f32 + 0.5)]);
                    [if (x as f32) < p.x { 1.0 } else { -1.0 }, 0.0]
                };
                (away, Throw::OutWindow)
            }
            ThrowTo::Container { at } => {
                actor.throw_into_container(at);
                let sign = match self.controller.player.animating_backwards {
                    true => -1.0,
                    false => 1.0,
                };
                let toward = [(at[0] - p.x) * sign, (at[1] - p.y) * sign];
                (toward, Throw::IntoContainer)
            }
        };
        if let Some(at) = slide {
            self.collision.put(scene, at);
        }
        let forward = zomboid_engine::zombie::iso::vector2::Vector2::new(forward[0], forward[1]);
        self.controller.throw_corpse(forward, how)
    }

    /// zombie.characters.IsoPlayer.updateUseKey and updateInternal2: the interact key throws the held corpse over the
    /// fence or out of the window there; else, once up again, it lets go. `true`: the key is the corpse's
    pub(crate) fn corpse_key(&mut self, scene: &Scene, down: bool) -> bool {
        let g = self.controller.grapple();
        let free = g.is_dragging_corpse() && !g.picking_up_body && !g.putting_down_body;
        if free && (down || self.combat.dragging.throw.press_context) {
            let p = self.collision.position();
            let f = self.controller.player.base.forward_direction;
            let facing = IsoDirections::from_angle_xy(f.x, f.y);
            let mut to = None;
            let key = &mut self.combat.dragging.throw;
            key.update(down, 1.0 / TICK_HZ, true, true, |seconds| {
                to = scene.corpse_throw_context(p, facing, seconds);
                to.is_some()
            });
            if let Some(Err(e)) = to.map(|to| self.throw_corpse(scene, to)) {
                log::error!("the corpse was not thrown: {e}");
            }
        } else {
            self.combat.dragging.throw.clear();
        }
        let g = self.controller.grapple();
        let (held, free) = (g.grappling, g.is_dragging_corpse() && !g.picking_up_body);
        let [was, asks] = self.combat.dragging.key;
        let asks = held && (asks || free && down && !was);
        let lets_go = asks && !down;
        if lets_go {
            self.controller.let_go_of_corpse();
        }
        self.combat.dragging.key = [down, asks && !lets_go];
        held
    }

    /// zombie.iso.objects.IsoDeadBody.Grappled of the corpse asked for: the slot of the zombie it became
    pub(super) fn grab_corpse(
        &mut self,
        scene: &Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
    ) -> Option<usize> {
        if let Some((body, kind)) = self.combat.dragging.item.take() {
            let place = body.place();
            let at = [place[0], place[1], place[2]].map(|v| v.floor() as i32);
            let at = (at[0], at[1], at[2]);
            let kept = Box::new(body.clone());
            let slot = self.hold_corpse(scene, zombies, body, clock, &kind);
            if let Some(a) = slot.and_then(|i| self.combat.actors[i].as_mut()) {
                // isVisible of tryAddCorpseToWorld, until the animation shows it
                a.sp.thrown.hidden = true;
            }
            if slot.is_none() {
                // it lies there, as the original leaves it
                let back = WorldRequest::AddCorpse { at, body: kept };
                crate::session_ui::push_world_requests(vec![back]);
            }
            return slot;
        }
        let (place, kind) = self.combat.dragging.asked.take()?;
        let [x, y] = [place[0], place[1]].map(|v| (v.floor() as i32).div_euclid(8));
        let body = scene.corpses((x, y)).find(|b| b.place() == place).cloned();
        let Some(body) = body.filter(|b| !b.fake_dead) else {
            log::warn!("no corpse at {place:?} to pick up");
            return None;
        };
        let slot = self.hold_corpse(scene, zombies, body, clock, &kind)?;
        self.combat.eatable.resting(|c| c.place != place);
        let at = [place[0], place[1], place[2]].map(|v| v.floor() as i32);
        let at = (at[0], at[1], at[2]);
        crate::session_ui::push_world_requests(vec![WorldRequest::RemoveCorpse { at, place }]);
        Some(slot)
    }

    /// The corpse stands as a zombie in the player's hands
    fn hold_corpse(
        &mut self,
        scene: &Scene,
        zombies: &mut Vec<Zombie>,
        body: IsoDeadBody,
        clock: Option<&GameClock>,
        kind: &str,
    ) -> Option<usize> {
        if !self.controller.can_grapple_corpse() {
            self.controller.grapple_mut().reject();
            return None;
        }
        self.sync_combat_world(scene, false);
        let hours = Self::inventory_clock(clock).get_world_age_hours();
        let slot = (self.stand_to_be_dragged(scene, zombies, body, hours, kind))
            .and_then(|(a, party)| Ok((self.insert_population_actor(zombies, a)?, party)));
        let (slot, party) = match slot {
            Ok(made) => made,
            Err(e) => {
                log::warn!("the corpse was not picked up: {e}");
                return None;
            }
        };
        self.controller.grapple_corpse(party, kind);
        self.combat.dragging.slot = Some(slot);
        Some(slot)
    }

    /// IsoDeadBody.reanimateZombieForGrapple, then BaseGrappleable.Grappled of the zombie
    fn stand_to_be_dragged(
        &mut self,
        scene: &Scene,
        zombies: &[Zombie],
        body: IsoDeadBody,
        hours: f64,
        kind: &str,
    ) -> Result<(IsoZombie, Party), String> {
        let skeleton = body.was_skeleton;
        let mut actor = self.reanimate(scene, zombies, body, hours)?;
        actor.sp.landing.fake_dead = false;
        actor.sp.reanimate = false;
        actor.crawling = false;
        actor.sp.can_walk = true;
        actor.on_floor = true;
        let m = &actor.character.moving;
        let own = Party {
            position: [m.x, m.y, m.z],
            forward: actor.character.forward_direction,
            on_floor: true,
            fall_on_front: actor.sp.fall_on_front,
            skeleton,
            ..Party::default()
        };
        let mut dragged = Box::<Dragged>::default();
        dragged.grapple.own = own.clone();
        let by = "zombie.characters.IsoPlayer_0";
        dragged.grapple.grappled(by, kind);
        actor.sp.dragged = Some(dragged);
        Ok((actor, own))
    }

    /// Before the player's tick: where the held corpse is now
    pub(crate) fn look_at_dragged(&mut self) {
        let Some(slot) = self.combat.dragging.slot else {
            return;
        };
        let actor = self.combat.actors.get(slot).and_then(Option::as_ref);
        let held = actor.filter(|a| !a.sp.died_body && !a.sp.population_virtualization_pending);
        let grapple = self.controller.grapple_mut();
        match held.and_then(|a| a.sp.dragged.as_ref()) {
            Some(d) if d.grapple.being_grappled => grapple.other = d.grapple.own.clone(),
            _ => {
                grapple.let_go_of_grappled("GrappledDied");
                grapple.let_go = None;
                self.combat.dragging.slot = None;
            }
        }
    }

    /// After the player's tick: what its animation did to the held corpse
    pub(crate) fn lead_dragged(&mut self) -> Result<(), String> {
        let Some(slot) = self.combat.dragging.slot else {
            return Ok(());
        };
        let grapple = self.controller.grapple_mut();
        let sets = std::mem::take(&mut grapple.target_sets);
        let let_go = grapple.let_go.take();
        let Some(actor) = self.combat.actors.get_mut(slot).and_then(Option::as_mut) else {
            return Ok(());
        };
        for (name, value) in sets {
            actor.sp_set_string(&name, &value)?;
        }
        let Some(d) = actor.sp.dragged.as_mut() else {
            return Ok(());
        };
        if let Some(result) = let_go {
            d.grapple.grappler_let_go(&result);
            self.combat.dragging.slot = None;
        } else {
            d.grapple.follow_grappler(self.controller.grapple());
        }
        Ok(())
    }
}
