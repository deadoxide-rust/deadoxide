//! The zombies and the corpses of the vehicle and zone stories (zombie.randomizedWorld.RandomizedWorldBase.addZombiesOnSquare,
//! createRandomDeadBody), made in the live combat world.
//!
//! NOT PORTED: the blood on the clothes (`addBlood` reddens the skin alone), the texture of a skeleton, a corpse that only
//! plays dead getting up.
use super::*;
use zomboid_engine::zombie::characters::iso_zombie_kill::Corpse;
use zomboid_engine::zombie::characters::iso_zombie_sp::SpRead;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::sprite_details::{
    iso_flag_type::IsoFlagType as F, iso_object_type::IsoObjectType as T,
};
use zomboid_engine::zombie::lua::vehicles::story_host::StoryPeople;
use zomboid_engine::zombie::pathfind::line_clear_collide_main::is_not_clear_old;
use zomboid_engine::zombie::population_spawn::can_spawn_at;
use zomboid_engine::zombie::randomized_world::vehicle_story_bodies::{
    EatsCorpse, StoryCorpse, StoryZombie, ZombieCorpse,
};
use zomboid_engine::zombie::randomized_world::zone_story_bodies::StoryLook;
use zomboid_scene::scene::SceneState;
use zomboid_scene::sim::GameClock;

type At = (i32, i32, i32);

/// RandomizedWorldBase.isSquareClear(square)
fn is_square_clear(st: &SceneState, (x, y, z): At) -> bool {
    st.get_grid_square(x, y, z).is_some_and(|s| {
        !s.has_stairs()
            && can_spawn_at([x, y, z], &|p| st.population_spawn_square(p, false))
            && !s.has_type(T::tree)
            && !s.has(F::bed)
            && !s.has(F::waterPiped)
    })
}

/// RandomizedWorldBase.isSquareClear(square1, dir)
fn is_clear_to(st: &SceneState, (x, y, z): At, dx: i32, dy: i32) -> bool {
    let to = (x + dx, y + dy, z);
    is_square_clear(st, to)
        && st
            .get_grid_square(x, y, z)
            .zip(st.get_grid_square(to.0, to.1, z))
            .is_some_and(|(a, b)| !a.is_something_to(b, st) && a.room_id == b.room_id)
}

/// RandomizedWorldBase.alignCorpseToSquare
fn align_corpse_to_square(
    st: &SceneState,
    at @ (x, y, z): At,
    rand: &mut RandAbstract<Random>,
    actor: &mut IsoZombie,
) -> Result<(), String> {
    let north_south = |at| is_square_clear(st, at) && is_clear_to(st, at, 0, -1);
    let west_east = |at| is_square_clear(st, at) && is_clear_to(st, at, -1, 0);
    let (fx, fy) = (x as f32, y as f32);
    let mut dir = IsoDirections::get_random(rand);
    let (mut clear_1x2, mut clear_2x1) = (north_south(at), west_east(at));
    if clear_1x2 && clear_2x1 {
        clear_1x2 = rand.next(2) == 0;
        clear_2x1 = !clear_1x2;
    }
    let along_y = |rand: &mut RandAbstract<Random>| match rand.next(2) {
        0 => IsoDirections::N,
        _ => IsoDirections::S,
    };
    let along_x = |rand: &mut RandAbstract<Random>| match rand.next(2) {
        0 => IsoDirections::W,
        _ => IsoDirections::E,
    };
    let place = if north_south(at) && is_clear_to(st, at, -1, 0) && is_clear_to(st, at, -1, -1) {
        Some((fx, fy))
    } else if clear_1x2 {
        dir = along_y(rand);
        Some((fx + 0.5, fy))
    } else if clear_2x1 {
        dir = along_x(rand);
        Some((fx, fy + 0.5))
    } else if north_south((x, y + 1, z)) {
        dir = along_y(rand);
        Some((fx + 0.5, fy + 0.99))
    } else if west_east((x + 1, y, z)) {
        dir = along_x(rand);
        Some((fx + 0.99, fy + 0.5))
    } else {
        None
    };
    if let Some((px, py)) = place {
        actor.place(px, py, z as f32);
    }
    actor.character.set_forward_iso_direction(dir)
}

/// VirtualZombieManager.pickEatingZombieSquare: whether a zombie can eat the corpse from there
fn can_eat_from(st: &SceneState, [bx, by, bz]: [f32; 3], [x, y]: [f32; 2]) -> bool {
    let z = bz.floor() as i32;
    let at = [x.floor() as i32, y.floor() as i32, z];
    st.get_grid_square(at[0], at[1], z)
        .is_some_and(|s| !s.has_stairs())
        && can_spawn_at(at, &|p| st.population_spawn_square(p, false))
        // lineClearCollide(..., ignoreDoors = false, closeToWalls = true)
        && matches!(
            is_not_clear_old(st, &st.world.alias, bx, by, x, y, z, 2),
            Ok(false)
        )
}

/// setHairModel, setHairColor, setBeardModel and the tints of the clothes; then the blood and the way it moves
fn apply_look(actor: &mut IsoZombie, world: &mut ZombieWorld, look: &StoryLook) {
    let color = |c: [f32; 3]| c.map(|v| (v * 255.0) as i32);
    let visual = &mut actor.character.human_visual;
    visual.hair_model = Some(look.hair.into());
    visual.hair_color = Some(color(look.hair_color));
    if let Some(beard) = look.beard {
        visual.beard_model = Some(beard.into());
    }
    if let Some(o) = actor.sp.live_outfit.as_mut() {
        o.hair_model = look.hair.into();
        o.hair_color = color(look.hair_color);
        if let Some(beard) = look.beard {
            o.beard_model = Some(beard.into());
        }
        for (name, tint) in look.tints {
            for g in &mut o.garments {
                if g.visual.clothing_item_name == *name {
                    g.visual.tint = Some(color(*tint));
                }
            }
        }
    }
    if look.bloody_leg {
        // BloodBodyPartType.LowerLeg_L twice, UpperLeg_L twice
        for part in [13, 13, 11, 11] {
            stain(actor, world, Some(part), true);
        }
    }
    if look.crawler {
        actor.crawling = true;
        actor.sp.can_walk = false;
        actor.sp.landing.crawler_type = 1;
    }
}

/// zombie.characters.IsoGameCharacter.addBlood(part, scratched, true, true)
fn stain(actor: &mut IsoZombie, world: &mut ZombieWorld, part: Option<usize>, scratched: bool) {
    let degradation = world.sp.as_ref().map_or(3, |sp| sp.clothing_degradation);
    actor.add_blood(
        &mut world.outfit_rng,
        degradation,
        part,
        scratched,
        true,
        true,
    );
}

impl DesktopPlayer {
    /// The stories' people wait here for `spawn_story_people`.
    pub(crate) fn queue_story_people(&mut self, people: StoryPeople) {
        let waiting = &mut self.combat.story_people;
        // the numbers of the corpses go on from those that wait already
        let before = waiting.corpses.len();
        waiting
            .zombies
            .extend(people.zombies.into_iter().map(|mut z| {
                if let Some(e) = &mut z.0.eats {
                    e.corpse += before;
                }
                z
            }));
        waiting.corpses.extend(people.corpses);
    }

    /// The slots of the new zombies; the corpses go with those of the tick.
    pub(crate) fn spawn_story_people(
        &mut self,
        scene: &Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
    ) -> Result<Vec<usize>, String> {
        let waiting = &self.combat.story_people;
        if !self.combat.live || (waiting.zombies.is_empty() && waiting.corpses.is_empty()) {
            return Ok(Vec::new());
        }
        let people = std::mem::take(&mut self.combat.story_people);
        self.sync_combat_world(scene, false);
        let hours = Self::inventory_clock(clock).get_world_age_hours();
        // the corpses first: a zombie that eats one stands beside where it came to lie
        let mut made = Vec::new();
        for (c, carried) in people.corpses {
            let at = c.at;
            let corpse = self.story_corpse(scene, zombies, c, carried, hours);
            made.push(match corpse {
                Ok(number) => Some(number),
                Err(e) => {
                    log::warn!("the corpse of a story at {at:?}: {e}");
                    None
                }
            });
        }
        let mut slots = Vec::new();
        for (z, items) in people.zombies {
            let at = z.square;
            let food = z.eats.map(|e| (e, made.get(e.corpse).copied().flatten()));
            match self.story_zombie(scene, zombies, z, items, food, hours) {
                Ok(slot) => slots.extend(slot),
                Err(e) => log::warn!("the zombie of a story at {at:?}: {e}"),
            }
        }
        Ok(slots)
    }

    /// createRealZombieAlways(dir, false), setFemaleEtc, and dressInPersistentOutfit or dressInRandomOutfit
    pub(super) fn story_actor(
        &mut self,
        scene: &Scene,
        zombies: &[Zombie],
        at: At,
        dir: IsoDirections,
        (female, outfit): (Option<bool>, Option<&str>),
        hours: f64,
    ) -> Result<IsoZombie, String> {
        let st = scene.state.as_ref().ok_or("no scene")?;
        let slot = self.population_actor_slot(zombies);
        let sandbox = self.assets.inventory_sandbox();
        let toughness = sandbox
            .get_int("ZombieLore.Toughness")
            .ok_or("missing ZombieLore.Toughness")?;
        let no_black = matches!(sandbox.get("NoBlackClothes"), Some(Value::Boolean(true)));
        let days = (hours / 24.0).max(0.0) as i32;
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        let outfits = self.combat.outfits.as_mut().ok_or("no outfits")?;
        // VirtualZombieManager.createZombieOutsideWorld draws the one-element choice
        let _ = world.rand.next(1);
        let mut actor = crate::desktop_zombies::construct_population_actor(
            world,
            st,
            outfits,
            [at.0, at.1, at.2],
            dir,
            0,
            slot,
            days,
            toughness,
            no_black,
        )?;
        crate::desktop_zombies::dress_story_actor(
            &mut actor, world, st, outfits, no_black, days, female, outfit,
        )?;
        Ok(actor)
    }

    fn story_zombie(
        &mut self,
        scene: &Scene,
        zombies: &mut Vec<Zombie>,
        z: StoryZombie,
        items: Vec<InventoryItem>,
        food: Option<(EatsCorpse, Option<usize>)>,
        hours: f64,
    ) -> Result<Option<usize>, String> {
        let st = scene.state.as_ref().ok_or("no scene")?;
        // what it eats, where that lies, and where it stands to eat
        let food = match food {
            Some((eats, corpse)) => {
                let food = corpse
                    .and_then(|i| Some((i, self.combat.eatable.position(i)?)))
                    .map(|(i, b)| (i, b, [b[0] + eats.offset[0], b[1] + eats.offset[1]]));
                if eats.checked && !food.is_some_and(|(_, b, at)| can_eat_from(st, b, at)) {
                    return Ok(None);
                }
                food.map(|f| (f, eats.checked))
            }
            None => None,
        };
        let look = (z.female, z.outfit.as_deref());
        let mut actor = self.story_actor(scene, zombies, z.square, z.dir, look, hours)?;
        if let Some(((corpse, [bx, by, bz], [x, y]), placed_first)) = food {
            let world = self.combat.world.as_mut().ok_or("no combat world")?;
            // faceLocationF; the zombie of a camp still stands on its first square then
            if placed_first {
                actor.place(x, y, bz);
            }
            let m = &actor.character.moving;
            let (dx, dy) = (bx - m.x, by - m.y);
            let far = dx.hypot(dy);
            if far > 0.0 {
                actor.character.set_forward_direction(dx / far, dy / far)?;
            }
            actor.place(x, y, bz);
            actor.eat_body(&mut world.rand, corpse);
        }
        actor.sp.items_to_spawn_at_death = items;
        if let Some(health) = z.person.health {
            actor.lunger = true;
            actor.character.health = health;
        }
        if let Some(skin) = z.person.skin {
            actor.character.human_visual.skin_texture = skin;
            // the look has a name already here; the original's is made from the number when it is drawn
            actor.character.human_visual.skin_texture_name = None;
            let world = self.combat.world.as_mut().ok_or("no combat world")?;
            let days = (hours / 24.0).max(0.0) as i32;
            crate::desktop_zombies::initialize_body_skin(&mut actor, world, days);
        }
        if let Some((forename, surname)) = z.person.name {
            if let Some(d) = actor.character.descriptor.as_mut() {
                d.forename = forename.into();
                d.surname = surname.into();
            }
        }
        if z.person.damaged {
            self.random_damage(scene, &mut actor)?;
        }
        if let Some(look) = z.person.look {
            let world = self.combat.world.as_mut().ok_or("no combat world")?;
            apply_look(&mut actor, world, look);
        }
        let Some(ZombieCorpse { skeleton, crawler }) = z.corpse else {
            return self.insert_population_actor(zombies, actor).map(Some);
        };
        if crawler {
            self.play_dead(scene, &mut actor)?;
        }
        self.drop_story_corpse(actor, Vec::new(), hours, |body, _| {
            body.was_skeleton = skeleton;
            if skeleton {
                body.human_visual.hair_model = Some(String::new());
                body.human_visual.beard_model = Some(String::new());
            }
        })?;
        Ok(None)
    }

    /// zombie.characters.IsoZombie.addRandomVisualDamages, one of ScriptManager.getZedDmgMap each time. The list is in
    /// the order of the scripts here, in the original in the order of a hash map.
    fn random_damage(&mut self, scene: &Scene, actor: &mut IsoZombie) -> Result<(), String> {
        let st = scene.state.as_ref().ok_or("no scene")?;
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        for _ in 0..5 {
            if world.outfit_rng.next(5) != 0 {
                continue;
            }
            let all = st.world.scripts.items.iter().map(|i| i.full_name());
            let all: Vec<_> = all.filter(|n| n.starts_with("Base.ZedDmg_")).collect();
            if let Some(i) = world.outfit_rng.pick_random_index(all.len()) {
                let name = all[i].trim_start_matches("Base.");
                let asset = damage_asset(&self.equipment_root, name)?;
                actor.add_visual_damage(&mut world.outfit_rng, &asset)?;
            }
        }
        Ok(())
    }

    /// setFakeDead(true), setCrawler(true), setCanWalk(false), setCrawlerType(1)
    fn play_dead(&mut self, scene: &Scene, actor: &mut IsoZombie) -> Result<(), String> {
        let st = scene.state.as_ref().ok_or("no scene")?;
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        let sp = world.sp.as_ref().ok_or("no single-player world")?;
        actor.set_fake_dead(&mut world.rand, &SpRead::new(st, sp), true);
        actor.crawling = true;
        actor.sp.can_walk = false;
        actor.sp.landing.crawler_type = 1;
        Ok(())
    }

    fn story_corpse(
        &mut self,
        scene: &Scene,
        zombies: &[Zombie],
        c: StoryCorpse,
        carried: Vec<InventoryItem>,
        hours: f64,
    ) -> Result<usize, String> {
        let [x, y, z] = c.at;
        let at = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let dir = IsoDirections::from_angle(c.direction);
        let look = (c.female, c.outfit.as_deref());
        let mut actor = self.story_actor(scene, zombies, at, dir, look, hours)?;
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        if world.rand.next(100) < c.crawler_chance {
            self.play_dead(scene, &mut actor)?;
        } else {
            actor.character.health = 0.0;
        }
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        if !c.skeleton {
            // `zombieRotStage = pickRandomZombieRotStage()`: the skin is made again
            actor.character.human_visual.zombie_rot_stage = -1;
            actor.character.human_visual.skin_texture_name = None;
            let days = (hours / 24.0).max(0.0) as i32;
            crate::desktop_zombies::initialize_body_skin(&mut actor, world, days);
        }
        for _ in 0..c.blood {
            stain(&mut actor, world, None, false);
        }
        if let Some(wound) = c.wound {
            let asset = damage_asset(&self.equipment_root, wound)?;
            actor.add_visual_damage(&mut world.outfit_rng, &asset)?;
        }
        actor.place(x, y, z);
        actor
            .character
            .set_forward_direction(c.direction.cos(), c.direction.sin())?;
        if c.align_to_square {
            let st = scene.state.as_ref().ok_or("no scene")?;
            let world = self.combat.world.as_mut().ok_or("no combat world")?;
            align_corpse_to_square(st, at, &mut world.rand, &mut actor)?;
        }
        self.drop_story_corpse(actor, carried, hours, |body, rand| {
            if c.skeleton {
                body.was_skeleton = true;
                rand.next_range(1, 3);
                body.human_visual.skin_texture = 2;
                body.human_visual.hair_model = Some(String::new());
                body.human_visual.beard_model = Some(String::new());
                return;
            }
            if !c.human && !body.fake_dead && !body.was_skeleton && rand.next(20) == 0 {
                body.fake_dead = true;
                if rand.next(5) == 0 {
                    body.crawling = true;
                }
            }
        })
    }

    /// `new IsoDeadBody(zombie, ...)`, and what is changed on it; its number among those a zombie may eat
    fn drop_story_corpse(
        &mut self,
        actor: IsoZombie,
        carried: Vec<InventoryItem>,
        hours: f64,
        then: impl FnOnce(&mut IsoDeadBody, &mut RandAbstract<Random>),
    ) -> Result<usize, String> {
        let world = self.combat.world.as_mut().ok_or("no combat world")?;
        let outfit = actor.sp.live_outfit.clone();
        let mut corpse: Corpse = actor.into_dead_body(world)?;
        then(&mut corpse.body, &mut world.rand);
        let seed = i64::from(world.rand.next(i32::MAX));
        let mut drop = corpse_drop(&corpse, outfit.as_ref(), hours as f32, seed);
        drop.carried.extend(carried);
        let number = self.combat.eatable.add(&drop.body);
        self.combat.corpses.push(drop);
        Ok(number)
    }
}
