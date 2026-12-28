//! zombie.iso.BrokenFences: which fence sprites break into which, their debris, adjacent damage cascade,
//! and dropped items. `media/lua/server/Items/BrokenFences.lua` hands its tables to `addBrokenTiles` and
//! `addDebrisTiles`.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::iso_directions::IsoDirections;
use super::iso_grid_square::IsoGridSquare;
use super::iso_object::{IsoObject, ObjectKind};
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use super::sprite_details::iso_flag_type::IsoFlagType;
use super::tile_overlays::npe;
use crate::java::{self, Random};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{cast_table, TableRef, Throwable, R};
use crate::zombie::characters::iso_zombie_sp::play_sound_impl;
use crate::zombie::characters::iso_zombie_thump::{recalc_all_with_neighbours, SquaresMut};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::game_sounds::GameSounds;

/// One world inventory item dropped on a square by `BrokenFences.addItems`.
#[derive(Clone, Debug, PartialEq)]
pub struct DroppedFenceItem {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub item_type: String,
    pub item_id: i32,
    pub xoff: f32,
    pub yoff: f32,
    pub world_z_rotation: f32,
}

/// Observable side effects emitted by `BrokenFences` / `BentFences` operations (sounds and dropped items).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FenceEventLog {
    pub sounds: Vec<(i32, i32, i32, String)>,
    pub dropped: Vec<DroppedFenceItem>,
}

/// World references and RNG needed by `BrokenFences` and `BentFences` mutators.
pub struct FenceContext<'a> {
    pub sm: &'a IsoSpriteManager,
    pub alias: &'a TilePropertyAliasMap,
    /// `(full_item_type, model_index_count)` for every item `BrokenFences.addItems` may create.
    pub dropped_items: &'a [(String, Option<i32>)],
    /// Present only when a real `SoundManager` (not `DummySoundManager` / dedicated server) plays clips.
    pub game_sounds: Option<&'a Rc<GameSounds>>,
    pub server: bool,
    pub rand: &'a mut RandAbstract<Random>,
    pub log: Option<&'a mut FenceEventLog>,
}

impl FenceContext<'_> {
    pub(crate) fn record_sound(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        sound_name: &str,
    ) -> Result<(), String> {
        if let Some(log) = self.log.as_deref_mut() {
            log.sounds.push((x, y, z, sound_name.to_string()));
        }
        if !self.server {
            if let Some(gs) = self.game_sounds {
                play_sound_impl(Some(gs), Some(sound_name), self.rand)?;
            }
        }
        Ok(())
    }

    pub(crate) fn spawn_world_item(
        &mut self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        item_type: &str,
    ) -> Result<(), String> {
        // InventoryItemFactory.CreateItem(itemType) -> Item.InstanceItem:
        // OutfitRNG.setSeed(Rand.Next(Integer.MAX_VALUE)), optional modelIndex draw, then id draw.
        let (_, models) = self
            .dropped_items
            .iter()
            .find(|(name, _)| name == item_type)
            .ok_or_else(|| format!("BrokenFences.addItems: no item script {item_type}"))?;
        let _ = self.rand.next(i32::MAX);
        if let Some(n) = models {
            let _ = self.rand.next(*n);
        }
        let item_id = self.rand.next(2_146_250_223) + 1_233_423;
        // Arguments to AddWorldInventoryItem(item, Rand.Next(0.0F, 0.5F), Rand.Next(0.0F, 0.5F), 0.0F)
        let mut xoff = self.rand.next_float(0.0, 0.5);
        let mut yoff = self.rand.next_float(0.0, 0.5);
        // new IsoWorldInventoryObject(item, square, xoff, yoff, 0.0F)
        let world_z_rotation = self.rand.next_range(0, 360) as f32;
        if xoff == 0.0 {
            xoff = self.rand.next(1000) as f32 / 1000.0;
        }
        if yoff == 0.0 {
            yoff = self.rand.next(1000) as f32 / 1000.0;
        }
        if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
            let mut world_obj = IsoObject::new(ObjectKind::IsoWorldInventoryObject, None);
            world_obj.outline_on_mouseover = true;
            sq.objects.push(world_obj);
        }
        if let Some(log) = self.log.as_deref_mut() {
            log.dropped.push(DroppedFenceItem {
                x,
                y,
                z,
                item_type: item_type.to_string(),
                item_id,
                xoff,
                yoff,
                world_z_rotation,
            });
        }
        Ok(())
    }
}

/// zombie.iso.BrokenFences.Tile (shared between the maps, so a later addDebrisTiles shows through all of them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    pub self_: Option<Vec<String>>,
    pub left: Option<Vec<String>>,
    pub right: Option<Vec<String>>,
    pub debris_n: Option<Vec<String>>,
    pub debris_s: Option<Vec<String>>,
    pub debris_w: Option<Vec<String>>,
    pub debris_e: Option<Vec<String>>,
}

/// zombie.iso.BrokenFences (one instance: BrokenFences.getInstance()).
#[derive(Clone, Debug, Default)]
pub struct BrokenFences {
    /// THashMaps in the original: their order is not observable through the class.
    pub unbroken_map: HashMap<String, Rc<RefCell<Tile>>>,
    pub broken_left_map: HashMap<String, Rc<RefCell<Tile>>>,
    pub broken_right_map: HashMap<String, Rc<RefCell<Tile>>>,
    pub all_map: HashMap<String, Rc<RefCell<Tile>>>,
}

/// zombie.iso.BrokenFences.tableToTiles(KahluaTableImpl): the values as strings; null for a missing table and
/// also for an empty one (the list is made on the first value).
fn table_to_tiles(tiles: Option<TableRef>) -> Option<Vec<String>> {
    let tiles = tiles?;
    let mut result: Option<Vec<String>> = None;
    for (_, v) in KahluaTableImpl::iterate_snapshot(&tiles) {
        result.get_or_insert_with(Vec::new).push(v.java_to_string());
    }
    result
}

/// zombie.iso.BrokenFences.tableToTiles(KahluaTable, String)
fn table_to_tiles_at(table: &TableRef, key: &str) -> R<Option<Vec<String>>> {
    Ok(table_to_tiles(KahluaTableImpl::rawget_table(table, key)?))
}

/// Helper: insert a tile object on a square with `placeWallAndDoorCheck` and `RecalcAllWithNeighbours(true)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_tile_object_at(
    squares: &mut dyn SquaresMut,
    x: i32,
    y: i32,
    z: i32,
    obj: IsoObject,
    index: i32,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> usize {
    let inserted_at = if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
        let idx = sq.place_wall_and_door_check(sm, &obj, index);
        let pos = if idx != -1 && idx >= 0 && (idx as usize) <= sq.objects.len() {
            let p = idx as usize;
            sq.objects.insert(p, obj);
            p
        } else {
            let p = sq.objects.len();
            sq.objects.push(obj);
            p
        };
        sq.properties_dirty = true;
        pos
    } else {
        0
    };
    recalc_all_with_neighbours(squares, (x, y, z), sm, alias);
    inserted_at
}

impl BrokenFences {
    /// zombie.iso.BrokenFences.addBrokenTiles: every key but VERSION is an unbroken sprite with its `self`, `left`
    /// and `right` broken sprites; the broken ones map back to the same Tile. Then allMap takes all three maps.
    pub fn add_broken_tiles(&mut self, tiles: &TableRef) -> R<()> {
        for (key, value) in KahluaTableImpl::iterate_snapshot(tiles) {
            let key = key.java_to_string();
            if java::equals_ignore_case("VERSION", &key) {
                continue;
            }
            let value = cast_table(&value)?.ok_or_else(npe)?;
            let tile = Rc::new(RefCell::new(Tile {
                self_: table_to_tiles_at(&value, "self")?,
                left: table_to_tiles_at(&value, "left")?,
                right: table_to_tiles_at(&value, "right")?,
                ..Tile::default()
            }));
            self.unbroken_map.insert(key.clone(), tile.clone());
            for s in tile.borrow().left.iter().flatten() {
                self.broken_left_map.insert(s.clone(), tile.clone());
            }
            for s in tile.borrow().right.iter().flatten() {
                self.broken_right_map.insert(s.clone(), tile.clone());
            }
        }
        for map in [
            &self.unbroken_map,
            &self.broken_left_map,
            &self.broken_right_map,
        ] {
            for (k, v) in map {
                self.all_map.insert(k.clone(), v.clone());
            }
        }
        Ok(())
    }

    /// zombie.iso.BrokenFences.onTileDefinitionsLoaded: the unbroken sprites (added when the sprite manager does not know
    /// the name) without a `ThumpSound` property. Returns the DebugType.Sound errors, by name (the original's THashMap
    /// order is not modelled).
    pub fn on_tile_definitions_loaded(
        &self,
        sprites: &mut IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Vec<String> {
        let mut keys: Vec<&String> = self.unbroken_map.keys().collect();
        keys.sort();
        let mut log = Vec::new();
        for key in keys {
            let sprite = sprites.get_sprite(key);
            if sprites
                .sprite(sprite)
                .properties
                .get(alias, "ThumpSound")
                .is_none()
            {
                log.push(format!("Missing ThumpSound for breakable object {key}"));
            }
        }
        log
    }

    /// zombie.iso.BrokenFences.addDebrisTiles: every key but VERSION must already be an unbroken sprite
    /// (IllegalArgumentException otherwise); its `north`/`south`/`west`/`east` debris lists are set.
    pub fn add_debris_tiles(&mut self, tiles: &TableRef) -> R<()> {
        for (key, value) in KahluaTableImpl::iterate_snapshot(tiles) {
            let key = key.java_to_string();
            if java::equals_ignore_case("VERSION", &key) {
                continue;
            }
            let value = cast_table(&value)?.ok_or_else(npe)?;
            let tile = self
                .unbroken_map
                .get(&key)
                .cloned()
                .ok_or_else(|| Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: Some("addDebrisTiles() with unknown tile".into()),
                })?;
            let mut tile = tile.borrow_mut();
            tile.debris_n = table_to_tiles_at(&value, "north")?;
            tile.debris_s = table_to_tiles_at(&value, "south")?;
            tile.debris_w = table_to_tiles_at(&value, "west")?;
            tile.debris_e = table_to_tiles_at(&value, "east")?;
        }
        Ok(())
    }

    /// zombie.iso.BrokenFences.Reset
    pub fn reset(&mut self) {
        self.unbroken_map.clear();
        self.broken_left_map.clear();
        self.broken_right_map.clear();
        self.all_map.clear();
    }

    /// zombie.iso.BrokenFences.isBreakableSprite
    pub fn is_breakable_sprite(&self, sprite: &str) -> bool {
        self.all_map.contains_key(sprite)
    }

    /// zombie.iso.BrokenFences.isUnbroken
    pub fn is_unbroken(&self, obj: &IsoObject, sm: &IsoSpriteManager) -> bool {
        obj.sprite
            .and_then(|s| sm.sprite(s).name.as_deref())
            .is_some_and(|n| self.unbroken_map.contains_key(n))
    }

    /// zombie.iso.BrokenFences.isBrokenLeft
    pub fn is_broken_left(&self, obj: &IsoObject, sm: &IsoSpriteManager) -> bool {
        obj.sprite
            .and_then(|s| sm.sprite(s).name.as_deref())
            .is_some_and(|n| self.broken_left_map.contains_key(n))
    }

    /// zombie.iso.BrokenFences.isBrokenRight
    pub fn is_broken_right(&self, obj: &IsoObject, sm: &IsoSpriteManager) -> bool {
        obj.sprite
            .and_then(|s| sm.sprite(s).name.as_deref())
            .is_some_and(|n| self.broken_right_map.contains_key(n))
    }

    /// zombie.iso.BrokenFences.isBreakableObject
    pub fn is_breakable_object(&self, obj: &IsoObject, sm: &IsoSpriteManager) -> bool {
        obj.sprite
            .and_then(|s| sm.sprite(s).name.as_deref())
            .is_some_and(|n| self.all_map.contains_key(n))
    }

    /// zombie.iso.BrokenFences.isNW
    pub fn is_nw(&self, obj: &IsoObject, sm: &IsoSpriteManager) -> bool {
        obj.has_property(sm, IsoFlagType::collideN) && obj.has_property(sm, IsoFlagType::collideW)
    }

    /// zombie.iso.BrokenFences.getBreakableObject
    pub fn get_breakable_object(
        &self,
        sq: &IsoGridSquare,
        north: bool,
        sm: &IsoSpriteManager,
    ) -> Option<usize> {
        sq.objects.iter().position(|obj| {
            self.is_breakable_object(obj, sm)
                && ((north && obj.has_property(sm, IsoFlagType::collideN))
                    || (!north && obj.has_property(sm, IsoFlagType::collideW)))
        })
    }

    /// zombie.iso.BrokenFences.Tile.pickRandom (`PZArrayUtil.pickRandom`)
    fn pick_random(
        choices: Option<&Vec<String>>,
        rand: &mut RandAbstract<Random>,
    ) -> Option<String> {
        let list = choices?;
        if list.is_empty() {
            return None;
        }
        let idx = rand.next(list.len() as i32) as usize;
        list.get(idx).cloned()
    }

    /// zombie.iso.BrokenFences.setDestroyed
    pub fn set_destroyed(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        ctx: &mut FenceContext<'_>,
    ) {
        if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
            if let Some(obj) = sq.objects.get_mut(obj_idx) {
                obj.attached_anim_sprite = None;
            }
        }
        self.update_sprite(squares, x, y, z, obj_idx, true, true, ctx);
    }

    /// zombie.iso.BrokenFences.setDamagedLeft
    pub fn set_damaged_left(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        ctx: &mut FenceContext<'_>,
    ) {
        self.update_sprite(squares, x, y, z, obj_idx, true, false, ctx);
    }

    /// zombie.iso.BrokenFences.setDamagedRight
    pub fn set_damaged_right(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        ctx: &mut FenceContext<'_>,
    ) {
        self.update_sprite(squares, x, y, z, obj_idx, false, true, ctx);
    }

    /// zombie.iso.BrokenFences.updateSprite
    #[allow(clippy::too_many_arguments)]
    pub fn update_sprite(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        broken_left: bool,
        broken_right: bool,
        ctx: &mut FenceContext<'_>,
    ) {
        let sprite_name = {
            let Some(sq) = squares.get_grid_square(x, y, z) else {
                return;
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return;
            };
            if !self.is_breakable_object(obj, ctx.sm) {
                return;
            }
            let Some(name) = obj.sprite.and_then(|s| ctx.sm.sprite(s).name.as_deref()) else {
                return;
            };
            let Some(tile_rc) = self.all_map.get(name) else {
                return;
            };
            let tile = tile_rc.borrow();
            if broken_left && broken_right {
                Self::pick_random(tile.self_.as_ref(), ctx.rand)
            } else if broken_left {
                Self::pick_random(tile.left.as_ref(), ctx.rand)
            } else if broken_right {
                Self::pick_random(tile.right.as_ref(), ctx.rand)
            } else {
                None
            }
        };
        if let Some(sn) = sprite_name {
            if let Some(&new_spr) = ctx.sm.named_map.get(&sn) {
                if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
                    if let Some(obj) = sq.objects.get_mut(obj_idx) {
                        obj.sprite = Some(new_spr);
                    }
                    sq.properties_dirty = true;
                }
                recalc_all_with_neighbours(squares, (x, y, z), ctx.sm, ctx.alias);
            }
        }
    }

    /// zombie.iso.BrokenFences.addItems
    pub fn add_items(
        &self,
        obj: &IsoObject,
        squares: &mut dyn SquaresMut,
        tx: i32,
        ty: i32,
        tz: i32,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let Some(spr) = obj.sprite else {
            return Ok(());
        };
        let props = &ctx.sm.sprite(spr).properties;
        let m1 = props.get(ctx.alias, "Material");
        let m2 = props.get(ctx.alias, "Material2");
        let m3 = props.get(ctx.alias, "Material3");
        let has_mat = |name: &str| m1 == Some(name) || m2 == Some(name) || m3 == Some(name);
        if has_mat("Wood") {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.UnusableWood")?;
            if ctx.rand.next_bool(5) {
                ctx.spawn_world_item(squares, tx, ty, tz, "Base.UnusableWood")?;
            }
        }
        if has_mat("MetalBars") && ctx.rand.next_bool(2) {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.MetalBar")?;
        }
        if has_mat("MetalWire") && ctx.rand.next_bool(3) {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.Wire")?;
        }
        if has_mat("MetalPlates") && ctx.rand.next_bool(2) {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.SheetMetal")?;
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.NutsBolts")?;
        }
        if has_mat("MetalScrap") && ctx.rand.next_bool(2) {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.SteelChunk")?;
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.SteelPiece")?;
        }
        if has_mat("Nails") && ctx.rand.next_bool(2) {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.Nails")?;
        }
        if has_mat("Screws") && ctx.rand.next_bool(2) {
            ctx.spawn_world_item(squares, tx, ty, tz, "Base.Screws")?;
        }
        Ok(())
    }

    /// zombie.iso.BrokenFences.addDebrisObject: returns the updated object index of the broken fence on `(x, y, z)`.
    #[allow(clippy::too_many_arguments)]
    fn add_debris_object(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        dir: IsoDirections,
        ctx: &mut FenceContext<'_>,
    ) -> Result<usize, String> {
        let info = {
            let Some(sq) = squares.get_grid_square(x, y, z) else {
                return Ok(obj_idx);
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return Ok(obj_idx);
            };
            if !self.is_breakable_object(obj, ctx.sm) {
                return Ok(obj_idx);
            }
            let Some(name) = obj.sprite.and_then(|s| ctx.sm.sprite(s).name.as_deref()) else {
                return Ok(obj_idx);
            };
            let Some(tile_rc) = self.all_map.get(name) else {
                return Ok(obj_idx);
            };
            let tile = tile_rc.borrow();
            let (sprite_name, (dx, dy)) = match dir {
                IsoDirections::N => (Self::pick_random(tile.debris_n.as_ref(), ctx.rand), (0, -1)),
                IsoDirections::S => (Self::pick_random(tile.debris_s.as_ref(), ctx.rand), (0, 0)),
                IsoDirections::W => (Self::pick_random(tile.debris_w.as_ref(), ctx.rand), (-1, 0)),
                IsoDirections::E => (Self::pick_random(tile.debris_e.as_ref(), ctx.rand), (0, 0)),
                _ => {
                    return Err("java.lang.IllegalArgumentException: invalid direction".to_string());
                }
            };
            (sprite_name, (x + dx, y + dy, z), obj.clone())
        };
        let (Some(sprite_name), (tx, ty, tz), orig_obj) = info else {
            return Ok(obj_idx);
        };
        let has_floor = squares
            .get_grid_square(tx, ty, tz)
            .is_some_and(|s| s.treat_as_solid_floor(ctx.alias));
        if !has_floor {
            return Ok(obj_idx);
        }
        let new_spr = ctx.sm.named_map.get(&sprite_name).copied();
        let mut debris = IsoObject::new(ObjectKind::IsoObject, new_spr);
        debris.tile = Some(sprite_name);
        let same_sq = tx == x && ty == y && tz == z;
        let insert_idx = if same_sq { obj_idx as i32 } else { -1 };
        let placed_at =
            add_tile_object_at(squares, tx, ty, tz, debris, insert_idx, ctx.sm, ctx.alias);
        let new_obj_idx = if same_sq && placed_at <= obj_idx {
            obj_idx + 1
        } else {
            obj_idx
        };
        self.add_items(&orig_obj, squares, tx, ty, tz, ctx)?;
        Ok(new_obj_idx)
    }

    /// zombie.iso.BrokenFences.damageAdjacent
    #[allow(clippy::too_many_arguments)]
    fn damage_adjacent(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        dir_adjacent: IsoDirections,
        dir_break: IsoDirections,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let ax = x + dir_adjacent.dx();
        let ay = y + dir_adjacent.dy();
        let north = matches!(dir_adjacent, IsoDirections::W | IsoDirections::E);
        let adj_info = {
            let Some(adj) = squares.get_grid_square(ax, ay, z) else {
                return Ok(());
            };
            let Some(idx) = self.get_breakable_object(adj, north, ctx.sm) else {
                return Ok(());
            };
            let obj = &adj.objects[idx];
            (
                idx,
                self.is_nw(obj, ctx.sm),
                self.is_broken_left(obj, ctx.sm),
                self.is_broken_right(obj, ctx.sm),
            )
        };
        let (idx, is_nw, broken_left, broken_right) = adj_info;
        let break_left = matches!(dir_adjacent, IsoDirections::N | IsoDirections::E);
        let break_right = matches!(dir_adjacent, IsoDirections::S | IsoDirections::W);
        if is_nw && matches!(dir_adjacent, IsoDirections::S | IsoDirections::E) {
            return Ok(());
        }
        if (break_left && broken_right) || (break_right && broken_left) {
            self.destroy_fence(squares, ax, ay, z, idx, dir_break, ctx)?;
        } else {
            self.update_sprite(squares, ax, ay, z, idx, break_left, break_right, ctx);
        }
        Ok(())
    }

    /// zombie.iso.BrokenFences.destroyFence
    #[allow(clippy::too_many_arguments)]
    pub fn destroy_fence(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        dir: IsoDirections,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let (north, west, sound_name, is_thumpable) = {
            let Some(sq) = squares.get_grid_square(x, y, z) else {
                return Ok(());
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return Ok(());
            };
            if !self.is_breakable_object(obj, ctx.sm) {
                return Ok(());
            }
            let mut sound_name = if let ObjectKind::IsoThumpable(th) = &obj.kind {
                th.get_break_sound_str(obj.sprite, ctx.sm, ctx.alias)
                    .to_string()
            } else {
                "BreakObject".to_string()
            };
            let thump_sound = obj
                .sprite
                .and_then(|s| ctx.sm.sprite(s).properties.get(ctx.alias, "ThumpSound"));
            if thump_sound == Some("ZombieThumpWood") {
                sound_name = "ZombieThumpWoodCollapse".to_string();
            }
            (
                obj.has_property(ctx.sm, IsoFlagType::collideN),
                obj.has_property(ctx.sm, IsoFlagType::collideW),
                sound_name,
                matches!(obj.kind, ObjectKind::IsoThumpable(_)),
            )
        };
        ctx.record_sound(x, y, z, &sound_name)?;
        let obj_idx = if is_thumpable {
            let spr = squares
                .get_grid_square(x, y, z)
                .and_then(|sq| sq.objects.get(obj_idx))
                .and_then(|o| o.sprite);
            if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
                sq.objects.remove(obj_idx);
                sq.properties_dirty = true;
            }
            recalc_all_with_neighbours(squares, (x, y, z), ctx.sm, ctx.alias);
            let obj_new = IsoObject::new(ObjectKind::IsoObject, spr);
            add_tile_object_at(squares, x, y, z, obj_new, obj_idx as i32, ctx.sm, ctx.alias)
        } else {
            obj_idx
        };
        let obj_idx = self.add_debris_object(squares, x, y, z, obj_idx, dir, ctx)?;
        self.set_destroyed(squares, x, y, z, obj_idx, ctx);
        if north && west {
            self.damage_adjacent(squares, x, y, z, IsoDirections::S, dir, ctx)?;
            self.damage_adjacent(squares, x, y, z, IsoDirections::E, dir, ctx)?;
        } else if north {
            self.damage_adjacent(squares, x, y, z, IsoDirections::W, dir, ctx)?;
            self.damage_adjacent(squares, x, y, z, IsoDirections::E, dir, ctx)?;
        } else if west {
            self.damage_adjacent(squares, x, y, z, IsoDirections::N, dir, ctx)?;
            self.damage_adjacent(squares, x, y, z, IsoDirections::S, dir, ctx)?;
        }
        if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
            sq.properties_dirty = true;
        }
        recalc_all_with_neighbours(squares, (x, y, z), ctx.sm, ctx.alias);
        Ok(())
    }
}
