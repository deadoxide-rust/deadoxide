//! Contextual door welding. Resident navigation, original Lua equipment
//! queue, existing adjacent action animation and shared native transaction.
use super::*;
use crate::lua_inventory::LuaInventory;
use std::collections::VecDeque;
use zomboid_engine::zombie::{
    inventory::runtime::item::Kind,
    iso::{iso_object::ObjectKind, vector2::Vector2},
    lua::inventory_ui::EquipmentAction,
};
use zomboid_scene::{
    async_stream::AsyncWorldStreamer,
    scene::{
        metal_barricade::{
            DoorMetalTarget, MetalBarricadeAction as A, MetalBarricadeMutation, MetalSite,
        },
        DoorOutcome,
    },
};

type Square = (i32, i32, i32);
type Mutation = MetalBarricadeMutation<DoorMetalTarget>;
/// `material_tree`'s result: the container handles, then one tuple per material item.
type MaterialTree = (Vec<usize>, Vec<(usize, i32, usize, usize, i32)>);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // a Copy value type: a Box would lose Copy
enum Phase {
    Approach,
    Equip,
    Closing,
    Work,
    Publish(Mutation),
}
pub(super) struct DoorMetalJob {
    target: MetalSite,
    action: A,
    ids: Vec<(usize, i32, usize)>,
    ancestry: Vec<(usize, i32, usize, usize, i32)>,
    transfer: Option<(usize, usize)>,
    consume: Vec<usize>,
    phase: Phase,
    route: VecDeque<Square>,
    previous: Square,
    equip: Option<(usize, EquipmentAction)>,
    ticks: u32,
    walk_ticks: u32,
    replans: u8,
    cancelled_close: bool,
}

impl DesktopPlayer {
    // The installed container codec admits only explicit ordinary material
    // bags. Traverse the actual ownership tree, never external inventories.
    fn material_tree(&self) -> Result<MaterialTree, String> {
        let inv = &self.controller.player.inventory;
        let mut stack = vec![inv.root];
        let mut seen = std::collections::HashSet::new();
        let mut handles = std::collections::HashSet::new();
        let mut items = Vec::new();
        let mut ancestry = Vec::new();
        while let Some(c) = stack.pop() {
            let mut children = Vec::new();
            if !seen.insert(c) {
                return Err("cyclic/shared material container".into());
            }
            for &h in &inv
                .containers()
                .get(c)
                .ok_or("missing material container")?
                .items
            {
                let i = inv.items().get(h).ok_or("missing material item")?;
                if i.container != Some(c) || !handles.insert(h) {
                    return Err("invalid material ownership".into());
                }
                items.push(h);
                if let Kind::Bag {
                    container: Some(inner),
                    ..
                } = i.kind
                {
                    if inv.equipment().primary() == Some(h)
                        || inv.equipment().secondary() == Some(h)
                        || inv.equipment().is_worn(h)
                    {
                        continue;
                    }
                    let native = inv.containers().get(inner).ok_or("missing native bag")?.id;
                    ancestry.push((h, i.id, c, inner, native));
                    children.push(inner);
                }
            }
            stack.extend(children.into_iter().rev());
        }
        Ok((items, ancestry))
    }
    fn choose_context_metal(
        &self,
        t: MetalSite,
        action: WindowMenuAction,
    ) -> Result<(A, Vec<usize>, Vec<usize>), String> {
        if self.saved_inventory_origin.is_some()
            && self
                .saved_hand_protection
                .unwrap_or([true; 2])
                .into_iter()
                .any(|b| b)
        {
            return Err("protected native hands".into());
        }
        let inv = &self.controller.player.inventory;
        let (items, _) = self.material_tree()?;
        let valid = |h: usize, ty: &str| {
            items.contains(&h)
                && inv.items().get(h).is_some_and(|i| {
                    i.full_type == ty
                        && i.condition > 0
                        && i.condition <= i.condition_max
                        && !i.broken
                        && !inv.equipment().is_worn(h)
                        && match ty {
                            "Base.BlowTorch" => matches!(i.kind, Kind::Drainable(_)) && i.uses > 0,
                            "Base.MetalBar" => matches!(i.kind, Kind::WindowTool),
                            "Base.SheetMetal" => matches!(i.kind, Kind::Combo),
                            _ => false,
                        }
                })
        };
        let select = |ty: &str, held: Option<usize>| {
            held.filter(|&h| valid(h, ty))
                .or_else(|| items.iter().copied().find(|&h| valid(h, ty)))
        };
        let torch = select("Base.BlowTorch", inv.equipment().primary())
            .ok_or("no usable owned BlowTorch")?;
        if action == WindowMenuAction::RemoveMetal {
            if !t.barricade().is_some_and(|b| {
                b.num_planks() == 0
                    && ((b.metal_health > 0 && b.metal_bar_health == 0)
                        || (b.metal_health == 0 && b.metal_bar_health > 0))
            }) {
                return Err("no character-side metal barricade".into());
            }
            return Ok((A::Remove { torch }, vec![torch], vec![]));
        }
        if t.barricade().is_some() {
            return Err("occupied barricade side".into());
        }
        let bars = action == WindowMenuAction::MetalBars;
        if !bars && action != WindowMenuAction::MetalSheet {
            return Err("not a metal action".into());
        }
        let ty = if bars {
            "Base.MetalBar"
        } else {
            "Base.SheetMetal"
        };
        let material =
            select(ty, inv.equipment().secondary()).ok_or("no admitted metal material")?;
        let n = if bars { 3 } else { 1 };
        if items.iter().filter(|&&h| valid(h, ty)).count() < n {
            return Err("insufficient admitted materials".into());
        }
        // Root matches retain the original RemoveAll order, even when the
        // equipped material is a different item. Only missing matches move.
        let consume = items
            .iter()
            .copied()
            .filter(|&h| inv.items()[h].full_type == ty)
            .take(n)
            .collect::<Vec<_>>();
        if consume.len() != n || consume.iter().any(|&h| !valid(h, ty)) {
            return Err("first reserved materials unavailable or broken".into());
        }
        let mut handles = vec![torch];
        handles.extend(consume.iter().copied());
        if !handles.contains(&material) {
            handles.push(material);
        }
        Ok((
            if bars {
                A::Bars { torch, material }
            } else {
                A::Sheet { torch, material }
            },
            handles,
            consume,
        ))
    }
    fn validate_site(&self, scene: &Scene, t: MetalSite) -> Result<(), String> {
        match t {
            MetalSite::Door(d)
                if scene.door_metal_target(
                    d.door.square,
                    d.door.object_index,
                    d.span.0,
                    &self.controller.player.inventory.key_ids(),
                )? == d =>
            {
                Ok(())
            }
            MetalSite::Window(w) if scene.observe_window(w)? == w => Ok(()),
            _ => Err("stale metal site".into()),
        }
    }
    pub(super) fn window_context_metal_available(
        &self,
        scene: &Scene,
        t: WindowTarget,
        a: WindowMenuAction,
    ) -> bool {
        self.choose_context_metal(t.into(), a).is_ok()
            && scene
                .validate_metal_barricade(MetalBarricadeMutation {
                    target: t,
                    health: if a == WindowMenuAction::RemoveMetal {
                        0
                    } else {
                        2500
                    },
                    bars: a == WindowMenuAction::MetalBars
                        || (a == WindowMenuAction::RemoveMetal
                            && t.barricade.is_some_and(|b| b.metal_bar_health > 0)),
                })
                .is_ok()
    }
    pub fn door_metal_options(
        &self,
        scene: &Scene,
        t: DoorMetalTarget,
    ) -> Vec<(WindowMenuAction, &'static str, bool)> {
        let can = |a| {
            self.choose_context_metal(t.into(), a).is_ok()
                && (!t.door.open
                    || (t.door.outcome == DoorOutcome::Toggle
                        && a != WindowMenuAction::RemoveMetal))
                && self
                    .controller
                    .player
                    .current_square
                    .is_some_and(|s| scene.context_path(s, t.span.0).is_ok())
        };
        if t.barricade.is_none() {
            vec![
                (
                    WindowMenuAction::MetalSheet,
                    "Barricade (metal sheet)",
                    can(WindowMenuAction::MetalSheet),
                ),
                (
                    WindowMenuAction::MetalBars,
                    "Barricade (metal bars)",
                    can(WindowMenuAction::MetalBars),
                ),
            ]
        } else if t.barricade.is_some_and(|b| !b.is_wooden()) {
            vec![(
                WindowMenuAction::RemoveMetal,
                "Remove metal barricade",
                can(WindowMenuAction::RemoveMetal),
            )]
        } else {
            vec![]
        }
    }
    /// Search actual resident sprites and choose the shortest admitted route
    /// to one of the closed edge's two sides. Reject overlapping identities.
    pub fn pick_context_metal_door(
        &self,
        scene: &Scene,
        pixel: [f32; 2],
    ) -> Option<DoorMetalTarget> {
        let start = self.controller.player.current_square?;
        let st = scene.state.as_ref()?;
        let keys = self.controller.player.inventory.key_ids();
        let mut hit: Option<DoorMetalTarget> = None;
        for y in start.1 - 12..=start.1 + 12 {
            for x in start.0 - 12..=start.0 + 12 {
                let square = (x, y, start.2);
                let Some(sq) = st.get_grid_square(x, y, start.2) else {
                    continue;
                };
                for (i, o) in sq.objects.iter().enumerate() {
                    let north = match &o.kind {
                        ObjectKind::IsoDoor(d) => d.north,
                        ObjectKind::IsoThumpable(d) if d.is_door => d.north,
                        _ => continue,
                    };
                    let opposite = if north {
                        (x, y - 1, start.2)
                    } else {
                        (x - 1, y, start.2)
                    };
                    let mut best: Option<(usize, DoorMetalTarget)> = None;
                    let object_hit = Self::sprite_hit(scene, square, i, pixel);
                    for side in [square, opposite] {
                        let Ok(t) = scene.door_metal_target(square, i, side, &keys) else {
                            continue;
                        };
                        // Click on the visible barricade itself, as well as the
                        // actual door; a barricade on the other side is not removed.
                        if !object_hit
                            && !t.barricade.is_some_and(|b| {
                                Self::sprite_hit(scene, b.square, b.object_index, pixel)
                            })
                        {
                            continue;
                        }
                        let Ok(path) = scene.context_path(start, side) else {
                            continue;
                        };
                        if best.as_ref().is_none_or(|(len, _)| path.len() < *len) {
                            best = Some((path.len(), t));
                        }
                    }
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
    pub fn request_door_metal(
        &mut self,
        scene: &Scene,
        t: DoorMetalTarget,
        action: WindowMenuAction,
    ) -> Result<(), String> {
        if t.door.open
            && (t.door.outcome != DoorOutcome::Toggle || action == WindowMenuAction::RemoveMetal)
        {
            return Err("door cannot close for welding".into());
        }
        self.request_context_metal(scene, t.into(), action)
    }
    pub(super) fn request_context_metal(
        &mut self,
        scene: &Scene,
        t: MetalSite,
        action: WindowMenuAction,
    ) -> Result<(), String> {
        if self.window_action_busy()
            || self.controller.fence_climb_pending_or_active()
            || self.controller.rope_pending_or_active()
            || self.controller.player.is_dead()
            || self.controller.player.asleep
            || self.controller.player.aiming
        {
            return Err("busy or unable to weld".into());
        }
        self.validate_site(scene, t)?;
        let (a, handles, consume) = self.choose_context_metal(t, action)?;
        let inv = &self.controller.player.inventory;
        let (_, ancestry) = self.material_tree()?;
        let ids = handles
            .into_iter()
            .map(|h| (h, inv.items()[h].id, inv.items()[h].container.unwrap()))
            .collect::<Vec<_>>();
        let start = self
            .controller
            .player
            .current_square
            .ok_or("actor not resident")?;
        let route = scene.context_path(start, t.span().0)?.into();
        self.door_metal_job = Some(DoorMetalJob {
            target: t,
            action: a,
            ids,
            ancestry,
            consume,
            transfer: None,
            phase: Phase::Approach,
            route,
            previous: start,
            equip: None,
            ticks: 0,
            walk_ticks: 0,
            replans: 0,
            cancelled_close: false,
        });
        Ok(())
    }
    pub(super) fn context_transfer_allowed(&self, item: usize, source: usize, dest: usize) -> bool {
        self.door_metal_job.as_ref().is_some_and(|j| {
            j.phase == Phase::Equip
                && j.transfer == Some((item, source))
                && dest == self.controller.player.inventory.root
                && self.reserved_door_items_valid(j)
        })
    }
    pub(super) fn context_equip_allowed(&self, item: usize, action: EquipmentAction) -> bool {
        self.door_metal_job.as_ref().is_some_and(|j| {
            j.phase == Phase::Equip
                && j.equip == Some((item, action))
                && j.ids.iter().any(|&(h, id, _)| {
                    h == item
                        && self
                            .controller
                            .player
                            .inventory
                            .items()
                            .get(h)
                            .is_some_and(|i| i.id == id)
                })
        })
    }
    fn reserved_door_items_valid(&self, j: &DoorMetalJob) -> bool {
        let inv = &self.controller.player.inventory;
        let Ok((_, ancestry)) = self.material_tree() else {
            return false;
        };
        if ancestry != j.ancestry {
            return false;
        }
        let valid_bag_ids = ancestry.iter().all(|&(h, id, _, inner, native)| {
            inv.items()
                .iter()
                .filter(|i| i.container.is_some() && i.id == id)
                .count()
                == 1
                && inv.containers().get(inner).is_some_and(|c| c.id == native)
                && inv.items().get(h).is_some()
        });
        if !valid_bag_ids {
            return false;
        }
        j.ids.iter().all(|&(h, id, owner)| {
            inv.items().get(h).is_some_and(|i| {
                let c = i.container;
                (c == Some(owner) || (j.transfer == Some((h, owner)) && c == Some(inv.root)))
                    && i.id == id
                    && i.condition > 0
                    && i.condition <= i.condition_max
                    && !i.broken
                    && (i.full_type != "Base.BlowTorch" || i.uses > 0)
                    && !inv.equipment().is_worn(h)
                    && c.and_then(|c| inv.containers().get(c))
                        .is_some_and(|c| c.items.iter().filter(|&&k| k == h).count() == 1)
                    && inv
                        .items()
                        .iter()
                        .filter(|i| i.container.is_some() && i.id == id)
                        .count()
                        == 1
            })
        })
    }
    fn consume_order_valid(&self, j: &DoorMetalJob) -> bool {
        let inv = &self.controller.player.inventory;
        let ty = match j.action {
            A::Bars { .. } => "Base.MetalBar",
            A::Sheet { .. } => "Base.SheetMetal",
            A::Remove { .. } => return true,
        };
        inv.containers()[inv.root]
            .items
            .iter()
            .copied()
            .filter(|&h| inv.items()[h].full_type == ty)
            .take(j.consume.len())
            .eq(j.consume.iter().copied())
    }
    pub(super) fn context_move_vector(&self) -> Option<Vector2> {
        let job = self.door_metal_job.as_ref()?;
        if job.phase != Phase::Approach {
            return None;
        }
        let p = self.position();
        let q = *job.route.front()?;
        let dx = q.0 as f32 + 0.5 - p.x;
        let dy = q.1 as f32 + 0.5 - p.y;
        // Inverse of LocalPlayer.updateMovementFromInput:
        // world=(input.y+input.x,input.y-input.x).
        let mut v = Vector2::new((dx - dy) * 0.5, (dx + dy) * 0.5);
        if v.get_length_squared() > 0.0 {
            v.set_length(1.95);
        }
        Some(v)
    }
    /// Called once before the ordinary player tick. A synchronous close
    /// returns true so the render-side scene can publish its updated sprites.
    pub fn advance_door_metal(
        &mut self,
        scene: &mut Scene,
        clock: Option<&GameClock>,
        worker: Option<&mut AsyncWorldStreamer>,
        ui: &mut LuaInventory,
        cancel: bool,
    ) -> Result<bool, String> {
        let Some(mut job) = self.door_metal_job.take() else {
            return Ok(false);
        };
        if matches!(job.phase, Phase::Publish(_)) {
            self.door_metal_job = Some(job);
            return Ok(false);
        }
        if job.phase == Phase::Closing {
            if cancel {
                job.cancelled_close = true;
            }
            self.door_metal_job = Some(job);
            return Ok(false);
        }
        let result = (|| -> Result<bool, String> {
            if cancel
                || self.controller.player.is_dead()
                || self.controller.player.asleep
                || self.controller.player.aiming
            {
                return Err("door metal action cancelled".into());
            }
            if !self.reserved_door_items_valid(&job)
                || self.validate_site(scene, job.target).is_err()
            {
                return Err("reserved inventory or door changed".into());
            }
            let p = self.position();
            let current = self
                .controller
                .player
                .current_square
                .ok_or("approach square lost")?;
            match job.phase {
                Phase::Approach => {
                    job.walk_ticks += 1;
                    if job.walk_ticks > 1200 {
                        return Err("context approach timed out".into());
                    }
                    // Root-motion direction changes can carry the character into
                    // another resident square before the next input takes effect.
                    // Replan from that observed position, never move/snap it to
                    // the old waypoint or grant collision exemptions.
                    if job
                        .route
                        .front()
                        .is_some_and(|&q| current != q && current != job.previous)
                    {
                        job.replans += 1;
                        if job.replans > 8 {
                            return Err(format!(
                                "context approach repeatedly left route at {current:?}"
                            ));
                        }
                        job.route = scene.context_path(current, job.target.span().0)?.into();
                        job.previous = current;
                        job.ticks = 0;
                    }
                    if let Some(&q) = job.route.front() {
                        if !scene.context_path_edge(job.previous, q) {
                            return Err("context path became blocked or unloaded".into());
                        }
                        if current == q
                            && (p.x - q.0 as f32 - 0.5).hypot(p.y - q.1 as f32 - 0.5) < 0.19
                        {
                            job.previous = q;
                            job.route.pop_front();
                            job.ticks = 0;
                        } else {
                            job.ticks += 1;
                            if job.ticks > 180 {
                                return Err("context approach made no progress".into());
                            }
                        }
                    }
                    if job.route.is_empty() {
                        if current != job.target.span().0 {
                            return Err("context approach did not reach target".into());
                        }
                        job.phase = Phase::Equip;
                    }
                }
                Phase::Equip => {
                    if current != job.target.span().0 {
                        return Err("equipment approach changed".into());
                    }
                    if let Some((h, source)) = job.transfer {
                        if ui.timed_action_active() {
                            return Ok(false);
                        }
                        let root = self.controller.player.inventory.root;
                        if self.controller.player.inventory.items()[h].container != Some(root) {
                            return Err("context transfer interrupted".into());
                        }
                        for (k, _, owner) in &mut job.ids {
                            if *k == h && *owner == source {
                                *owner = root;
                            }
                        }
                        job.transfer = None;
                    }
                    let root = self.controller.player.inventory.root;
                    if let Some(&(h, _, source)) =
                        job.ids.iter().find(|&&(_, _, owner)| owner != root)
                    {
                        if ui.timed_action_active() {
                            return Err("foreign inventory action".into());
                        }
                        ui.queue_context_transfer(self, scene, clock, h, source)?;
                        job.transfer = Some((h, source));
                        return Ok(false);
                    }
                    if !self.consume_order_valid(&job) {
                        return Err("reserved consumption order changed".into());
                    }
                    if let Some((h, mode)) = job.equip {
                        if ui.timed_action_active() {
                            return Ok(false);
                        }
                        let e = self.controller.player.inventory.equipment();
                        if (if mode == EquipmentAction::Primary {
                            e.primary()
                        } else {
                            e.secondary()
                        }) != Some(h)
                        {
                            return Err("context equipment interrupted".into());
                        }
                        job.equip = None;
                    }
                    let (torch, material) = match job.action {
                        A::Sheet { torch, material } | A::Bars { torch, material } => {
                            (torch, Some(material))
                        }
                        A::Remove { torch } => (torch, None),
                    };
                    let e = self.controller.player.inventory.equipment();
                    let need = if e.primary() != Some(torch) || e.secondary() == Some(torch) {
                        Some((torch, EquipmentAction::Primary))
                    } else {
                        material
                            .filter(|&m| e.secondary() != Some(m) || e.primary() == Some(m))
                            .map(|m| (m, EquipmentAction::Secondary))
                    };
                    if let Some((h, mode)) = need {
                        if ui.timed_action_active() {
                            return Err("foreign inventory action".into());
                        }
                        ui.queue_context_equip(
                            self,
                            scene,
                            clock,
                            h,
                            mode == EquipmentAction::Primary,
                        )?;
                        job.equip = Some((h, mode));
                        return Ok(false);
                    }
                    if let MetalSite::Door(d) = job.target {
                        if d.door.open {
                            if let Some(w) = worker {
                                w.close_door_for_metal(d)?;
                                self.await_door_mutation(d.door);
                                job.phase = Phase::Closing;
                                return Ok(false);
                            }
                            if !scene.close_door_for_metal_unrebuilt(d)? {
                                return Err("door did not close".into());
                            }
                            scene.rebuild();
                            let after = scene.observe_door_metal(d)?;
                            job.target = after.into();
                            if after.door.open {
                                return Err("door remained open".into());
                            }
                            return Ok(true);
                        }
                    }
                    let remove = matches!(job.action, A::Remove { .. });
                    if self.metal_preflight(
                        scene,
                        job.target,
                        remove,
                        matches!(job.action, A::Bars { .. }),
                    )? != job.action
                    {
                        return Err("context tool or material changed".into());
                    }
                    let p = &self.controller.player;
                    let aux = WindowAuxAction::MetalWork {
                        remove,
                        welding: p.perk_level("MetalWelding"),
                    };
                    let duration = DesktopInventory::timing(p, self.assets.inventory_sandbox())?
                        .adjust_max_time(f64::from(
                            aux.duration(p.perk_level("Woodwork"), p.has_trait("Handy")),
                        ))? as i32;
                    self.controller.request_window_aux_duration(
                        job.target.span().0,
                        job.target.span().1,
                        aux,
                        duration as f32,
                    )?;
                    job.phase = Phase::Work;
                }
                Phase::Work => {
                    if current != job.target.span().0
                        || self.metal_preflight(
                            scene,
                            job.target,
                            matches!(job.action, A::Remove { .. }),
                            matches!(job.action, A::Bars { .. }),
                        )? != job.action
                        || !self.controller.window_action_pending_or_active()
                    {
                        return Err("door welding interrupted".into());
                    }
                }
                _ => unreachable!(),
            }
            Ok(false)
        })();
        match result {
            Ok(changed) => {
                self.door_metal_job = Some(job);
                Ok(changed)
            }
            Err(e) => {
                if let Some((h, c)) = job.transfer {
                    ui.cancel_context_transfer(h, c)?;
                }
                if job.equip.is_some() {
                    ui.cancel_context_equip()?;
                }
                self.controller.cancel_window_action();
                Err(e)
            }
        }
    }
    pub fn acknowledge_metal_close(
        &mut self,
        scene: &Scene,
        target: DoorTarget,
        result: &Result<bool, String>,
    ) -> Result<(), String> {
        let Some(mut j) = self.door_metal_job.take() else {
            return Ok(());
        };
        if j.phase != Phase::Closing || !matches!(j.target,MetalSite::Door(d) if d.door==target) {
            self.door_metal_job = Some(j);
            return Ok(());
        }
        if !matches!(result, Ok(true)) || j.cancelled_close {
            return Ok(());
        }
        let MetalSite::Door(d) = j.target else {
            return Err("not a door closure".into());
        };
        let after = scene.observe_door_metal(d)?;
        j.target = after.into();
        if after.door.open {
            return Err("worker did not close selected door".into());
        }
        j.phase = Phase::Equip;
        self.door_metal_job = Some(j);
        Ok(())
    }
    /// Consumes only the controller's exact welding event for this job.
    /// Inventory/XP/RNG publish only after the authoritative worker accepts.
    pub fn complete_door_metal_event(
        &mut self,
        scene: &mut Scene,
        clock: Option<&GameClock>,
        worker: Option<&mut AsyncWorldStreamer>,
    ) -> Result<bool, String> {
        if !self
            .door_metal_job
            .as_ref()
            .is_some_and(|j| j.phase == Phase::Work)
        {
            return Ok(false);
        }
        let Some((a, b, event)) = self.controller.take_window_mutation() else {
            return Ok(false);
        };
        let mut j = self.door_metal_job.take().unwrap();
        if event != WindowMutation::MetalWorkReady
            || (a, b) != j.target.span()
            || self.controller.player.current_square != Some(a)
            || !self.reserved_door_items_valid(&j)
            || !self.consume_order_valid(&j)
            || self.metal_preflight(
                scene,
                j.target,
                matches!(j.action, A::Remove { .. }),
                matches!(j.action, A::Bars { .. }),
            )? != j.action
        {
            self.controller.cancel_window_action();
            return Err("stale door welding event".into());
        }
        let (inventory, xp, rng) = match j.target {
            MetalSite::Door(d) => {
                let (m, inventory, xp, rng) = self.stage_metal_work(scene, clock, d, j.action)?;
                if let Some(w) = worker {
                    w.apply_door_metal_mutation(m)?;
                    j.phase = Phase::Publish(m);
                    self.door_metal_job = Some(j);
                } else {
                    scene.apply_metal_barricade_unrebuilt(m)?;
                    scene.rebuild();
                }
                (inventory, xp, rng)
            }
            MetalSite::Window(t) => {
                let (m, inventory, xp, rng) = self.stage_metal_work(scene, clock, t, j.action)?;
                if let Some(w) = worker {
                    w.apply_metal_mutation(m)?;
                    self.metal_publication = Some(m);
                    self.await_window_mutation(t, WindowMutation::MetalWorkReady);
                } else {
                    scene.apply_metal_barricade_unrebuilt(m)?;
                    scene.rebuild();
                }
                (inventory, xp, rng)
            }
        };
        self.controller.player.inventory = inventory;
        self.controller.player.xp = xp;
        self.rng = rng;
        Ok(true)
    }
    pub fn acknowledge_door_metal(&mut self, scene: &Scene, m: Mutation) -> Result<(), String> {
        let j = self
            .door_metal_job
            .take()
            .ok_or("unexpected door metal publication")?;
        if j.phase != Phase::Publish(m) {
            self.door_metal_job = Some(j);
            return Err("wrong door metal acknowledgement".into());
        }
        let after = scene.observe_door_metal(m.target)?;
        let valid = if m.health == 0 {
            after.barricade.is_none()
        } else {
            after.barricade.is_some_and(|b| {
                b.num_planks() == 0
                    && b.metal_health == if m.bars { 0 } else { m.health }
                    && b.metal_bar_health == if m.bars { m.health } else { 0 }
            })
        };
        if !valid || after.door.open {
            return Err("published door metal state mismatch".into());
        }
        Ok(())
    }
}
