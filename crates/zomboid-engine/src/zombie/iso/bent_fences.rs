//! zombie.iso.BentFences: the stages a fence bends through under zombie thumping, its collapsed sprites,
//! smashing, resetting and debris. `media/lua/server/Items/BentFences.lua` hands its table to `addFenceTiles`.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::broken_fences::{add_tile_object_at, BrokenFences, FenceContext};
use super::iso_directions::{IsoDirections, VALUES};
use super::iso_grid_square::{GetSquare, IsoGridSquare};
use super::iso_object::{IsoObject, ObjectKind};
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use super::sprite_details::iso_flag_type::IsoFlagType as F;
use super::tile_overlays::npe;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{cast_table, TableRef, Throwable, R};
use crate::zombie::characters::iso_zombie_thump::{recalc_all_with_neighbours, SquaresMut};
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;

/// Sandbox lore knobs read by `BentFences` (`FenceThumpersRequired`, `FenceDamageMultiplier`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BentFenceConfig {
    pub fence_thumpers_required: i32,
    pub fence_damage_multiplier: f32,
}

impl Default for BentFenceConfig {
    fn default() -> Self {
        BentFenceConfig {
            fence_thumpers_required: 50,
            fence_damage_multiplier: 1.0,
        }
    }
}

/// zombie.iso.BentFences.ThumpData
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumpData {
    pub total_thumpers: i32,
    pub bend_stage: i32,
    pub direction_to_bend: Option<IsoDirections>,
    pub direction_bent: Option<IsoDirections>,
    pub health: i32,
    pub stages: i32,
    pub thumpers_to_damage: i32,
    pub damage_modifier: f32,
    pub damage_multiplier: f32,
}

impl Default for ThumpData {
    fn default() -> Self {
        ThumpData {
            total_thumpers: 0,
            bend_stage: 0,
            direction_to_bend: None,
            direction_bent: None,
            health: 100,
            stages: 0,
            thumpers_to_damage: 100,
            damage_modifier: 0.1,
            damage_multiplier: 1.0,
        }
    }
}

/// zombie.iso.BentFences.Entry
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub dir: IsoDirections,
    pub health: i32,
    /// HashMap<Integer, ArrayList<String>>: read by stage number only.
    pub stages: HashMap<i32, Vec<String>>,
    pub collapsed: Vec<String>,
    pub debris: Vec<String>,
    pub length: i32,
    pub collapsed_offset: i32,
    pub collapsed_size_x: i32,
    pub collapsed_size_y: i32,
    pub do_smash: bool,
}

/// zombie.iso.BentFences (one instance: BentFences.getInstance()).
#[derive(Clone, Debug, Default)]
pub struct BentFences {
    pub entries: Vec<Rc<Entry>>,
    /// HashSets/HashMap in the original: their order is not observable through the class.
    pub collapsed_tiles: HashSet<String>,
    pub debris_tiles: HashSet<String>,
    pub fence_map: HashMap<String, Vec<Rc<Entry>>>,
}

/// zombie.iso.BentFences.tableToTiles(KahluaTable, String): the values of `table[key]` as strings, empty for a
/// missing table.
fn table_to_tiles(table: &TableRef, key: &str) -> R<Vec<String>> {
    let mut result = Vec::new();
    if let Some(tiles) = KahluaTableImpl::rawget_table(table, key)? {
        for (_, v) in KahluaTableImpl::iterate_snapshot(&tiles) {
            result.push(v.java_to_string());
        }
    }
    Ok(result)
}

/// `IsoDirections.valueOf(name)`
fn iso_directions_value_of(name: Option<&str>) -> R<IsoDirections> {
    let name = name.ok_or_else(|| Throwable::npe("Name is null"))?;
    VALUES
        .iter()
        .copied()
        .find(|d| d.name() == name)
        .ok_or_else(|| Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some(format!("No enum constant zombie.iso.IsoDirections.{name}")),
        })
}

impl BentFences {
    /// zombie.iso.BentFences.addFenceTiles: one entry per value (`dir`, `health` (100 when absent),
    /// `collapsedOffset`, `collapsedSizeX/Y`, `doSmash`, `stages = { { stage, tiles } }`, `collapsed`, `debris`).
    /// An entry without stages, or whose collapsed list does not hold sizeX * sizeY sprites, is dropped before its
    /// debris is read; one whose stages turn out empty is dropped after. A kept entry is listed under every sprite
    /// of stages 0 .. count-1. `version` is not read.
    pub fn add_fence_tiles(&mut self, _version: i32, tiles: &TableRef) -> R<()> {
        for (_, value) in KahluaTableImpl::iterate_snapshot(tiles) {
            let value = cast_table(&value)?.ok_or_else(npe)?;
            let dir =
                iso_directions_value_of(KahluaTableImpl::rawget_str(&value, "dir")?.as_deref())?;
            let health = match KahluaTableImpl::rawget_int_of(&value, "health")? {
                -1 => 100,
                h => h,
            };
            let mut entry = Entry {
                dir,
                health,
                stages: HashMap::new(),
                collapsed: Vec::new(),
                debris: Vec::new(),
                length: -1,
                collapsed_offset: KahluaTableImpl::rawget_int_of(&value, "collapsedOffset")?,
                collapsed_size_x: KahluaTableImpl::rawget_int_of(&value, "collapsedSizeX")?,
                collapsed_size_y: KahluaTableImpl::rawget_int_of(&value, "collapsedSizeY")?,
                do_smash: KahluaTableImpl::rawget_bool(&value, "doSmash")?,
            };
            let stage_table = KahluaTableImpl::rawget_table(&value, "stages")?;
            let collapsed_table = KahluaTableImpl::rawget_table(&value, "collapsed")?;
            let debris_table = KahluaTableImpl::rawget_table(&value, "debris")?;
            let Some(stage_table) = stage_table else {
                continue;
            };
            for (_, next) in KahluaTableImpl::iterate_snapshot(&stage_table) {
                let next = cast_table(&next)?.ok_or_else(npe)?;
                let stage = KahluaTableImpl::rawget_int_of(&next, "stage")?;
                entry.stages.insert(stage, table_to_tiles(&next, "tiles")?);
            }
            if collapsed_table.is_some() {
                entry.collapsed.extend(table_to_tiles(&value, "collapsed")?);
                if entry.collapsed_size_x.wrapping_mul(entry.collapsed_size_y)
                    != entry.collapsed.len() as i32
                {
                    continue;
                }
                self.collapsed_tiles.extend(entry.collapsed.iter().cloned());
            }
            if debris_table.is_some() {
                entry.debris.extend(table_to_tiles(&value, "debris")?);
                self.debris_tiles.extend(entry.debris.iter().cloned());
            }
            if !entry.stages.is_empty() {
                entry.length = entry.stages.get(&0).ok_or_else(npe)?.len() as i32;
                let count = entry.stages.len() as i32;
                let entry = Rc::new(entry);
                self.entries.push(entry.clone());
                for i in 0..count {
                    for sprite_name in entry.stages.get(&i).ok_or_else(npe)? {
                        self.fence_map
                            .entry(sprite_name.clone())
                            .or_default()
                            .push(entry.clone());
                    }
                }
            }
        }
        Ok(())
    }

    /// zombie.iso.BentFences.Reset
    pub fn reset(&mut self) {
        self.entries.clear();
        self.fence_map.clear();
    }

    /// zombie.iso.BentFences.isEnabled
    pub fn is_enabled(config: BentFenceConfig) -> bool {
        config.fence_thumpers_required >= 1
    }
}

impl Entry {
    /// The signs of the collapsed rectangle for a direction
    pub fn rev(&self, dir: IsoDirections) -> (i32, i32) {
        (
            if dir == IsoDirections::W { -1 } else { 1 },
            if dir == IsoDirections::N { -1 } else { 1 },
        )
    }

    /// `offsetX`, `offsetY` of checkCanCollapse, collapse and removeCollapsedTiles
    pub fn collapse_corner(
        &self,
        (x, y): (i32, i32),
        dir: IsoDirections,
        index: i32,
    ) -> (i32, i32) {
        let off = self.collapsed_offset;
        if self.is_north() {
            (
                x + off - index,
                y + if dir == IsoDirections::N { -1 } else { 0 },
            )
        } else {
            (
                x + if dir == IsoDirections::W { -1 } else { 0 },
                y + off - index,
            )
        }
    }

    /// zombie.iso.BentFences.isWallBlockingObjectOnTile
    fn wall_blocks(&self, dir: IsoDirections, x: i32, y: i32, north: bool, west: bool) -> bool {
        match dir {
            IsoDirections::E => x != 0,
            IsoDirections::S => y != 0,
            IsoDirections::W if x + 1 == self.collapsed_size_x => !west,
            IsoDirections::N if y + 1 == self.collapsed_size_y => !north,
            _ => true,
        }
    }

    /// zombie.iso.BentFences.Entry.isNorth
    pub fn is_north(&self) -> bool {
        self.dir == IsoDirections::N || self.dir == IsoDirections::S
    }

    /// zombie.iso.BentFences.Entry.getFacingDirection (`true` = NORTH_SOUTH, `false` = EAST_WEST)
    pub fn facing_north_south(&self) -> bool {
        self.is_north()
    }

    /// zombie.iso.BentFences.getBendStage: the first stage whose tiles hold the sprite, -1 for none.
    pub fn bend_stage(&self, name: &str) -> i32 {
        for i in 0..self.stages.len() as i32 {
            if self
                .stages
                .get(&i)
                .is_some_and(|t| t.iter().any(|n| n == name))
            {
                return i;
            }
        }
        -1
    }
}

/// The sprite name of an object (`obj.sprite.name`).
fn sprite_name<'a>(sm: &'a IsoSpriteManager, obj: &IsoObject) -> Option<&'a str> {
    obj.sprite.and_then(|s| sm.sprite(s).name.as_deref())
}

/// zombie.iso.BentFences.doSquareUpdateTasks
fn do_square_update_tasks(
    squares: &mut dyn SquaresMut,
    x: i32,
    y: i32,
    z: i32,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) {
    if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
        sq.properties_dirty = true;
    }
    recalc_all_with_neighbours(squares, (x, y, z), sm, alias);
}

/// zombie.iso.BentFences.splitCorner
#[allow(clippy::too_many_arguments)]
fn split_corner(
    squares: &mut dyn SquaresMut,
    x: i32,
    y: i32,
    z: i32,
    obj_idx: usize,
    entry: &Entry,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) {
    let pair = {
        let Some(sq) = squares.get_grid_square(x, y, z) else {
            return;
        };
        let Some(obj) = sq.objects.get(obj_idx) else {
            return;
        };
        let Some(spr) = obj.sprite else {
            return;
        };
        let props = &sm.sprite(spr).properties;
        match (
            props.get(alias, "CornerNorthWall"),
            props.get(alias, "CornerWestWall"),
        ) {
            (Some(cn), Some(cw)) => Some((cn.to_string(), cw.to_string())),
            _ => None,
        }
    };
    let Some((corner_north, corner_west)) = pair else {
        return;
    };
    let (first_name, second_name) = if entry.is_north() {
        (corner_north, corner_west)
    } else {
        (corner_west, corner_north)
    };
    if let Some(&first_spr) = sm.named_map.get(&first_name) {
        if let Some(sq) = squares.get_grid_square_mut(x, y, z) {
            if let Some(obj) = sq.objects.get_mut(obj_idx) {
                obj.sprite = Some(first_spr);
            }
            sq.properties_dirty = true;
        }
    }
    let second_spr = sm.named_map.get(&second_name).copied();
    let mut obj2 = IsoObject::new(ObjectKind::IsoObject, second_spr);
    obj2.tile = Some(second_name);
    let push_idx = squares
        .get_grid_square(x, y, z)
        .map_or(1, |s| s.objects.len() as i32 + 1);
    add_tile_object_at(squares, x, y, z, obj2, push_idx, sm, alias);
    do_square_update_tasks(squares, x, y, z, sm, alias);
}

impl BentFences {
    /// zombie.iso.BentFences.getObjectForEntry: index of the first object on `square` with `tiles[index]`.
    fn get_object_for_entry(
        sm: &IsoSpriteManager,
        square: &IsoGridSquare,
        tiles: &[String],
        index: usize,
    ) -> Option<usize> {
        square
            .objects
            .iter()
            .position(|o| sprite_name(sm, o) == Some(tiles[index].as_str()))
    }

    /// zombie.iso.BentFences.isValidSpan: every tile of the fence span has a square, and an object with its sprite.
    fn is_valid_span<G: GetSquare + ?Sized>(
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        tiles: &[String],
        entry: &Entry,
        index: usize,
    ) -> bool {
        for i in 0..tiles.len() {
            let d = i as i32 - index as i32;
            let (x, y) = if entry.is_north() {
                (sq.x + d, sq.y)
            } else {
                (sq.x, sq.y + d)
            };
            let Some(square) = g.get_grid_square(x, y, sq.z) else {
                return false;
            };
            if index != i && Self::get_object_for_entry(sm, square, tiles, i).is_none() {
                return false;
            }
        }
        true
    }

    /// zombie.iso.BentFences.getTileIndex(tiles, obj, entry, forceFirst).
    #[allow(clippy::too_many_arguments)]
    pub fn tile_index<G: GetSquare + ?Sized>(
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        name: &str,
        tiles: &[String],
        entry: &Entry,
        force_first: bool,
    ) -> i32 {
        let (mut index, mut last_index) = (-1i32, -1i32);
        let center = tiles.len() / 2;
        for (i, t) in tiles.iter().enumerate() {
            if t == name && Self::is_valid_span(sm, g, sq, tiles, entry, i) {
                if force_first || i == center {
                    return i as i32;
                }
                last_index = index;
                index = i as i32;
            }
        }
        if entry.bend_stage(name) == 0 {
            if last_index == -1 {
                index
            } else {
                last_index
            }
        } else {
            index
        }
    }

    /// zombie.iso.BentFences.isValidObject
    fn is_valid_object<G: GetSquare + ?Sized>(
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        name: &str,
        entry: &Entry,
    ) -> bool {
        let stage = entry.bend_stage(name);
        stage != -1
            && entry
                .stages
                .get(&stage)
                .is_some_and(|t| Self::tile_index(sm, g, sq, name, t, entry, false) != -1)
    }

    /// zombie.iso.BentFences.getEntryForObject(obj, dir): of the entries listing the sprite, the valid one with the
    /// longest span (the first of equals). `alias` is only read for a direction (checkCanCollapse).
    pub fn entry_for_object<G: GetSquare + ?Sized>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
        dir: Option<(IsoDirections, &TilePropertyAliasMap)>,
    ) -> Option<Rc<Entry>> {
        let name = sprite_name(sm, obj)?;
        let mut matched: Option<Rc<Entry>> = None;
        for entry in self.fence_map.get(name)? {
            let longer = |m: &Option<Rc<Entry>>| m.as_ref().is_none_or(|m| m.length < entry.length);
            let ok = match dir {
                None => Self::is_valid_object(sm, g, sq, name, entry),
                Some((d, alias)) => {
                    entry.dir == d
                        && Self::is_valid_object(sm, g, sq, name, entry)
                        && (entry.bend_stage(name) < entry.stages.len() as i32
                            || entry.collapsed.is_empty()
                            || Self::check_can_collapse(sm, alias, g, sq, name, d, entry))
                }
            };
            if ok && longer(&matched) {
                matched = Some(entry.clone());
            }
        }
        matched
    }

    /// zombie.iso.BentFences.checkCanCollapse
    pub fn check_can_collapse<G: GetSquare + ?Sized>(
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        g: &G,
        sq: &IsoGridSquare,
        name: &str,
        dir: IsoDirections,
        entry: &Entry,
    ) -> bool {
        if entry.collapsed.is_empty() {
            return false;
        }
        let Some(tiles) = entry.stages.get(&entry.bend_stage(name)) else {
            return false;
        };
        let index = Self::tile_index(sm, g, sq, name, tiles, entry, false);
        let (rev_x, rev_y) = entry.rev(dir);
        let (offset_x, offset_y) = entry.collapse_corner((sq.x, sq.y), dir, index);
        for x in 0..entry.collapsed_size_x {
            for y in 0..entry.collapsed_size_y {
                let Some(square) =
                    g.get_grid_square(offset_x + x * rev_x, offset_y + y * rev_y, sq.z)
                else {
                    return false;
                };
                if !square.treat_as_solid_floor(alias) {
                    return false;
                }
                for object in square.objects.iter().skip(1).rev() {
                    let Some(s) = object.sprite.map(|r| sm.sprite(r)) else {
                        continue;
                    };
                    use super::sprite_details::iso_object_type::IsoObjectType as T;
                    if matches!(
                        s.tile_type,
                        T::stairsTN
                            | T::stairsTW
                            | T::stairsMN
                            | T::stairsMW
                            | T::stairsBN
                            | T::stairsBW
                    ) {
                        return false;
                    }
                    let has = |f| s.properties.has(f);
                    let north = has(F::WallN) || has(F::WallNTrans);
                    let west = has(F::WallW) || has(F::WallWTrans);
                    if (north || west) && entry.wall_blocks(dir, x, y, north, west) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// zombie.iso.BentFences.isBentObject
    pub fn is_bent_object<G: GetSquare + ?Sized>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
    ) -> bool {
        let Some(entry) = self.entry_for_object(sm, g, sq, obj, None) else {
            return false;
        };
        let Some(name) = sprite_name(sm, obj) else {
            return false;
        };
        entry.bend_stage(name) > 0
    }

    /// zombie.iso.BentFences.isUnbentObject(obj): a fence object that has bend stages left.
    pub fn is_unbent_object<G: GetSquare + ?Sized>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
    ) -> bool {
        let Some(entry) = self.entry_for_object(sm, g, sq, obj, None) else {
            return false;
        };
        let Some(name) = sprite_name(sm, obj) else {
            return false;
        };
        entry.bend_stage(name) < entry.stages.len() as i32 - 1
    }

    /// zombie.iso.BentFences.isUnbentObject(obj, facingDirection)
    pub fn is_unbent_object_facing<G: GetSquare + ?Sized>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
        north_south: bool,
    ) -> bool {
        let Some(entry) = self.entry_for_object(sm, g, sq, obj, None) else {
            return false;
        };
        if entry.facing_north_south() != north_south {
            return false;
        }
        let Some(name) = sprite_name(sm, obj) else {
            return false;
        };
        entry.bend_stage(name) < entry.stages.len() as i32 - 1
    }

    /// zombie.iso.BentFences.isBendableFence
    pub fn is_bendable_fence<G: GetSquare + ?Sized>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
    ) -> bool {
        self.is_bent_object(sm, g, sq, obj) || self.is_unbent_object(sm, g, sq, obj)
    }

    /// zombie.iso.BentFences.getCollapsedFence
    pub fn get_collapsed_fence(&self, sm: &IsoSpriteManager, sq: &IsoGridSquare) -> Option<usize> {
        sq.objects
            .iter()
            .position(|obj| sprite_name(sm, obj).is_some_and(|n| self.collapsed_tiles.contains(n)))
    }

    /// zombie.iso.BentFences.getThumpData(obj)
    pub fn get_thump_data<G, F>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
        config: BentFenceConfig,
        zombie_count: F,
    ) -> ThumpData
    where
        G: GetSquare + ?Sized,
        F: Fn(i32, i32, i32) -> i32,
    {
        let Some(entry) = self.entry_for_object(sm, g, sq, obj, None) else {
            return ThumpData::default();
        };
        self.get_thump_data_for_entry(sm, g, sq, obj, &entry, config, zombie_count)
    }

    /// zombie.iso.BentFences.getThumpData(obj, entry)
    #[allow(clippy::too_many_arguments)]
    pub fn get_thump_data_for_entry<G, F>(
        &self,
        sm: &IsoSpriteManager,
        g: &G,
        sq: &IsoGridSquare,
        obj: &IsoObject,
        entry: &Entry,
        config: BentFenceConfig,
        zombie_count: F,
    ) -> ThumpData
    where
        G: GetSquare + ?Sized,
        F: Fn(i32, i32, i32) -> i32,
    {
        let mut thump_data = ThumpData {
            health: entry.health,
            stages: entry.stages.len() as i32,
            ..ThumpData::default()
        };
        let Some(name) = sprite_name(sm, obj) else {
            return thump_data;
        };
        let bend_stage = entry.bend_stage(name);
        thump_data.bend_stage = bend_stage;
        if !Self::is_enabled(config) {
            thump_data.thumpers_to_damage = -1;
            thump_data.damage_multiplier = config.fence_damage_multiplier;
            return thump_data;
        }
        let mut thumpers_to_damage = config.fence_thumpers_required;
        if bend_stage > 0 {
            thump_data.direction_bent = Some(entry.dir);
            thumpers_to_damage = (config.fence_thumpers_required / (bend_stage + 1)).max(1);
        }
        thump_data.thumpers_to_damage = thumpers_to_damage;
        thump_data.damage_multiplier = config.fence_damage_multiplier;
        let Some(tiles) = entry.stages.get(&bend_stage) else {
            return thump_data;
        };
        let index = Self::tile_index(sm, g, sq, name, tiles, entry, false);
        let (mut n, mut s, mut e, mut w) = (0i32, 0i32, 0i32, 0i32);
        for i in 0..tiles.len() as i32 {
            let x = sq.x + if entry.is_north() { i - index } else { 0 };
            let y = sq.y + if entry.is_north() { 0 } else { i - index };
            let Some(square) = g.get_grid_square(x, y, sq.z) else {
                continue;
            };
            if entry.is_north() {
                let c = zombie_count(x, y, sq.z);
                thump_data.total_thumpers += c;
                s += c;
                if let Some(n_sq) = g.get_grid_square(x, y - 1, sq.z) {
                    let cn = zombie_count(x, y - 1, sq.z);
                    n += cn;
                    thump_data.total_thumpers += cn;
                    if let Some(n2) = n_sq.get_n(g) {
                        let cn2 = zombie_count(n2.x, n2.y, n2.z);
                        n += cn2;
                        thump_data.total_thumpers += cn2;
                    }
                }
                if let Some(s_sq) = square.get_s(g) {
                    let cs = zombie_count(s_sq.x, s_sq.y, s_sq.z);
                    s += cs;
                    thump_data.total_thumpers += cs;
                }
                thump_data.direction_to_bend = Some(if n > s {
                    IsoDirections::S
                } else {
                    IsoDirections::N
                });
            } else {
                let c = zombie_count(x, y, sq.z);
                thump_data.total_thumpers += c;
                e += c;
                if let Some(w_sq) = g.get_grid_square(x - 1, y, sq.z) {
                    let cw = zombie_count(x - 1, y, sq.z);
                    w += cw;
                    thump_data.total_thumpers += cw;
                    if let Some(w2) = w_sq.get_w(g) {
                        let cw2 = zombie_count(w2.x, w2.y, w2.z);
                        w += cw2;
                        thump_data.total_thumpers += cw2;
                    }
                }
                if let Some(e_sq) = square.get_e(g) {
                    let ce = zombie_count(e_sq.x, e_sq.y, e_sq.z);
                    e += ce;
                    thump_data.total_thumpers += ce;
                }
                thump_data.direction_to_bend = Some(if e > w {
                    IsoDirections::W
                } else {
                    IsoDirections::E
                });
            }
        }
        thump_data
    }

    /// zombie.iso.BentFences.addDebrisObject: returns updated index on `(x, y, z)` if inserted on same square.
    #[allow(clippy::too_many_arguments)]
    fn add_debris_object(
        &self,
        squares: &mut dyn SquaresMut,
        x: i32,
        y: i32,
        z: i32,
        obj_idx: usize,
        dir: IsoDirections,
        entry: &Entry,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<usize, String> {
        let info = {
            let Some(sq) = squares.get_grid_square(x, y, z) else {
                return Ok(obj_idx);
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return Ok(obj_idx);
            };
            if obj.is_wall(ctx.sm) || entry.debris.is_empty() {
                return Ok(obj_idx);
            }
            let idx = ctx.rand.next(entry.debris.len() as i32) as usize;
            let sprite_name = entry.debris[idx].clone();
            let (tx, ty) = if matches!(dir, IsoDirections::N | IsoDirections::W) {
                (x + dir.dx(), y + dir.dy())
            } else {
                (x, y)
            };
            (sprite_name, (tx, ty, z), obj.clone())
        };
        let (sprite_name, (tx, ty, tz), orig_obj) = info;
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
        broken.add_items(&orig_obj, squares, tx, ty, tz, ctx)?;
        Ok(new_obj_idx)
    }

    /// zombie.iso.BentFences.collapse
    #[allow(clippy::too_many_arguments)]
    pub fn collapse(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        dir: IsoDirections,
        entry: &Entry,
        index: i32,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let north = entry.is_north();
        let rev_x = if dir == IsoDirections::W { -1 } else { 1 };
        let rev_y = if dir == IsoDirections::N { -1 } else { 1 };
        let off_xy = entry.collapsed_offset;
        let offset_x = ox
            + if north {
                off_xy - index
            } else if dir == IsoDirections::W {
                -1
            } else {
                0
            };
        let offset_y = oy
            + if north {
                if dir == IsoDirections::N {
                    -1
                } else {
                    0
                }
            } else {
                off_xy - index
            };
        let mut collapsed = entry.collapsed.iter();
        for x in 0..entry.collapsed_size_x {
            for y in 0..entry.collapsed_size_y {
                let sx = offset_x + x * rev_x;
                let sy = offset_y + y * rev_y;
                let Some(obj_count) = squares.get_grid_square(sx, sy, oz).map(|s| s.objects.len())
                else {
                    continue;
                };
                for i in (1..obj_count).rev() {
                    let action = {
                        let Some(sq) = squares.get_grid_square(sx, sy, oz) else {
                            break;
                        };
                        let Some(object) = sq.objects.get(i) else {
                            continue;
                        };
                        if broken.is_breakable_object(object, ctx.sm) {
                            1u8
                        } else if !object.is_wall(ctx.sm)
                            && !object.is_floor(ctx.sm)
                            && sprite_name(ctx.sm, object).is_some_and(|n| {
                                !self.fence_map.contains_key(n) && !self.collapsed_tiles.contains(n)
                            })
                        {
                            2u8
                        } else {
                            0u8
                        }
                    };
                    if action == 1 {
                        broken.destroy_fence(squares, sx, sy, oz, i, dir, ctx)?;
                    } else if action == 2 {
                        let removed = if let Some(sq) = squares.get_grid_square_mut(sx, sy, oz) {
                            let o = sq.objects.remove(i);
                            sq.properties_dirty = true;
                            Some(o)
                        } else {
                            None
                        };
                        recalc_all_with_neighbours(squares, (sx, sy, oz), ctx.sm, ctx.alias);
                        if let Some(obj_removed) = removed {
                            broken.add_items(&obj_removed, squares, sx, sy, oz, ctx)?;
                        }
                    }
                }
                if let Some(sprite_name) = collapsed.next() {
                    let spr = ctx.sm.named_map.get(sprite_name).copied();
                    let mut collapsed_obj = IsoObject::new(ObjectKind::IsoObject, spr);
                    collapsed_obj.tile = Some(sprite_name.clone());
                    let push_idx = squares
                        .get_grid_square(sx, sy, oz)
                        .map_or(1, |s| s.objects.len() as i32 + 1);
                    add_tile_object_at(
                        squares,
                        sx,
                        sy,
                        oz,
                        collapsed_obj,
                        push_idx,
                        ctx.sm,
                        ctx.alias,
                    );
                    do_square_update_tasks(squares, sx, sy, oz, ctx.sm, ctx.alias);
                }
            }
        }
        Ok(())
    }

    /// zombie.iso.BentFences.removeCollapsedTiles
    #[allow(clippy::too_many_arguments)]
    pub fn remove_collapsed_tiles(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        dir: IsoDirections,
        entry: &Entry,
        index: i32,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) {
        let north = entry.is_north();
        let rev_x = if dir == IsoDirections::W { -1 } else { 1 };
        let rev_y = if dir == IsoDirections::N { -1 } else { 1 };
        let off_xy = entry.collapsed_offset;
        let offset_x = ox
            + if north {
                off_xy - index
            } else if dir == IsoDirections::W {
                -1
            } else {
                0
            };
        let offset_y = oy
            + if north {
                if dir == IsoDirections::N {
                    -1
                } else {
                    0
                }
            } else {
                off_xy - index
            };
        for x in 0..entry.collapsed_size_x {
            for y in 0..entry.collapsed_size_y {
                let sx = offset_x + x * rev_x;
                let sy = offset_y + y * rev_y;
                let Some(obj_count) = squares.get_grid_square(sx, sy, oz).map(|s| s.objects.len())
                else {
                    continue;
                };
                for i in (1..obj_count).rev() {
                    let remove = squares
                        .get_grid_square(sx, sy, oz)
                        .and_then(|sq| sq.objects.get(i))
                        .and_then(|o| sprite_name(sm, o))
                        .is_some_and(|n| self.collapsed_tiles.contains(n));
                    if remove {
                        if let Some(sq) = squares.get_grid_square_mut(sx, sy, oz) {
                            sq.objects.remove(i);
                            sq.properties_dirty = true;
                        }
                    }
                    do_square_update_tasks(squares, sx, sy, oz, sm, alias);
                }
            }
        }
    }

    /// zombie.iso.BentFences.resetFence
    #[allow(clippy::too_many_arguments)]
    pub fn reset_fence(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) {
        let info = {
            let g = crate::zombie::characters::iso_zombie_sp::Sq(&*squares);
            let Some(sq) = g.get_grid_square(ox, oy, oz) else {
                return;
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return;
            };
            let Some(entry) = self.entry_for_object(sm, &g, sq, obj, None) else {
                return;
            };
            let Some(name) = sprite_name(sm, obj) else {
                return;
            };
            let bend_stage = entry.bend_stage(name);
            if bend_stage == -1 {
                return;
            }
            let (Some(tiles), Some(base_tiles)) =
                (entry.stages.get(&bend_stage), entry.stages.get(&0))
            else {
                return;
            };
            if tiles.len() != base_tiles.len() {
                return;
            }
            let index = Self::tile_index(sm, &g, sq, name, tiles, &entry, false);
            (entry, bend_stage, index)
        };
        let (entry, bend_stage, index) = info;
        let tiles = &entry.stages[&bend_stage];
        let base_tiles = &entry.stages[&0];
        #[allow(clippy::needless_range_loop)]
        for i in 0..tiles.len() {
            let x = ox
                + if entry.is_north() {
                    i as i32 - index
                } else {
                    0
                };
            let y = oy
                + if entry.is_north() {
                    0
                } else {
                    i as i32 - index
                };
            let fence_idx = squares
                .get_grid_square(x, y, oz)
                .and_then(|sq| Self::get_object_for_entry(sm, sq, tiles, i));
            let Some(fidx) = fence_idx else {
                continue;
            };
            let has_corner = squares
                .get_grid_square(x, y, oz)
                .and_then(|sq| sq.objects.get(fidx))
                .is_some_and(|o| o.has_property_str(sm, alias, "CornerNorthWall"));
            if has_corner {
                split_corner(squares, x, y, oz, fidx, &entry, sm, alias);
            }
            if let Some(&new_spr) = sm.named_map.get(&base_tiles[i]) {
                if let Some(sq) = squares.get_grid_square_mut(x, y, oz) {
                    if let Some(fo) = sq.objects.get_mut(fidx) {
                        fo.sprite = Some(new_spr);
                        fo.damage = entry.health as i16;
                    }
                    sq.properties_dirty = true;
                }
            }
            do_square_update_tasks(squares, x, y, oz, sm, alias);
        }
        if bend_stage + 1 == entry.stages.len() as i32 {
            self.remove_collapsed_tiles(squares, ox, oy, oz, entry.dir, &entry, index, sm, alias);
        }
    }

    /// zombie.iso.BentFences.smashFence(obj, dir)
    #[allow(clippy::too_many_arguments)]
    pub fn smash_fence(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        dir: IsoDirections,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        self.smash_fence_at(squares, ox, oy, oz, obj_idx, dir, -1, broken, ctx)
    }

    /// zombie.iso.BentFences.smashFence(obj, dir, index)
    #[allow(clippy::too_many_arguments)]
    pub fn smash_fence_at(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        dir: IsoDirections,
        index: i32,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let info = {
            let g = crate::zombie::characters::iso_zombie_sp::Sq(&*squares);
            let Some(sq) = g.get_grid_square(ox, oy, oz) else {
                return Ok(());
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return Ok(());
            };
            let Some(entry) = self.entry_for_object(ctx.sm, &g, sq, obj, None) else {
                return Ok(());
            };
            let Some(tiles) = entry.stages.get(&0) else {
                return Ok(());
            };
            let Some(name) = sprite_name(ctx.sm, obj) else {
                return Ok(());
            };
            let bend_stage = entry.bend_stage(name);
            let use_index = if index != -1 {
                index
            } else {
                Self::tile_index(ctx.sm, &g, sq, name, tiles, &entry, true)
            };
            (entry, bend_stage, use_index)
        };
        let (entry, bend_stage, use_index) = info;
        if bend_stage != 0 {
            self.reset_fence(squares, ox, oy, oz, obj_idx, ctx.sm, ctx.alias);
        }
        let tiles = &entry.stages[&0];
        for i in 1..tiles.len().saturating_sub(1) {
            let x = ox
                + if entry.is_north() {
                    i as i32 - use_index
                } else {
                    0
                };
            let y = oy
                + if entry.is_north() {
                    0
                } else {
                    i as i32 - use_index
                };
            let fence_idx = squares.get_grid_square(x, y, oz).and_then(|sq| {
                Self::get_object_for_entry(ctx.sm, sq, tiles, i)
                    .or_else(|| broken.get_breakable_object(sq, entry.is_north(), ctx.sm))
            });
            let Some(fidx) = fence_idx else {
                continue;
            };
            let sprite_name = &tiles[i];
            if let Some(&spr) = ctx.sm.named_map.get(sprite_name) {
                if let Some(sq) = squares.get_grid_square_mut(x, y, oz) {
                    if let Some(fo) = sq.objects.get_mut(fidx) {
                        fo.sprite = Some(spr);
                    }
                    sq.properties_dirty = true;
                }
            }
            if broken.is_breakable_sprite(sprite_name) {
                broken.destroy_fence(squares, x, y, oz, fidx, dir, ctx)?;
            } else {
                let obj_clone = squares
                    .get_grid_square(x, y, oz)
                    .and_then(|sq| sq.objects.get(fidx))
                    .cloned();
                if let Some(o) = obj_clone {
                    broken.add_items(&o, squares, x, y, oz, ctx)?;
                }
                if let Some(sq) = squares.get_grid_square_mut(x, y, oz) {
                    if fidx < sq.objects.len() {
                        sq.objects.remove(fidx);
                        sq.properties_dirty = true;
                    }
                }
                do_square_update_tasks(squares, x, y, oz, ctx.sm, ctx.alias);
            }
        }
        Ok(())
    }

    /// zombie.iso.BentFences.swapTiles(obj, dir, bending, forceStage): returns the tracked object index on `(ox, oy, oz)`.
    #[allow(clippy::too_many_arguments)]
    pub fn swap_tiles(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        dir: Option<IsoDirections>,
        bending: bool,
        force_stage: i32,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<usize, String> {
        let setup = {
            let g = crate::zombie::characters::iso_zombie_sp::Sq(&*squares);
            let Some(sq) = g.get_grid_square(ox, oy, oz) else {
                return Ok(obj_idx);
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return Ok(obj_idx);
            };
            let entry =
                match self.entry_for_object(ctx.sm, &g, sq, obj, dir.map(|d| (d, ctx.alias))) {
                    Some(e) => e,
                    None => {
                        if !bending {
                            return Ok(obj_idx);
                        }
                        match self.entry_for_object(ctx.sm, &g, sq, obj, None) {
                            Some(e) => e,
                            None => return Ok(obj_idx),
                        }
                    }
                };
            if let Some(d) = dir {
                if entry.is_north() && !matches!(d, IsoDirections::N | IsoDirections::S) {
                    return Ok(obj_idx);
                }
                if !entry.is_north() && !matches!(d, IsoDirections::W | IsoDirections::E) {
                    return Ok(obj_idx);
                }
            }
            let Some(name) = sprite_name(ctx.sm, obj) else {
                return Ok(obj_idx);
            };
            let bend_stage = if force_stage != -1 {
                force_stage
            } else {
                entry.bend_stage(name)
            };
            if bend_stage == -1 || (!bending && bend_stage == 0) {
                return Ok(obj_idx);
            }
            let do_smash = bending && bend_stage > 0 && dir != Some(entry.dir);
            let do_collapse =
                !do_smash && bending && bend_stage + 1 >= entry.stages.len() as i32 - 1;
            let do_smash_collapse = do_collapse
                && dir.is_some_and(|d| {
                    !Self::check_can_collapse(ctx.sm, ctx.alias, &g, sq, name, d, &entry)
                })
                && entry.do_smash;
            let do_remove_collapsed_tiles = !bending && bend_stage + 1 == entry.stages.len() as i32;
            let do_debris = do_collapse && !entry.debris.is_empty();
            if bend_stage == entry.stages.len() as i32 && bending {
                return Ok(obj_idx);
            }
            let next_stage = bend_stage + if bending { 1 } else { -1 };
            let (Some(tiles), Some(_base_tiles), Some(swap_tiles)) = (
                entry.stages.get(&bend_stage),
                entry.stages.get(&0),
                entry.stages.get(&next_stage),
            ) else {
                return Ok(obj_idx);
            };
            if tiles.len() != swap_tiles.len() {
                return Ok(obj_idx);
            }
            let index = Self::tile_index(ctx.sm, &g, sq, name, tiles, &entry, false);
            (
                entry,
                bend_stage,
                next_stage,
                index,
                do_smash,
                do_collapse,
                do_smash_collapse,
                do_remove_collapsed_tiles,
                do_debris,
            )
        };
        let (
            entry,
            bend_stage,
            next_stage,
            index,
            do_smash,
            do_collapse,
            do_smash_collapse,
            do_remove_collapsed_tiles,
            do_debris,
        ) = setup;
        let tiles = &entry.stages[&bend_stage];
        let base_tiles = &entry.stages[&0];
        let swap_tiles = &entry.stages[&next_stage];
        let mut tracked_idx = obj_idx;
        let mut squares_to_update: Vec<(i32, i32, i32)> = Vec::new();
        for i in 0..tiles.len() {
            let x = ox
                + if entry.is_north() {
                    i as i32 - index
                } else {
                    0
                };
            let y = oy
                + if entry.is_north() {
                    0
                } else {
                    i as i32 - index
                };
            let fence_idx = squares
                .get_grid_square(x, y, oz)
                .and_then(|sq| Self::get_object_for_entry(ctx.sm, sq, tiles, i));
            let Some(mut fidx) = fence_idx else {
                continue;
            };
            let has_corner = squares
                .get_grid_square(x, y, oz)
                .and_then(|sq| sq.objects.get(fidx))
                .is_some_and(|o| o.has_property_str(ctx.sm, ctx.alias, "CornerNorthWall"));
            if has_corner {
                split_corner(squares, x, y, oz, fidx, &entry, ctx.sm, ctx.alias);
            }
            if bending {
                let obj_len = squares
                    .get_grid_square(x, y, oz)
                    .map_or(0, |sq| sq.objects.len());
                for j in (1..obj_len).rev() {
                    let is_sign = squares
                        .get_grid_square(x, y, oz)
                        .and_then(|sq| sq.objects.get(j))
                        .is_some_and(|o| {
                            o.has_property(ctx.sm, F::attachedN)
                                || o.has_property(ctx.sm, F::attachedW)
                                || o.has_property(ctx.sm, F::attachedS)
                                || o.has_property(ctx.sm, F::attachedE)
                        });
                    if is_sign {
                        let removed = squares.get_grid_square_mut(x, y, oz).map(|sq| {
                            let o = sq.objects.remove(j);
                            sq.properties_dirty = true;
                            o
                        });
                        if j < fidx {
                            fidx -= 1;
                        }
                        if x == ox && y == oy && j < tracked_idx {
                            tracked_idx -= 1;
                        }
                        recalc_all_with_neighbours(squares, (x, y, oz), ctx.sm, ctx.alias);
                        if let Some(sign_obj) = removed {
                            broken.add_items(&sign_obj, squares, x, y, oz, ctx)?;
                        }
                    }
                }
            }
            let sprite_name = if !do_smash && !do_smash_collapse {
                &swap_tiles[i]
            } else {
                &base_tiles[i]
            };
            if let Some(&new_spr) = ctx.sm.named_map.get(sprite_name) {
                if let Some(sq) = squares.get_grid_square_mut(x, y, oz) {
                    if let Some(fo) = sq.objects.get_mut(fidx) {
                        fo.sprite = Some(new_spr);
                    }
                    sq.properties_dirty = true;
                }
            }
            if do_debris {
                if let Some(d) = dir {
                    let new_fidx =
                        self.add_debris_object(squares, x, y, oz, fidx, d, &entry, broken, ctx)?;
                    if x == ox && y == oy && new_fidx != fidx {
                        tracked_idx += new_fidx - fidx;
                    }
                    fidx = new_fidx;
                }
            }
            squares_to_update.push((x, y, oz));
            if let Some(sq) = squares.get_grid_square_mut(x, y, oz) {
                if let Some(fo) = sq.objects.get_mut(fidx) {
                    fo.damage = entry.health as i16;
                }
            }
        }
        for (sx, sy, sz) in squares_to_update {
            do_square_update_tasks(squares, sx, sy, sz, ctx.sm, ctx.alias);
        }
        if let Some(d) = dir {
            if do_smash || do_smash_collapse {
                self.smash_fence_at(squares, ox, oy, oz, tracked_idx, d, index, broken, ctx)?;
            } else if do_collapse {
                self.collapse(squares, ox, oy, oz, d, &entry, index, broken, ctx)?;
            }
        } else if do_remove_collapsed_tiles {
            self.remove_collapsed_tiles(
                squares, ox, oy, oz, entry.dir, &entry, index, ctx.sm, ctx.alias,
            );
        }
        Ok(tracked_idx)
    }

    /// zombie.iso.BentFences.bendFence
    #[allow(clippy::too_many_arguments)]
    pub fn bend_fence(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        dir: IsoDirections,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        self.bend_fence_opt(squares, ox, oy, oz, obj_idx, Some(dir), broken, ctx)
    }

    /// zombie.iso.BentFences.bendFence (nullable `dir`, as called by `checkDamageHoppableFence` at stage 0)
    #[allow(clippy::too_many_arguments)]
    pub fn bend_fence_opt(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        mut dir: Option<IsoDirections>,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let pre = {
            let g = crate::zombie::characters::iso_zombie_sp::Sq(&*squares);
            let Some(sq) = g.get_grid_square(ox, oy, oz) else {
                return Ok(());
            };
            let Some(obj) = sq.objects.get(obj_idx) else {
                return Ok(());
            };
            let mut entry = self.entry_for_object(ctx.sm, &g, sq, obj, dir.map(|d| (d, ctx.alias)));
            let valid = entry
                .as_ref()
                .zip(sprite_name(ctx.sm, obj))
                .is_some_and(|(e, name)| Self::is_valid_object(ctx.sm, &g, sq, name, e));
            if !valid {
                let alt = match dir {
                    Some(IsoDirections::N) => Some(IsoDirections::W),
                    Some(IsoDirections::S) => Some(IsoDirections::E),
                    Some(IsoDirections::E) => Some(IsoDirections::S),
                    Some(IsoDirections::W) => Some(IsoDirections::N),
                    _ => None,
                };
                if let Some(a) = alt {
                    entry = self.entry_for_object(ctx.sm, &g, sq, obj, Some((a, ctx.alias)));
                    dir = Some(a);
                }
            }
            let Some(entry) = entry else {
                return Ok(());
            };
            let bend_stage_old = sprite_name(ctx.sm, obj).map_or(-1, |n| entry.bend_stage(n));
            let thump_sound = obj
                .sprite
                .and_then(|s| ctx.sm.sprite(s).properties.get(ctx.alias, "ThumpSound"))
                .unwrap_or("ZombieThumpGeneric")
                .to_string();
            (entry, bend_stage_old, thump_sound)
        };
        let (entry, bend_stage_old, thump_sound) = pre;
        let tracked_idx =
            self.swap_tiles(squares, ox, oy, oz, obj_idx, dir, true, -1, broken, ctx)?;
        let bend_stage_new = {
            let g = crate::zombie::characters::iso_zombie_sp::Sq(&*squares);
            g.get_grid_square(ox, oy, oz)
                .and_then(|sq| {
                    let obj = sq.objects.get(tracked_idx)?;
                    let e2 = self.entry_for_object(ctx.sm, &g, sq, obj, None)?;
                    let name = sprite_name(ctx.sm, obj)?;
                    Some(e2.bend_stage(name))
                })
                .unwrap_or(-1)
        };
        if bend_stage_new > bend_stage_old {
            let stages_len = entry.stages.len() as i32;
            let sound_name = if thump_sound == "ZombieThumpChainlinkFence" {
                if bend_stage_new == 1 {
                    "ZombieThumpChainlinkFenceDamageLow"
                } else if bend_stage_new < stages_len - 1 {
                    "ZombieThumpChainlinkFenceDamageHigh"
                } else {
                    "ZombieThumpChainlinkFenceDamageCollapse"
                }
            } else if thump_sound == "ZombieThumpMetalPoleFence" {
                if bend_stage_new == 1 {
                    "ZombieThumpMetalPoleFenceDamageLow"
                } else if bend_stage_new < stages_len - 1 {
                    "ZombieThumpMetalPoleFenceDamageHigh"
                } else {
                    "ZombieThumpMetalPoleFenceDamageCollapse"
                }
            } else if thump_sound == "ZombieThumpWood" && bend_stage_new >= stages_len {
                "ZombieThumpWoodCollapse"
            } else {
                "BreakObject"
            };
            ctx.record_sound(ox, oy, oz, sound_name)?;
        }
        Ok(())
    }

    /// zombie.iso.BentFences.unbendFence
    #[allow(clippy::too_many_arguments)]
    pub fn unbend_fence(
        &self,
        squares: &mut dyn SquaresMut,
        ox: i32,
        oy: i32,
        oz: i32,
        obj_idx: usize,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String> {
        let _ = self.swap_tiles(squares, ox, oy, oz, obj_idx, None, false, -1, broken, ctx)?;
        Ok(())
    }

    /// zombie.iso.BentFences.checkDamageHoppableFence
    #[allow(clippy::too_many_arguments)]
    pub fn check_damage_hoppable_fence<F>(
        &self,
        squares: &mut dyn SquaresMut,
        hop_x: i32,
        hop_y: i32,
        hop_z: i32,
        hop_idx: usize,
        config: BentFenceConfig,
        zombie_count: F,
        broken: &BrokenFences,
        ctx: &mut FenceContext<'_>,
    ) -> Result<(), String>
    where
        F: Fn(i32, i32, i32) -> i32,
    {
        if !Self::is_enabled(config) {
            return Ok(());
        }
        let thump_data = {
            let g = crate::zombie::characters::iso_zombie_sp::Sq(&*squares);
            let Some(sq) = g.get_grid_square(hop_x, hop_y, hop_z) else {
                return Ok(());
            };
            let Some(hoppable) = sq.objects.get(hop_idx) else {
                return Ok(());
            };
            if !self.is_bendable_fence(ctx.sm, &g, sq, hoppable) {
                return Ok(());
            }
            self.get_thump_data(ctx.sm, &g, sq, hoppable, config, zombie_count)
        };
        // Java: `hoppable.setDamage((short)(hoppable.getDamage() - Rand.Next(0, 1) * thumpData.damageMultiplier * 0.1F));`
        let rnd = ctx.rand.next_range(0, 1) as f32;
        let new_dmg = {
            let Some(sq) = squares.get_grid_square_mut(hop_x, hop_y, hop_z) else {
                return Ok(());
            };
            let Some(hoppable) = sq.objects.get_mut(hop_idx) else {
                return Ok(());
            };
            let d = (hoppable.damage as f32 - rnd * thump_data.damage_multiplier * 0.1) as i16;
            hoppable.damage = d;
            d
        };
        if new_dmg <= 0 {
            self.bend_fence_opt(
                squares,
                hop_x,
                hop_y,
                hop_z,
                hop_idx,
                thump_data.direction_bent,
                broken,
                ctx,
            )?;
            if let Some(sq) = squares.get_grid_square_mut(hop_x, hop_y, hop_z) {
                if let Some(hoppable) = sq.objects.get_mut(hop_idx) {
                    hoppable.damage = thump_data.health as i16;
                }
            }
        }
        Ok(())
    }
}
