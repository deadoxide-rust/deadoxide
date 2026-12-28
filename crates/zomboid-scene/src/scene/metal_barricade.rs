//! Original metal barricade actions for admitted resident windows and doors.
use super::{
    checked_door, DoorTarget, IsoDirections, IsoFlagType, ObjectKind, Scene, TraversalSpan,
    WindowBarricadeTarget, WindowTarget,
};
use zomboid_engine::zombie::inventory::runtime::{item::Kind, ContainerId, ItemId, World};
use zomboid_engine::zombie::iso::{
    iso_grid_square::GetSquare,
    iso_object::{IsoBarricade, IsoObject},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetalBarricadeAction {
    Sheet { torch: ItemId, material: ItemId },
    Bars { torch: ItemId, material: ItemId },
    Remove { torch: ItemId },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetalBarricadeMutation<T = WindowTarget> {
    pub target: T,
    pub health: i32,
    pub bars: bool,
}
pub fn metal_strength(welding: i32, woodwork: i32) -> f32 {
    let l = if (2..=10).contains(&welding) {
        welding
    } else {
        woodwork
    };
    match l {
        2 => 1.1,
        3 => 1.14,
        4 => 1.18,
        5 => 1.22,
        6 => 1.26,
        7 => 1.3,
        8 => 1.34,
        9 => 1.4,
        10 => 1.5,
        _ => 1.0,
    }
}
/// Exact closed-edge identity, independent of which sprite edge an open door presents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorMetalTarget {
    pub door: DoorTarget,
    pub span: TraversalSpan,
    pub barricade: Option<WindowBarricadeTarget>,
    pub opposite_barricade: Option<WindowBarricadeTarget>,
    native_identity: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetalSite {
    Window(WindowTarget),
    Door(DoorMetalTarget),
}
impl From<WindowTarget> for MetalSite {
    fn from(t: WindowTarget) -> Self {
        Self::Window(t)
    }
}
impl From<DoorMetalTarget> for MetalSite {
    fn from(t: DoorMetalTarget) -> Self {
        Self::Door(t)
    }
}
impl MetalSite {
    pub fn square(self) -> (i32, i32, i32) {
        match self {
            Self::Window(t) => t.square,
            Self::Door(t) => t.door.square,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Window(t) => t.object_index,
            Self::Door(t) => t.door.object_index,
        }
    }
    pub fn span(self) -> TraversalSpan {
        match self {
            Self::Window(t) => t.span,
            Self::Door(t) => t.span,
        }
    }
    pub fn north(self) -> bool {
        match self {
            Self::Window(t) => t.north,
            Self::Door(t) => t.door.north,
        }
    }
    pub fn barricade(self) -> Option<WindowBarricadeTarget> {
        match self {
            Self::Window(t) => t.barricade,
            Self::Door(t) => t.barricade,
        }
    }
}
fn direction(t: MetalSite) -> IsoDirections {
    if t.square() == t.span().0 {
        if t.north() {
            IsoDirections::N
        } else {
            IsoDirections::W
        }
    } else if t.north() {
        IsoDirections::S
    } else {
        IsoDirections::E
    }
}
fn sprite_name(d: IsoDirections, bars: bool, h: i32) -> String {
    let n = if bars {
        match d {
            IsoDirections::W => 55,
            IsoDirections::N => 53,
            IsoDirections::E => 52,
            _ => 54,
        }
    } else {
        (match d {
            IsoDirections::W => 24,
            IsoDirections::N => 25,
            IsoDirections::E => 28,
            _ => 29,
        }) + if h <= 2500 { 2 } else { 0 }
    };
    format!("constructedobjects_01_{n}")
}
fn owned(w: &World<'_>, root: ContainerId, id: ItemId, ty: &str) -> Result<(), String> {
    let i = w.items.get(id).ok_or("missing equipped item")?;
    if i.full_type != ty
        || i.container != Some(root)
        || !w
            .containers
            .get(root)
            .is_some_and(|c| c.items.iter().filter(|&&h| h == id).count() == 1)
    {
        return Err(format!("expected owned equipped {ty}"));
    }
    Ok(())
}
impl Scene {
    /// IsoBarricade.GetBarricadeForCharacter / IsoDoor.isBarricadeAllowed /
    /// IsoThumpable.isBarricadeAllowed. Use the closed edge, not the swung leaf.
    pub fn door_metal_target(
        &self,
        square: (i32, i32, i32),
        index: usize,
        start: (i32, i32, i32),
        keys: &[i32],
    ) -> Result<DoorMetalTarget, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let owner = st
            .get_grid_square(square.0, square.1, square.2)
            .ok_or("door owner not resident")?;
        let obj = owner.objects.get(index).ok_or("stale door index")?;
        let north = match &obj.kind {
            ObjectKind::IsoDoor(d) => d.north,
            ObjectKind::IsoThumpable(d)
                if d.is_door && d.can_barricade && !d.is_door_frame && !d.block_all_the_square =>
            {
                d.north
            }
            _ => return Err("door cannot be barricaded".into()),
        };
        let opposite = if north {
            (square.0, square.1 - 1, square.2)
        } else {
            (square.0 - 1, square.1, square.2)
        };
        if start != square && start != opposite {
            return Err("not on door edge".into());
        }
        let end = if start == square { opposite } else { square };
        let dir = if north {
            if start == square {
                IsoDirections::N
            } else {
                IsoDirections::S
            }
        } else if start == square {
            IsoDirections::W
        } else {
            IsoDirections::E
        };
        let door = checked_door(st, start, dir, square, index, keys)?;
        if door.double_door || door.garage {
            return Err("grouped door cannot be barricaded".into());
        }
        if let ObjectKind::IsoThumpable(d) = &obj.kind {
            if d.locked_by_padlock || d.locked_by_code != 0 {
                return Err("locked constructed door outside metal action scope".into());
            }
        }
        let sm = &st.world.sprites;
        let mut sides = [None, None];
        for (side, coords) in [start, end].into_iter().enumerate() {
            let sq = st
                .get_grid_square(coords.0, coords.1, coords.2)
                .ok_or("door edge not resident")?;
            if !sq.has(IsoFlagType::solidfloor)
                || sq.get_floor(sm).is_none()
                || sq.has_stairs()
                || sq.get_sloped_surface_direction(&st.world.alias).is_some()
                || [
                    IsoFlagType::solid,
                    IsoFlagType::solidtrans,
                    IsoFlagType::water,
                    IsoFlagType::bed,
                ]
                .into_iter()
                .any(|f| sq.has(f))
            {
                return Err("unsupported door approach floor".into());
            }
            let face = if side == 0 { dir } else { dir.rot180() };
            for (oi, o) in sq.objects.iter().enumerate() {
                if std::ptr::eq(o, obj) {
                    continue;
                }
                if super::door_context_edge(st, o, true)
                    == Some(if north {
                        IsoDirections::N
                    } else {
                        IsoDirections::W
                    })
                    && coords == square
                {
                    return Err("competing door edge".into());
                }
                if let ObjectKind::IsoBarricade(b) = &o.kind {
                    if b.direction != face {
                        continue;
                    }
                    if !o.special
                        || sides[side].is_some()
                        || b.sprite_name().is_none()
                        || o.sprite.and_then(|s| sm.sprite(s).name.as_deref())
                            != b.sprite_name().as_deref()
                    {
                        return Err("ambiguous door barricade".into());
                    }
                    sides[side] = Some(WindowBarricadeTarget {
                        square: coords,
                        object_index: oi,
                        plank_health: b.plank_health,
                        metal_health: b.metal_health,
                        metal_bar_health: b.metal_bar_health,
                    });
                }
            }
        }
        if !zomboid_engine::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
            st,
            &st.world.alias,
            start.0 as f32 + 0.5,
            start.1 as f32 + 0.5,
            start.2 as f32,
            18,
        )? {
            return Err("door approach is obstructed".into());
        }
        let dictionary = st
            .stream
            .as_ref()
            .and_then(|s| s.save.as_ref())
            .or(st.fixed_save.as_ref())
            .map(|s| &s.dictionary);
        let record = zomboid_engine::zombie::iso::chunk_save_writer::native_door_record(
            obj, sm, dictionary,
        )?;
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        record.hash(&mut hash);
        Ok(DoorMetalTarget {
            door,
            span: (start, end),
            barricade: sides[0],
            opposite_barricade: sides[1],
            native_identity: hash.finish(),
        })
    }
    pub fn observe_door_metal(&self, t: DoorMetalTarget) -> Result<DoorMetalTarget, String> {
        let key = [t.door.resolved_key_id];
        let keys = if t.door.matching_key { &key[..] } else { &[] };
        let current = self.door_metal_target(t.door.square, t.door.object_index, t.span.0, keys)?;
        if current.door.closed_sprite_id != t.door.closed_sprite_id
            || current.door.open_sprite_id != t.door.open_sprite_id
            || current.door.thumpable != t.door.thumpable
            || current.span != t.span
        {
            return Err("stale door metal identity".into());
        }
        Ok(current)
    }
    pub fn validate_metal_barricade<T: Into<MetalSite> + Copy>(
        &self,
        m: MetalBarricadeMutation<T>,
    ) -> Result<(), String> {
        let t = m.target.into();
        match t {
            MetalSite::Window(w) => {
                self.revalidate_window(w)?;
            }
            MetalSite::Door(d) => {
                if self.observe_door_metal(d)? != d {
                    return Err("stale door metal state".into());
                }
                if d.door.open {
                    return Err("close door before metal work".into());
                }
            }
        }
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if let Some(save) = st
            .stream
            .as_ref()
            .and_then(|s| s.save.as_ref())
            .or(st.fixed_save.as_ref())
        {
            save.construction_zones.as_ref().map_err(Clone::clone)?;
        }
        if m.health == 0 {
            let b = t.barricade().ok_or("no character-side metal barricade")?;
            if b.num_planks() != 0
                || (if m.bars {
                    b.metal_bar_health <= 0 || b.metal_health > 0
                } else {
                    b.metal_health <= 0 || b.metal_bar_health > 0
                })
            {
                return Err("wrong barricade variant".into());
            }
            if t.span().0 == t.square() && b.object_index <= t.index() {
                return Err("removal shifts edge identity".into());
            }
        } else if !(1..=7500).contains(&m.health)
            || t.barricade().is_some()
            || !st.world.sprites.named_map.contains_key(&sprite_name(
                direction(t),
                m.bars,
                m.health,
            ))
        {
            return Err("occupied side, invalid health or missing metal barricade sprite".into());
        }
        Ok(())
    }
    /// Caller supplies equipped primary/secondary identities and an isolated
    /// inventory World; discard staging on error. Scene stays untouched.
    pub fn prepare_metal_barricade<T: Into<MetalSite> + Copy>(
        &self,
        t: T,
        w: &mut World<'_>,
        root: ContainerId,
        a: MetalBarricadeAction,
        strength: f32,
    ) -> Result<MetalBarricadeMutation<T>, String> {
        let torch = match a {
            MetalBarricadeAction::Sheet { torch, .. }
            | MetalBarricadeAction::Bars { torch, .. }
            | MetalBarricadeAction::Remove { torch } => torch,
        };
        owned(w, root, torch, "Base.BlowTorch")?;
        if !matches!(w.items[torch].kind, Kind::Drainable(_))
            || w.items[torch].uses <= 0
            || w.items[torch].broken
        {
            return Err("usable blowtorch required".into());
        }
        let m = match a {
            MetalBarricadeAction::Bars { material, .. } => {
                owned(w, root, material, "Base.MetalBar")?;
                let i = &w.items[material];
                if !matches!(i.kind, Kind::WindowTool)
                    || i.condition <= 0
                    || i.condition_max <= 0
                    || i.condition > i.condition_max
                    || !strength.is_finite()
                    || !(1.0..=1.5).contains(&strength)
                {
                    return Err("invalid bar material or strength".into());
                }
                let condition = i.condition;
                let consume: Vec<_> = w.containers[root]
                    .items
                    .iter()
                    .copied()
                    .filter(|&j| {
                        w.items
                            .get(j)
                            .is_some_and(|i| i.full_type == "Base.MetalBar")
                    })
                    .take(3)
                    .collect();
                if consume.len() != 3 {
                    return Err("three root MetalBar items required".into());
                }
                for &j in &consume {
                    owned(w, root, j, "Base.MetalBar")?;
                    if !matches!(w.items[j].kind, Kind::WindowTool)
                        || w.items[j].condition_max != i.condition_max
                    {
                        return Err("unsupported bar material codec or condition maximum".into());
                    }
                }
                let health = ((condition as f32 / i.condition_max as f32 * 5000.0) as i32 as f32
                    * strength) as i32;
                let m = MetalBarricadeMutation {
                    target: t,
                    health,
                    bars: true,
                };
                self.validate_metal_barricade(m)?;
                for j in consume {
                    w.remove_item(root, j)?;
                }
                m
            }
            MetalBarricadeAction::Sheet { material, .. } => {
                owned(w, root, material, "Base.SheetMetal")?;
                let i = &w.items[material];
                if !matches!(i.kind, Kind::Combo)
                    || i.condition <= 0
                    || i.condition_max <= 0
                    || i.condition > i.condition_max
                    || !strength.is_finite()
                    || !(1.0..=1.5).contains(&strength)
                {
                    return Err("invalid sheet material or strength".into());
                }
                let health = ((i.condition as f32 / i.condition_max as f32 * 5000.0) as i32 as f32
                    * strength) as i32;
                let m = MetalBarricadeMutation {
                    target: t,
                    health,
                    bars: false,
                };
                self.validate_metal_barricade(m)?;
                // Lua RemoveAll consumes first matching root item, but uses
                // secondary-hand condition. Bound to identical admitted type.
                let consume = w.containers[root]
                    .items
                    .iter()
                    .copied()
                    .find(|&j| w.items[j].full_type == "Base.SheetMetal")
                    .ok_or("sheet missing")?;
                if !matches!(w.items[consume].kind, Kind::Combo)
                    || w.items[consume].container != Some(root)
                {
                    return Err("unsupported sheet ownership".into());
                }
                w.remove_item(root, consume)?;
                m
            }
            MetalBarricadeAction::Remove { .. } => {
                let b = t.into().barricade().ok_or("no character-side barricade")?;
                let bars = b.metal_bar_health > 0 && b.metal_health <= 0;
                let m = MetalBarricadeMutation {
                    target: t,
                    health: 0,
                    bars,
                };
                self.validate_metal_barricade(m)?;
                let ty = if bars {
                    "Base.MetalBar"
                } else {
                    "Base.SheetMetal"
                };
                let i = w
                    .create_item(ty)?
                    .ok_or("missing original metal material script")?;
                if bars && !matches!(w.items[i].kind, Kind::WindowTool) {
                    return Err("returned MetalBar codec not admitted".into());
                }
                let condition = if bars {
                    // IsoBarricade.removeMetalBar uses MIN, not MAX, and
                    // nominal health 3000 even when addMetalBar used 5000.
                    (w.items[i].condition_max as f32
                        * (b.metal_bar_health as f32 / 3000.0).min(1.0))
                    .min(1.0) as i32
                } else {
                    (w.items[i].condition_max as f32 * (b.metal_health as f32 / 5000.0).min(1.0))
                        .max(1.0) as i32
                };
                w.set_condition(i, condition)?;
                if w.add_item(root, i)? != i {
                    return Err("returned metal ID collision".into());
                }
                if bars {
                    // ISUnbarricadeAction.complete creates two further bars
                    // and copies the first returned bar's condition.
                    let condition = w.items[i].condition;
                    for _ in 0..2 {
                        let j = w
                            .create_item(ty)?
                            .ok_or("missing original MetalBar script")?;
                        if !matches!(w.items[j].kind, Kind::WindowTool) {
                            return Err("returned MetalBar codec not admitted".into());
                        }
                        w.set_condition(j, condition)?;
                        if w.add_item(root, j)? != j {
                            return Err("returned metal bar ID collision".into());
                        }
                    }
                }
                m
            }
        };
        w.use_item(torch)?;
        Ok(m)
    }
    pub fn apply_metal_barricade_unrebuilt<T: Into<MetalSite> + Copy>(
        &mut self,
        m: MetalBarricadeMutation<T>,
    ) -> Result<(), String> {
        self.validate_metal_barricade(m)?;
        let t = m.target.into();
        let side = t.span().0;
        let dir = direction(t);
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let sprite = if m.health > 0 {
            Some(
                *st.world
                    .sprites
                    .named_map
                    .get(&sprite_name(dir, m.bars, m.health))
                    .ok_or("missing metal sprite")?,
            )
        } else {
            None
        };
        let ci = st
            .chunk(side.0, side.1)
            .ok_or("barricade chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(side.0.rem_euclid(8), side.1.rem_euclid(8), side.2)
            .ok_or("barricade square not resident")?;
        // ISBarricadeAction/ISUnbarricadeAction -> buildUtil.setHaveConstruction:
        // mark the object's square's original zone, not the actor's side.
        if let Some(save) = st
            .stream
            .as_mut()
            .and_then(|s| s.save.as_mut())
            .or(st.fixed_save.as_mut())
        {
            if let Some(zones) = save.construction_zones.as_mut().map_err(|e| e.clone())? {
                zones.mark(&st.world.meta_grid, t.square())?;
            }
        }
        if let Some(old) = t.barricade() {
            sq.remove_object(old.object_index);
        } else {
            let mut obj = IsoObject::new(
                ObjectKind::IsoBarricade(IsoBarricade {
                    direction: dir,
                    plank_health: [0; 4],
                    metal_health: if m.bars { 0 } else { m.health },
                    metal_bar_health: if m.bars { m.health } else { 0 },
                }),
                sprite,
            );
            obj.special = true;
            let index = if side == t.square() {
                t.index() + 1
            } else if let Some(i) = sq.objects.iter().position(|o| {
                matches!(o.kind, ObjectKind::IsoCurtain(_))
                    && o.get_type(&st.world.sprites) == super::curtain_type(dir)
            }) {
                i
            } else {
                sq.objects
                    .iter()
                    .rposition(|o| o.has_property(&st.world.sprites, IsoFlagType::solidfloor))
                    .map_or(sq.objects.len(), |i| i + 1)
            };
            sq.insert_object(index, obj);
        }
        sq.recalc_properties(&st.world.sprites);
        self.touch_window_square(side);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_sprite_variants() {
        assert_eq!(
            sprite_name(IsoDirections::N, false, 2501),
            "constructedobjects_01_25"
        );
        assert_eq!(
            sprite_name(IsoDirections::N, false, 2500),
            "constructedobjects_01_27"
        );
        assert_eq!(
            sprite_name(IsoDirections::E, true, 5000),
            "constructedobjects_01_52"
        );
        assert_eq!(metal_strength(1, 10), 1.5);
        assert_eq!(metal_strength(2, 10), 1.1);
    }
    #[test]
    #[ignore = "requires installed game and original MetalBarricadeFixtureProbe output"]
    fn original_metal_sheet_native_roundtrip() -> anyhow::Result<()> {
        original_metal_native_roundtrip(false)
    }
    #[test]
    #[ignore = "requires installed game and original MetalBarricadeFixtureProbe output"]
    fn original_metal_bars_native_roundtrip() -> anyhow::Result<()> {
        original_metal_native_roundtrip(true)
    }
    #[test]
    #[ignore = "requires original DoorMetalFixtureProbe output and installed assets"]
    fn original_door_metal_admission_and_stale_state() -> anyhow::Result<()> {
        use zomboid_engine::zombie::inventory::runtime::Scripts;
        use zomboid_engine::zombie::sandbox_options::SandboxOptions;
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../target/oracle/door-metal-probe/pz-oracle-door-metal/Saves/Multiplayer/oracle",
        );
        let save = super::super::SaveFiles::open(
            &root,
            &dir,
            crate::scene::Arc::new(crate::scene::ScriptManager::load(&root).unwrap()),
        )?;
        let mut scene = super::super::load_streaming(&root, Some(&dir), 8283.5, 11667.5, 2, false)?;
        let ord = (8283, 11667, 0);
        let built = (8285, 11669, 0);
        let get = |s: &Scene, q, side| {
            s.door_metal_target(q, 1, side, &[])
                .map_err(anyhow::Error::msg)
        };
        let open = get(&scene, ord, ord)?;
        assert!(open.door.open);
        assert!(scene
            .validate_metal_barricade(MetalBarricadeMutation {
                target: open,
                health: 2500,
                bars: false
            })
            .is_err());
        assert!(scene
            .close_door_for_metal_unrebuilt(open)
            .map_err(anyhow::Error::msg)?);
        assert!(scene.close_door_for_metal_unrebuilt(open).is_err());
        assert!(scene
            .door_metal_target((8285, 11665, 0), 1, (8285, 11665, 0), &[])
            .is_err());
        let t = get(&scene, built, built)?;
        let ci = scene
            .state
            .as_ref()
            .unwrap()
            .chunk(built.0, built.1)
            .unwrap();
        // Concurrent damage to the selected original native constructed door.
        let st = scene.state.as_mut().unwrap();
        let o = &mut st.chunks[ci].get_grid_square_mut(5, 5, 0).unwrap().objects[1];
        let ObjectKind::IsoThumpable(d) = &mut o.kind else {
            unreachable!()
        };
        d.health -= 1;
        assert!(scene
            .apply_metal_barricade_unrebuilt(MetalBarricadeMutation {
                target: t,
                health: 2500,
                bars: true
            })
            .is_err());
        let t = get(&scene, built, built)?;
        let scripts = Scripts::from_dictionary(&save.scripts, &save.dictionary);
        let mut w = World::new(&scripts, SandboxOptions::default(), 1.0, 42);
        let inv = w.new_container("inventory", 50);
        let torch = w
            .add_item_type(inv, "Base.BlowTorch")
            .map_err(anyhow::Error::msg)?
            .unwrap();
        let sheet = w
            .add_item_type(inv, "Base.SheetMetal")
            .map_err(anyhow::Error::msg)?
            .unwrap();
        let bar = w
            .add_item_type(inv, "Base.MetalBar")
            .map_err(anyhow::Error::msg)?
            .unwrap();
        let uses = w.items[torch].uses;
        let items = w.containers[inv].items.clone();
        let a = MetalBarricadeAction::Bars {
            torch,
            material: bar,
        };
        assert!(scene
            .prepare_metal_barricade(t, &mut w, inv, a, 1.)
            .is_err());
        assert!(scene
            .prepare_metal_barricade(
                t,
                &mut w,
                inv,
                MetalBarricadeAction::Sheet {
                    torch: bar,
                    material: sheet
                },
                1.
            )
            .is_err());
        w.set_current_uses(torch, 0);
        assert!(scene
            .prepare_metal_barricade(
                t,
                &mut w,
                inv,
                MetalBarricadeAction::Sheet {
                    torch,
                    material: sheet
                },
                1.
            )
            .is_err());
        assert_eq!(w.containers[inv].items, items);
        assert_eq!(w.items[torch].uses, 0);
        w.set_current_uses(torch, uses);
        // Both opposite-facing directions, no crossing through the closed
        // leaf. Install on the opposite square, then remove on that side.
        for (q, side, dir) in [
            (ord, (ord.0, ord.1 - 1, 0), IsoDirections::S),
            (built, (built.0 - 1, built.1, 0), IsoDirections::E),
        ] {
            let t = get(&scene, q, side)?;
            assert!(!scene.context_path_edge(q, side));
            assert!(
                scene
                    .context_path(q, side)
                    .map_err(anyhow::Error::msg)?
                    .len()
                    > 1
            );
            scene
                .apply_metal_barricade_unrebuilt(MetalBarricadeMutation {
                    target: t,
                    health: 2500,
                    bars: true,
                })
                .map_err(anyhow::Error::msg)?;
            let after = get(&scene, q, side)?;
            let b = after.barricade.unwrap();
            assert_eq!(b.square, side);
            assert_eq!(b.object_index, 1);
            let st = scene.state.as_ref().unwrap();
            let o = &st.get_grid_square(side.0, side.1, 0).unwrap().objects[b.object_index];
            assert!(
                matches!(&o.kind,ObjectKind::IsoBarricade(bar) if bar.direction==dir&&bar.metal_bar_health==2500)
            );
            assert_eq!(
                o.sprite
                    .and_then(|r| st.world.sprites.sprite(r).name.as_deref()),
                Some(sprite_name(dir, true, 2500).as_str())
            );
            let other = get(&scene, q, q)?;
            assert!(other.barricade.is_none() && other.opposite_barricade == Some(b));
            assert!(scene
                .validate_metal_barricade(MetalBarricadeMutation {
                    target: other,
                    health: 0,
                    bars: true
                })
                .is_err());
            scene
                .apply_metal_barricade_unrebuilt(MetalBarricadeMutation {
                    target: after,
                    health: 0,
                    bars: true,
                })
                .map_err(anyhow::Error::msg)?;
            assert!(get(&scene, q, side)?.barricade.is_none());
        }
        Ok(())
    }
    fn original_metal_native_roundtrip(bars: bool) -> anyhow::Result<()> {
        use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
        use zomboid_engine::zombie::inventory::{
            inventory_item_factory::InventoryItemFactory, runtime::Scripts,
        };
        use zomboid_engine::zombie::iso::{chunk_save::SaveLoadContext, iso_chunk::IsoChunk};
        use zomboid_engine::zombie::sandbox_options::SandboxOptions;
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let dir=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(if bars {"../../target/oracle/bars-player-probe/pz-oracle-bars-player/Saves/Multiplayer/oracle"} else {"../../target/oracle/metal-barricade-probe/pz-oracle-metal-barricade/Saves/Multiplayer/oracle"});
        let save = super::super::SaveFiles::open(
            &root,
            &dir,
            crate::scene::Arc::new(crate::scene::ScriptManager::load(&root).unwrap()),
        )?;
        let mut scene = super::super::load_streaming(&root, None, 8283.5, 11667.5, 4, false)?;
        let factory = InventoryItemFactory::new(
            &save.dictionary,
            &save.scripts,
            save.recorded_media.clone(),
            &save.recorded_media_lua,
        );
        let mut rng = RandAbstract::new(zomboid_engine::java::Random::new(0));
        let mut load = |st: &mut super::super::SceneState,
                        name: &str|
         -> anyhow::Result<IsoChunk> {
            let mut ctx = SaveLoadContext {
                sprites: &mut st.world.sprites,
                alias: &st.world.alias,
                dictionary: &save.dictionary,
                items: &factory,
                meta_grid: &mut st.world.meta_grid,
                rand: &mut rng,
                has_lot_header: false,
            };
            let ch =
                IsoChunk::load_from_buffer(&std::fs::read(dir.join(name))?, 1035, 1458, &mut ctx)
                    .map_err(anyhow::Error::msg)?;
            let meta = ch.save.as_ref().unwrap();
            assert!(!meta.crc_mismatch && !meta.length_mismatch);
            Ok(ch)
        };
        let st = scene.state.as_mut().unwrap();
        let before = if bars {
            None
        } else {
            Some(load(st, "fixture_before.bin")?)
        };
        let original = load(
            st,
            if bars {
                "fixture_bars.bin"
            } else {
                "fixture_sheet.bin"
            },
        )?;
        let removed = load(
            st,
            if bars {
                "fixture_bars_removed.bin"
            } else {
                "fixture_removed.bin"
            },
        )?;
        if let Some(before) = before {
            assert_eq!(
                before.get_grid_square(3, 3, 0).unwrap().objects.len(),
                removed.get_grid_square(3, 3, 0).unwrap().objects.len()
            );
        }
        if bars {
            assert!(!removed
                .get_grid_square(3, 3, 0)
                .unwrap()
                .objects
                .iter()
                .any(|o| matches!(o.kind, ObjectKind::IsoBarricade(_))));
        }
        let expected = original
            .get_grid_square(3, 3, 0)
            .unwrap()
            .objects
            .iter()
            .find(|o| matches!(o.kind, ObjectKind::IsoBarricade(_)))
            .unwrap();
        // Use an admitted actual authored window, not the unsupported saved
        // window geometry in the controlled Java chunk. Compare the exact
        // resulting original native barricade class and sprite independently.
        let (_, _, t) = scene
            .find_window_aux_fixture()
            .expect("authored window with clear adjacent floors");
        let (x, y, z) = t.span.0;
        let (lx, ly) = (x.rem_euclid(8), y.rem_euclid(8));
        let st = scene.state.as_ref().unwrap();
        let ci = st.chunk(x, y).unwrap();
        let count = st.chunks[ci]
            .get_grid_square(lx, ly, z)
            .unwrap()
            .objects
            .len();
        eprintln!("metal sheet authored fixture {t:?}");
        let scripts = Scripts::from_dictionary(&save.scripts, &save.dictionary);
        let mut w = World::new(&scripts, SandboxOptions::default(), 1.0, 42);
        if bars {
            use zomboid_engine::java_nio::{ByteBuffer, ByteBufferWriter};
            let mut check = World::new(&scripts, SandboxOptions::default(), 1.0, 42);
            let raw = std::fs::read(dir.join("fixture_bar_modified.bin"))?;
            let mut frame = ByteBufferWriter::new();
            frame.put_int(raw.len() as i32);
            frame.put_bytes(&raw);
            assert!(
                check
                    .load_item(&mut ByteBuffer::wrap(frame.bytes()), 249)
                    .is_err(),
                "modified weapon fields silently accepted"
            );
        }
        let inv = w.new_container("inventory", 50);
        let torch = w
            .add_item_type(inv, "Base.BlowTorch")
            .map_err(anyhow::Error::msg)?
            .unwrap();
        let ty = if bars {
            "Base.MetalBar"
        } else {
            "Base.SheetMetal"
        };
        let first = w
            .add_item_type(inv, ty)
            .map_err(anyhow::Error::msg)?
            .unwrap();
        let material = w
            .add_item_type(inv, ty)
            .map_err(anyhow::Error::msg)?
            .unwrap();
        let uses = w.items[torch].uses;
        let cond = w.items[material].condition_max / 2;
        if bars {
            assert_eq!((cond, w.items[material].condition_max), (4, 8));
        }
        w.set_condition(material, cond)
            .map_err(anyhow::Error::msg)?;
        assert!(scene
            .prepare_metal_barricade(
                t,
                &mut w,
                inv,
                MetalBarricadeAction::Sheet {
                    torch: first,
                    material
                },
                1.0
            )
            .is_err());
        assert_eq!(w.items[torch].uses, uses);
        let a = if bars {
            MetalBarricadeAction::Bars { torch, material }
        } else {
            MetalBarricadeAction::Sheet { torch, material }
        };
        if bars {
            w.set_current_uses(torch, 0);
            assert!(
                scene
                    .prepare_metal_barricade(t, &mut w, inv, a, 1.0)
                    .is_err(),
                "empty torch admitted"
            );
            w.set_current_uses(torch, uses);
            // Only two root bars: no tool use or inventory mutation.
            let initial = w.containers[inv].items.clone();
            assert!(scene
                .prepare_metal_barricade(t, &mut w, inv, a, 1.0)
                .is_err());
            assert_eq!(w.containers[inv].items, initial);
            assert_eq!(w.items[torch].uses, uses);
            let third = w
                .add_item_type(inv, ty)
                .map_err(anyhow::Error::msg)?
                .unwrap();
            let fourth = w
                .add_item_type(inv, ty)
                .map_err(anyhow::Error::msg)?
                .unwrap();
            assert!(scene
                .prepare_metal_barricade(
                    t,
                    &mut w,
                    inv,
                    MetalBarricadeAction::Bars {
                        torch,
                        material: torch
                    },
                    1.0
                )
                .is_err());
            let m = scene
                .prepare_metal_barricade(t, &mut w, inv, a, 1.0)
                .map_err(anyhow::Error::msg)?;
            assert_eq!(w.items[material].container, None);
            assert_eq!(w.items[third].container, None);
            assert_eq!(w.items[fourth].container, Some(inv));
            assert!(m.bars);
            assert_eq!(m.health, 2500);
            // Restore only the scene mutation below, not the inventory.
            assert_eq!(
                m.health,
                ((cond as f32 / w.items[material].condition_max as f32) * 5000.0) as i32
            );
            scene
                .apply_metal_barricade_unrebuilt(m)
                .map_err(anyhow::Error::msg)?;
            assert!(scene.apply_metal_barricade_unrebuilt(m).is_err());
        } else {
            let m = scene
                .prepare_metal_barricade(t, &mut w, inv, a, 1.0)
                .map_err(anyhow::Error::msg)?;
            assert_eq!(w.items[material].container, Some(inv));
            scene
                .apply_metal_barricade_unrebuilt(m)
                .map_err(anyhow::Error::msg)?;
            assert!(scene.apply_metal_barricade_unrebuilt(m).is_err());
        }
        assert_eq!(w.items[torch].uses, uses - 1);
        assert_eq!(w.items[first].container, None);
        let after = scene.observe_window(t).map_err(anyhow::Error::msg)?;
        let b = after.barricade.unwrap();
        let st = scene.state.as_mut().unwrap();
        let actual = &st.chunks[ci].get_grid_square(lx, ly, z).unwrap().objects[b.object_index];
        let ObjectKind::IsoBarricade(mut expected_kind) = expected.kind.clone() else {
            unreachable!()
        };
        // The Java control is north-facing. Transform only the direction
        // using the actual authored edge; health fields must match exactly.
        expected_kind.direction = direction(t.into());
        assert_eq!(actual.kind, ObjectKind::IsoBarricade(expected_kind.clone()));
        let name = expected_kind.sprite_name().unwrap();
        assert_eq!(
            actual
                .sprite
                .and_then(|r| st.world.sprites.sprite(r).name.as_deref()),
            Some(name.as_str())
        );
        let actual_sprite = actual.sprite;
        assert!(actual.special && expected.special);
        let bytes = st.chunks[ci]
            .save_to_buffer(&st.world.sprites, Some(&save.dictionary))
            .map_err(anyhow::Error::msg)?;
        let mut ctx = SaveLoadContext {
            sprites: &mut st.world.sprites,
            alias: &st.world.alias,
            dictionary: &save.dictionary,
            items: &factory,
            meta_grid: &mut st.world.meta_grid,
            rand: &mut rng,
            has_lot_header: false,
        };
        let restored =
            IsoChunk::load_from_buffer(&bytes, x.div_euclid(8), y.div_euclid(8), &mut ctx)
                .map_err(anyhow::Error::msg)?;
        let reloaded = &restored.get_grid_square(lx, ly, z).unwrap().objects[b.object_index];
        assert_eq!(reloaded.kind, ObjectKind::IsoBarricade(expected_kind));
        assert_eq!(reloaded.sprite, actual_sprite);
        assert!(reloaded.special);
        // Replace the resident chunk with its actual native decoding. All
        // square/object save metadata now exists, as after a restart.
        let mut restored = restored;
        for zz in restored.get_min_level()..=restored.get_max_level() {
            for xx in 0..8 {
                for yy in 0..8 {
                    if let Some(sq) = restored.get_grid_square_mut(xx, yy, zz) {
                        sq.recalc_properties(&st.world.sprites);
                    }
                }
            }
        }
        st.chunks[ci] = restored;
        let after = scene.observe_window(after).map_err(anyhow::Error::msg)?;
        assert_eq!(after.barricade, Some(b));
        assert!(scene
            .validate_metal_barricade(MetalBarricadeMutation {
                target: after,
                health: 0,
                bars: !bars
            })
            .is_err());
        let before_count = w.containers[inv].items.len();
        let m = scene
            .prepare_metal_barricade(
                after,
                &mut w,
                inv,
                MetalBarricadeAction::Remove { torch },
                1.0,
            )
            .map_err(anyhow::Error::msg)?;
        assert_eq!(m.bars, bars);
        assert_eq!(w.items[torch].uses, uses - 2);
        let returned = *w.containers[inv].items.last().unwrap();
        assert_ne!(returned, material);
        assert_eq!(w.items[returned].full_type, ty);
        if bars {
            assert_eq!(w.containers[inv].items.len(), before_count + 3);
            for &j in &w.containers[inv].items[before_count..] {
                assert_eq!(w.items[j].full_type, ty);
                assert_eq!(w.items[j].condition, 1);
                assert_eq!(
                    w.items[j].condition,
                    (w.items[j].condition_max as f32
                        * (b.metal_bar_health as f32 / 3000.0).min(1.0))
                    .min(1.0) as i32
                );
            }
        } else {
            assert_eq!(w.items[returned].condition, cond.max(1));
        }
        scene
            .apply_metal_barricade_unrebuilt(m)
            .map_err(anyhow::Error::msg)?;
        assert!(scene
            .observe_window(after)
            .map_err(anyhow::Error::msg)?
            .barricade
            .is_none());
        let st = scene.state.as_ref().unwrap();
        assert_eq!(
            st.chunks[ci]
                .get_grid_square(lx, ly, z)
                .unwrap()
                .objects
                .len(),
            count
        );
        Ok(())
    }
}
