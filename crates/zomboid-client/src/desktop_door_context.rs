//! Resident contextual approach for original ISOpenCloseDoor (zero duration)
//! and ISPadlockAction/ISPadlockByCodeAction (20 ticks before modifiers).
use super::*;
use std::collections::VecDeque;
use zomboid_engine::zombie::iso::vector2::Vector2;
use zomboid_engine::zombie::lua::exposed_doors::{PlayerMove, WorldRequest};
use zomboid_scene::{
    async_stream::AsyncWorldStreamer,
    scene::locks::{LockAction, LockTarget},
};

type Square = (i32, i32, i32);
#[derive(Clone, Copy)]
enum Action {
    Door(DoorTarget),
    Lock(LockTarget, LockAction),
    Code(LockTarget, Option<usize>),
    /// A script's walk, by its number.
    Walk(u32),
}
pub(super) struct DoorContextJob {
    action: Action,
    goal: Square,
    /// Where a walk to a vehicle ends, past the last square
    point: Option<[f32; 2]>,
    previous: Square,
    route: VecDeque<Square>,
    ticks: u32,
    step_ticks: u32,
    /// How near to `point` the walk has come
    nearest: f32,
    replans: u8,
    item: Option<(usize, i32)>,
}
impl DesktopPlayer {
    fn context_action_available(&self) -> bool {
        !self.window_action_busy()
            && !self.controller.fence_climb_pending_or_active()
            && !self.controller.rope_pending_or_active()
            && !self.controller.player.is_dead()
            && !self.controller.player.asleep
            && !self.controller.player.aiming
    }
    pub fn pick_context_door(&self, scene: &Scene, pixel: [f32; 2]) -> Option<DoorTarget> {
        let start = self.controller.player.current_square?;
        let st = scene.state.as_ref()?;
        let keys = self.controller.player.inventory.key_ids();
        let room = st.get_grid_square(start.0, start.1, start.2)?.room;
        let mut hit = None;
        for y in start.1 - 12..=start.1 + 12 {
            for x in start.0 - 12..=start.0 + 12 {
                let square = (x, y, start.2);
                let Some(s) = st.get_grid_square(x, y, start.2) else {
                    continue;
                };
                for (i, _) in s.objects.iter().enumerate() {
                    if !Self::sprite_hit(scene, square, i, pixel) {
                        continue;
                    }
                    let best = scene
                        .context_door_approaches(square, i, &keys)
                        .into_iter()
                        .filter_map(|t| {
                            let a = t.approach();
                            let same_room = st.get_grid_square(a.0, a.1, a.2)?.room == room;
                            scene
                                .context_path(start, a)
                                .ok()
                                .map(|p| ((!same_room, p.len()), t))
                        })
                        .min_by_key(|(rank, _)| *rank);
                    if let Some((_, t)) = best {
                        if hit.is_some() {
                            return None;
                        }
                        hit = Some(t);
                    }
                }
            }
        }
        hit
    }
    pub fn pick_context_lock(&self, scene: &Scene, pixel: [f32; 2]) -> Option<LockTarget> {
        let start = self.controller.player.current_square?;
        let mut hit: Option<(usize, LockTarget)> = None;
        for y in start.1 - 12..=start.1 + 12 {
            for x in start.0 - 12..=start.0 + 12 {
                let approach = (x, y, start.2);
                for t in scene.lock_targets(approach) {
                    if !Self::sprite_hit(scene, t.square, t.object_index, pixel) {
                        continue;
                    }
                    let Ok(path) = scene.context_path(start, approach) else {
                        continue;
                    };
                    if let Some((len, old)) = hit {
                        if (old.square, old.object_index) != (t.square, t.object_index) {
                            return None;
                        }
                        if len <= path.len() {
                            continue;
                        }
                    }
                    hit = Some((path.len(), t));
                }
            }
        }
        hit.map(|(_, t)| t)
    }
    fn queue_context_door(&mut self, scene: &Scene, action: Action) -> Result<(), String> {
        if !self.context_action_available() {
            return Err("player busy or unable to approach".into());
        }
        let (goal, handle) = match action {
            Action::Walk(_) => return Err("a script's walk has its own request".into()),
            Action::Door(t) => {
                scene.revalidate_context_door(t, &self.controller.player.inventory.key_ids())?;
                (t.approach(), None)
            }
            Action::Lock(t, a) => {
                if !scene.lock_targets(t.approach).contains(&t) {
                    return Err("stale lock context".into());
                }
                let h = match a {
                    LockAction::InstallPadlock(i) | LockAction::InstallCode { item: i, .. } => {
                        Some(i)
                    }
                    _ => None,
                };
                (t.approach, h)
            }
            Action::Code(t, h) => {
                if !scene.lock_targets(t.approach).contains(&t) {
                    return Err("stale code context".into());
                }
                (t.approach, h)
            }
        };
        let inv = &self.controller.player.inventory;
        let item = handle
            .map(|h| {
                let i = inv.items().get(h).ok_or("missing lock item")?;
                if i.container != Some(inv.root) || inv.equipment().is_equipped(h) {
                    return Err("lock item not available");
                }
                Ok((h, i.id))
            })
            .transpose()?;
        let start = self
            .controller
            .player
            .current_square
            .ok_or("no approach square")?;
        let route = scene.context_path(start, goal)?.into();
        self.door_context_job = Some(DoorContextJob {
            action,
            goal,
            point: None,
            previous: start,
            route,
            ticks: 0,
            step_ticks: 0,
            nearest: f32::INFINITY,
            replans: 0,
            item,
        });
        Ok(())
    }
    /// What a script changed in the world (exposed_doors). `Ok(true)`: the scene here changed and must be drawn again;
    /// with a worker, the change comes back with its next chunks.
    pub fn world_request(
        &mut self,
        scene: &mut Scene,
        worker: Option<&AsyncWorldStreamer>,
        r: &WorldRequest,
    ) -> Result<bool, String> {
        match r {
            WorldRequest::Door { .. }
            | WorldRequest::Curtain { .. }
            | WorldRequest::Container { .. }
            | WorldRequest::Overlay { .. }
            | WorldRequest::Class { .. }
            | WorldRequest::Unplugged { .. }
            | WorldRequest::Component { .. }
            | WorldRequest::Corpse { .. }
            | WorldRequest::AddCorpse { .. }
            | WorldRequest::RemoveCorpse { .. }
            | WorldRequest::AgeCorpse { .. }
            | WorldRequest::FillCorpse { .. }
            | WorldRequest::AddObject { .. }
            | WorldRequest::SetObject { .. }
            | WorldRequest::RemoveObject { .. }
            | WorldRequest::HaveConstruction { .. }
            | WorldRequest::DisableErosion { .. }
            | WorldRequest::SquareModData { .. }
            | WorldRequest::AddFloorItem { .. }
            | WorldRequest::RemoveFloorItem { .. } => match worker {
                Some(w) => w.set_object(r.clone()).map(|()| false),
                None => scene.set_object(r).map(|()| true),
            },
            // both copies of the map take the blood
            WorldRequest::Blood { .. } => {
                if let Some(w) = worker {
                    w.set_object(r.clone())?;
                }
                scene.set_object_unrebuilt(r).map(|()| false)
            }
            WorldRequest::RemoveBlood { at, .. } => match worker {
                Some(w) => {
                    if !matches!(
                        r,
                        WorldRequest::RemoveBlood {
                            only_wall: true,
                            ..
                        }
                    ) {
                        scene.remove_floor_blood(*at);
                    }
                    w.set_object(r.clone()).map(|()| false)
                }
                None => scene.set_object(r).map(|()| true),
            },
            // the lights are computed from this scene's rooms, the switch is saved by the worker's
            WorldRequest::Light { .. } | WorldRequest::GeneratorPower { .. } => {
                if let Some(w) = worker {
                    w.set_object(r.clone())?;
                }
                scene.set_object_unrebuilt(r).map(|()| false)
            }
            WorldRequest::Window { .. } if self.controller.window_order_ignored() => Ok(false),
            WorldRequest::Window { at, index, open } => {
                if !self.context_action_available() {
                    return Err("player busy".into());
                }
                let start = self
                    .controller
                    .player
                    .current_square
                    .ok_or("no square to work the window from")?;
                let t = scene.window_worked_from(start, *at, *index)?;
                self.controller.request_window_toggle_with_lock(
                    t.span.0,
                    t.span.1,
                    *open,
                    t.locked,
                    t.perma_locked,
                    t.exterior,
                )?;
                self.window_target = Some(t);
                Ok(false)
            }
            WorldRequest::Move(m) => {
                self.script_move = Some((*m, 30));
                Ok(false)
            }
            WorldRequest::PickUpCorpse { place, kind, .. } => {
                self.ask_corpse(*place, kind.clone());
                Ok(false)
            }
            WorldRequest::PickUpCorpseItem { body, kind, .. } => {
                self.ask_corpse_item((**body).clone(), kind.clone());
                Ok(false)
            }
            WorldRequest::ThrowCorpse(to) => self.throw_corpse(scene, *to).map(|()| false),
            WorldRequest::LetGoOfCorpse => {
                self.controller.let_go_of_corpse();
                Ok(false)
            }
            WorldRequest::Face(x, y) => {
                let base = &mut self.controller.player.base;
                base.set_forward_direction(*x, *y).map(|()| false)
            }
            WorldRequest::Zoom(_) | WorldRequest::RenderEffect { .. } => {
                Err("the window's own".into())
            }
            WorldRequest::BlockMovement(v) => {
                self.controller.player.block_movement = *v;
                Ok(false)
            }
            WorldRequest::Callout {
                voice,
                sound,
                radius,
            } => {
                let p = &self.controller.player.base;
                if let Some(voice) = voice {
                    let prefix = p
                        .descriptor
                        .as_ref()
                        .map_or("", |d| d.voice_prefix.as_str());
                    crate::sound::with_player(|s, a| s.player_voice_sound(a, prefix, voice));
                }
                if let Some(sound) = sound {
                    crate::sound::play_player(sound);
                }
                if let Some(world) = self.combat.world.as_ref() {
                    // PZMath.fastfloor of the position
                    let at = [p.moving.x, p.moving.y, p.moving.z].map(|v| v.floor() as i32);
                    let hearing = world.lore.hearing;
                    self.combat
                        .sounds
                        .add_player_sound(1, at, *radius, *radius, hearing);
                }
                Ok(false)
            }
            WorldRequest::Sneak(v) => {
                self.controller.player.sneaking = *v;
                Ok(false)
            }
            WorldRequest::AimingDelay(v) => {
                self.set_aiming_delay(*v);
                Ok(false)
            }
            WorldRequest::Attack => {
                self.script_attack = true;
                Ok(false)
            }
            WorldRequest::RangedWeaponEmpty(v) => {
                self.firearm.empty = *v;
                Ok(false)
            }
            WorldRequest::WorldSound { radius, volume } => {
                if let Some(world) = self.combat.world.as_ref() {
                    let m = &self.controller.player.base.moving;
                    let at = [m.x, m.y, m.z].map(|v| v.floor() as i32);
                    let hearing = world.lore.hearing;
                    self.combat
                        .sounds
                        .add_player_sound(1, at, *radius, *volume, hearing);
                }
                Ok(false)
            }
            WorldRequest::NullifyAiming => {
                let p = &mut self.controller.player;
                p.force_aim = false;
                p.charging = false;
                p.aiming = false;
                Ok(false)
            }
            WorldRequest::SetAiming { aiming } => {
                self.controller.player.aiming = *aiming;
                Ok(false)
            }
            WorldRequest::Walk(_, None) => {
                if matches!(
                    self.door_context_job,
                    Some(DoorContextJob {
                        action: Action::Walk(_),
                        ..
                    })
                ) {
                    self.door_context_job = None;
                }
                self.lua_walk = None;
                Ok(false)
            }
            WorldRequest::Walk(number, Some(goal)) => {
                self.walk_to_nearest(scene, *number, std::slice::from_ref(goal));
                Ok(false)
            }
            WorldRequest::WalkToPoint { number, to, direct } => {
                self.walk_to_point(scene, *number, to, *direct);
                Ok(false)
            }
            WorldRequest::WalkNearest(number, goals) => {
                self.walk_to_nearest(scene, *number, goals);
                Ok(false)
            }
        }
    }
    /// A script's climb or blow (player_moves): its tests are done, the body's state starts here.
    /// shortcut: the original's walking player answers these events at once, here the walk ends first (a second at
    /// most); when the controller starts climbs from the movement state, the wait can go.
    fn step_script_move(&mut self, scene: &Scene) {
        let Some((order, ticks)) = self.script_move.take() else {
            return;
        };
        if self.controller.window_order_ignored() || !self.context_action_available() {
            if ticks == 0 {
                log::error!("a script's {order:?}: the player did not stand still");
            } else {
                self.script_move = Some((order, ticks - 1));
            }
        } else if let Err(e) = self.start_script_move(scene, order) {
            log::error!("a script's {order:?}: {e}");
        }
    }
    fn start_script_move(&mut self, scene: &Scene, order: PlayerMove) -> Result<(), String> {
        let penalty = self.climb_penalty();
        let c = &mut self.controller;
        let start = c.player.current_square.ok_or("no square to move from")?;
        match order {
            PlayerMove::Fence(dir) => {
                let span = scene.low_fence_in_direction(start, dir)?;
                let (start, end) = span.ok_or("no fence to climb there")?;
                c.request_low_fence_climb(start, end)
            }
            PlayerMove::Wall(dir) => {
                let span = scene.tall_wall_in_direction(start, dir)?;
                let (start, end) = span.ok_or("no wall to climb there")?;
                c.request_tall_wall_climb(start, end, penalty, &mut self.rng)
            }
            PlayerMove::RopeUp => {
                let top = scene.sheet_rope_endpoint(start, true);
                let target = scene.rope_target_from_top(top.ok_or("no rope here")?)?;
                let t = target.ok_or("a rope the scene does not climb")?;
                let exit = match t.exit {
                    RopeTransition::Fence(_) => RopeExit::Fence,
                    RopeTransition::Window(_) => RopeExit::OpenWindow,
                };
                let span = scene.rope_transition_span(t, t.exit)?;
                c.request_rope(t.bottom, t.top, t.direction, span, exit, true)?;
                self.rope_target = Some(t);
                Ok(())
            }
            PlayerMove::Window { at, index } => {
                if let Ok((start, end)) = scene.frame_climb_span(start, at, index) {
                    return c.request_window_climb_with_glass(start, end, false);
                }
                let t = scene.window_worked_from(start, at, index)?;
                request_window_climb(c, scene, t)?;
                self.window_target = Some(t);
                Ok(())
            }
            PlayerMove::Smash { at, index } => {
                let t = scene.window_worked_from(start, at, index)?;
                let glass = scene.window_smash_spawns_glass(t)?;
                c.request_window_smash_with_floor_glass(t.span.0, t.span.1, glass)?;
                self.window_target = Some(t);
                Ok(())
            }
            PlayerMove::SmashCar { toward } => c.request_car_window_smash(toward),
        }
    }

    /// A script's walk to a vehicle: straight, or the shortest of the ways to `to`.
    fn walk_to_point(&mut self, scene: &Scene, number: u32, to: &[[f32; 3]], direct: bool) {
        let p = self.position();
        let keys = self.controller.player.inventory.key_ids();
        let start = self.controller.player.current_square;
        let start = start.filter(|_| self.context_action_available());
        let mut best: Option<([f32; 3], Vec<Square>)> = None;
        for &at in to {
            let route = match start {
                None => continue,
                Some(_) if direct => Vec::new(),
                // of several places, those where one can stand
                Some(_) if to.len() > 1 && !scene.can_stand_beside_vehicle(at) => continue,
                Some(s) => match scene.walk_path_to_point(s, [p.x, p.y], at, &keys) {
                    Ok(r) => r,
                    Err(_) => continue,
                },
            };
            if best.as_ref().is_none_or(|b| route.len() < b.1.len()) {
                best = Some((at, route));
            }
        }
        let (Some(start), Some((at, route))) = (start, best) else {
            log::info!("a script's walk to a vehicle at {to:?}: no way there");
            self.lua_walk = Some((number, BehaviorResult::Failed));
            return;
        };
        self.lua_walk = Some((number, BehaviorResult::Working));
        self.door_context_job = Some(DoorContextJob {
            action: Action::Walk(number),
            goal: route.last().copied().unwrap_or(start),
            point: Some([at[0], at[1]]),
            previous: start,
            route: route.into(),
            ticks: 0,
            step_ticks: 0,
            nearest: f32::INFINITY,
            replans: 0,
            item: None,
        });
    }
    /// A script's walk: the shortest of the ways to `goals`.
    fn walk_to_nearest(&mut self, scene: &Scene, number: u32, goals: &[(i32, i32, i32)]) {
        let route = if self.context_action_available() {
            let start = self.controller.player.current_square;
            let start = start.ok_or("no square to walk from".to_string());
            start.and_then(|s| {
                let keys = self.controller.player.inventory.key_ids();
                let mut best = Err("no way there".to_string());
                for goal in goals {
                    match scene.walk_path(s, *goal, &keys) {
                        Ok(r) => match &best {
                            Ok((_, _, b)) if Vec::len(b) <= r.len() => {}
                            _ => best = Ok((s, *goal, r)),
                        },
                        Err(e) if best.is_err() => best = Err(e),
                        Err(_) => {}
                    }
                }
                best
            })
        } else {
            Err("player busy or unable to walk".into())
        };
        match route {
            Ok((start, goal, route)) => {
                self.lua_walk = Some((number, BehaviorResult::Working));
                self.door_context_job = Some(DoorContextJob {
                    action: Action::Walk(number),
                    goal,
                    point: None,
                    previous: start,
                    route: route.into(),
                    ticks: 0,
                    step_ticks: 0,
                    nearest: f32::INFINITY,
                    replans: 0,
                    item: None,
                });
            }
            Err(e) => {
                log::info!("a script's walk to {goals:?}: {e}");
                self.lua_walk = Some((number, BehaviorResult::Failed));
            }
        }
    }
    pub fn request_context_door(&mut self, scene: &Scene, t: DoorTarget) -> Result<(), String> {
        self.queue_context_door(scene, Action::Door(t))
    }
    pub fn request_context_lock(
        &mut self,
        scene: &Scene,
        t: LockTarget,
        a: LockAction,
    ) -> Result<(), String> {
        self.queue_context_door(scene, Action::Lock(t, a))
    }
    pub fn request_context_code(
        &mut self,
        scene: &Scene,
        t: LockTarget,
        item: Option<usize>,
    ) -> Result<(), String> {
        self.queue_context_door(scene, Action::Code(t, item))
    }
    pub(super) fn context_door_move_vector(&self) -> Option<Vector2> {
        let job = self.door_context_job.as_ref()?;
        let to = match (job.route.front(), job.point) {
            (Some(q), _) => [q.0 as f32 + 0.5, q.1 as f32 + 0.5],
            (None, point) => point?,
        };
        let p = self.position();
        let (dx, dy) = (to[0] - p.x, to[1] - p.y);
        let mut v = Vector2::new((dx - dy) * 0.5, (dx + dy) * 0.5);
        if v.get_length_squared() > 0.0 {
            v.set_length(1.95);
        }
        Some(v)
    }
    /// One tick of the approach; a script's walk also gets its result.
    pub fn advance_context_door(
        &mut self,
        scene: &mut Scene,
        clock: Option<&GameClock>,
        worker: Option<&mut AsyncWorldStreamer>,
        ui: Option<&mut crate::lua_inventory::LuaInventory>,
        cancel: bool,
    ) -> Result<bool, String> {
        let walk = match self.door_context_job.as_ref().map(|j| j.action) {
            Some(Action::Walk(number)) => Some(number),
            _ => None,
        };
        let r = self.advance_approach(scene, clock, worker, ui, cancel);
        if let (Some(number), None) = (walk, &self.door_context_job) {
            let result = if r.is_ok() {
                BehaviorResult::Succeeded
            } else {
                BehaviorResult::Failed
            };
            self.lua_walk = Some((number, result));
        }
        r
    }
    fn advance_approach(
        &mut self,
        scene: &mut Scene,
        clock: Option<&GameClock>,
        worker: Option<&mut AsyncWorldStreamer>,
        ui: Option<&mut crate::lua_inventory::LuaInventory>,
        cancel: bool,
    ) -> Result<bool, String> {
        self.step_script_move(scene);
        let Some(mut job) = self.door_context_job.take() else {
            return Ok(false);
        };
        if cancel
            || self.controller.player.is_dead()
            || self.controller.player.asleep
            || self.controller.player.aiming
        {
            return Err("context approach cancelled".into());
        }
        let inv = &self.controller.player.inventory;
        if let Some((h, id)) = job.item {
            if !inv
                .items()
                .get(h)
                .is_some_and(|i| i.id == id && i.container == Some(inv.root))
                || inv.equipment().is_equipped(h)
                || inv
                    .items()
                    .iter()
                    .filter(|i| i.container.is_some() && i.id == id)
                    .count()
                    != 1
            {
                return Err("reserved lock item changed".into());
            }
        }
        match job.action {
            Action::Walk(_) => {}
            Action::Door(t) => scene.revalidate_context_door(t, &inv.key_ids())?,
            Action::Lock(t, _) | Action::Code(t, _) => {
                if !scene.lock_targets(t.approach).contains(&t) {
                    return Err("lock context changed".into());
                }
            }
        }
        let p = self.position();
        let current = self
            .controller
            .player
            .current_square
            .ok_or("approach square lost")?;
        job.ticks += 1;
        if job.ticks > 1200 {
            return Err("context approach timed out".into());
        }
        if job
            .route
            .front()
            .is_some_and(|&q| current != q && current != job.previous)
        {
            job.replans += 1;
            if job.replans > 8 {
                return Err("context route repeatedly deviated".into());
            }
            job.route = match job.action {
                Action::Walk(_) => scene.walk_path(current, job.goal, &inv.key_ids())?,
                _ => scene.context_path(current, job.goal)?,
            }
            .into();
            job.previous = current;
            job.step_ticks = 0;
        }
        // PathFindBehavior2.checkDoorHoppableWindow: a walk opens the closed door in its way
        if let (Action::Walk(_), Some(&q)) = (job.action, job.route.front()) {
            if self.door_waiting.is_some() {
                self.door_context_job = Some(job);
                return Ok(false);
            }
            if let Some(t) = scene.closed_door_between(job.previous, q, &inv.key_ids()) {
                let changed = match worker {
                    Some(w) => w.toggle_door_target(t).map(|()| {
                        self.await_door_mutation(t);
                        false
                    })?,
                    None => {
                        let changed = scene.toggle_door(t)?;
                        crate::desktop_player::player_sound::door(scene, t, &Ok(changed));
                        changed
                    }
                };
                if changed {
                    crate::session_ui::push_door(scene, t);
                }
                self.door_context_job = Some(job);
                return Ok(changed);
            }
        }
        if let Some(&q) = job.route.front() {
            if !scene.context_path_edge(job.previous, q) {
                return Err("context path became blocked or unloaded".into());
            }
            if current == q && (p.x - q.0 as f32 - 0.5).hypot(p.y - q.1 as f32 - 0.5) < 0.19 {
                job.previous = q;
                job.route.pop_front();
                job.step_ticks = 0;
            } else {
                job.step_ticks += 1;
                if job.step_ticks > 180 {
                    return Err("context approach made no progress".into());
                }
            }
        }
        if !job.route.is_empty() {
            self.door_context_job = Some(job);
            return Ok(false);
        }
        if let Some(to) = job.point {
            // shortcut: arrives within a step's length, not the original's 0.05 with its last short steps
            // (PathFindBehavior2.update); measure if a car is entered from the wrong place
            let far = (p.x - to[0]).hypot(p.y - to[1]);
            if far < 0.12 {
                return Ok(false);
            }
            job.step_ticks += 1;
            if far < job.nearest - 0.05 {
                (job.nearest, job.step_ticks) = (far, 0);
            }
            if job.step_ticks > 180 {
                return Err("the walk to the point made no progress".into());
            }
            self.door_context_job = Some(job);
            return Ok(false);
        }
        if current != job.goal || !scene.context_standable(current) {
            return Err("context approach lost".into());
        }
        match job.action {
            Action::Walk(_) => Ok(false),
            Action::Door(t) => {
                // ISOpenCloseDoor has zero duration. Face the selected edge;
                // existing worker mutation retains unlock-before-obstruction order.
                self.controller
                    .player
                    .base
                    .set_forward_iso_direction(t.direction)?;
                let t = self.request_door_menu_action(scene, t)?;
                if let Some(w) = worker {
                    w.toggle_door_target(t)?;
                    self.await_door_mutation(t);
                    Ok(false)
                } else {
                    let changed = scene.toggle_door(t)?;
                    crate::desktop_player::player_sound::door(scene, t, &Ok(changed));
                    if changed {
                        crate::session_ui::push_door(scene, t);
                    }
                    Ok(changed)
                }
            }
            Action::Lock(t, a) => {
                self.request_lock_action(scene, clock, t, a)?;
                Ok(false)
            }
            Action::Code(t, h) => {
                let p = self.position();
                ui.ok_or("no window for the lock's code")?
                    .open_context_code_dialog(t, h, [p.x, p.y, p.z])?;
                Ok(false)
            }
        }
    }
}
