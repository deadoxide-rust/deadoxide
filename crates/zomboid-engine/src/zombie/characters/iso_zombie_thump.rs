//! The single-player zombie against a door or a window: `zombie.ai.states.ThumpState`,
//! `zombie.characters.ThumpAnimations`, the collision that picks the thump target (`IsoZombie.collideWith`,
//! `IsoZombie.tryThump`) and the thumped object's side (`IsoDoor`/`IsoWindow`/`IsoBarricade`: `Thump`,
//! `getThumpableFor`, `getThumpCondition`, the smash, the door's destruction).
//!
//! Wooden barricade damage is modelled. Metal sheets and bars are valid thump targets, but their damage is
//! explicitly unsupported until the square-edit path can persist their health; the world has no `IsoThumpable` and no bent fence here. NOT PORTED (each an `Err`): a zombie whose
//! cognition opens the door or window, climbing (a window, a window frame, a hoppable door), a thumped window frame,
//! a double or garage door, a saved door's health, a smashed window's alarm and attached glass, the lunge at a player
//! behind a broken door, the path to the last seen target.
use std::cell::RefCell;
use std::rc::Rc;

use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::{play_sound_impl, SpRead};
use crate::zombie::core::math::pz_math::{self, clamp_i32};
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::{IsoBarricade, IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::path_find_behavior2::Goal;

/// A `Thumpable` of the world: the object at `index` of a square's object list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumpTarget {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub index: usize,
}

/// The health and the `destroyed` flag of a thumped object (the map's squares keep neither).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumpedObject {
    pub health: i32,
    pub max_health: i32,
    pub destroyed: bool,
}

/// The squares a thump changes: what the owner of the chunks lets the pending edits write to.
pub trait SquaresMut: GetSquare {
    fn get_grid_square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare>;
}

/// The item scripts a broken door can drop (by full name), each with the size of its `modelIndex` list.
pub type DroppedItems = Vec<(String, Option<i32>)>;

/// The names of those items: `IsoObject.addItemsFromProperties` by material, and `IsoDoor.destroy`'s own.
pub const DOOR_DROPS: [&str; 10] = [
    "Base.UnusableWood",
    "Base.MetalBar",
    "Base.SheetMetal",
    "Base.MetalPipe",
    "Base.Wire",
    "Base.Nails",
    "Base.Screws",
    "Base.Plank",
    "Base.Doorknob",
    "Base.Hinge",
];

/// The item scripts `BrokenFences.addItems` can drop by material property.
pub const FENCE_DROPS: [&str; 9] = [
    "Base.UnusableWood",
    "Base.MetalBar",
    "Base.Wire",
    "Base.SheetMetal",
    "Base.NutsBolts",
    "Base.SteelChunk",
    "Base.SteelPiece",
    "Base.Nails",
    "Base.Screws",
];

/// What the world's squares are to take over from a tick: the owner of the chunks applies it after the update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SquareEdit {
    /// `IsoGridSquare.RemoveTileObject` of a destroyed door, with the recalculation of the squares around it
    RemoveObject(ThumpTarget),
    /// `IsoGridSquare.AddWorldInventoryItem`: an `IsoWorldInventoryObject` on the floor
    AddWorldItem { x: i32, y: i32, z: i32 },
    /// `IsoWindow.smashWindow`: `destroyed`, and the smashed sprite
    SmashWindow(ThumpTarget),
    /// `IsoBarricade.chooseSprite` after a plank broke: the sprite of the planks left
    SetSprite { target: ThumpTarget, planks: usize },
    /// `IsoGridSquare.addBrokenGlass`: an `IsoBrokenGlass` of sprite `brokenglass_1_<variant>` as a special object
    AddBrokenGlass {
        x: i32,
        y: i32,
        z: i32,
        variant: i32,
    },
}

impl SquareEdit {
    /// The change made to the squares: a removed object (with `RecalcAllWithNeighbours`), a dropped item, the smashed
    /// window's flag and sprite (the original recalculates no square property then), or the broken glass.
    pub fn apply(
        &self,
        squares: &mut dyn SquaresMut,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Result<(), String> {
        let (x, y, z) = match *self {
            SquareEdit::RemoveObject(t)
            | SquareEdit::SmashWindow(t)
            | SquareEdit::SetSprite { target: t, .. } => (t.x, t.y, t.z),
            SquareEdit::AddWorldItem { x, y, z } | SquareEdit::AddBrokenGlass { x, y, z, .. } => {
                (x, y, z)
            }
        };
        let sq = squares
            .get_grid_square_mut(x, y, z)
            .ok_or_else(|| format!("a square edit outside the loaded squares at {x},{y},{z}"))?;
        match *self {
            SquareEdit::RemoveObject(t) => {
                if t.index >= sq.objects.len() {
                    return Err("IsoGridSquare.RemoveTileObject: the object is gone".into());
                }
                sq.objects.remove(t.index);
                recalc_all_with_neighbours(squares, (x, y, z), sm, alias);
            }
            SquareEdit::AddWorldItem { .. } => {
                sq.objects
                    .push(IsoObject::new(ObjectKind::IsoWorldInventoryObject, None));
            }
            SquareEdit::SetSprite { target, planks } => {
                let o = sq
                    .objects
                    .get_mut(target.index)
                    .ok_or("IsoBarricade.chooseSprite: the barricade is gone")?;
                let ObjectKind::IsoBarricade(b) = &o.kind else {
                    return Err("IsoBarricade.chooseSprite: not a barricade".into());
                };
                o.sprite = Some(barricade_sprite(sm, b.direction, planks)?);
            }
            SquareEdit::SmashWindow(t) => {
                let o = sq
                    .objects
                    .get_mut(t.index)
                    .ok_or("IsoWindow.smashWindow: the window is gone")?;
                let ObjectKind::IsoWindow(w) = &mut o.kind else {
                    return Err("IsoWindow.smashWindow: the object is not a window".into());
                };
                w.smashed = true;
                o.sprite = w.smashed_sprite;
            }
            SquareEdit::AddBrokenGlass { variant, .. } => {
                let name = format!("brokenglass_1_{variant}");
                let sprite = sm
                    .named_map
                    .get(&name)
                    .copied()
                    .ok_or_else(|| format!("IsoBrokenGlass: no sprite {name}"))?;
                let mut o = IsoObject::new(ObjectKind::IsoBrokenGlass, Some(sprite));
                o.special = true;
                sq.objects.push(o);
                sq.recalc_properties(sm);
            }
        }
        Ok(())
    }
}

/// zombie.iso.objects.IsoBarricade.chooseSprite for planks.
fn barricade_sprite(
    sm: &IsoSpriteManager,
    dir: IsoDirections,
    planks: usize,
) -> Result<SpriteRef, String> {
    let name = if planks == 0 {
        "media/ui/missing-tile.png".to_string()
    } else {
        let first = match dir {
            IsoDirections::W => 8,
            IsoDirections::N => 9,
            IsoDirections::E => 0,
            IsoDirections::S => 1,
            _ => return Err("IsoBarricade.chooseSprite: not a side".into()),
        };
        format!("carpentry_01_{}", first + (planks - 1) * 2)
    };
    sm.named_map
        .get(&name)
        .copied()
        .ok_or_else(|| format!("IsoBarricade.chooseSprite: no sprite {name}"))
}

/// zombie.iso.objects.IsoBarricade.AddBarricadeToObject, then `addPlank(null, null)` for each plank, and `setHealth`
/// when a health is given: a barricade on the window's or door's square, or on the square opposite. Returns it.
pub fn add_barricade(
    squares: &mut dyn SquaresMut,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    to: ThumpTarget,
    opposite: bool,
    planks: usize,
    health: Option<i32>,
) -> Result<ThumpTarget, String> {
    let north = match squares
        .get_grid_square(to.x, to.y, to.z)
        .and_then(|s| s.objects.get(to.index))
        .map(|o| &o.kind)
    {
        Some(ObjectKind::IsoWindow(w)) => w.north,
        Some(ObjectKind::IsoDoor(d)) => d.north,
        _ => return Err("IsoBarricade.AddBarricadeToObject: not a door or window".into()),
    };
    let (x, y) = match (opposite, north) {
        (false, _) => (to.x, to.y),
        (true, true) => (to.x, to.y - 1),
        (true, false) => (to.x - 1, to.y),
    };
    let dir = match (north, opposite) {
        (true, false) => IsoDirections::N,
        (true, true) => IsoDirections::S,
        (false, false) => IsoDirections::W,
        (false, true) => IsoDirections::E,
    };
    let sq = squares
        .get_grid_square_mut(x, y, to.z)
        .ok_or("IsoBarricade.AddBarricadeToObject: no square")?;
    // getNewBarricadeIndex: after the object on its own square; else before this side's curtain, or after the floor
    let index = if (x, y) == (to.x, to.y) {
        to.index + 1
    } else {
        let curtain = match dir {
            IsoDirections::N => IsoObjectType::curtainN,
            IsoDirections::S => IsoObjectType::curtainS,
            IsoDirections::W => IsoObjectType::curtainW,
            _ => IsoObjectType::curtainE,
        };
        sq.objects
            .iter()
            .position(|o| matches!(o.kind, ObjectKind::IsoCurtain(_)) && o.get_type(sm) == curtain)
            .or_else(|| {
                sq.objects
                    .iter()
                    .rposition(|o| o.has_property(sm, F::solidfloor))
                    .map(|floor| floor + 1)
            })
            .unwrap_or(sq.objects.len())
    };
    // `placeWallAndDoorCheck`: the barricade has no sprite yet
    let mut plank_health = [0; 4];
    let mut o = IsoObject::new(
        ObjectKind::IsoBarricade(IsoBarricade { direction: dir, plank_health, metal_health: 0, metal_bar_health: 0 }),
        None,
    );
    o.special = true;
    sq.objects.insert(index, o);
    recalc_all_with_neighbours(squares, (x, y, to.z), sm, alias);
    for p in plank_health.iter_mut().take(planks) {
        *p = 1000;
    }
    if let Some(h) = health {
        for p in plank_health.iter_mut().filter(|p| **p > 0) {
            *p = clamp_i32(h, 0, 1000);
        }
    }
    let sprite = barricade_sprite(sm, dir, plank_health.iter().filter(|p| **p > 0).count())?;
    let sq = squares
        .get_grid_square_mut(x, y, to.z)
        .ok_or("IsoBarricade.addPlank: no square")?;
    let o = &mut sq.objects[index];
    o.kind = ObjectKind::IsoBarricade(IsoBarricade { direction: dir, plank_health, metal_health: 0, metal_bar_health: 0 });
    o.sprite = Some(sprite);
    sq.recalc_properties(sm);
    Ok(ThumpTarget {
        x,
        y,
        z: to.z,
        index,
    })
}

/// zombie.iso.IsoGridSquare.ReCalculateAll(true, b): both squares' dirty properties, then the collide, path and vision
/// bits each has for the other (the grid navigation pointers are not modelled).
fn recalculate_all(
    squares: &mut dyn SquaresMut,
    a: (i32, i32, i32),
    b: (i32, i32, i32),
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) {
    for p in [a, b] {
        if let Some(sq) = squares.get_grid_square_mut(p.0, p.1, p.2) {
            sq.recalc_properties_if_needed(sm);
        }
    }
    // collide a then b, path a then b, vision a then b: each reads properties only
    for (from, to) in [(a, b), (b, a)] {
        let bits = {
            let g = super::iso_zombie_sp::Sq(&*squares);
            match (
                g.get_grid_square(from.0, from.1, from.2),
                g.get_grid_square(to.0, to.1, to.2),
            ) {
                (Some(f), Some(t)) => Some((
                    f.calculate_collide(alias, Some(t), false, false, false, false, &g),
                    f.calculate_collide(alias, Some(t), false, true, false, false, &g),
                    f.calculate_vision_blocked(Some(t), &g),
                )),
                _ => None,
            }
        };
        if let (Some((c, p, v)), Some(sq)) =
            (bits, squares.get_grid_square_mut(from.0, from.1, from.2))
        {
            let bit =
                1i32 << ((1 + to.0 - from.0) + (1 + to.1 - from.1) * 3 + (1 + to.2 - from.2) * 9);
            let set = |m: &mut i32, on: bool| if on { *m |= bit } else { *m &= !bit };
            set(&mut sq.collide_matrix, c);
            set(&mut sq.path_matrix, p);
            set(&mut sq.vision_matrix, v);
        }
    }
}

/// zombie.iso.IsoGridSquare.RecalcAllWithNeighbours(true): the square with each square of the 3x3x3 block around it,
/// then the four diagonal pairs of its side neighbours.
pub fn recalc_all_with_neighbours(
    squares: &mut dyn SquaresMut,
    at: (i32, i32, i32),
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) {
    let (x, y, z) = at;
    if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
        sq.recalc_properties_if_needed(sm);
    }
    let exists =
        |s: &dyn SquaresMut, p: (i32, i32, i32)| s.get_grid_square(p.0, p.1, p.2).is_some();
    for nx in x - 1..=x + 1 {
        for ny in y - 1..=y + 1 {
            for nz in z - 1..=z + 1 {
                if (nx, ny, nz) != at && exists(squares, (nx, ny, nz)) {
                    recalculate_all(squares, at, (nx, ny, nz), sm, alias);
                }
            }
        }
    }
    let (north, south, west, east) = ((x, y - 1, z), (x, y + 1, z), (x - 1, y, z), (x + 1, y, z));
    for (a, b) in [(north, west), (north, east), (south, west), (south, east)] {
        if exists(squares, a) && exists(squares, b) {
            recalculate_all(squares, a, b, sm, alias);
        }
    }
}

/// The thumped objects and the pending square changes, shared between the world and the tick's snapshot of it.
#[derive(Debug, Default)]
pub struct ThumpWorld {
    objects: Vec<(ThumpTarget, ThumpedObject)>,
    /// the planks of the thumped barricades
    barricades: Vec<(ThumpTarget, [i32; 4])>,
    /// the destroyed doors that left their square, as they were
    removed: Vec<(ThumpTarget, IsoObject)>,
    pub edits: Vec<SquareEdit>,
    /// Live owner must publish native changes before another simulation tick.
    live_scene_bridge: bool,
}

pub type SharedThumpWorld = Rc<RefCell<ThumpWorld>>;

/// Original object state read by a live thump. Sprite arena references cannot
/// cross between the scene and WorldStreamer, so the batch contains only
/// stable tile IDs and ordinary value fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveThumpState {
    Door { north: bool, open: bool, locked: bool, locked_by_key: bool, key_id: i32, health: i32, max_health: i32 },
    Window { north: bool, open: bool, locked: bool, perma_locked: bool, smashed: bool, glass_removed: bool, health: i32, max_health: i32 },
    Barricade { direction: IsoDirections, planks: [i32; 4], metal_health: i32, metal_bar_health: i32 },
}

#[derive(Clone, Debug)]
pub struct LiveThumpChange {
    pub target: ThumpTarget,
    pub before: LiveThumpState,
    pub after: LiveThumpState,
}

#[derive(Clone, Debug)]
pub struct LiveThumpSquareIdentity {
    pub square: (i32, i32, i32),
    pub objects: Vec<(String, Option<i32>, bool)>,
}

/// One native update batch. Preflight every affected square against the
/// authoritative scene before touching any of them, including removals.
#[derive(Clone, Debug, Default)]
pub struct LiveThumpBatch {
    pub changes: Vec<LiveThumpChange>,
    pub glass: Vec<((i32, i32, i32), i32)>,
    pub identities: Vec<LiveThumpSquareIdentity>,
}

fn live_square_identity(sq: &IsoGridSquare, sm: &IsoSpriteManager) -> Vec<(String, Option<i32>, bool)> {
    sq.objects.iter().map(|o| (o.kind.class_name().to_owned(), o.sprite.map(|s| sm.sprite(s).id), o.special)).collect()
}

fn live_thump_state(o: &IsoObject, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) -> Result<LiveThumpState, String> {
    match &o.kind {
        ObjectKind::IsoDoor(d) => {
            let (health, max_health) = match o.save.as_ref().map(|s| &s.class) {
                Some(ClassSave::Door { health, max_health, .. }) => (*health, *max_health),
                None | Some(ClassSave::None) => {
                    let sprite = o.sprite.ok_or("IsoDoor: a door without a sprite")?;
                    let mut health = if d.closed_sprite.is_some_and(|c| sm.sprite(c).properties.has_str(alias, "forceLocked")) { 2000 } else { 500 };
                    if sm.sprite(sprite).name.as_deref().is_some_and(|n| n.contains("fences")) { health = 100; }
                    (health, health)
                }
                _ => return Err("IsoDoor: incompatible saved class".into()),
            };
            Ok(LiveThumpState::Door { north: d.north, open: d.open, locked: d.locked, locked_by_key: d.locked_by_key, key_id: d.key_id, health, max_health })
        }
        ObjectKind::IsoWindow(w) => Ok(LiveThumpState::Window {
            north: w.north, open: w.open, locked: w.locked, perma_locked: w.perma_locked, smashed: w.smashed,
            glass_removed: w.glass_removed, health: w.health, max_health: w.max_health,
        }),
        ObjectKind::IsoBarricade(b) => Ok(LiveThumpState::Barricade { direction: b.direction, planks: b.plank_health,
            metal_health: b.metal_health, metal_bar_health: b.metal_bar_health }),
        _ => Err(format!("live thump target {} is not ported", o.kind.class_name())),
    }
}

impl LiveThumpState {
    fn is_removed(&self) -> bool {
        matches!(self, Self::Barricade { planks, metal_health, metal_bar_health, .. }
            if *metal_health <= 0 && *metal_bar_health <= 0 && planks.iter().all(|h| *h <= 0))
    }

    fn changed_sprite(&self, before: &Self, o: &IsoObject, sm: &IsoSpriteManager) -> Result<Option<SpriteRef>, String> {
        match (before, self) {
            (Self::Door { health: old, max_health: old_max, .. }, Self::Door { health, max_health, .. })
                if *health > 0 && *health <= *old && max_health == old_max => Ok(None),
            (Self::Window { health: old, max_health: old_max, smashed: was_smashed, .. },
             Self::Window { health, max_health, smashed, .. })
                if *health >= 0 && *health <= *old && max_health == old_max && (!was_smashed || *smashed)
                    && (*health != 0 || *smashed) => {
                if *smashed && !was_smashed {
                    let ObjectKind::IsoWindow(w) = &o.kind else { return Err("window replaced".into()); };
                    Ok(Some(w.smashed_sprite.ok_or("IsoWindow: no smashed sprite")?))
                } else { Ok(None) }
            }
            (Self::Barricade { direction: old_dir, planks: old, metal_health: old_m, metal_bar_health: old_b },
             Self::Barricade { direction, planks, metal_health, metal_bar_health })
                if direction == old_dir && metal_health == old_m && metal_bar_health == old_b
                    && *metal_health <= 0 && *metal_bar_health <= 0
                    && planks.iter().zip(old).all(|(a,b)| *a >= 0 && a <= b) => {
                let count = planks.iter().filter(|p| **p > 0).count();
                if count == 0 || count == old.iter().filter(|p| **p > 0).count() { Ok(None) }
                else { Ok(Some(barricade_sprite(sm, *direction, count)?)) }
            }
            _ => Err("invalid or unported live thump state transition".into()),
        }
    }
}

impl LiveThumpBatch {
    pub fn is_empty(&self) -> bool { self.changes.is_empty() && self.glass.is_empty() }
    pub fn removed_targets(&self) -> impl Iterator<Item = ThumpTarget> + '_ {
        self.changes.iter().filter(|c| c.after.is_removed()).map(|c| c.target)
    }
    pub fn affected_squares(&self) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
        self.identities.iter().map(|id| id.square)
    }
    /// All target identities and every sprite/debris admission are checked
    /// before mutation. No stale ordinal may be interpreted as another object.
    pub fn apply(&self, squares: &mut dyn SquaresMut, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) -> Result<(), String> {
        for id in &self.identities {
            let (x,y,z) = id.square;
            let sq = squares.get_grid_square(x,y,z).ok_or("live thump square no longer resident")?;
            if live_square_identity(sq,sm) != id.objects { return Err(format!("stale live thump square {x},{y},{z}")); }
        }
        let mut sprites = Vec::with_capacity(self.changes.len());
        for (i,c) in self.changes.iter().enumerate() {
            let t = c.target;
            if self.changes[..i].iter().any(|previous| previous.target==t) {
                return Err("duplicate live thump target".into());
            }
            if !self.identities.iter().any(|id| id.square == (t.x,t.y,t.z)) { return Err("live thump missing square identity".into()); }
            let o = squares.get_grid_square(t.x,t.y,t.z).and_then(|sq| sq.objects.get(t.index)).ok_or("live thump object no longer resident")?;
            if live_thump_state(o,sm,alias)? != c.before { return Err(format!("stale live thump health/state {t:?}")); }
            sprites.push(c.after.changed_sprite(&c.before,o,sm)?);
        }
        let mut glass_sprites = Vec::with_capacity(self.glass.len());
        for (i,&((x,y,z),variant)) in self.glass.iter().enumerate() {
            if self.glass[..i].iter().any(|(at,_)| *at==(x,y,z)) {
                return Err("duplicate live broken glass square".into());
            }
            if !self.identities.iter().any(|id| id.square == (x,y,z)) { return Err("live glass missing square identity".into()); }
            let sq = squares.get_grid_square(x,y,z).ok_or("live glass square no longer resident")?;
            if !(0..4).contains(&variant) || sq.objects.iter().any(|o| matches!(o.kind,ObjectKind::IsoBrokenGlass)) {
                return Err("stale or invalid live broken glass".into());
            }
            if !sq.is_free(false,false) { return Err("live broken glass square no longer free".into()); }
            glass_sprites.push(*sm.named_map.get(&format!("brokenglass_1_{variant}")).ok_or("missing original broken glass sprite")?);
        }
        let mut removals = Vec::new();
        // Update surviving objects before any ordinal can shift.
        for (c, sprite) in self.changes.iter().zip(sprites) {
            let t = c.target;
            if c.after.is_removed() { removals.push(t); continue; }
            let sq = squares.get_grid_square_mut(t.x,t.y,t.z).expect("preflight square");
            let o = &mut sq.objects[t.index];
            match (&mut o.kind,&c.after) {
                (ObjectKind::IsoDoor(d),LiveThumpState::Door { health,max_health,.. }) => {
                    let save = o.save.get_or_insert_with(|| Box::new(Default::default()));
                    match &mut save.class {
                        ClassSave::Door { health: h,max_health:m,.. } => { *h=*health; *m=*max_health; }
                        _ => save.class = ClassSave::Door { health:*health,max_health:*max_health,key_id:d.key_id,
                            has_curtain:false,curtain_open:false,curtain_inside:false },
                    }
                }
                (ObjectKind::IsoWindow(w),LiveThumpState::Window { health,max_health,smashed,.. }) => {
                    w.health=*health; w.max_health=*max_health; w.smashed=*smashed;
                    if let Some(save)=o.save.as_mut() { save.class=ClassSave::Window { health:*health,max_health:*max_health }; }
                }
                (ObjectKind::IsoBarricade(b),LiveThumpState::Barricade { planks,.. }) => b.plank_health=*planks,
                _ => unreachable!("preflight kind"),
            }
            if let Some(sprite)=sprite { o.sprite=Some(sprite); sq.recalc_properties(sm); }
        }
        removals.sort_by_key(|t| (t.x,t.y,t.z,std::cmp::Reverse(t.index)));
        for t in removals {
            let sq=squares.get_grid_square_mut(t.x,t.y,t.z).expect("preflight removal square");
            sq.remove_object(t.index);
            sq.recalc_properties(sm);
        }
        for (&((x,y,z),_),sprite) in self.glass.iter().zip(glass_sprites) {
            let sq=squares.get_grid_square_mut(x,y,z).expect("preflight glass square");
            let mut o=IsoObject::new(ObjectKind::IsoBrokenGlass,Some(sprite));
            o.special=true;
            sq.objects.push(o);
            sq.recalc_properties(sm);
        }
        for at in self.affected_squares() { recalc_all_with_neighbours(squares,at,sm,alias); }
        Ok(())
    }

    /// Rebase ordinal handles after the authoritative batch is accepted.
    pub fn rebase_target(&self, target: ThumpTarget) -> Option<ThumpTarget> {
        let mut shift=0;
        for t in self.removed_targets() {
            if (t.x,t.y,t.z)==(target.x,target.y,target.z) {
                if t.index==target.index { return None; }
                if t.index<target.index { shift+=1; }
            }
        }
        Some(ThumpTarget { index: target.index-shift,..target })
    }
}


impl ThumpWorld {
    /// Enable the scene-owned health/mutation path. The headless oracle
    /// retains its original separate overlay and SquareEdit publication.
    pub fn enable_live_scene_bridge(&mut self) { self.live_scene_bridge=true; }

    /// Drain an entire successful live update batch. The owner MUST publish
    /// this batch (or stop the affected simulation) before another tick.
    pub fn take_live_mutations(&mut self, squares: &dyn GetSquare, sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap) -> Result<LiveThumpBatch,String> {
        if !self.live_scene_bridge { return Err("live thump scene bridge not enabled".into()); }
        let mut batch=LiveThumpBatch::default();
        let mut add_identity=|at:(i32,i32,i32)| -> Result<(),String> {
            if !batch.identities.iter().any(|i| i.square==at) {
                let sq=squares.get_grid_square(at.0,at.1,at.2).ok_or("live thump square vanished before publication")?;
                batch.identities.push(LiveThumpSquareIdentity { square:at,objects:live_square_identity(sq,sm) });
            }
            Ok(())
        };
        for &(t,state) in &self.objects {
            add_identity((t.x,t.y,t.z))?;
            let o=squares.get_grid_square(t.x,t.y,t.z).and_then(|sq|sq.objects.get(t.index)).ok_or("live thump object vanished before publication")?;
            let before=live_thump_state(o,sm,alias)?;
            let mut after=before.clone();
            match &mut after {
                LiveThumpState::Door { health,max_health,.. } => {
                    if state.destroyed || state.health<=0 { return Err("native door destruction/drop publication is not ported".into()); }
                    *health=state.health; *max_health=state.max_health;
                }
                LiveThumpState::Window { health,max_health,smashed,.. } => {
                    *health=state.health; *max_health=state.max_health; *smashed=state.destroyed;
                }
                _ => return Err("live thump health target replaced".into()),
            }
            if before!=after { batch.changes.push(LiveThumpChange { target:t,before,after }); }
        }
        for &(t,planks) in &self.barricades {
            add_identity((t.x,t.y,t.z))?;
            let o=squares.get_grid_square(t.x,t.y,t.z).and_then(|sq|sq.objects.get(t.index)).ok_or("live barricade vanished before publication")?;
            let before=live_thump_state(o,sm,alias)?;
            let mut after=before.clone();
            let LiveThumpState::Barricade { planks:p,.. }=&mut after else { return Err("live barricade target replaced".into()); };
            *p=planks;
            if before!=after { batch.changes.push(LiveThumpChange { target:t,before,after }); }
        }
        for edit in &self.edits {
            match *edit {
                SquareEdit::AddBrokenGlass { x,y,z,variant } => {
                    add_identity((x,y,z))?;
                    batch.glass.push(((x,y,z),variant));
                }
                SquareEdit::AddWorldItem { .. } => return Err("native zombie door item drop publication is not ported".into()),
                _ => {} // represented by full final health/sprite state above
            }
        }
        self.objects.clear(); self.barricades.clear(); self.removed.clear(); self.edits.clear();
        Ok(batch)
    }

    /// A door that was destroyed and left its square (`getObjectIndex() == -1`).
    pub fn removed_object(&self, t: ThumpTarget) -> Option<&IsoObject> {
        self.removed.iter().find(|o| o.0 == t).map(|o| &o.1)
    }

    fn find(&self, t: ThumpTarget) -> Option<ThumpedObject> {
        self.objects.iter().find(|o| o.0 == t).map(|o| o.1)
    }

    fn put(&mut self, t: ThumpTarget, state: ThumpedObject) {
        match self.objects.iter_mut().find(|o| o.0 == t) {
            Some(o) => o.1 = state,
            None => self.objects.push((t, state)),
        }
    }
}

/// zombie.characters.IsoZombie `thumpTimer`, `timeThumping`, `thumpFlag`, `thumpCondition` and IsoMovingObject
/// `thumpTarget` (a cell: the `bthump` variable's getter clears it).
#[derive(Clone, Debug)]
pub struct ThumpFields {
    pub target: std::cell::Cell<Option<ThumpTarget>>,
    pub timer: i32,
    pub time_thumping: i32,
    pub flag: i32,
    pub condition: f32,
}

impl Default for ThumpFields {
    fn default() -> Self {
        ThumpFields {
            target: std::cell::Cell::new(None),
            timer: 0,
            time_thumping: 0,
            flag: 0,
            condition: 1.0,
        }
    }
}

fn square<'a>(rd: &'a SpRead, x: i32, y: i32, z: i32) -> Option<&'a IsoGridSquare> {
    rd.squares.get_grid_square(x, y, z)
}

/// The target's object while it is on its square.
fn object<'a>(rd: &'a SpRead, t: ThumpTarget) -> Option<&'a IsoObject> {
    if rd.world.thump.borrow().removed_object(t).is_some() {
        return None;
    }
    square(rd, t.x, t.y, t.z).and_then(|s| s.objects.get(t.index))
}

/// The door's or window's health and `destroyed`: as thumped so far, else as the map made (or the save loaded) it.
pub fn thumped_state(rd: &SpRead, t: ThumpTarget) -> Result<ThumpedObject, String> {
    if let Some(s) = rd.world.thump.borrow().find(t) {
        return Ok(s);
    }
    let o = object(rd, t).ok_or("Thumpable: the object is not on its square")?;
    if rd.world.thump.borrow().live_scene_bridge {
        return match live_thump_state(o,&rd.world.sprites,&rd.world.alias)? {
            LiveThumpState::Door { health,max_health,.. } => Ok(ThumpedObject { health,max_health,destroyed:false }),
            LiveThumpState::Window { health,max_health,smashed,.. } => Ok(ThumpedObject { health,max_health,destroyed:smashed }),
            _ => Err("live thump health requires door/window".into()),
        };
    }
    let saved = o.save.as_ref().map(|s| &s.class);
    match &o.kind {
        ObjectKind::IsoWindow(w) => {
            // `IsoWindow.type` is always SinglePane: 50
            let (health, max_health) = match saved {
                Some(ClassSave::Window { health, max_health }) => (*health, *max_health),
                _ => (50, 50),
            };
            Ok(ThumpedObject {
                health,
                max_health,
                destroyed: w.smashed,
            })
        }
        ObjectKind::IsoDoor(d) => {
            if saved.is_some() {
                return Err("IsoDoor: a saved door's health is not read".into());
            }
            // a map door: WeakWooden 500, `forceLocked` 2000, a fence's gate 100
            let sprite = o.sprite.ok_or("IsoDoor: a door without a sprite")?;
            let sprite = rd.world.sprites.sprite(sprite);
            let mut health = 500;
            let closed = d.closed_sprite.map(|s| rd.world.sprites.sprite(s));
            if closed.is_some_and(|c| c.properties.has_str(&rd.world.alias, "forceLocked")) {
                health = 2000;
            }
            if sprite.name.as_deref().is_some_and(|n| n.contains("fences")) {
                health = 100;
            }
            Ok(ThumpedObject {
                health,
                max_health: health,
                destroyed: false,
            })
        }
        _ => Err(format!(
            "Thumpable: thumping an {} is not ported",
            o.kind.class_name()
        )),
    }
}

/// Read the original material and health fields together, overlaying the
/// pending wooden damage. A metal barricade normally has no planks at all.
fn barricade_state(rd: &SpRead, t: ThumpTarget) -> Result<IsoBarricade, String> {
    let Some(ObjectKind::IsoBarricade(b)) = square(rd, t.x, t.y, t.z)
        .and_then(|s| s.objects.get(t.index))
        .map(|o| &o.kind)
    else {
        return Err("IsoBarricade: no barricade".into());
    };
    let mut state = b.clone();
    if let Some(p) = rd.world.thump.borrow().barricades.iter().find(|b| b.0 == t) {
        state.plank_health = p.1;
    }
    Ok(state)
}

/// The planks of the barricade at `t`: as thumped so far, else as it was put there.
pub fn barricade_planks(rd: &SpRead, t: ThumpTarget) -> Result<[i32; 4], String> {
    // The oracle can read the final plank health after removal.
    if let Some(p) = rd.world.thump.borrow().barricades.iter().find(|b| b.0 == t) {
        return Ok(p.1);
    }
    Ok(barricade_state(rd, t)?.plank_health)
}

/// IsoBarricade.isDestroyed: all three material health sources must be exhausted.
fn barricade_destroyed(b: &IsoBarricade) -> bool {
    b.metal_health <= 0 && b.metal_bar_health <= 0 && b.num_planks() == 0
}

/// ThumpState.execute and IsoBarricade.getThumpCondition: metal takes
/// precedence over planks; metal sheets and bars use different capacities.
fn barricade_feedback(b: &IsoBarricade, claw: bool) -> (i32, f32) {
    if b.metal_health > 0 {
        (4, clamp_i32(b.metal_health, 0, 5000) as f32 / 5000.0)
    } else if b.metal_bar_health > 0 {
        (4, clamp_i32(b.metal_bar_health, 0, 3000) as f32 / 3000.0)
    } else {
        let health = b.plank_health.iter().rev().find(|p| **p > 0).copied().unwrap_or(0);
        (if claw && health > 0 { 8 } else { 1 }, clamp_i32(health, 0, 1000) as f32 / 1000.0)
    }
}

/// IsoBarricade.Damage selects sheet metal before metal bars, and only then
/// a plank. The current overlay and square edits can represent wooden damage
/// only. Do not silently ignore metal, damage a different material, or remove it.
fn wooden_barricade_planks_for_thump(b: &IsoBarricade) -> Result<[i32; 4], String> {
    if b.metal_health > 0 {
        return Err("IsoBarricade.Thump: sheet-metal health mutation is not ported".into());
    }
    if b.metal_bar_health > 0 {
        return Err("IsoBarricade.Thump: metal-bar health mutation is not ported".into());
    }
    Ok(b.plank_health)
}

/// zombie.iso.objects.IsoBarricade.GetBarricadeOnSquare
fn barricade_on_square(
    rd: &SpRead,
    x: i32,
    y: i32,
    z: i32,
    dir: IsoDirections,
) -> Option<ThumpTarget> {
    let index = square(rd, x, y, z)?
        .objects
        .iter()
        .position(|o| matches!(&o.kind, ObjectKind::IsoBarricade(b) if b.direction == dir))?;
    let t = ThumpTarget { x, y, z, index };
    object(rd, t).map(|_| t)
}

/// The barricade of a door or window on its own square (`near`) or on the opposite one.
fn barricade_of(rd: &SpRead, t: ThumpTarget, north: bool, own: bool) -> Option<ThumpTarget> {
    match (own, north) {
        (true, true) => barricade_on_square(rd, t.x, t.y, t.z, IsoDirections::N),
        (true, false) => barricade_on_square(rd, t.x, t.y, t.z, IsoDirections::W),
        (false, true) => barricade_on_square(rd, t.x, t.y - 1, t.z, IsoDirections::S),
        (false, false) => barricade_on_square(rd, t.x - 1, t.y, t.z, IsoDirections::E),
    }
}

/// zombie.iso.objects.IsoWindow.isBarricaded
fn is_barricaded(rd: &SpRead, t: ThumpTarget, north: bool) -> bool {
    barricade_of(rd, t, north, true).is_some() || barricade_of(rd, t, north, false).is_some()
}

/// InventoryItemFactory.CreateItem(type) -> Item.InstanceItem: the random draws of making one of a door's drops (the
/// outfit seed, the model index when the script lists models by index, the item id).
fn create_item_draws(world: &mut ZombieWorld, rd: &SpRead, name: &str) -> Result<(), String> {
    let items = rd
        .world
        .dropped_items
        .as_ref()
        .ok_or("IsoDoor.destroy: the item scripts are not loaded")?;
    let (_, models) = items
        .iter()
        .find(|i| i.0 == name)
        .ok_or_else(|| format!("IsoDoor.destroy: no item script {name}"))?;
    let _ = world.rand.next(i32::MAX);
    if let Some(n) = models {
        let _ = world.rand.next(*n);
    }
    let _ = world.rand.next(2146250223);
    Ok(())
}

/// `new IsoWorldInventoryObject(item, square, x, y, 0)`: the item's turn, and a random place for a zero offset.
fn world_item(world: &mut ZombieWorld, rd: &SpRead, t: ThumpTarget, x: f32, y: f32) {
    let _ = world.rand.next_range(0, 360);
    if x == 0.0 {
        let _ = world.rand.next(1000);
    }
    if y == 0.0 {
        let _ = world.rand.next(1000);
    }
    rd.world
        .thump
        .borrow_mut()
        .edits
        .push(SquareEdit::AddWorldItem {
            x: t.x,
            y: t.y,
            z: t.z,
        });
}

/// `square.AddWorldInventoryItem(type, 0, 0, 0)`
fn drop_item(
    world: &mut ZombieWorld,
    rd: &SpRead,
    t: ThumpTarget,
    name: &str,
) -> Result<(), String> {
    create_item_draws(world, rd, name)?;
    world_item(world, rd, t, 0.0, 0.0);
    Ok(())
}

impl IsoZombie {
    /// Rebase the ordinal thump handle after the owner publishes a batch.
    pub fn rebase_live_thump_target(&mut self, batch:&LiveThumpBatch) {
        self.sp.thump.target.set(self.sp.thump.target.get().and_then(|t|batch.rebase_target(t)));
    }

    /// zombie.iso.objects.IsoBarricade.GetBarricadeForCharacter, and with `opposite` GetBarricadeOppositeCharacter.
    fn barricade_for(
        &self,
        rd: &SpRead,
        t: ThumpTarget,
        north: bool,
        opposite: bool,
    ) -> Option<ThumpTarget> {
        let m = &self.character.moving;
        let beyond = if north {
            m.y < t.y as f32
        } else {
            m.x < t.x as f32
        };
        barricade_of(rd, t, north, beyond == opposite)
    }

    /// `getThumpableFor(zombie)` of a window (IsoWindow), a door (IsoDoor) or a barricade (IsoBarricade).
    pub fn thumpable_for(
        &self,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<Option<ThumpTarget>, String> {
        let o = object(rd, t).ok_or("Thumpable: the object is not on its square")?;
        if matches!(o.kind, ObjectKind::IsoBarricade(_)) {
            let destroyed = barricade_destroyed(&barricade_state(rd, t)?);
            return Ok((!destroyed).then_some(t));
        }
        let (open, door, north) = match &o.kind {
            ObjectKind::IsoWindow(w) => (w.open, false, w.north),
            ObjectKind::IsoDoor(d) => (d.open, true, d.north),
            _ => {
                return Err(format!(
                    "Thumpable: thumping an {} is not ported",
                    o.kind.class_name()
                ))
            }
        };
        if let Some(b) = self.barricade_for(rd, t, north, false) {
            return Ok(Some(b));
        }
        // a door gives the barricade behind it first, a window only when it is open or smashed itself
        let behind = self.barricade_for(rd, t, north, true);
        if door && behind.is_some() {
            return Ok(behind);
        }
        if !thumped_state(rd, t)?.destroyed && !open {
            return Ok(Some(t));
        }
        Ok(if door { None } else { behind })
    }

    /// IsoWindow.canClimbThrough(zombie) (nobody closing it, not invincible on these squares).
    pub fn can_climb_through_window(&self, rd: &SpRead, t: ThumpTarget) -> Result<bool, String> {
        let sq = square(rd, t.x, t.y, t.z).ok_or("IsoWindow.canClimbThrough: no square")?;
        let Some(ObjectKind::IsoWindow(w)) = object(rd, t).map(|o| &o.kind) else {
            return Err("IsoWindow.canClimbThrough: the object is not a window".into());
        };
        if sq.has(F::makeWindowInvincible) {
            return Err("IsoWindow.isInvincible: an invincible window is not ported".into());
        }
        if is_barricaded(rd, t, w.north) {
            return Ok(false);
        }
        let state = thumped_state(rd, t)?;
        if !(state.health <= 0 || state.destroyed || w.open) {
            return Ok(false);
        }
        // canClimbThroughHelper: the square on the other side from the zombie
        let (mut test, mut dx, mut dy) = ((t.x, t.y), 0.5f32, 0.5f32);
        let m = &self.character.moving;
        if w.north {
            if m.y >= t.y as f32 {
                test = (t.x, t.y - 1);
                dy = 0.7;
            } else {
                dy = 0.3;
            }
        } else if m.x >= t.x as f32 {
            test = (t.x - 1, t.y);
            dx = 0.7;
        } else {
            dx = 0.3;
        }
        let Some(test_sq) = square(rd, test.0, test.1, t.z) else {
            return Ok(false);
        };
        if test_sq.has(F::solid) || test_sq.has(F::water) {
            return Ok(false);
        }
        // `canClimbDownSheetRope(testSquare)`: no sheet rope hangs on a map square without the flags
        if [
            F::climbSheetN,
            F::climbSheetS,
            F::climbSheetW,
            F::climbSheetE,
        ]
        .iter()
        .any(|f| test_sq.has(*f))
        {
            return Err(
                "IsoGameCharacter.canClimbDownSheetRope: a sheet rope is not ported".into(),
            );
        }
        let below_has_stairs =
            square(rd, test.0, test.1, t.z - 1).is_some_and(IsoGridSquare::has_stairs);
        let can_stand = crate::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
            rd.squares,
            &rd.world.alias,
            test_sq.x as f32 + dx,
            test_sq.y as f32 + dy,
            test_sq.z as f32,
            19,
        )?;
        if !below_has_stairs && !can_stand {
            return Ok(!test_sq.treat_as_solid_floor(&rd.world.alias));
        }
        Ok(true)
    }

    /// IsoGameCharacter.climbThroughWindow(window): when it can be climbed, the move to the square next to it,
    /// `ClimbThroughWindowState.setParams` and the event `EventClimbWindow` (a zombie holds no heavy item to drop). An
    /// action state without a transition on the event loses it.
    pub(crate) fn climb_through_window(
        &mut self,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        if self.can_climb_through_window(rd, t)? {
            let Some(ObjectKind::IsoWindow(w)) = object(rd, t).map(|o| &o.kind) else {
                return Err("IsoGameCharacter.climbThroughWindow: not a window".into());
            };
            self.climb_through_window_start(rd, t, w.north)?;
        }
        Ok(())
    }

    /// IsoGameCharacter.isFacingObject(window, 0.8): the look vector against the middle of the window's edge
    /// (`IsoWindow.getFacingPosition`).
    fn is_facing_window(&self, t: ThumpTarget, north: bool) -> bool {
        let (x, y) = if north {
            (t.x as f32 + 0.5, t.y as f32)
        } else {
            (t.x as f32, t.y as f32 + 0.5)
        };
        let mut to = crate::zombie::iso::vector2::Vector2::new(
            x - self.character.moving.x,
            y - self.character.moving.y,
        );
        to.normalize();
        let look = self.look_vector();
        to.x * look.x + to.y * look.y >= 0.8f32
    }

    /// zombie.ai.states.ThumpState.enter
    pub(crate) fn thump_enter(&mut self, world: &mut ZombieWorld) -> Result<(), String> {
        let kind = match world.rand.next(3) {
            0 => "DoorClaw",
            1 => "Door",
            _ => "DoorBang",
        };
        self.sp_set_string("ThumpType", kind)
    }

    /// zombie.ai.states.ThumpState.exit
    pub(crate) fn thump_exit(&mut self) {
        self.sp.thump.target.set(None);
        self.sp.thump.timer = 200;
    }

    /// zombie.ai.states.ThumpState.execute
    pub(crate) fn thump_execute(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let Some(target) = self.sp.thump.target.get() else {
            self.thump_exit();
            return Ok(());
        };
        // `getSquare() == null` of the original: a removed door keeps its square, so only a missing object ends here
        let Some(kind) = object(rd, target).map(|o| o.kind.clone()) else {
            return Err("ThumpState.execute: the thump target is not on its square".into());
        };
        self.face_this_object(rd, target)?;
        self.slide_away_from_edge(rd, target)?;
        let mut thump_count = 0;
        let delta = world.time_delta();
        if let Some(anim) = self.anim.as_ref() {
            if anim.animation_updating_this_frame {
                if let Some((times, track)) = anim.animator.thump_track()? {
                    let speed_delta = track.get_speed_delta();
                    let previous = track.get_accumulated_time_value();
                    let current = previous + delta * anim.animation_time_scale * speed_delta;
                    // ThumpAnimations.countThumpEventsBetween
                    let duration = track.get_duration();
                    for time in times {
                        let s = f64::from((previous - time * duration) / duration).floor() as i32;
                        let e = f64::from((current - time * duration) / duration).floor() as i32;
                        thump_count += e - s;
                    }
                }
            }
        }
        for _ in 0..thump_count {
            if let Some(anim) = self.anim.as_mut() {
                anim.action_context.clear_event("ThumpFrame");
            }
            self.sp.thump.time_thumping += 1;
            if self.time_since_seen_flesh < 5.0 {
                self.sp.thump.time_thumping = 0;
            }
            let Some(current) = self.sp.thump.target.get() else {
                return Err("ThumpState.execute: the thump target went away (not ported)".into());
            };
            self.thump_object(world, rd, current)?;
            let thumpable_for = match self.sp.thump.target.get() {
                Some(t) => self.thumpable_for(rd, t)?,
                None => None,
            };
            // `SoundManager.isListenerInRange(x, y, 70)`; nobody is asleep
            let (px, py) = (rd.world.player.x, rd.world.player.y);
            let (ex, ey) = (px - self.character.moving.x, py - self.character.moving.y);
            if ex * ex + ey * ey < 70.0f32 * 70.0f32 {
                if let Some(t) = thumpable_for {
                    self.set_thump_flag_for(world, rd, t)?;
                }
            }
            if !self.is_thump_target_valid(rd, self.sp.thump.target.get())? {
                break;
            }
        }
        if !self.is_thump_target_valid(rd, self.sp.thump.target.get())? {
            self.sp.thump.target.set(None);
            self.sp.thump.time_thumping = 0;
            match &kind {
                ObjectKind::IsoWindow(_) if self.can_climb_through_window(rd, target)? => {
                    self.climb_through_window(rd, target)?;
                    return Ok(());
                }
                ObjectKind::IsoDoor(d) if d.open || thumped_state(rd, target)?.destroyed => {
                    self.lunge_through_door(rd, target, d.north)?;
                }
                _ => {}
            }
            if self.sp.last_target_seen_x != -1 {
                return Err(
                    "ThumpState.execute: the path to the last seen target is not ported".into(),
                );
            }
        }
        Ok(())
    }

    /// The thump flag (the sound the network and FMOD play) and condition after a thump.
    fn set_thump_flag_for(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let o = object(rd, t).ok_or("ThumpState: the object is not on its square")?;
        if matches!(o.kind, ObjectKind::IsoBarricade(_)) {
            let state = barricade_state(rd, t)?;
            let claw =
                self.sp_variable_string(None, "ThumpType", rd).as_deref() == Some("DoorClaw");
            let (flag, condition) = barricade_feedback(&state, claw);
            self.sp.thump.flag = flag;
            self.sp.thump.condition = condition;
            return Ok(());
        }
        match &o.kind {
            ObjectKind::IsoWindow(_) => {
                self.sp.thump.flag = if world.rand.next(3) == 0 { 2 } else { 3 };
            }
            ObjectKind::IsoDoor(d) => {
                let closed = d.closed_sprite.map(|s| rd.world.sprites.sprite(s));
                let prefix = closed
                    .and_then(|c| c.properties.get(&rd.world.alias, "DoorSound"))
                    .unwrap_or("WoodDoor");
                let own = o
                    .sprite
                    .and_then(|s| {
                        let props = &rd.world.sprites.sprite(s).properties;
                        props.get(&rd.world.alias, "ThumpSound")
                    })
                    .filter(|s| !s.trim().is_empty());
                let mut sound = own.unwrap_or(match prefix {
                    "MetalGate" => "ZombieThumpChainlinkFence",
                    "MetalPoleGate" | "MetalPoleGateDouble" => "ZombieThumpMetalPoleFence",
                    "GarageDoor" => "ZombieThumpGarageDoor",
                    "MetalDoor" | "PrisonMetalDoor" => "ZombieThumpMetal",
                    "SlidingGlassDoor" => "ZombieThumpWindow",
                    _ => "ZombieThumpGeneric",
                });
                if prefix.eq_ignore_ascii_case("WoodDoor")
                    && self.sp_variable_string(None, "ThumpType", rd).as_deref() == Some("DoorClaw")
                {
                    sound = "ZombieThumpWood";
                }
                self.sp.thump.flag = match sound {
                    "ZombieThumpWindow" => 3,
                    "ZombieThumpWindowExtra" => 2,
                    "ZombieThumpMetal" => 4,
                    "ZombieThumpGarageDoor" => 5,
                    "ZombieThumpChainlinkFence" => 6,
                    "ZombieThumpMetalPoleFence" | "ZombieThumpMetalPoleGate" => 7,
                    "ZombieThumpWood" => 8,
                    _ => 1,
                };
            }
            _ => return Err("ThumpState: the thump sound of this object is not ported".into()),
        }
        let s = thumped_state(rd, t)?;
        self.sp.thump.condition = clamp_i32(s.health, 0, s.max_health) as f32 / s.max_health as f32;
        Ok(())
    }

    /// `ThumpState.isThumpTargetValid`
    fn is_thump_target_valid(
        &self,
        rd: &SpRead,
        target: Option<ThumpTarget>,
    ) -> Result<bool, String> {
        let Some(t) = target else {
            return Ok(false);
        };
        let Some(o) = object(rd, t) else {
            return Ok(false);
        };
        let barricade = matches!(o.kind, ObjectKind::IsoBarricade(_));
        if !barricade && thumped_state(rd, t)?.destroyed {
            return Ok(false);
        }
        if !rd.world.has_chunk_for_square(t.x, t.y) {
            return Ok(false);
        }
        Ok(self.thumpable_for(rd, t)?.is_some())
    }

    /// IsoGameCharacter.faceThisObject(door or window): along the object's axis from its own or the opposite square,
    /// else towards its facing position; then the animation player's `updateForwardDirection`.
    fn face_this_object(&mut self, rd: &SpRead, t: ThumpTarget) -> Result<(), String> {
        let north = match object(rd, t).map(|o| &o.kind) {
            Some(ObjectKind::IsoWindow(w)) => w.north,
            Some(ObjectKind::IsoDoor(d)) => d.north,
            _ => return Err("IsoGameCharacter.faceThisObject: not a door or window".into()),
        };
        let opposite = if north {
            (t.x, t.y - 1, t.z)
        } else {
            (t.x - 1, t.y, t.z)
        };
        if self.sp.current == Some((t.x, t.y, t.z)) {
            self.character.set_forward_iso_direction(if north {
                IsoDirections::N
            } else {
                IsoDirections::W
            })?;
        } else if self.sp.current == Some(opposite) {
            self.character.set_forward_iso_direction(if north {
                IsoDirections::S
            } else {
                IsoDirections::E
            })?;
        } else {
            let (fx, fy) = if north {
                (t.x as f32 + 0.5, t.y as f32)
            } else {
                (t.x as f32, t.y as f32 + 0.5)
            };
            let m = &self.character.moving;
            let mut facing = Vector2::new(fx - m.x, fy - m.y);
            facing.normalize();
            self.character.moving.dir = IsoDirections::from_angle_xy(facing.x, facing.y) as i32;
            if facing.get_length() > 0.0 {
                self.character.set_forward_direction(facing.x, facing.y)?;
            }
        }
        if self.sp.anim_player.is_some() {
            self.sp_update_player_forward();
        }
        Ok(())
    }

    /// `ThumpState.slideAwayFromEdge`: the next position kept 0.4 off the door's or window's edge.
    fn slide_away_from_edge(&mut self, rd: &SpRead, t: ThumpTarget) -> Result<(), String> {
        let north = match object(rd, t).map(|o| &o.kind) {
            Some(ObjectKind::IsoWindow(w)) => w.north,
            Some(ObjectKind::IsoDoor(d)) => d.north,
            _ => return Err("ThumpState.slideAwayFromEdge: not a door or window".into()),
        };
        // 0.47 off the edge when a barricade is on the zombie's side
        let dist = if self.barricade_for(rd, t, north, false).is_some() {
            0.47f32
        } else {
            0.4f32
        };
        let (x, y) = (self.character.moving.x, self.character.moving.y);
        if north {
            let edge = t.y as f32;
            if y < edge {
                if y > edge - dist {
                    self.sp.next_y = edge - dist;
                }
            } else if y < edge + dist {
                self.sp.next_y = edge + dist;
            }
        } else {
            let edge = t.x as f32;
            if x < edge {
                if x > edge - dist {
                    self.sp.next_x = edge - dist;
                }
            } else if x < edge + dist {
                self.sp.next_x = edge + dist;
            }
        }
        Ok(())
    }

    /// zombie.iso.objects.IsoBarricade.Thump: a wooden barricade's highest plank
    /// takes the zombie's strength. Metal damage is rejected before mutation.
    fn barricade_thump(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let mut planks = wooden_barricade_planks_for_thump(&barricade_state(rd, t)?)?;
        let count = |p: &[i32; 4]| p.iter().filter(|h| **h > 0).count();
        let before = count(&planks);
        if before == 0 {
            return Ok(());
        }
        // Damage(strength): the last plank left
        if let Some(p) = planks.iter_mut().rev().find(|p| **p > 0) {
            *p = (*p as f32 - self.strength as f32) as i32;
            if *p < 0 {
                *p = 0;
            }
        }
        let left = count(&planks);
        {
            let mut w = rd.world.thump.borrow_mut();
            match w.barricades.iter_mut().find(|b| b.0 == t) {
                Some(b) => b.1 = planks,
                None => w.barricades.push((t, planks)),
            }
            if left != before {
                w.edits.push(SquareEdit::SetSprite {
                    target: t,
                    planks: left,
                });
            }
        }
        if left != before {
            play_sound_impl(
                rd.world.game_sounds.as_ref(),
                Some("BreakBarricadePlank"),
                &mut world.rand,
            )?;
        }
        if left == 0 {
            let mut gone = object(rd, t)
                .ok_or("IsoBarricade.Thump: the barricade is gone")?
                .clone();
            let ObjectKind::IsoBarricade(b) = &mut gone.kind else {
                return Err("IsoBarricade.Thump: not a barricade".into());
            };
            b.plank_health = planks;
            gone.sprite = Some(barricade_sprite(&rd.world.sprites, b.direction, 0)?);
            let mut w = rd.world.thump.borrow_mut();
            w.removed.push((t, gone));
            w.edits.push(SquareEdit::RemoveObject(t));
        } else {
            // `setRenderEffect(Hit_Door, true)`
            let _ = world.rand.next_float(15.0, 30.0);
        }
        // WorldSoundManager.addSound
        Ok(())
    }

    /// `thumpTarget.Thump(zombie)`: one thump event.
    fn thump_object(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let kind = object(rd, t).map(|o| &o.kind);
        if matches!(kind, Some(ObjectKind::IsoBarricade(_))) {
            return self.barricade_thump(world, rd, t);
        }
        let (is_window, open, locked) = match kind {
            Some(ObjectKind::IsoWindow(w)) => (true, w.open, w.locked),
            Some(ObjectKind::IsoDoor(d)) => (false, d.open, d.locked),
            _ => return Err("Thumpable.Thump: not a door or window".into()),
        };
        if !is_window && thumped_state(rd, t)?.destroyed {
            return Ok(());
        }
        // getThumpableFor(zombie): null (an open or smashed object without a barricade) ends it; a barricade takes the
        // thump instead
        match self.thumpable_for(rd, t)? {
            None => return Ok(()),
            Some(b) if b != t => return self.barricade_thump(world, rd, b),
            Some(_) => {}
        }
        let inside = self
            .sp
            .current
            .and_then(|c| square(rd, c.0, c.1, c.2))
            .is_some_and(|s| !s.has(F::exterior));
        let may_open = !locked || (self.sp.current.is_some() && inside);
        if self.cognition == 1 && !open && may_open {
            return Err("Thumpable.Thump: the zombie opens the door or window (not ported)".into());
        }
        let mut state = thumped_state(rd, t)?;
        if is_window {
            // IsoWindow.damage(strength, zombie)
            if square(rd, t.x, t.y, t.z).is_some_and(|s| s.has(F::makeWindowInvincible)) {
                return Err("IsoWindow.isInvincible: an invincible window is not ported".into());
            }
            let previous=state;
            let live=rd.world.thump.borrow().live_scene_bridge;
            state.health -= self.strength;
            if state.health < 0 {
                state.health = 0;
            }
            if live && !state.destroyed && state.health == 0 {
                // The original damage path may run alarm and attachment
                // removal code. Do not publish a half-smashed zero-health
                // window when one of these branches is unsupported.
                if rd.world.trigger_house_alarm {
                    return Err("IsoWindow.handleAlarm: the house alarm is not ported".into());
                }
                let o=object(rd,t).ok_or("IsoWindow.smashWindow: window disappeared")?;
                let ObjectKind::IsoWindow(w)=&o.kind else { return Err("IsoWindow.smashWindow: not a window".into()); };
                if w.smashed_sprite.is_none() {
                    return Err("IsoWindow.smashWindow: no smashed sprite".into());
                }
                self.validate_smash_attachments(rd,t)?;
            }
            rd.world.thump.borrow_mut().put(t, state);
            if !state.destroyed && state.health == 0 {
                if rd.world.trigger_house_alarm {
                    return Err("IsoWindow.handleAlarm: the house alarm is not ported".into());
                }
                if let Err(e)=self.smash_window(world,rd,t) {
                    if live { rd.world.thump.borrow_mut().put(t,previous); }
                    return Err(e);
                }
                self.window_add_broken_glass(world, rd, t)?;
            }
            // WorldSoundManager.addSound: no draw, and no zombie answers a zombie's thump here
            if !thumped_state(rd, t)?.destroyed && state.health <= 0 {
                return Err("IsoWindow.Thump: a window at no health that is not smashed".into());
            }
        } else {
            self.door_thump(world, rd, t)?;
        }
        Ok(())
    }

    /// IsoDoor.Thump, the zombie's part: damage with two or more thumpers at hand, the door's shudder, and at no health
    /// its destruction.
    fn door_thump(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let mut state = thumped_state(rd, t)?;
        let surrounding = self.surrounding_thumpers(rd);
        if surrounding >= 2 {
            state.health -= self.strength;
            if world.lore.strength == 1 {
                state.health -= surrounding * 2;
            }
            if state.health <= 0 && rd.world.thump.borrow().live_scene_bridge {
                return Err("IsoDoor.destroy: native door drop publication is not ported".into());
            }
            rd.world.thump.borrow_mut().put(t, state);
        }
        // WorldSoundManager.addSound; `setRenderEffect(Hit_Door, true)` -> a new effect: `Rand.Next(15.0F, 30.0F)`
        let _ = world.rand.next_float(15.0, 30.0);
        if state.health <= 0 {
            if rd.world.thump.borrow().live_scene_bridge {
                return Err("IsoDoor.destroy: native door drop publication is not ported".into());
            }
            let door = object(rd, t)
                .ok_or("IsoDoor.Thump: the door is gone")?
                .clone();
            let ObjectKind::IsoDoor(d) = &door.kind else {
                return Err("IsoDoor.Thump: not a door".into());
            };
            let props = door
                .sprite
                .map(|s| &rd.world.sprites.sprite(s).properties)
                .ok_or("IsoDoor.destroy: a door without a sprite")?;
            let alias = &rd.world.alias;
            if props.has_str(alias, "DoubleDoor") || props.has_str(alias, "GarageDoor") {
                return Err("IsoDoor.destroy: a double or garage door is not ported".into());
            }
            // playDoorSound(emitter, "Break")
            let prefix = d
                .closed_sprite
                .and_then(|s| {
                    let p = &rd.world.sprites.sprite(s).properties;
                    p.get(alias, "DoorSound")
                })
                .unwrap_or("WoodDoor");
            play_sound_impl(
                rd.world.game_sounds.as_ref(),
                Some(&format!("{prefix}Break")),
                &mut world.rand,
            )?;
            self.sp.thump.target.set(None);
            self.destroy_door(world, rd, t)?;
            state.destroyed = true;
            let mut w = rd.world.thump.borrow_mut();
            w.put(t, state);
            w.removed.push((t, door));
            w.edits.push(SquareEdit::RemoveObject(t));
        }
        Ok(())
    }

    /// IsoDoor.destroy: the materials the door's tile names (or one or two planks), its doorknob and up to two hinges
    /// go to the floor.
    fn destroy_door(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let o = object(rd, t).ok_or("IsoDoor.destroy: the door is gone")?;
        let sprite = o.sprite.ok_or("IsoDoor.destroy: a door without a sprite")?;
        let props = &rd.world.sprites.sprite(sprite).properties;
        let materials: Vec<&str> = ["Material", "Material2", "Material3"]
            .iter()
            .filter_map(|m| props.get(&rd.world.alias, m))
            .filter(|m| !m.is_empty())
            .collect();
        let drop = |world: &mut ZombieWorld, name: &str| drop_item(world, rd, t, name);
        if materials.is_empty() {
            let planks = world.rand.next(2) + 1;
            for _ in 0..planks {
                drop(world, "Base.Plank")?;
            }
        } else {
            // IsoObject.addItemsFromProperties
            let has = |m: &str| materials.contains(&m);
            // `AddWorldInventoryItem(CreateItem(type), Rand.Next(0.0F, 0.5F), Rand.Next(0.0F, 0.5F), 0.0F)`
            let scattered = |world: &mut ZombieWorld, name: &str| {
                create_item_draws(world, rd, name)?;
                let x = world.rand.next_float(0.0, 0.5);
                let y = world.rand.next_float(0.0, 0.5);
                world_item(world, rd, t, x, y);
                Ok::<(), String>(())
            };
            if has("Wood") {
                scattered(world, "Base.UnusableWood")?;
                if world.rand.next_bool(5) {
                    scattered(world, "Base.UnusableWood")?;
                }
            }
            for (material, chance, name) in [
                ("MetalBars", 2, "Base.MetalBar"),
                ("MetalPlates", 2, "Base.SheetMetal"),
                ("MetalPipe", 2, "Base.MetalPipe"),
                ("MetalWire", 3, "Base.Wire"),
                ("Nails", 2, "Base.Nails"),
                ("Screws", 2, "Base.Screws"),
            ] {
                if has(material) && world.rand.next_bool(chance) {
                    scattered(world, name)?;
                }
            }
        }
        // `checkKeyId` draws nothing
        drop(world, "Base.Doorknob")?;
        let hinges = world.rand.next(3);
        for _ in 0..hinges {
            drop(world, "Base.Hinge")?;
        }
        // `hasCurtain`: a map door has no curtain of its own
        Ok(())
    }

    /// IsoMovingObject.getSurroundingThumpers: the zombies of the cell's list closer than 1.5.
    pub fn surrounding_thumpers(&self, rd: &SpRead) -> i32 {
        if self.sp.current.is_none() {
            return 1;
        }
        let m = &self.character.moving;
        rd.world.crowd.count_near(m.x,m.y)
    }

    /// `ThumpState.lungeThroughDoor`: a player by the square on the door's other side would become the target (not
    /// ported: `Err`); without one nothing happens.
    fn lunge_through_door(&self, rd: &SpRead, t: ThumpTarget, north: bool) -> Result<(), String> {
        let door = (t.x, t.y, t.z);
        // IsoDoor.getOppositeSquare
        let other = if north {
            (t.x, t.y - 1, t.z)
        } else {
            (t.x - 1, t.y, t.z)
        };
        if square(rd, door.0, door.1, door.2).is_none()
            || square(rd, other.0, other.1, other.2).is_none()
        {
            return Ok(());
        }
        let north = door.1 > other.1;
        let far = if self.sp.current == Some(door) {
            Some(other)
        } else if self.sp.current == Some(other) {
            Some(door)
        } else {
            None
        };
        let Some(far) = far else {
            return Ok(());
        };
        // findPlayer's block around the far square (the two branches of the original use the same shapes)
        let (x1, x2, y1, y2) = match (far == other, north) {
            (true, true) => (far.0 - 1, far.0 + 1, far.1 - 1, far.1),
            (true, false) => (far.0 - 1, far.0, far.1 - 1, far.1 + 1),
            (false, true) => (far.0 - 1, far.0 + 1, far.1, far.1 + 1),
            (false, false) => (far.0, far.0 + 1, far.1 - 1, far.1 + 1),
        };
        let p = &rd.world.player;
        let (px, py, pz) = (
            pz_math::fastfloor(p.x),
            pz_math::fastfloor(p.y),
            pz_math::fastfloor(p.z),
        );
        if (x1..=x2).contains(&px) && (y1..=y2).contains(&py) && pz == far.2 {
            return Err(
                "ThumpState.lungeThroughDoor: the lunge at a player behind the door is not ported"
                    .into(),
            );
        }
        Ok(())
    }

    fn validate_smash_attachments(&self,rd:&SpRead,t:ThumpTarget)->Result<(),String> {
        let o = object(rd, t).ok_or("IsoWindow.smashWindow: the window is gone")?;
        if o.attached_anim_sprite
            .as_ref()
            .is_some_and(|a| !a.is_empty())
        {
            return Err("IsoWindow.smashWindow: attached sprites are not ported".into());
        }
        // IsoGridSquare.removeGlassAttachments
        let sq = square(rd, t.x, t.y, t.z).ok_or("IsoWindow.smashWindow: no square")?;
        for other in &sq.objects {
            let Some(sprite) = other.sprite else { continue };
            let props = &rd.world.sprites.sprite(sprite).properties;
            if props.has_str(&rd.world.alias, "AttachedToGlass")
                || matches!(other.kind, ObjectKind::IsoLightSwitch)
                    && props.has_str(&rd.world.alias, "IsMoveAble")
            {
                return Err(
                    "IsoGridSquare.removeGlassAttachments: an attachment is not ported".into(),
                );
            }
        }
        Ok(())
    }

    /// IsoWindow.smashWindow(false, doAlarm = false)
    fn smash_window(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let mut state = thumped_state(rd, t)?;
        if state.destroyed {
            return Ok(());
        }
        // SoundManager.PlayWorldSound("SmashWindow", square)
        play_sound_impl(
            rd.world.game_sounds.as_ref(),
            Some("SmashWindow"),
            &mut world.rand,
        )?;
        state.destroyed = true;
        self.validate_smash_attachments(rd,t)?;
        let mut w = rd.world.thump.borrow_mut();
        w.put(t, state);
        w.edits.push(SquareEdit::SmashWindow(t));
        Ok(())
    }

    /// IsoWindow.addBrokenGlass(zombie): glass on the square across the window from the zombie, when it is free.
    fn window_add_broken_glass(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let Some(ObjectKind::IsoWindow(w)) = object(rd, t).map(|o| &o.kind) else {
            return Err("IsoWindow.addBrokenGlass: not a window".into());
        };
        let m = &self.character.moving;
        let on_opposite = if w.north {
            m.y >= t.y as f32
        } else {
            m.x >= t.x as f32
        };
        let (x, y) = match (on_opposite, w.north) {
            (false, _) => (t.x, t.y),
            (true, true) => (t.x, t.y - 1),
            (true, false) => (t.x - 1, t.y),
        };
        let Some(sq) = square(rd, x, y, t.z) else {
            return Ok(());
        };
        // IsoGridSquare.addBrokenGlass: `isFree(false)` and no glass yet
        if rd.world.thump.borrow().live_scene_bridge && rd.world.thump.borrow().edits.iter().any(|e|
            matches!(e,SquareEdit::AddBrokenGlass{x:gx,y:gy,z:gz,..} if (*gx,*gy,*gz)==(x,y,t.z))) { return Ok(()); }
        if !sq.is_free(false, false)
            || sq
                .objects
                .iter()
                .any(|o| matches!(o.kind, ObjectKind::IsoBrokenGlass))
        {
            return Ok(());
        }
        let variant = world.rand.next(4);
        rd.world
            .thump
            .borrow_mut()
            .edits
            .push(SquareEdit::AddBrokenGlass {
                x,
                y,
                z: t.z,
                variant,
            });
        Ok(())
    }

    /// IsoZombie.collideWith(door, window or window frame): a moving zombie thumps it.
    pub(crate) fn collide_with(&mut self, rd: &SpRead, t: ThumpTarget) -> Result<(), String> {
        let moving = matches!(
            self.current_state,
            Some(ZombieState::PathFind) | Some(ZombieState::Lunge) | Some(ZombieState::WalkToward)
        );
        let o = object(rd, t).ok_or("IsoZombie.collideWith: the object is gone")?;
        // without `bMoving` nothing but the Lua event (no listener changes the zombie) happens
        if !moving {
            return Ok(());
        }
        match &o.kind {
            ObjectKind::IsoWindow(w) => {
                if self.can_climb_through_window(rd, t)? {
                    // `isFacingObject(window, 0.8)`, not on a found path, not crawling
                    if self.is_facing_window(t, w.north)
                        && self.current_state != Some(ZombieState::PathFind)
                        && !self.crawling
                    {
                        self.climb_through_window_start(rd, t, w.north)?;
                    }
                    return Ok(());
                }
            }
            ObjectKind::IsoDoor(_) => {
                if self.is_hoppable_door(rd, t) {
                    return Ok(());
                }
            }
            _ => {
                return Err(format!(
                    "IsoZombie.collideWith: an {} is not ported",
                    o.kind.class_name()
                ))
            }
        }
        if self.thumpable_for(rd, t)?.is_some() {
            if !rd.world.thump_no_chasing && !self.sp.target && !self.chasing_sound() {
                self.sp_set_bool("bPathfind", false)?;
                self.sp_set_bool("bMoving", false)?;
            } else {
                self.sp.thump.target.set(Some(t));
            }
            // setPath2(null): the headless path finder never gave a path
        }
        Ok(())
    }

    /// (PathFind or WalkToward) and `getPathFindBehavior2().isGoalSound()`
    fn chasing_sound(&self) -> bool {
        matches!(
            self.current_state,
            Some(ZombieState::PathFind) | Some(ZombieState::WalkToward)
        ) && self.path.goal == Goal::Sound
    }

    /// IsoDoor.isHoppable: a closed door whose closed sprite is a hoppable edge.
    fn is_hoppable_door(&self, rd: &SpRead, t: ThumpTarget) -> bool {
        let Some(ObjectKind::IsoDoor(d)) = object(rd, t).map(|o| &o.kind) else {
            return false;
        };
        if d.open {
            return false;
        }
        d.closed_sprite.is_some_and(|s| {
            let p = &rd.world.sprites.sprite(s).properties;
            p.has(F::HoppableN) || p.has(F::HoppableW)
        })
    }

    /// IsoZombie.tryThump(null): a moving zombie looks at the tile ahead of it.
    pub(crate) fn try_thump(&mut self, rd: &SpRead) -> Result<(), String> {
        let moving = matches!(
            self.current_state,
            Some(ZombieState::PathFind) | Some(ZombieState::Lunge) | Some(ZombieState::WalkToward)
        );
        if self.crawling || !moving {
            return Ok(());
        }
        let feeler = self.get_feeler_tile(rd, 0.5);
        let (Some(feeler), Some(current)) = (feeler, self.sp.current) else {
            return Ok(());
        };
        let Some(cur_sq) = square(rd, current.0, current.1, current.2) else {
            return Ok(());
        };
        let next = square(rd, feeler.0, feeler.1, feeler.2);
        let g = super::iso_zombie_sp::Sq(rd.squares);
        let Some(at) = cur_sq.test_collide_special_objects(&rd.world.sprites, &rd.world.alias, next, &g) else {
            return Ok(());
        };
        let t = ThumpTarget {
            x: at.0,
            y: at.1,
            z: at.2,
            index: at.3,
        };
        let o = object(rd, t).ok_or("IsoZombie.tryThump: the object is gone")?;
        match &o.kind {
            ObjectKind::IsoWindow(w) => {
                if self.can_climb_through_window(rd, t)? {
                    if self.is_facing_window(t, w.north) {
                        self.climb_through_window_start(rd, t, w.north)?;
                    }
                    return Ok(());
                }
            }
            ObjectKind::IsoDoor(_) => {
                if self.is_hoppable_door(rd, t) {
                    return Err("IsoZombie.tryThump: climbing a door is not ported".into());
                }
            }
            _ => {
                return Err(format!(
                    "IsoZombie.tryThump: an {} is not ported",
                    o.kind.class_name()
                ))
            }
        }
        if self.thumpable_for(rd, t)?.is_none() {
            return Ok(());
        }
        let dif_x = feeler.0 - current.0;
        let dif_y = feeler.1 - current.1;
        let abs_x = dif_x.abs();
        let abs_y = dif_y.abs();
        let mut dir = IsoDirections::N;
        if dif_x < 0 && abs_x > abs_y {
            dir = IsoDirections::S;
        }
        if dif_x < 0 && abs_x <= abs_y {
            dir = IsoDirections::SW;
        }
        if dif_x > 0 && abs_x > abs_y {
            dir = IsoDirections::W;
        }
        if dif_x > 0 && abs_x <= abs_y {
            dir = IsoDirections::SE;
        }
        if dif_y < 0 && abs_x < abs_y {
            dir = IsoDirections::N;
        }
        if dif_y < 0 && abs_x >= abs_y {
            dir = IsoDirections::NW;
        }
        if dif_y > 0 && abs_x < abs_y {
            dir = IsoDirections::E;
        }
        if dif_y > 0 && abs_x >= abs_y {
            dir = IsoDirections::NE;
        }
        if self.character.moving.dir == dir as i32
            && (rd.world.thump_no_chasing || self.sp.target || self.chasing_sound())
        {
            self.sp.thump.target.set(Some(t));
        }
        Ok(())
    }

    /// The `bthump` variable's getter: a target too far from its square or a running thump timer is dropped.
    pub(crate) fn get_thump(&self, rd: &SpRead) -> bool {
        if let Some(t) = self.sp.thump.target.get() {
            let m = &self.character.moving;
            let (ex, ey) = (m.x - (t.x as f32 + 0.5), m.y - (t.y as f32 + 0.5));
            if object(rd, t).is_none() || ex * ex + ey * ey > 9.0 {
                self.sp.thump.target.set(None);
            }
        }
        if self.sp.thump.timer > 0 {
            self.sp.thump.target.set(None);
        }
        self.sp.thump.target.get().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_thump_batch_persists_damage_and_rejects_stale_square() -> Result<(),String> {
        use crate::zombie::iso::iso_object::{IsoDoor,IsoWindow};
        struct Grid(IsoGridSquare);
        impl GetSquare for Grid {
            fn get_grid_square(&self,x:i32,y:i32,z:i32)->Option<&IsoGridSquare>{
                ((x,y,z)==(self.0.x,self.0.y,self.0.z)).then_some(&self.0)
            }
        }
        impl SquaresMut for Grid {
            fn get_grid_square_mut(&mut self,x:i32,y:i32,z:i32)->Option<&mut IsoGridSquare>{
                ((x,y,z)==(self.0.x,self.0.y,self.0.z)).then_some(&mut self.0)
            }
        }
        let mut sm=IsoSpriteManager::new();
        let floor=sm.add_sprite_with_id("floor_fixture",1001);
        sm.sprite_mut(floor).properties.set(F::solidfloor);
        let door=sm.add_sprite_with_id("door_fixture",1002);
        let window=sm.add_sprite_with_id("window_fixture",1003);
        let smashed=sm.add_sprite_with_id("smashed_fixture",1004);
        let barricade=sm.add_sprite_with_id("carpentry_01_9",1005);
        let glass=sm.add_sprite_with_id("brokenglass_1_0",1006);
        let alias=TilePropertyAliasMap::default();
        let mut sq=IsoGridSquare::new(2,3,0);
        sq.objects.push(IsoObject::new(ObjectKind::IsoObject,Some(floor)));
        sq.objects.push(IsoObject::new(ObjectKind::IsoDoor(IsoDoor {closed_sprite:Some(door),..Default::default()}),Some(door)));
        sq.objects.push(IsoObject::new(ObjectKind::IsoBarricade(IsoBarricade {direction:IsoDirections::N,plank_health:[10,0,0,0],metal_health:0,metal_bar_health:0}),Some(barricade)));
        sq.objects.push(IsoObject::new(ObjectKind::IsoWindow(IsoWindow {closed_sprite:Some(window),smashed_sprite:Some(smashed),..Default::default()}),Some(window)));
        sq.recalc_properties(&sm);
        let mut grid=Grid(sq);
        let target=|index|ThumpTarget {x:2,y:3,z:0,index};
        let mut thump=ThumpWorld::default();
        thump.enable_live_scene_bridge();
        thump.put(target(1),ThumpedObject {health:497,max_health:500,destroyed:false});
        thump.put(target(3),ThumpedObject {health:0,max_health:50,destroyed:true});
        thump.barricades.push((target(2),[0;4]));
        thump.edits.push(SquareEdit::AddBrokenGlass {x:2,y:3,z:0,variant:0});
        let batch=thump.take_live_mutations(&grid,&sm,&alias)?;
        assert!(!batch.is_empty());
        assert!(thump.take_live_mutations(&grid,&sm,&alias)?.is_empty());
        assert_eq!(batch.rebase_target(target(2)),None);
        assert_eq!(batch.rebase_target(target(3)),Some(target(2)));
        let mut stale=Grid(grid.0.clone());
        let ObjectKind::IsoDoor(d)=&mut stale.0.objects[1].kind else {unreachable!()};
        d.locked=true;
        let before=stale.0.clone();
        assert!(batch.apply(&mut stale,&sm,&alias).is_err());
        assert_eq!(stale.0,before);

        batch.apply(&mut grid,&sm,&alias)?;
        assert_eq!(grid.0.objects.len(),4);
        assert!(matches!(&grid.0.objects[1].save.as_ref().unwrap().class,ClassSave::Door {health:497,max_health:500,..}));
        assert!(matches!(&grid.0.objects[2].kind,ObjectKind::IsoWindow(w) if w.smashed && w.health==0));
        assert_eq!(grid.0.objects[2].sprite,Some(smashed));
        assert!(matches!(grid.0.objects[3].kind,ObjectKind::IsoBrokenGlass));
        assert_eq!(grid.0.objects[3].sprite,Some(glass));
        let before=grid.0.clone();
        assert!(batch.apply(&mut grid,&sm,&alias).is_err());
        assert_eq!(grid.0,before);
        Ok(())
    }

    #[test]
    fn metal_barricades_are_not_destroyed_or_damaged_as_planks() {
        let mut b = IsoBarricade {
            direction: IsoDirections::N,
            plank_health: [0; 4],
            metal_health: 2500,
            metal_bar_health: 0,
        };
        assert!(!barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, true), (4, 0.5));
        let before = b.clone();
        assert!(wooden_barricade_planks_for_thump(&b).unwrap_err().contains("sheet-metal"));
        assert_eq!(b, before);

        b.metal_health = 0;
        b.metal_bar_health = 1500;
        assert!(!barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, false), (4, 0.5));
        let before = b.clone();
        assert!(wooden_barricade_planks_for_thump(&b).unwrap_err().contains("metal-bar"));
        assert_eq!(b, before);

        // Java selects metal first even if a loaded object has other material health.
        b.plank_health[3] = 100;
        assert!(wooden_barricade_planks_for_thump(&b).is_err());
        b.metal_health = 1250;
        assert_eq!(barricade_feedback(&b, true), (4, 0.25));
        b.metal_health = 0;
        b.metal_bar_health = 0;
        assert!(!barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, true), (8, 0.1));
        assert_eq!(wooden_barricade_planks_for_thump(&b).unwrap(), [0, 0, 0, 100]);
        b.plank_health = [0; 4];
        assert!(barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, true), (1, 0.0));
    }
}
