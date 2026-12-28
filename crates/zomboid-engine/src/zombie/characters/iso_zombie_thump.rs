//! The single-player zombie against a door, window, barricade or fence: `zombie.ai.states.ThumpState`,
//! `zombie.characters.ThumpAnimations`, the collision that picks the thump target (`IsoZombie.collideWith`,
//! `IsoZombie.tryThump`, `IsoMovingObject.checkBreakHoppable`/`checkBreakBendableFence`) and the thumped object's side
//! (`IsoDoor`/`IsoWindow`/`IsoBarricade`/`IsoObject`: `Thump`, `ToggleDoorActual`, `ToggleWindow`, `getThumpableFor`,
//! `getThumpCondition`, `lungeThroughDoor`, the smash, the door's destruction, `BrokenFences`, `BentFences`).
//!
//! NOT PORTED (each an `Err`): a thumped window frame, a double or garage door, a saved door's health, a smashed or
//! opened window's alarm (`triggerHouseAlarm`) and attached glass.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::{play_sound_impl, SpRead};
use crate::zombie::core::math::pz_math::{self, clamp_i32};
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::broken_fences::FenceContext;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::{line_clear_collide, GetSquare, IsoGridSquare};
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

/// The health, `destroyed` and `open` flags of a thumped door or window (the map's squares keep neither health nor
/// pending same-tick open/destroy edits before `SquareEdit::apply`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumpedObject {
    pub health: i32,
    pub max_health: i32,
    pub destroyed: bool,
    pub open: bool,
}

/// The squares a thump changes: what the owner of the chunks lets the pending edits write to.
pub trait SquaresMut: GetSquare {
    fn get_grid_square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare>;
}

/// Local copy-on-write square overlay so `BrokenFences` / `BentFences` mutators can run in-tick with exact `Rand`
/// draw ordering and publish their modified squares via `SquareEdit::ReplaceSquare`.
pub(crate) struct OverlaySquares<'a> {
    base: &'a dyn GetSquare,
    pub modified: BTreeMap<(i32, i32, i32), IsoGridSquare>,
}

impl<'a> OverlaySquares<'a> {
    pub(crate) fn new(base: &'a dyn GetSquare) -> Self {
        Self {
            base,
            modified: BTreeMap::new(),
        }
    }

    pub(crate) fn push_edits(self, thump: &SharedThumpWorld) {
        let mut w = thump.borrow_mut();
        for ((x, y, z), square) in self.modified {
            w.edits.push(SquareEdit::ReplaceSquare {
                x,
                y,
                z,
                square: Box::new(square),
            });
        }
    }
}

impl GetSquare for OverlaySquares<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.modified
            .get(&(x, y, z))
            .or_else(|| self.base.get_grid_square(x, y, z))
    }
}

impl SquaresMut for OverlaySquares<'_> {
    fn get_grid_square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        use std::collections::btree_map::Entry;
        match self.modified.entry((x, y, z)) {
            Entry::Occupied(e) => Some(e.into_mut()),
            Entry::Vacant(e) => {
                let sq = self.base.get_grid_square(x, y, z)?.clone();
                Some(e.insert(sq))
            }
        }
    }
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

/// The item of an `AddWorldItem`, as the zombie's `Rand` made it: its id, its turn on the ground and its place on the tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DroppedItem {
    pub full_type: &'static str,
    pub id: i32,
    pub rotation: i32,
    pub xoff: f32,
    pub yoff: f32,
}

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
#[derive(Clone, Debug, PartialEq)]
pub enum SquareEdit {
    /// `IsoGridSquare.RemoveTileObject` of a destroyed door or barricade, with the recalculation of the squares around it
    RemoveObject(ThumpTarget),
    /// `IsoGridSquare.AddWorldInventoryItem`: an `IsoWorldInventoryObject` on the floor
    AddWorldItem {
        x: i32,
        y: i32,
        z: i32,
        item: DroppedItem,
    },
    /// `IsoWindow.smashWindow`: `destroyed`, and the smashed sprite
    SmashWindow(ThumpTarget),
    /// `IsoDoor.ToggleDoorActual`: `open = true`, `locked = false`, `openSprite`, `RecalcAllWithNeighbours(true)`
    OpenDoor(ThumpTarget),
    /// `IsoWindow.ToggleWindow`: `open = true`, `locked = false`, `openSprite`, `RecalcProperties`
    OpenWindow(ThumpTarget),
    /// `IsoBarricade.Damage` + optional `chooseSprite` (planks, sheet metal, metal bars)
    SetBarricade {
        target: ThumpTarget,
        planks: [i32; 4],
        metal_health: i32,
        metal_bar_health: i32,
        update_sprite: bool,
    },
    /// `IsoGridSquare.addBrokenGlass`: an `IsoBrokenGlass` of sprite `brokenglass_1_<variant>` as a special object
    AddBrokenGlass {
        x: i32,
        y: i32,
        z: i32,
        variant: i32,
    },
    /// `IsoObject.damage` updated in place by `IsoObject.Thump`
    SetObjectDamage { target: ThumpTarget, damage: i16 },
    /// Whole square mutated by `BrokenFences` / `BentFences` (including debris, dropped items and neighbour matrices)
    ReplaceSquare {
        x: i32,
        y: i32,
        z: i32,
        square: Box<IsoGridSquare>,
    },
}

impl SquareEdit {
    /// The change made to the squares: a removed object (with `RecalcAllWithNeighbours`), a dropped item, the smashed
    /// or opened window/door, barricade health/sprite, broken glass, fence damage or replaced square.
    pub fn apply(
        &self,
        squares: &mut dyn SquaresMut,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Result<(), String> {
        let (x, y, z) = match self {
            SquareEdit::RemoveObject(t)
            | SquareEdit::SmashWindow(t)
            | SquareEdit::OpenDoor(t)
            | SquareEdit::OpenWindow(t)
            | SquareEdit::SetBarricade { target: t, .. }
            | SquareEdit::SetObjectDamage { target: t, .. } => (t.x, t.y, t.z),
            SquareEdit::AddWorldItem { x, y, z, .. }
            | SquareEdit::AddBrokenGlass { x, y, z, .. }
            | SquareEdit::ReplaceSquare { x, y, z, .. } => (*x, *y, *z),
        };
        let sq = squares
            .get_grid_square_mut(x, y, z)
            .ok_or_else(|| format!("a square edit outside the loaded squares at {x},{y},{z}"))?;
        match self {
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
            SquareEdit::SetBarricade {
                target,
                planks,
                metal_health,
                metal_bar_health,
                update_sprite,
            } => {
                let o = sq
                    .objects
                    .get_mut(target.index)
                    .ok_or("IsoBarricade.chooseSprite: the barricade is gone")?;
                let ObjectKind::IsoBarricade(b) = &mut o.kind else {
                    return Err("IsoBarricade.chooseSprite: not a barricade".into());
                };
                b.plank_health = *planks;
                b.metal_health = *metal_health;
                b.metal_bar_health = *metal_bar_health;
                if *update_sprite {
                    o.sprite = Some(barricade_sprite_for(sm, b)?);
                }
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
            SquareEdit::OpenDoor(t) => {
                let o = sq
                    .objects
                    .get_mut(t.index)
                    .ok_or("IsoDoor.ToggleDoorActual: the door is gone")?;
                let ObjectKind::IsoDoor(d) = &mut o.kind else {
                    return Err("IsoDoor.ToggleDoorActual: not a door".into());
                };
                d.locked = false;
                d.locked_by_key = false;
                d.open = true;
                o.sprite = d.open_sprite;
                recalc_all_with_neighbours(squares, (x, y, z), sm, alias);
            }
            SquareEdit::OpenWindow(t) => {
                let o = sq
                    .objects
                    .get_mut(t.index)
                    .ok_or("IsoWindow.ToggleWindow: the window is gone")?;
                let ObjectKind::IsoWindow(w) = &mut o.kind else {
                    return Err("IsoWindow.ToggleWindow: not a window".into());
                };
                w.locked = false;
                w.open = true;
                o.sprite = w.open_sprite;
                sq.recalc_properties(sm);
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
            SquareEdit::SetObjectDamage { target, damage } => {
                let o = sq
                    .objects
                    .get_mut(target.index)
                    .ok_or("IsoObject.Thump: the object is gone")?;
                o.damage = *damage;
            }
            SquareEdit::ReplaceSquare { square, .. } => {
                *sq = (**square).clone();
            }
        }
        Ok(())
    }
}

/// zombie.iso.objects.IsoBarricade.chooseSprite for planks, sheet metal or metal bars.
fn barricade_sprite_for(sm: &IsoSpriteManager, b: &IsoBarricade) -> Result<SpriteRef, String> {
    let name = b
        .sprite_name()
        .unwrap_or_else(|| "media/ui/missing-tile.png".to_string());
    sm.named_map
        .get(&name)
        .copied()
        .ok_or_else(|| format!("IsoBarricade.chooseSprite: no sprite {name}"))
}

/// zombie.iso.objects.IsoBarricade.AddBarricadeToObject + addMetal / addMetalBar + optional setHealth.
/// Note: Java `setHealth` does NOT call `chooseSprite()`, so the sprite matches the freshly-placed full-health metal.
pub fn add_metal_barricade(
    squares: &mut dyn SquaresMut,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    to: ThumpTarget,
    opposite: bool,
    bars: bool,
    health: Option<i32>,
) -> Result<ThumpTarget, String> {
    let target = add_barricade(squares, sm, alias, to, opposite, 0, None)?;
    let sq = squares
        .get_grid_square_mut(target.x, target.y, target.z)
        .ok_or("IsoBarricade.addMetal: no square")?;
    let o = &mut sq.objects[target.index];
    let ObjectKind::IsoBarricade(b) = &mut o.kind else {
        return Err("IsoBarricade.addMetal: not a barricade".into());
    };
    if bars {
        b.metal_health = 0;
        b.metal_bar_health = 3000;
    } else {
        b.metal_health = 5000;
        b.metal_bar_health = 0;
    }
    let sprite = barricade_sprite_for(sm, b)?;
    if let Some(h) = health {
        if bars {
            b.metal_bar_health = clamp_i32(h, 0, 3000);
        } else {
            b.metal_health = clamp_i32(h, 0, 5000);
        }
    }
    o.sprite = Some(sprite);
    sq.recalc_properties(sm);
    Ok(target)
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
        ObjectKind::IsoBarricade(IsoBarricade {
            direction: dir,
            plank_health,
            metal_health: 0,
            metal_bar_health: 0,
        }),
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
    o.kind = ObjectKind::IsoBarricade(IsoBarricade {
        direction: dir,
        plank_health,
        metal_health: 0,
        metal_bar_health: 0,
    });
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
    /// the overlaid health state of the thumped barricades (planks, sheet metal, metal bars)
    barricades: Vec<(ThumpTarget, IsoBarricade)>,
    /// the overlaid `(damage, partial_thump_dmg)` of thumped `IsoObject` fences
    fence_objects: Vec<(ThumpTarget, i16, f32)>,
    /// the destroyed doors/barricades that left their square, as they were
    removed: Vec<(ThumpTarget, IsoObject)>,
    pub edits: Vec<SquareEdit>,
    /// `setRenderEffect(Hit_Door, true)` of a live world, for the scene that draws
    pub shaken: Vec<ThumpTarget>,
    /// `WorldSoundManager.addSound` of a live world, for who hears it
    pub sounds: Vec<ThumpSound>,
    /// Live owner must publish native changes before another simulation tick.
    live_scene_bridge: bool,
}

/// `WorldSoundManager.instance.addSound(thumper, x, y, z, radius, 20, true, 4.0F, 15.0F)` of a thump (radius 20) or,
/// without a source, of a window that breaks (10)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumpSound {
    /// `zombie_object_id` of the thumper
    pub source: Option<i32>,
    pub at: [i32; 3],
    pub radius: i32,
}

pub type SharedThumpWorld = Rc<RefCell<ThumpWorld>>;

/// Original object state read by a live thump. Sprite arena references cannot
/// cross between the scene and WorldStreamer, so the batch contains only
/// stable tile IDs and ordinary value fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveThumpState {
    Door {
        north: bool,
        open: bool,
        locked: bool,
        locked_by_key: bool,
        key_id: i32,
        health: i32,
        max_health: i32,
    },
    Window {
        north: bool,
        open: bool,
        locked: bool,
        perma_locked: bool,
        smashed: bool,
        glass_removed: bool,
        health: i32,
        max_health: i32,
    },
    Barricade {
        direction: IsoDirections,
        planks: [i32; 4],
        metal_health: i32,
        metal_bar_health: i32,
    },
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
    /// What a destroyed door left on the floor: the scene that owns the save makes the items.
    pub items: Vec<((i32, i32, i32), DroppedItem)>,
    /// `GameTime`'s nights survived and time of day at the tick: the items' drop time
    pub clock: (i32, f32),
    pub identities: Vec<LiveThumpSquareIdentity>,
}

fn live_square_identity(
    sq: &IsoGridSquare,
    sm: &IsoSpriteManager,
) -> Vec<(String, Option<i32>, bool)> {
    sq.objects
        .iter()
        .map(|o| {
            (
                o.kind.class_name().to_owned(),
                o.sprite.map(|s| sm.sprite(s).id),
                o.special,
            )
        })
        .collect()
}

fn live_thump_state(
    o: &IsoObject,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> Result<LiveThumpState, String> {
    match &o.kind {
        ObjectKind::IsoDoor(d) => {
            let (health, max_health) = match o.save.as_ref().map(|s| &s.class) {
                Some(ClassSave::Door {
                    health, max_health, ..
                }) => (*health, *max_health),
                None | Some(ClassSave::None) => {
                    let sprite = o.sprite.ok_or("IsoDoor: a door without a sprite")?;
                    let mut health = if d
                        .closed_sprite
                        .is_some_and(|c| sm.sprite(c).properties.has_str(alias, "forceLocked"))
                    {
                        2000
                    } else {
                        500
                    };
                    if sm
                        .sprite(sprite)
                        .name
                        .as_deref()
                        .is_some_and(|n| n.contains("fences"))
                    {
                        health = 100;
                    }
                    (health, health)
                }
                _ => return Err("IsoDoor: incompatible saved class".into()),
            };
            Ok(LiveThumpState::Door {
                north: d.north,
                open: d.open,
                locked: d.locked,
                locked_by_key: d.locked_by_key,
                key_id: d.key_id,
                health,
                max_health,
            })
        }
        ObjectKind::IsoWindow(w) => Ok(LiveThumpState::Window {
            north: w.north,
            open: w.open,
            locked: w.locked,
            perma_locked: w.perma_locked,
            smashed: w.smashed,
            glass_removed: w.glass_removed,
            health: w.health,
            max_health: w.max_health,
        }),
        ObjectKind::IsoBarricade(b) => Ok(LiveThumpState::Barricade {
            direction: b.direction,
            planks: b.plank_health,
            metal_health: b.metal_health,
            metal_bar_health: b.metal_bar_health,
        }),
        _ => Err(format!(
            "live thump target {} is not ported",
            o.kind.class_name()
        )),
    }
}

impl LiveThumpState {
    fn is_removed(&self) -> bool {
        matches!(self, Self::Barricade { planks, metal_health, metal_bar_health, .. }
            if *metal_health <= 0 && *metal_bar_health <= 0 && planks.iter().all(|h| *h <= 0))
            || matches!(self, Self::Door { health, .. } if *health <= 0)
    }

    fn changed_sprite(
        &self,
        before: &Self,
        o: &IsoObject,
        sm: &IsoSpriteManager,
    ) -> Result<Option<SpriteRef>, String> {
        match (before, self) {
            (
                Self::Door {
                    health: old,
                    max_health: old_max,
                    ..
                },
                Self::Door {
                    health, max_health, ..
                },
            ) if *health <= *old && max_health == old_max => Ok(None),
            (
                Self::Window {
                    health: old,
                    max_health: old_max,
                    smashed: was_smashed,
                    ..
                },
                Self::Window {
                    health,
                    max_health,
                    smashed,
                    ..
                },
            ) if *health >= 0
                && *health <= *old
                && max_health == old_max
                && (!was_smashed || *smashed)
                && (*health != 0 || *smashed) =>
            {
                if *smashed && !was_smashed {
                    let ObjectKind::IsoWindow(w) = &o.kind else {
                        return Err("window replaced".into());
                    };
                    Ok(Some(
                        w.smashed_sprite.ok_or("IsoWindow: no smashed sprite")?,
                    ))
                } else {
                    Ok(None)
                }
            }
            (
                Self::Barricade {
                    direction: old_dir,
                    planks: old,
                    metal_health: old_m,
                    metal_bar_health: old_b,
                },
                Self::Barricade {
                    direction,
                    planks,
                    metal_health,
                    metal_bar_health,
                },
            ) if direction == old_dir
                && *metal_health >= 0
                && metal_health <= old_m
                && *metal_bar_health >= 0
                && metal_bar_health <= old_b
                && planks.iter().zip(old).all(|(a, b)| *a >= 0 && a <= b) =>
            {
                let metal_broke = *old_m > 0 && *metal_health == 0;
                let bar_broke = *old_b > 0 && *metal_bar_health == 0;
                let count = planks.iter().filter(|p| **p > 0).count();
                let plank_broke = count != old.iter().filter(|p| **p > 0).count();
                if self.is_removed() || (!metal_broke && !bar_broke && !plank_broke) {
                    Ok(None)
                } else {
                    let b = IsoBarricade {
                        direction: *direction,
                        plank_health: *planks,
                        metal_health: *metal_health,
                        metal_bar_health: *metal_bar_health,
                    };
                    Ok(Some(barricade_sprite_for(sm, &b)?))
                }
            }
            _ => Err("invalid or unported live thump state transition".into()),
        }
    }
}

impl LiveThumpBatch {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.glass.is_empty()
    }
    pub fn removed_targets(&self) -> impl Iterator<Item = ThumpTarget> + '_ {
        self.changes
            .iter()
            .filter(|c| c.after.is_removed())
            .map(|c| c.target)
    }
    pub fn affected_squares(&self) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
        self.identities.iter().map(|id| id.square)
    }
    /// All target identities and every sprite/debris admission are checked
    /// before mutation. No stale ordinal may be interpreted as another object.
    pub fn apply(
        &self,
        squares: &mut dyn SquaresMut,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Result<(), String> {
        for id in &self.identities {
            let (x, y, z) = id.square;
            let sq = squares
                .get_grid_square(x, y, z)
                .ok_or("live thump square no longer resident")?;
            if live_square_identity(sq, sm) != id.objects {
                return Err(format!("stale live thump square {x},{y},{z}"));
            }
        }
        let mut sprites = Vec::with_capacity(self.changes.len());
        for (i, c) in self.changes.iter().enumerate() {
            let t = c.target;
            if self.changes[..i]
                .iter()
                .any(|previous| previous.target == t)
            {
                return Err("duplicate live thump target".into());
            }
            if !self
                .identities
                .iter()
                .any(|id| id.square == (t.x, t.y, t.z))
            {
                return Err("live thump missing square identity".into());
            }
            let o = squares
                .get_grid_square(t.x, t.y, t.z)
                .and_then(|sq| sq.objects.get(t.index))
                .ok_or("live thump object no longer resident")?;
            if live_thump_state(o, sm, alias)? != c.before {
                return Err(format!("stale live thump health/state {t:?}"));
            }
            sprites.push(c.after.changed_sprite(&c.before, o, sm)?);
        }
        let mut glass_sprites = Vec::with_capacity(self.glass.len());
        for (i, &((x, y, z), variant)) in self.glass.iter().enumerate() {
            if self.glass[..i].iter().any(|(at, _)| *at == (x, y, z)) {
                return Err("duplicate live broken glass square".into());
            }
            if !self.identities.iter().any(|id| id.square == (x, y, z)) {
                return Err("live glass missing square identity".into());
            }
            let sq = squares
                .get_grid_square(x, y, z)
                .ok_or("live glass square no longer resident")?;
            if !(0..4).contains(&variant)
                || sq
                    .objects
                    .iter()
                    .any(|o| matches!(o.kind, ObjectKind::IsoBrokenGlass))
            {
                return Err("stale or invalid live broken glass".into());
            }
            if !sq.is_free(false, false) {
                return Err("live broken glass square no longer free".into());
            }
            glass_sprites.push(
                *sm.named_map
                    .get(&format!("brokenglass_1_{variant}"))
                    .ok_or("missing original broken glass sprite")?,
            );
        }
        let mut removals = Vec::new();
        // Update surviving objects before any ordinal can shift.
        for (c, sprite) in self.changes.iter().zip(sprites) {
            let t = c.target;
            if c.after.is_removed() {
                removals.push(t);
                continue;
            }
            let sq = squares
                .get_grid_square_mut(t.x, t.y, t.z)
                .expect("preflight square");
            let o = &mut sq.objects[t.index];
            match (&mut o.kind, &c.after) {
                (
                    ObjectKind::IsoDoor(d),
                    LiveThumpState::Door {
                        health, max_health, ..
                    },
                ) => {
                    let save = o.save.get_or_insert_with(Box::default);
                    match &mut save.class {
                        ClassSave::Door {
                            health: h,
                            max_health: m,
                            ..
                        } => {
                            *h = *health;
                            *m = *max_health;
                        }
                        _ => {
                            save.class = ClassSave::Door {
                                health: *health,
                                max_health: *max_health,
                                key_id: d.key_id,
                                has_curtain: false,
                                curtain_open: false,
                                curtain_inside: false,
                            }
                        }
                    }
                }
                (
                    ObjectKind::IsoWindow(w),
                    LiveThumpState::Window {
                        health,
                        max_health,
                        smashed,
                        ..
                    },
                ) => {
                    w.health = *health;
                    w.max_health = *max_health;
                    w.smashed = *smashed;
                    if let Some(save) = o.save.as_mut() {
                        save.class = ClassSave::Window {
                            health: *health,
                            max_health: *max_health,
                        };
                    }
                }
                (
                    ObjectKind::IsoBarricade(b),
                    LiveThumpState::Barricade {
                        planks,
                        metal_health,
                        metal_bar_health,
                        ..
                    },
                ) => {
                    b.plank_health = *planks;
                    b.metal_health = *metal_health;
                    b.metal_bar_health = *metal_bar_health;
                }
                _ => unreachable!("preflight kind"),
            }
            if let Some(sprite) = sprite {
                o.sprite = Some(sprite);
                sq.recalc_properties(sm);
            }
        }
        removals.sort_by_key(|t| (t.x, t.y, t.z, std::cmp::Reverse(t.index)));
        for t in removals {
            let sq = squares
                .get_grid_square_mut(t.x, t.y, t.z)
                .expect("preflight removal square");
            sq.remove_object(t.index);
            sq.recalc_properties(sm);
        }
        for (&((x, y, z), _), sprite) in self.glass.iter().zip(glass_sprites) {
            let sq = squares
                .get_grid_square_mut(x, y, z)
                .expect("preflight glass square");
            let mut o = IsoObject::new(ObjectKind::IsoBrokenGlass, Some(sprite));
            o.special = true;
            sq.objects.push(o);
            sq.recalc_properties(sm);
        }
        for at in self.affected_squares() {
            recalc_all_with_neighbours(squares, at, sm, alias);
        }
        Ok(())
    }

    /// Rebase ordinal handles after the authoritative batch is accepted.
    pub fn rebase_target(&self, target: ThumpTarget) -> Option<ThumpTarget> {
        let mut shift = 0;
        for t in self.removed_targets() {
            if (t.x, t.y, t.z) == (target.x, target.y, target.z) {
                if t.index == target.index {
                    return None;
                }
                if t.index < target.index {
                    shift += 1;
                }
            }
        }
        Some(ThumpTarget {
            index: target.index - shift,
            ..target
        })
    }
}

impl ThumpWorld {
    /// Enable the scene-owned health/mutation path. The headless oracle
    /// retains its original separate overlay and SquareEdit publication.
    pub fn enable_live_scene_bridge(&mut self) {
        self.live_scene_bridge = true;
    }

    /// Drain an entire successful live update batch. The owner MUST publish
    /// this batch (or stop the affected simulation) before another tick.
    pub fn take_live_mutations(
        &mut self,
        squares: &dyn GetSquare,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Result<LiveThumpBatch, String> {
        if !self.live_scene_bridge {
            return Err("live thump scene bridge not enabled".into());
        }
        let mut batch = LiveThumpBatch::default();
        let mut add_identity = |at: (i32, i32, i32)| -> Result<(), String> {
            if !batch.identities.iter().any(|i| i.square == at) {
                let sq = squares
                    .get_grid_square(at.0, at.1, at.2)
                    .ok_or("live thump square vanished before publication")?;
                batch.identities.push(LiveThumpSquareIdentity {
                    square: at,
                    objects: live_square_identity(sq, sm),
                });
            }
            Ok(())
        };
        for &(t, state) in &self.objects {
            add_identity((t.x, t.y, t.z))?;
            let o = squares
                .get_grid_square(t.x, t.y, t.z)
                .and_then(|sq| sq.objects.get(t.index))
                .ok_or("live thump object vanished before publication")?;
            let before = live_thump_state(o, sm, alias)?;
            let mut after = before.clone();
            match &mut after {
                LiveThumpState::Door {
                    health, max_health, ..
                } => {
                    *health = state.health;
                    *max_health = state.max_health;
                }
                LiveThumpState::Window {
                    health,
                    max_health,
                    smashed,
                    ..
                } => {
                    *health = state.health;
                    *max_health = state.max_health;
                    *smashed = state.destroyed;
                }
                _ => return Err("live thump health target replaced".into()),
            }
            if before != after {
                batch.changes.push(LiveThumpChange {
                    target: t,
                    before,
                    after,
                });
            }
        }
        for &(t, ref bstate) in &self.barricades {
            add_identity((t.x, t.y, t.z))?;
            let o = squares
                .get_grid_square(t.x, t.y, t.z)
                .and_then(|sq| sq.objects.get(t.index))
                .ok_or("live barricade vanished before publication")?;
            let before = live_thump_state(o, sm, alias)?;
            let mut after = before.clone();
            let LiveThumpState::Barricade {
                planks: p,
                metal_health: mh,
                metal_bar_health: mbh,
                ..
            } = &mut after
            else {
                return Err("live barricade target replaced".into());
            };
            *p = bstate.plank_health;
            *mh = bstate.metal_health;
            *mbh = bstate.metal_bar_health;
            if before != after {
                batch.changes.push(LiveThumpChange {
                    target: t,
                    before,
                    after,
                });
            }
        }
        for edit in &self.edits {
            match edit {
                SquareEdit::AddBrokenGlass { x, y, z, variant } => {
                    add_identity((*x, *y, *z))?;
                    batch.glass.push(((*x, *y, *z), *variant));
                }
                SquareEdit::AddWorldItem { x, y, z, item } => {
                    add_identity((*x, *y, *z))?;
                    batch.items.push(((*x, *y, *z), *item));
                }
                SquareEdit::OpenDoor(_) | SquareEdit::OpenWindow(_) => {
                    return Err("native zombie door/window open publication is not ported".into())
                }
                SquareEdit::SetObjectDamage { .. } | SquareEdit::ReplaceSquare { .. } => {
                    return Err("native zombie fence damage publication is not ported".into())
                }
                _ => {} // represented by full final health/sprite state above
            }
        }
        self.objects.clear();
        self.barricades.clear();
        self.fence_objects.clear();
        self.removed.clear();
        self.edits.clear();
        Ok(batch)
    }

    /// A door that was destroyed and left its square (`getObjectIndex() == -1`).
    pub fn removed_object(&self, t: ThumpTarget) -> Option<&IsoObject> {
        self.removed.iter().find(|o| o.0 == t).map(|o| &o.1)
    }

    /// The headless world draws nothing.
    fn shake(&mut self, t: ThumpTarget) {
        if self.live_scene_bridge {
            self.shaken.push(t);
        }
    }

    fn sound(&mut self, source: Option<i32>, t: ThumpTarget, radius: i32) {
        if self.live_scene_bridge {
            self.sounds.push(ThumpSound {
                source,
                at: [t.x, t.y, t.z],
                radius,
            });
        }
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

/// The door's or window's health, `destroyed` and `open`: as thumped/opened so far, else as the map made (or the save loaded) it.
pub fn thumped_state(rd: &SpRead, t: ThumpTarget) -> Result<ThumpedObject, String> {
    if let Some(s) = rd.world.thump.borrow().find(t) {
        return Ok(s);
    }
    let o = object(rd, t).ok_or("Thumpable: the object is not on its square")?;
    if rd.world.thump.borrow().live_scene_bridge {
        return match live_thump_state(o, &rd.world.sprites, &rd.world.alias)? {
            LiveThumpState::Door {
                health,
                max_health,
                open,
                ..
            } => Ok(ThumpedObject {
                health,
                max_health,
                destroyed: false,
                open,
            }),
            LiveThumpState::Window {
                health,
                max_health,
                smashed,
                open,
                ..
            } => Ok(ThumpedObject {
                health,
                max_health,
                destroyed: smashed,
                open,
            }),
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
                open: w.open,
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
                open: d.open,
            })
        }
        _ => Err(format!(
            "Thumpable: thumping an {} is not ported",
            o.kind.class_name()
        )),
    }
}

/// Read the original material and health fields together, overlaying any pending barricade damage.
fn barricade_state(rd: &SpRead, t: ThumpTarget) -> Result<IsoBarricade, String> {
    if let Some(p) = rd.world.thump.borrow().barricades.iter().find(|b| b.0 == t) {
        return Ok(p.1.clone());
    }
    let Some(ObjectKind::IsoBarricade(b)) = square(rd, t.x, t.y, t.z)
        .and_then(|s| s.objects.get(t.index))
        .map(|o| &o.kind)
    else {
        return Err("IsoBarricade: no barricade".into());
    };
    Ok(b.clone())
}

/// The full barricade state at `t` (planks, sheet metal, metal bars), readable even after removal.
pub fn barricade_state_full(rd: &SpRead, t: ThumpTarget) -> Result<IsoBarricade, String> {
    barricade_state(rd, t)
}

/// The planks of the barricade at `t`: as thumped so far, else as it was put there.
pub fn barricade_planks(rd: &SpRead, t: ThumpTarget) -> Result<[i32; 4], String> {
    Ok(barricade_state(rd, t)?.plank_health)
}

/// The `(damage, partial_thump_dmg)` of a thumped `IsoObject` (fence): overlaid if pending, else the square object's `damage`.
pub fn fence_object_state(rd: &SpRead, t: ThumpTarget) -> Result<(i16, f32), String> {
    if let Some(&(_, dmg, partial)) = rd
        .world
        .thump
        .borrow()
        .fence_objects
        .iter()
        .find(|f| f.0 == t)
    {
        return Ok((dmg, partial));
    }
    let o = object(rd, t).ok_or("IsoObject: the object is not on its square")?;
    Ok((o.damage, 0.0))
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
        let health = b
            .plank_health
            .iter()
            .rev()
            .find(|p| **p > 0)
            .copied()
            .unwrap_or(0);
        (
            if claw && health > 0 { 8 } else { 1 },
            clamp_i32(health, 0, 1000) as f32 / 1000.0,
        )
    }
}

/// zombie.iso.objects.IsoBarricade.Damage(float): selects sheet metal before metal bars before planks.
/// Returns `true` when a material layer reached `<= 0` and Java calls `chooseSprite()`.
fn barricade_apply_damage(b: &mut IsoBarricade, amount: f32) -> bool {
    if b.metal_health > 0 {
        b.metal_health = (b.metal_health as f32 - amount) as i32;
        if b.metal_health <= 0 {
            b.metal_health = 0;
            return true;
        }
        false
    } else if b.metal_bar_health > 0 {
        b.metal_bar_health = (b.metal_bar_health as f32 - amount) as i32;
        if b.metal_bar_health <= 0 {
            b.metal_bar_health = 0;
            return true;
        }
        false
    } else {
        for p in b.plank_health.iter_mut().rev() {
            if *p > 0 {
                *p = (*p as f32 - amount) as i32;
                if *p <= 0 {
                    *p = 0;
                    return true;
                }
                break;
            }
        }
        false
    }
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
/// Returns the item's `id`.
fn create_item_draws(world: &mut ZombieWorld, rd: &SpRead, name: &str) -> Result<i32, String> {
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
    Ok(world.rand.next(2146250223).wrapping_add(1233423))
}

/// `new IsoWorldInventoryObject(item, square, x, y, 0)`: the item's turn, and a random place for a zero offset.
fn world_item(
    world: &mut ZombieWorld,
    rd: &SpRead,
    t: ThumpTarget,
    (full_type, id): (&'static str, i32),
    (mut x, mut y): (f32, f32),
) {
    let rotation = world.rand.next_range(0, 360);
    if x == 0.0 {
        x = world.rand.next(1000) as f32 / 1000.0f32;
    }
    if y == 0.0 {
        y = world.rand.next(1000) as f32 / 1000.0f32;
    }
    rd.world
        .thump
        .borrow_mut()
        .edits
        .push(SquareEdit::AddWorldItem {
            x: t.x,
            y: t.y,
            z: t.z,
            item: DroppedItem {
                full_type,
                id,
                rotation,
                xoff: x,
                yoff: y,
            },
        });
}

/// `square.AddWorldInventoryItem(type, 0, 0, 0)`
fn drop_item(
    world: &mut ZombieWorld,
    rd: &SpRead,
    t: ThumpTarget,
    name: &'static str,
) -> Result<(), String> {
    let id = create_item_draws(world, rd, name)?;
    world_item(world, rd, t, (name, id), (0.0, 0.0));
    Ok(())
}

impl IsoZombie {
    /// Rebase the ordinal thump handle after the owner publishes a batch.
    pub fn rebase_live_thump_target(&mut self, batch: &LiveThumpBatch) {
        self.sp.thump.target.set(
            self.sp
                .thump
                .target
                .get()
                .and_then(|t| batch.rebase_target(t)),
        );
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

    /// zombie.characters.IsoZombie.isRespondingToPlayerSound
    pub(crate) fn is_responding_to_player_sound(&self) -> bool {
        self.time_since_respond_to_sound < 1000.0
            && (self.sp.sense.sound_source_is_player || self.sp.sense.sound_source_is_player_base)
    }

    /// Count of zombies on `(x, y, z)` (`IsoGridSquare.getZombieCount`): `self` if standing there plus any extra
    /// `square_zombies`.
    pub(crate) fn zombie_count_at(&self, rd: &SpRead, x: i32, y: i32, z: i32) -> i32 {
        i32::from(self.sp.current == Some((x, y, z)))
            + rd.world
                .square_zombies
                .iter()
                .filter(|&&p| p == (x, y, z))
                .count() as i32
    }

    /// `getThumpableFor(zombie)` of a window (`IsoWindow`), a door (`IsoDoor`), a barricade (`IsoBarricade`) or a
    /// breakable/bendable fence (`IsoObject`).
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
        if matches!(o.kind, ObjectKind::IsoObject) {
            let (dmg, _) = fence_object_state(rd, t)?;
            if dmg <= 0 {
                return Ok(None);
            }
            let sm = &*rd.world.sprites;
            let sq = square(rd, t.x, t.y, t.z).ok_or("IsoObject.getThumpableFor: no square")?;
            let g = super::iso_zombie_sp::Sq(rd.squares);
            if !o.is_hoppable(sm) && rd.world.fence_thumpers_required >= 1 {
                if let Some(bent) = &rd.world.bent_fences {
                    if bent.is_unbent_object(sm, &g, sq, o)
                        && (self.sp.target || self.is_responding_to_player_sound())
                    {
                        return Ok(Some(t));
                    }
                }
            }
            if let Some(broken) = &rd.world.broken_fences {
                if broken.is_breakable_object(o, sm) && self.crawling {
                    return Ok(Some(t));
                }
            }
            return Ok(None);
        }
        let (door, north) = match &o.kind {
            ObjectKind::IsoWindow(w) => (false, w.north),
            ObjectKind::IsoDoor(d) => (true, d.north),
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
        let st = thumped_state(rd, t)?;
        if !st.destroyed && !st.open {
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
        if !(state.health <= 0 || state.destroyed || w.open || state.open) {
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
            if self.thump_object(world, rd, current)? {
                // Vanilla 42.21.0 IsoDoor.ToggleDoorActual:1626 (`if (player.isLocalPlayer())` with null `player`
                // for an IsoZombie) throws NPE caught by StateMachine.stateExecute, aborting the rest of
                // ThumpState.execute for this tick (the door is already open; `thumpTarget` clears next tick).
                return Ok(());
            }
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
                    let claw = self.sp_variable_string(None, "ThumpType", rd).as_deref()
                        == Some("DoorClaw");
                    self.sp
                        .notes
                        .push(crate::zombie::audio::zombie_sounds::ZombieCue::Thump {
                            flag: self.sp.thump.flag,
                            claw,
                            condition: self.sp.thump.condition,
                        });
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
                ObjectKind::IsoDoor(d)
                    if {
                        let st = thumped_state(rd, target)?;
                        d.open || st.open || st.destroyed
                    } && self.lunge_through_door(rd, target, d.north) =>
                {
                    return Ok(());
                }
                _ => {}
            }
            if self.sp.last_target_seen_x != -1 {
                let (x, y, z) = (
                    self.sp.last_target_seen_x,
                    self.sp.sense.last_target_seen_y,
                    self.sp.sense.last_target_seen_z,
                );
                self.path_to_location(x, y, z, rd)?;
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
            ObjectKind::IsoObject => {
                let sound = o
                    .sprite
                    .and_then(|s| {
                        rd.world
                            .sprites
                            .sprite(s)
                            .properties
                            .get(&rd.world.alias, "ThumpSound")
                    })
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("ZombieThumpGeneric");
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
                let (dmg, _) = fence_object_state(rd, t)?;
                self.sp.thump.condition = clamp_i32(dmg as i32, 0, 100) as f32 / 100.0;
                return Ok(());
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
        match &o.kind {
            ObjectKind::IsoBarricade(_) => {
                if barricade_destroyed(&barricade_state(rd, t)?) {
                    return Ok(false);
                }
            }
            ObjectKind::IsoObject => {
                if fence_object_state(rd, t)?.0 <= 0 {
                    return Ok(false);
                }
            }
            _ => {
                if thumped_state(rd, t)?.destroyed {
                    return Ok(false);
                }
            }
        }
        if !rd.world.has_chunk_for_square(t.x, t.y) {
            return Ok(false);
        }
        Ok(self.thumpable_for(rd, t)?.is_some())
    }

    /// IsoGameCharacter.faceThisObject: along the axis for `BarricadeAble` (door/window) from its own or opposite
    /// square, else towards `getFacingPosition` (`IsoBarricade` / `IsoObject`); then `updateForwardDirection`.
    fn face_this_object(&mut self, rd: &SpRead, t: ThumpTarget) -> Result<(), String> {
        let o = object(rd, t).ok_or("IsoGameCharacter.faceThisObject: object missing")?;
        let barricade_able_north = match &o.kind {
            ObjectKind::IsoWindow(w) => Some(w.north),
            ObjectKind::IsoDoor(d) => Some(d.north),
            _ => None,
        };
        if let Some(north) = barricade_able_north {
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
                if self.sp.anim_player.is_some() {
                    self.sp_update_player_forward();
                }
                return Ok(());
            } else if self.sp.current == Some(opposite) {
                self.character.set_forward_iso_direction(if north {
                    IsoDirections::S
                } else {
                    IsoDirections::E
                })?;
                if self.sp.anim_player.is_some() {
                    self.sp_update_player_forward();
                }
                return Ok(());
            }
        }
        let (fx, fy) = match &o.kind {
            ObjectKind::IsoWindow(w) => {
                if w.north {
                    (t.x as f32 + 0.5, t.y as f32)
                } else {
                    (t.x as f32, t.y as f32 + 0.5)
                }
            }
            ObjectKind::IsoDoor(d) => {
                if d.north {
                    (t.x as f32 + 0.5, t.y as f32)
                } else {
                    (t.x as f32, t.y as f32 + 0.5)
                }
            }
            ObjectKind::IsoBarricade(b) => match b.direction {
                IsoDirections::N => (t.x as f32 + 0.5, t.y as f32),
                IsoDirections::S => (t.x as f32 + 0.5, t.y as f32 + 1.0),
                IsoDirections::W => (t.x as f32, t.y as f32 + 0.5),
                IsoDirections::E => (t.x as f32 + 1.0, t.y as f32 + 0.5),
                _ => (t.x as f32, t.y as f32 + 0.5),
            },
            ObjectKind::IsoObject => {
                let sm = &*rd.world.sprites;
                if let Some(spr) = o.sprite {
                    let props = &sm.sprite(spr).properties;
                    if o.get_type(sm) == IsoObjectType::wall {
                        if props.has(F::collideN) && props.has(F::collideW) {
                            (t.x as f32, t.y as f32)
                        } else if props.has(F::collideN) || props.has(F::DoorWallN) {
                            (t.x as f32 + 0.5, t.y as f32)
                        } else if props.has(F::collideW) || props.has(F::DoorWallW) {
                            (t.x as f32, t.y as f32 + 0.5)
                        } else {
                            (t.x as f32 + 0.5, t.y as f32 + 0.5)
                        }
                    } else if props.has(F::attachedN) {
                        (t.x as f32 + 0.5, t.y as f32)
                    } else if props.has(F::attachedS) {
                        (t.x as f32 + 0.5, t.y as f32 + 1.0)
                    } else if props.has(F::attachedW) {
                        (t.x as f32, t.y as f32 + 0.5)
                    } else if props.has(F::attachedE) {
                        (t.x as f32 + 1.0, t.y as f32 + 0.5)
                    } else {
                        (t.x as f32 + 0.5, t.y as f32 + 0.5)
                    }
                } else {
                    (t.x as f32 + 0.5, t.y as f32 + 0.5)
                }
            }
            _ => return Err("IsoGameCharacter.faceThisObject: unsupported object".into()),
        };
        let m = &self.character.moving;
        let mut facing = Vector2::new(fx - m.x, fy - m.y);
        facing.normalize();
        self.character.moving.dir = IsoDirections::from_angle_xy(facing.x, facing.y) as i32;
        if facing.get_length() > 0.0 {
            self.character.set_forward_direction(facing.x, facing.y)?;
        }
        if self.sp.anim_player.is_some() {
            self.sp_update_player_forward();
        }
        Ok(())
    }

    /// `ThumpState.slideAwayFromEdge`: the next position kept 0.4 (or 0.47 with a near barricade) off the edge.
    /// Note: in vanilla 42.21.0, plain `IsoObject` leaves `bSolid = false, bNorth = false`.
    fn slide_away_from_edge(&mut self, rd: &SpRead, t: ThumpTarget) -> Result<(), String> {
        let (north, is_barricade_able) = match object(rd, t).map(|o| &o.kind) {
            Some(ObjectKind::IsoWindow(w)) => (w.north, true),
            Some(ObjectKind::IsoDoor(d)) => (d.north, true),
            Some(ObjectKind::IsoBarricade(b)) => (
                matches!(b.direction, IsoDirections::N | IsoDirections::S),
                false,
            ),
            Some(ObjectKind::IsoObject) => (false, false),
            _ => return Err("ThumpState.slideAwayFromEdge: unsupported object".into()),
        };
        // 0.47 off the edge when a barricade is on the zombie's side of a door/window
        let dist = if is_barricade_able && self.barricade_for(rd, t, north, false).is_some() {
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

    /// zombie.iso.objects.IsoBarricade.Thump + Damage: sheet metal -> metal bars -> planks.
    fn barricade_thump(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        let mut state = barricade_state(rd, t)?;
        if barricade_destroyed(&state) {
            return Ok(());
        }
        let before_planks = state.num_planks();
        let sprite_changed = barricade_apply_damage(&mut state, self.strength as f32);
        let after_planks = state.num_planks();
        let destroyed = barricade_destroyed(&state);
        {
            let mut w = rd.world.thump.borrow_mut();
            match w.barricades.iter_mut().find(|b| b.0 == t) {
                Some(b) => b.1 = state.clone(),
                None => w.barricades.push((t, state.clone())),
            }
            w.edits.push(SquareEdit::SetBarricade {
                target: t,
                planks: state.plank_health,
                metal_health: state.metal_health,
                metal_bar_health: state.metal_bar_health,
                update_sprite: sprite_changed,
            });
        }
        // Java IsoBarricade.Thump:354: only plank breaks play "BreakBarricadePlank" (metal breaks play no sound here).
        if before_planks != after_planks {
            self.note_sound(Some("BreakBarricadePlank"));
            play_sound_impl(
                rd.world.game_sounds.as_ref(),
                Some("BreakBarricadePlank"),
                &mut world.rand,
            )?;
        }
        if destroyed {
            let mut gone = object(rd, t)
                .ok_or("IsoBarricade.Thump: the barricade is gone")?
                .clone();
            let ObjectKind::IsoBarricade(b) = &mut gone.kind else {
                return Err("IsoBarricade.Thump: not a barricade".into());
            };
            *b = state;
            gone.sprite = Some(barricade_sprite_for(&rd.world.sprites, b)?);
            let mut w = rd.world.thump.borrow_mut();
            w.removed.push((t, gone));
            w.edits.push(SquareEdit::RemoveObject(t));
        } else {
            // `setRenderEffect(Hit_Door, true)`
            let _ = world.rand.next_float(15.0, 30.0);
            rd.world.thump.borrow_mut().shake(t);
        }
        let source = Some(rd.world.zombie_object_id);
        rd.world.thump.borrow_mut().sound(source, t, 20);
        Ok(())
    }

    /// `thumpTarget.Thump(zombie)`: one thump event.
    /// Returns `Ok(true)` when vanilla 42.21.0 `IsoDoor.ToggleDoorActual:1626` NPE aborts `ThumpState.execute`.
    fn thump_object(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<bool, String> {
        let kind = object(rd, t).map(|o| &o.kind);
        if matches!(kind, Some(ObjectKind::IsoBarricade(_))) {
            self.barricade_thump(world, rd, t)?;
            return Ok(false);
        }
        if matches!(kind, Some(ObjectKind::IsoObject)) {
            self.iso_object_thump(world, rd, t)?;
            return Ok(false);
        }
        let (is_window, locked, perma_locked) = match kind {
            Some(ObjectKind::IsoWindow(w)) => (true, w.locked, w.perma_locked),
            Some(ObjectKind::IsoDoor(d)) => (false, d.locked, false),
            _ => return Err("Thumpable.Thump: not a door, window, barricade or fence".into()),
        };
        if !is_window && thumped_state(rd, t)?.destroyed {
            return Ok(false);
        }
        // getThumpableFor(zombie): null (an open or smashed object without a barricade) ends it; a barricade takes the
        // thump instead
        match self.thumpable_for(rd, t)? {
            None => return Ok(false),
            Some(b) if b != t => {
                self.barricade_thump(world, rd, b)?;
                return Ok(false);
            }
            Some(_) => {}
        }
        let inside = self
            .sp
            .current
            .and_then(|c| square(rd, c.0, c.1, c.2))
            .is_some_and(|s| !s.has(F::exterior));
        let may_open = !locked || (self.sp.current.is_some() && inside);
        let mut state = thumped_state(rd, t)?;
        // the live scene does not take over an opened door or window yet: only this zombie stops, not the whole tick
        if self.cognition == 1
            && !state.open
            && may_open
            && rd.world.thump.borrow().live_scene_bridge
        {
            return Err("Thumpable.Thump: the zombie opens the door or window (not ported)".into());
        }
        if is_window {
            // IsoWindow.Thump:434-442: cognition == 1 opens the window via ToggleWindow
            if self.cognition == 1 && !self.can_climb_through_window(rd, t)? && may_open {
                if square(rd, t.x, t.y, t.z).is_some_and(|s| s.has(F::makeWindowInvincible)) {
                    return Err("IsoWindow.isInvincible: an invincible window is not ported".into());
                }
                if !perma_locked && !state.destroyed {
                    state.open = !state.open;
                    if state.open && rd.world.trigger_house_alarm {
                        return Err("IsoWindow.handleAlarm: the house alarm is not ported".into());
                    }
                    let mut w = rd.world.thump.borrow_mut();
                    w.put(t, state);
                    w.edits.push(SquareEdit::OpenWindow(t));
                }
                if self.can_climb_through_window(rd, t)? {
                    return Ok(false);
                }
            }
            // IsoWindow.damage(strength, zombie)
            if square(rd, t.x, t.y, t.z).is_some_and(|s| s.has(F::makeWindowInvincible)) {
                return Err("IsoWindow.isInvincible: an invincible window is not ported".into());
            }
            let previous = state;
            let live = rd.world.thump.borrow().live_scene_bridge;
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
                let o = object(rd, t).ok_or("IsoWindow.smashWindow: window disappeared")?;
                let ObjectKind::IsoWindow(w) = &o.kind else {
                    return Err("IsoWindow.smashWindow: not a window".into());
                };
                if w.smashed_sprite.is_none() {
                    return Err("IsoWindow.smashWindow: no smashed sprite".into());
                }
                self.validate_smash_attachments(rd, t)?;
            }
            rd.world.thump.borrow_mut().put(t, state);
            let source = Some(rd.world.zombie_object_id);
            rd.world.thump.borrow_mut().sound(source, t, 20);
            if !state.destroyed && state.health == 0 {
                if rd.world.trigger_house_alarm {
                    return Err("IsoWindow.handleAlarm: the house alarm is not ported".into());
                }
                if let Err(e) = self.smash_window(world, rd, t) {
                    if live {
                        rd.world.thump.borrow_mut().put(t, previous);
                    }
                    return Err(e);
                }
                rd.world.thump.borrow_mut().sound(None, t, 10);
                self.window_add_broken_glass(world, rd, t)?;
            }
            if !thumped_state(rd, t)?.destroyed && state.health <= 0 {
                return Err("IsoWindow.Thump: a window at no health that is not smashed".into());
            }
            Ok(false)
        } else {
            // IsoDoor.Thump:1180-1187: cognition == 1 attempts ToggleDoorActual
            if self.cognition == 1
                && !state.open
                && may_open
                && self.toggle_door_zombie(world, rd, t)?
            {
                return Ok(true);
            }
            self.door_thump(world, rd, t)?;
            Ok(false)
        }
    }

    /// zombie.iso.objects.IsoDoor.ToggleDoorActual for an `IsoZombie` (`player == null`, `canBeOpenFromInside` is
    /// false for zombies). Returns `Ok(true)` when the door opens and hits vanilla 42.21.0 line 1626
    /// (`if (player.isLocalPlayer())` NPE) aborting `ThumpState.execute`.
    fn toggle_door_zombie(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<bool, String> {
        let o = object(rd, t).ok_or("IsoDoor.ToggleDoorActual: the door is gone")?;
        let ObjectKind::IsoDoor(d) = &o.kind else {
            return Err("IsoDoor.ToggleDoorActual: not a door".into());
        };
        let sq = square(rd, t.x, t.y, t.z).ok_or("IsoDoor.ToggleDoorActual: no square")?;
        let alias = &rd.world.alias;
        let prefix = d
            .closed_sprite
            .and_then(|s| {
                rd.world
                    .sprites
                    .sprite(s)
                    .properties
                    .get(alias, "DoorSound")
            })
            .unwrap_or("WoodDoor")
            .to_string();
        let props = o
            .sprite
            .map(|s| &rd.world.sprites.sprite(s).properties)
            .ok_or("IsoDoor.ToggleDoorActual: a door without a sprite")?;
        let eff_locked = if self.is_hoppable_door(rd, t) {
            false
        } else {
            d.locked
        };
        let mut state = thumped_state(rd, t)?;
        if eff_locked && !state.open {
            play_sound_impl(
                rd.world.game_sounds.as_ref(),
                Some(&format!("{prefix}Locked")),
                &mut world.rand,
            )?;
            // `this.setRenderEffect(RenderEffectType.Hit_Door, true)` -> `Rand.Next(15.0F, 30.0F)`
            let _ = world.rand.next_float(15.0, 30.0);
            return Ok(false);
        }
        if props.has_str(alias, "DoubleDoor") || props.has_str(alias, "GarageDoor") {
            return Err("IsoDoor.ToggleDoorActual: a double or garage door is not ported".into());
        }
        let obstructed =
            sq.has(F::solid) || sq.has(F::solidtrans) || sq.has_type(IsoObjectType::tree);
        if obstructed {
            play_sound_impl(
                rd.world.game_sounds.as_ref(),
                Some(&format!("{prefix}Blocked")),
                &mut world.rand,
            )?;
            return Ok(false);
        }
        // Opens the door: `setOpen(true)`, `playDoorSound("Open")`, `RecalcAllWithNeighbours(true)`, then line 1626 NPE
        state.open = true;
        play_sound_impl(
            rd.world.game_sounds.as_ref(),
            Some(&format!("{prefix}Open")),
            &mut world.rand,
        )?;
        let mut w = rd.world.thump.borrow_mut();
        w.put(t, state);
        w.edits.push(SquareEdit::OpenDoor(t));
        Ok(true)
    }

    /// zombie.iso.IsoObject.Thump(thumper, 1): bendable fences (`BentFences`) and crawler-breakable fences
    /// (`BrokenFences`).
    fn iso_object_thump(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        t: ThumpTarget,
    ) -> Result<(), String> {
        match self.thumpable_for(rd, t)? {
            None => return Ok(()),
            Some(other) if other != t => {
                self.thump_object(world, rd, other)?;
                return Ok(());
            }
            Some(_) => {}
        }
        let o = object(rd, t)
            .ok_or("IsoObject.Thump: the object is gone")?
            .clone();
        let sq = square(rd, t.x, t.y, t.z).ok_or("IsoObject.Thump: no square")?;
        let sm = &*rd.world.sprites;
        let g = super::iso_zombie_sp::Sq(rd.squares);
        let b_breakable = rd
            .world
            .broken_fences
            .as_ref()
            .is_some_and(|bf| bf.is_breakable_object(&o, sm));
        let b_bendable = rd
            .world
            .bent_fences
            .as_ref()
            .is_some_and(|bf| bf.is_unbent_object(sm, &g, sq, &o));
        let thump_data = if b_bendable {
            rd.world.bent_fences.as_ref().map(|bf| {
                bf.get_thump_data(sm, &g, sq, &o, rd.world.bent_fence_config(), |x, y, z| {
                    self.zombie_count_at(rd, x, y, z)
                })
            })
        } else {
            None
        };
        let (mut damage, mut partial) = fence_object_state(rd, t)?;
        if b_bendable
            && thump_data
                .as_ref()
                .is_some_and(|d| d.thumpers_to_damage > 0)
        {
            let td = thump_data.as_ref().expect("thump_data checked");
            if td.total_thumpers >= td.thumpers_to_damage {
                let total_damage = 0.1f32 * td.damage_multiplier;
                if total_damage >= 1.0 {
                    damage -= total_damage as i16;
                } else {
                    partial += total_damage;
                    if (partial as i32) > 0 {
                        let amount = partial as i32;
                        damage -= amount as i16;
                        partial -= amount as f32;
                    }
                }
            }
        } else {
            let total_thumpers = self.surrounding_thumpers(rd);
            if total_thumpers >= 8 {
                damage -= 1;
            } else {
                partial += total_thumpers as f32 / 8.0;
                if (partial as i32) > 0 {
                    let amount = partial as i32;
                    damage -= amount as i16;
                    partial -= amount as f32;
                }
            }
        }
        {
            let mut w = rd.world.thump.borrow_mut();
            match w.fence_objects.iter_mut().find(|f| f.0 == t) {
                Some(entry) => {
                    entry.1 = damage;
                    entry.2 = partial;
                }
                None => w.fence_objects.push((t, damage, partial)),
            }
            w.edits
                .push(SquareEdit::SetObjectDamage { target: t, damage });
        }
        if damage <= 0 {
            self.sp.thump.target.set(None);
            if b_breakable || b_bendable {
                let broken = rd
                    .world
                    .broken_fences
                    .as_ref()
                    .ok_or("IsoObject.Thump: BrokenFences not loaded")?;
                let dropped = rd
                    .world
                    .dropped_items
                    .as_deref()
                    .ok_or("IsoObject.Thump: item scripts not loaded for fence drops")?;
                let mut overlay = OverlaySquares::new(rd.squares);
                if let Some(osq) = overlay.get_grid_square_mut(t.x, t.y, t.z) {
                    if let Some(oo) = osq.objects.get_mut(t.index) {
                        oo.damage = damage;
                    }
                }
                let mut ctx = FenceContext {
                    sm: &rd.world.sprites,
                    alias: &rd.world.alias,
                    dropped_items: dropped,
                    game_sounds: rd.world.game_sounds.as_ref(),
                    server: false,
                    rand: &mut world.rand,
                    log: None,
                };
                if b_bendable
                    && thump_data
                        .as_ref()
                        .and_then(|d| d.direction_to_bend)
                        .is_some()
                {
                    let bent = rd
                        .world
                        .bent_fences
                        .as_ref()
                        .ok_or("IsoObject.Thump: BentFences not loaded")?;
                    bent.bend_fence_opt(
                        &mut overlay,
                        t.x,
                        t.y,
                        t.z,
                        t.index,
                        thump_data.and_then(|d| d.direction_to_bend),
                        broken,
                        &mut ctx,
                    )?;
                } else {
                    let dir_break = if o.has_property(sm, F::collideN) {
                        if self.character.moving.y >= t.y as f32 {
                            IsoDirections::N
                        } else {
                            IsoDirections::S
                        }
                    } else if self.character.moving.x >= t.x as f32 {
                        IsoDirections::W
                    } else {
                        IsoDirections::E
                    };
                    broken.destroy_fence(
                        &mut overlay,
                        t.x,
                        t.y,
                        t.z,
                        t.index,
                        dir_break,
                        &mut ctx,
                    )?;
                }
                // Drop overlay damage entry so the replaced/bent object's fresh damage (100) is read next tick.
                rd.world
                    .thump
                    .borrow_mut()
                    .fence_objects
                    .retain(|f| f.0 != t);
                overlay.push_edits(&rd.world.thump);
                return Ok(());
            }
            return Err("IsoObject.Thump: destroying a non-fence IsoObject is not ported".into());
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
            rd.world.thump.borrow_mut().put(t, state);
        }
        let source = Some(rd.world.zombie_object_id);
        rd.world.thump.borrow_mut().sound(source, t, 20);
        // `setRenderEffect(Hit_Door, true)` -> a new effect: `Rand.Next(15.0F, 30.0F)`
        let _ = world.rand.next_float(15.0, 30.0);
        rd.world.thump.borrow_mut().shake(t);
        if state.health <= 0 {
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
            let sound = format!("{prefix}Break");
            self.note_sound(Some(&sound));
            play_sound_impl(rd.world.game_sounds.as_ref(), Some(&sound), &mut world.rand)?;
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
        let drop = |world: &mut ZombieWorld, name: &'static str| drop_item(world, rd, t, name);
        if materials.is_empty() {
            let planks = world.rand.next(2) + 1;
            for _ in 0..planks {
                drop(world, "Base.Plank")?;
            }
        } else {
            // IsoObject.addItemsFromProperties
            let has = |m: &str| materials.contains(&m);
            // `AddWorldInventoryItem(CreateItem(type), Rand.Next(0.0F, 0.5F), Rand.Next(0.0F, 0.5F), 0.0F)`
            let scattered = |world: &mut ZombieWorld, name: &'static str| {
                let id = create_item_draws(world, rd, name)?;
                let x = world.rand.next_float(0.0, 0.5);
                let y = world.rand.next_float(0.0, 0.5);
                world_item(world, rd, t, (name, id), (x, y));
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
        rd.world.crowd.count_near(m.x, m.y)
    }

    /// `ThumpState.lungeThroughDoor`: a player by the square on the door's other side, with nothing between, becomes the
    /// target.
    fn lunge_through_door(&mut self, rd: &SpRead, t: ThumpTarget, north: bool) -> bool {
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
            return false;
        }
        let north = door.1 > other.1;
        let far = if self.sp.current == Some(door) {
            other
        } else if self.sp.current == Some(other) {
            door
        } else {
            return false;
        };
        // findPlayer's block around the far square (the two branches of the original use the same shapes)
        let (x1, x2, y1, y2) = match (far == other, north) {
            (true, true) => (far.0 - 1, far.0 + 1, far.1 - 1, far.1),
            (true, false) => (far.0 - 1, far.0, far.1 - 1, far.1 + 1),
            (false, true) => (far.0 - 1, far.0 + 1, far.1, far.1 + 1),
            (false, false) => (far.0, far.0 + 1, far.1 - 1, far.1 + 1),
        };
        let p = &rd.world.player;
        let at = (
            pz_math::fastfloor(p.x),
            pz_math::fastfloor(p.y),
            pz_math::fastfloor(p.z),
        );
        if !(x1..=x2).contains(&at.0)
            || !(y1..=y2).contains(&at.1)
            || at.2 != far.2
            || line_clear_collide(
                &rd.world.alias,
                &super::iso_zombie_sp::Sq(rd.squares),
                far.0,
                far.1,
                far.2,
                at.0,
                at.1,
                at.2,
                false,
            )
        {
            return false;
        }
        self.sp.target = true;
        self.sp.vector_to_target.x = p.x;
        self.sp.vector_to_target.y = p.y;
        self.sp.vector_to_target.x -= self.character.moving.x;
        self.sp.vector_to_target.y -= self.character.moving.y;
        self.time_since_seen_flesh = 0.0;
        self.sp.thump.target.set(None);
        true
    }

    fn validate_smash_attachments(&self, rd: &SpRead, t: ThumpTarget) -> Result<(), String> {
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
        self.sp
            .notes
            .push(crate::zombie::audio::zombie_sounds::ZombieCue::World(
                "SmashWindow".into(),
                (t.x, t.y, t.z),
            ));
        play_sound_impl(
            rd.world.game_sounds.as_ref(),
            Some("SmashWindow"),
            &mut world.rand,
        )?;
        state.destroyed = true;
        self.validate_smash_attachments(rd, t)?;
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
        let Some(at) =
            cur_sq.test_collide_special_objects(&rd.world.sprites, &rd.world.alias, next, &g)
        else {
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
    fn live_thump_batch_persists_damage_and_rejects_stale_square() -> Result<(), String> {
        use crate::zombie::iso::iso_object::{IsoDoor, IsoWindow};
        struct Grid(IsoGridSquare);
        impl GetSquare for Grid {
            fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
                ((x, y, z) == (self.0.x, self.0.y, self.0.z)).then_some(&self.0)
            }
        }
        impl SquaresMut for Grid {
            fn get_grid_square_mut(
                &mut self,
                x: i32,
                y: i32,
                z: i32,
            ) -> Option<&mut IsoGridSquare> {
                ((x, y, z) == (self.0.x, self.0.y, self.0.z)).then_some(&mut self.0)
            }
        }
        let mut sm = IsoSpriteManager::new();
        let floor = sm.add_sprite_with_id("floor_fixture", 1001);
        sm.sprite_mut(floor).properties.set(F::solidfloor);
        let door = sm.add_sprite_with_id("door_fixture", 1002);
        let window = sm.add_sprite_with_id("window_fixture", 1003);
        let smashed = sm.add_sprite_with_id("smashed_fixture", 1004);
        let barricade = sm.add_sprite_with_id("carpentry_01_9", 1005);
        let glass = sm.add_sprite_with_id("brokenglass_1_0", 1006);
        let alias = TilePropertyAliasMap::default();
        let mut sq = IsoGridSquare::new(2, 3, 0);
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(floor)));
        sq.objects.push(IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor {
                closed_sprite: Some(door),
                ..Default::default()
            }),
            Some(door),
        ));
        sq.objects.push(IsoObject::new(
            ObjectKind::IsoBarricade(IsoBarricade {
                direction: IsoDirections::N,
                plank_health: [10, 0, 0, 0],
                metal_health: 0,
                metal_bar_health: 0,
            }),
            Some(barricade),
        ));
        sq.objects.push(IsoObject::new(
            ObjectKind::IsoWindow(IsoWindow {
                closed_sprite: Some(window),
                smashed_sprite: Some(smashed),
                ..Default::default()
            }),
            Some(window),
        ));
        sq.recalc_properties(&sm);
        let mut grid = Grid(sq);
        let target = |index| ThumpTarget {
            x: 2,
            y: 3,
            z: 0,
            index,
        };
        let mut thump = ThumpWorld::default();
        thump.enable_live_scene_bridge();
        thump.put(
            target(1),
            ThumpedObject {
                health: 497,
                max_health: 500,
                destroyed: false,
                open: false,
            },
        );
        thump.put(
            target(3),
            ThumpedObject {
                health: 0,
                max_health: 50,
                destroyed: true,
                open: false,
            },
        );
        thump.barricades.push((
            target(2),
            IsoBarricade {
                direction: IsoDirections::N,
                plank_health: [0; 4],
                metal_health: 0,
                metal_bar_health: 0,
            },
        ));
        thump.edits.push(SquareEdit::AddBrokenGlass {
            x: 2,
            y: 3,
            z: 0,
            variant: 0,
        });
        let batch = thump.take_live_mutations(&grid, &sm, &alias)?;
        assert!(!batch.is_empty());
        assert!(thump.take_live_mutations(&grid, &sm, &alias)?.is_empty());
        assert_eq!(batch.rebase_target(target(2)), None);
        assert_eq!(batch.rebase_target(target(3)), Some(target(2)));
        let mut stale = Grid(grid.0.clone());
        let ObjectKind::IsoDoor(d) = &mut stale.0.objects[1].kind else {
            unreachable!()
        };
        d.locked = true;
        let before = stale.0.clone();
        assert!(batch.apply(&mut stale, &sm, &alias).is_err());
        assert_eq!(stale.0, before);

        batch.apply(&mut grid, &sm, &alias)?;
        assert_eq!(grid.0.objects.len(), 4);
        assert!(matches!(
            &grid.0.objects[1].save.as_ref().unwrap().class,
            ClassSave::Door {
                health: 497,
                max_health: 500,
                ..
            }
        ));
        assert!(
            matches!(&grid.0.objects[2].kind,ObjectKind::IsoWindow(w) if w.smashed && w.health==0)
        );
        assert_eq!(grid.0.objects[2].sprite, Some(smashed));
        assert!(matches!(grid.0.objects[3].kind, ObjectKind::IsoBrokenGlass));
        assert_eq!(grid.0.objects[3].sprite, Some(glass));
        let before = grid.0.clone();
        assert!(batch.apply(&mut grid, &sm, &alias).is_err());
        assert_eq!(grid.0, before);
        Ok(())
    }

    #[test]
    fn metal_barricades_damage_in_java_precedence_order() {
        let mut b = IsoBarricade {
            direction: IsoDirections::N,
            plank_health: [0, 0, 0, 100],
            metal_health: 2510,
            metal_bar_health: 1500,
        };
        assert!(!barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, true), (4, 2510.0 / 5000.0));
        // Crossing 2500 does not trigger chooseSprite() in Java IsoBarricade.Damage.
        assert!(!barricade_apply_damage(&mut b, 20.0));
        assert_eq!(b.metal_health, 2490);
        assert_eq!(b.metal_bar_health, 1500);
        assert_eq!(b.plank_health[3], 100);
        // Exhausting metal_health triggers chooseSprite() and clamps to 0.
        assert!(barricade_apply_damage(&mut b, 2500.0));
        assert_eq!(b.metal_health, 0);
        assert_eq!(barricade_feedback(&b, false), (4, 0.5));
        // Next damage hits metal_bar_health before planks.
        assert!(!barricade_apply_damage(&mut b, 500.0));
        assert_eq!(b.metal_bar_health, 1000);
        assert!(barricade_apply_damage(&mut b, 1000.0));
        assert_eq!(b.metal_bar_health, 0);
        assert!(!barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, true), (8, 0.1));
        assert!(barricade_apply_damage(&mut b, 100.0));
        assert!(barricade_destroyed(&b));
        assert_eq!(barricade_feedback(&b, true), (1, 0.0));
    }
}
