//! What zombie.iso.BentFences does to the world when a vehicle hits a fence: bend, smash, collapse. The choice of the
//! entry and of the tile of the span is in `iso/bent_fences.rs`.
//!
//! NOT PORTED: a player on foot under the collapsing fence (the bump fall), `MapCollisionData.squareChanged` and
//! `IsoRegions.squareChanged`. `unbendFence` and the zombies' `checkDamageHoppableFence` are not a vehicle's.
use std::rc::Rc;

use super::object_hits::{
    add_items, destroy_fence, held, is_breakable, look, objects_of, pick, put_object, recalc, Held,
};
use super::sounds::play_world_sound;
use super::Cx;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::bent_fences::{BentFences, Entry};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::IsoObject;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::lua::building::change;
use crate::zombie::lua::exposed_doors::{map_object, At};
use crate::zombie::lua::exposed_item_container::items_of;
use crate::zombie::lua::exposed_player::square_object;
use crate::zombie::lua::exposed_sprites::with_sprites;
use crate::zombie::lua::exposed_world::{the, BentFencesObject};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::{add_world_inventory_item, transmit_remove};

/// A zombie that a collapsing fence throws on the floor (`hitReaction = "Floor"`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FenceFall {
    /// getX, getY of the fence
    pub fence: [f32; 2],
    /// It stood before the fence (it falls on its front, if the fence is not behind it) rather than under it
    pub trip: bool,
}

struct View<'a> {
    fences: &'a BentFences,
    sm: &'a IsoSpriteManager,
    alias: &'a TilePropertyAliasMap,
    grid: &'a dyn GetSquare,
}

fn view<R>(cx: &Cx, f: impl FnOnce(View) -> R) -> Result<Option<R>, Fail> {
    let Object::Userdata(u) = the(cx.s, "zombie.iso.BentFences") else {
        return Ok(None);
    };
    let Some(fences) = u.as_any().downcast_ref::<BentFencesObject>() else {
        return Ok(None);
    };
    let grid =
        cx.s.state
            .world_grid
            .borrow()
            .clone()
            .ok_or_else(super::npe)?;
    let r = with_sprites(cx.s, |t| {
        Ok(f(View {
            fences: &fences.0.borrow(),
            sm: &t.sprites,
            alias: &t.alias,
            grid: &*grid.borrow(),
        }))
    })?;
    Ok(Some(r))
}

fn at_of(u: &Held) -> Result<At, Fail> {
    Ok(map_object(u)?.at)
}

/// The object and its square, when it is still on it
fn on_square<R>(
    cx: &Cx,
    u: &Held,
    f: impl FnOnce(&View, &IsoGridSquare, &IsoObject) -> R,
) -> Result<Option<R>, Fail> {
    let (at, index) = (at_of(u)?, map_object(u)?.index.get());
    let r = view(cx, |v| {
        let sq = v.grid.get_grid_square(at.0, at.1, at.2)?;
        let obj = sq.objects.get(index)?;
        Some(f(&v, sq, obj))
    })?;
    Ok(r.flatten())
}

/// zombie.iso.BentFences.getEntryForObject(obj, dir)
fn entry(cx: &Cx, u: &Held, dir: Option<D>) -> Result<Option<Rc<Entry>>, Fail> {
    let r = on_square(cx, u, |v, sq, obj| {
        let dir = dir.map(|d| (d, v.alias));
        v.fences.entry_for_object(v.sm, v.grid, sq, obj, dir)
    })?;
    Ok(r.flatten())
}

fn name_of(cx: &Cx, u: &Held) -> Result<String, Fail> {
    Ok(look(cx, map_object(u)?)?.sprite)
}

/// zombie.iso.BentFences.getBendStage with getEntryForObject(obj): what getThumpData(obj).bendStage is (0 without an
/// entry: `new ThumpData()`)
pub fn bend_stage(cx: &Cx, u: &Held) -> Result<i32, Fail> {
    let Some(e) = entry(cx, u, None)? else {
        return Ok(0);
    };
    Ok(e.bend_stage(&name_of(cx, u)?))
}

/// zombie.iso.BentFences.isUnbentObject(obj)
pub fn is_unbent(cx: &Cx, u: &Held) -> Result<bool, Fail> {
    let Some(e) = entry(cx, u, None)? else {
        return Ok(false);
    };
    Ok(e.bend_stage(&name_of(cx, u)?) < e.stages.len() as i32 - 1)
}

/// zombie.iso.BentFences.isBendableFence: isBentObject || isUnbentObject
pub fn is_bendable(cx: &Cx, u: &Held) -> Result<bool, Fail> {
    let Some(e) = entry(cx, u, None)? else {
        return Ok(false);
    };
    let stage = e.bend_stage(&name_of(cx, u)?);
    Ok(stage > 0 || stage < e.stages.len() as i32 - 1)
}

fn tile_index(
    cx: &Cx,
    u: &Held,
    tiles: &[String],
    e: &Entry,
    force_first: bool,
) -> Result<i32, Fail> {
    let name = name_of(cx, u)?;
    let r = on_square(cx, u, |v, sq, _| {
        BentFences::tile_index(v.sm, v.grid, sq, &name, tiles, e, force_first)
    })?;
    Ok(r.unwrap_or(-1))
}

/// The square of the span's tile `i`, when `index` is the tile at `at`
fn span((x, y, z): At, e: &Entry, i: usize, index: i32) -> At {
    let d = i as i32 - index;
    if e.is_north() {
        (x + d, y, z)
    } else {
        (x, y + d, z)
    }
}

fn loaded(cx: &Cx, at: At) -> Result<bool, Fail> {
    Ok(view(cx, |v| v.grid.get_grid_square(at.0, at.1, at.2).is_some())?.unwrap_or(false))
}

/// zombie.iso.BentFences.getObjectForEntry
fn object_for_entry(cx: &Cx, at: At, tiles: &[String], i: usize) -> Result<Option<Held>, Fail> {
    for u in objects_of(cx, at)? {
        let Ok(o) = map_object(&u) else { continue };
        if look(cx, o)?.sprite == tiles[i] {
            return Ok(Some(u));
        }
    }
    Ok(None)
}

/// `sprite = getSprite(name); obj.setSprite(sprite)`
fn set_sprite(cx: &mut Cx, u: &Held, name: &str) -> Result<(), Fail> {
    let r = with_sprites(cx.s, |t| Ok(t.sprites.get_sprite(name)))?;
    change(cx.s, map_object(u)?, |o| {
        o.sprite = Some(r);
        Ok(())
    })?;
    recalc(cx, at_of(u)?)
}

/// `fenceObject.setDamage(entry.health)`: the damage is kept by square and sprite
fn set_damage(cx: &mut Cx, u: &Held, health: i32) -> Result<(), Fail> {
    let key = (at_of(u)?, name_of(cx, u)?);
    cx.world()
        .object_damage
        .borrow_mut()
        .insert(key, health as i16);
    Ok(())
}

/// zombie.iso.BentFences.splitCorner
fn split_corner(cx: &mut Cx, u: &Held, e: &Entry) -> Result<(), Fail> {
    let l = look(cx, map_object(u)?)?;
    let north = l.properties.get("CornerNorthWall");
    let west = l.properties.get("CornerWestWall");
    if let (Some(north), Some(west)) = (north, west) {
        let (mine, other) = if e.is_north() {
            (north, west)
        } else {
            (west, north)
        };
        set_sprite(cx, u, mine)?;
        let at = at_of(u)?;
        put_object(cx, at, other, -1)?;
        recalc(cx, at)?;
    }
    Ok(())
}

fn has_corner(cx: &Cx, u: &Held) -> Result<bool, Fail> {
    Ok(look(cx, map_object(u)?)?
        .properties
        .contains_key("CornerNorthWall"))
}

/// zombie.iso.BentFences.bendFence
pub fn bend(cx: &mut Cx, u: &Held, dir: D) -> Result<(), Fail> {
    let mut dir = dir;
    let mut e = entry(cx, u, Some(dir))?;
    let name = name_of(cx, u)?;
    let valid = match &e {
        // isValidObject
        Some(e) => {
            let stage = e.bend_stage(&name);
            match e.stages.get(&stage) {
                Some(t) if stage != -1 => tile_index(cx, u, t, e, false)? != -1,
                _ => false,
            }
        }
        None => false,
    };
    if !valid {
        let other = match dir {
            D::N => Some(D::W),
            D::S => Some(D::E),
            D::E => Some(D::S),
            D::W => Some(D::N),
            _ => None,
        };
        if let Some(d) = other {
            e = entry(cx, u, Some(d))?;
            dir = d;
        }
    }
    let Some(e) = e else { return Ok(()) };
    let old = e.bend_stage(&name);
    let thump = look(cx, map_object(u)?)?
        .properties
        .get("ThumpSound")
        .cloned()
        .unwrap_or_else(|| "ZombieThumpGeneric".into());
    let at = at_of(u)?;
    swap_tiles(cx, u, Some(dir), true)?;
    // an object taken off its square has the base sprite, never a later stage
    let still = objects_of(cx, at)?.iter().any(|o| Rc::ptr_eq(o, u));
    let new = match entry(cx, u, None)? {
        Some(e) if still => e.bend_stage(&name_of(cx, u)?),
        _ => -1,
    };
    if new > old {
        let count = e.stages.len() as i32;
        let level = if new == 1 {
            "DamageLow"
        } else if new < count - 1 {
            "DamageHigh"
        } else {
            "DamageCollapse"
        };
        let sound = match thump.as_str() {
            "ZombieThumpChainlinkFence" | "ZombieThumpMetalPoleFence" => format!("{thump}{level}"),
            "ZombieThumpWood" if new >= count => "ZombieThumpWoodCollapse".into(),
            _ => "BreakObject".into(),
        };
        let place = [at.0 as f32 + 0.5, at.1 as f32 + 0.5, at.2 as f32];
        play_world_sound(cx, &sound, place, None);
    }
    Ok(())
}

/// zombie.iso.BentFences.swapTiles
fn swap_tiles(cx: &mut Cx, u: &Held, dir: Option<D>, bending: bool) -> Result<(), Fail> {
    let mut found = entry(cx, u, dir)?;
    if found.is_none() {
        if !bending {
            return Ok(());
        }
        found = entry(cx, u, None)?;
    }
    let Some(e) = found else { return Ok(()) };
    if let Some(d) = dir {
        if e.is_north() && d != D::N && d != D::S {
            return Ok(());
        }
        if !e.is_north() && d != D::W && d != D::E {
            return Ok(());
        }
    }
    let stage = e.bend_stage(&name_of(cx, u)?);
    let count = e.stages.len() as i32;
    if stage == -1 || (!bending && stage == 0) {
        return Ok(());
    }
    let do_smash = bending && stage > 0 && Some(e.dir) != dir;
    let do_collapse = !do_smash && bending && stage + 1 >= count - 1;
    // checkCanCollapse(obj, dir, entry), asked only with a direction
    let can = match dir {
        Some(d) if do_collapse => {
            let name = name_of(cx, u)?;
            on_square(cx, u, |v, sq, _| {
                BentFences::check_can_collapse(v.sm, v.alias, v.grid, sq, &name, d, &e)
            })?
            .unwrap_or(false)
        }
        _ => false,
    };
    let do_smash_collapse = do_collapse && !can && e.do_smash;
    let do_remove_collapsed = !bending && stage + 1 == count;
    let do_debris = do_collapse && !e.debris.is_empty();
    if stage == count && bending {
        return Ok(());
    }
    let next = stage + if bending { 1 } else { -1 };
    let (Some(tiles), Some(base), Some(swap)) =
        (e.stages.get(&stage), e.stages.get(&0), e.stages.get(&next))
    else {
        return Ok(());
    };
    if tiles.len() != swap.len() {
        return Ok(());
    }
    let index = tile_index(cx, u, tiles, &e, false)?;
    let at = at_of(u)?;
    let mut to_update = Vec::new();
    for i in 0..tiles.len() {
        let square = span(at, &e, i, index);
        if !loaded(cx, square)? {
            continue;
        }
        let Some(fence) = object_for_entry(cx, square, tiles, i)? else {
            continue;
        };
        if has_corner(cx, &fence)? {
            split_corner(cx, &fence, &e)?;
        }
        if bending {
            // the signs on the fence fall
            let mut j = objects_of(cx, square)?.len();
            while j > 1 {
                j -= 1;
                let Some(o) = objects_of(cx, square)?.get(j).cloned() else {
                    continue;
                };
                let Ok(m) = map_object(&o) else { continue };
                let l = look(cx, m)?;
                if l.attached {
                    transmit_remove(cx.s, cx.t, &held(&o)?)?;
                    add_items(cx, &l, square)?;
                }
            }
        }
        let name = if !do_smash && !do_smash_collapse {
            &swap[i]
        } else {
            &base[i]
        };
        set_sprite(cx, &fence, name)?;
        if do_debris {
            add_debris_object(cx, &fence, dir, &e)?;
        }
        to_update.push(square);
        set_damage(cx, &fence, e.health)?;
    }
    for square in to_update {
        recalc(cx, square)?;
    }
    match dir {
        Some(d) => {
            if do_smash || do_smash_collapse {
                smash(cx, u, d, index)?;
            } else if do_collapse {
                collapse(cx, u, d, &e, index)?;
            }
        }
        None if do_remove_collapsed => remove_collapsed(cx, u, e.dir, &e, index)?,
        None => {}
    }
    Ok(())
}

/// zombie.iso.BentFences.smashFence
pub fn smash(cx: &mut Cx, u: &Held, dir: D, index: i32) -> Result<(), Fail> {
    let Some(e) = entry(cx, u, None)? else {
        return Ok(());
    };
    let Some(tiles) = e.stages.get(&0) else {
        return Ok(());
    };
    let stage = e.bend_stage(&name_of(cx, u)?);
    let index = if index != -1 {
        index
    } else {
        tile_index(cx, u, tiles, &e, true)?
    };
    if stage != 0 {
        reset(cx, u)?;
    }
    let at = at_of(u)?;
    for (i, name) in tiles
        .iter()
        .enumerate()
        .take(tiles.len().saturating_sub(1))
        .skip(1)
    {
        let square = span(at, &e, i, index);
        if !loaded(cx, square)? {
            continue;
        }
        let fence = match object_for_entry(cx, square, tiles, i)? {
            Some(f) => f,
            // BrokenFences.getBreakableObject
            None => {
                let mut found = None;
                for o in objects_of(cx, square)? {
                    let Ok(m) = map_object(&o) else { continue };
                    let l = look(cx, m)?;
                    let side = if e.is_north() { l.north } else { l.west };
                    if side && is_breakable(cx, &l.sprite) {
                        found = Some(o);
                        break;
                    }
                }
                let Some(f) = found else { continue };
                f
            }
        };
        set_sprite(cx, &fence, name)?;
        if is_breakable(cx, name) {
            destroy_fence(cx, &fence, dir)?;
        } else {
            let l = look(cx, map_object(&fence)?)?;
            add_items(cx, &l, square)?;
            transmit_remove(cx.s, cx.t, &held(&fence)?)?;
            recalc(cx, square)?;
        }
    }
    Ok(())
}

/// zombie.iso.BentFences.resetFence
fn reset(cx: &mut Cx, u: &Held) -> Result<(), Fail> {
    let Some(e) = entry(cx, u, None)? else {
        return Ok(());
    };
    let stage = e.bend_stage(&name_of(cx, u)?);
    if stage == -1 {
        return Ok(());
    }
    let (Some(tiles), Some(base)) = (e.stages.get(&stage), e.stages.get(&0)) else {
        return Ok(());
    };
    if tiles.len() != base.len() {
        return Ok(());
    }
    let index = tile_index(cx, u, tiles, &e, false)?;
    let at = at_of(u)?;
    for (i, name) in base.iter().enumerate() {
        let square = span(at, &e, i, index);
        if !loaded(cx, square)? {
            continue;
        }
        let Some(fence) = object_for_entry(cx, square, tiles, i)? else {
            continue;
        };
        if has_corner(cx, &fence)? {
            split_corner(cx, &fence, &e)?;
        }
        set_sprite(cx, &fence, name)?;
        set_damage(cx, &fence, e.health)?;
    }
    if stage + 1 == e.stages.len() as i32 {
        remove_collapsed(cx, u, e.dir, &e, index)?;
    }
    Ok(())
}

/// zombie.iso.BentFences.removeCollapsedTiles
fn remove_collapsed(cx: &mut Cx, u: &Held, dir: D, e: &Entry, index: i32) -> Result<(), Fail> {
    let (x0, y0, z) = at_of(u)?;
    let (rev_x, rev_y) = e.rev(dir);
    let (ox, oy) = e.collapse_corner((x0, y0), dir, index);
    for x in 0..e.collapsed_size_x {
        for y in 0..e.collapsed_size_y {
            let square = (ox + x * rev_x, oy + y * rev_y, z);
            if !loaded(cx, square)? {
                continue;
            }
            let mut i = objects_of(cx, square)?.len();
            while i > 1 {
                i -= 1;
                let Some(o) = objects_of(cx, square)?.get(i).cloned() else {
                    continue;
                };
                if let Ok(m) = map_object(&o) {
                    let name = look(cx, m)?.sprite;
                    let collapsed = view(cx, |v| v.fences.collapsed_tiles.contains(&name))?;
                    if collapsed == Some(true) {
                        transmit_remove(cx.s, cx.t, &held(&o)?)?;
                    }
                }
                recalc(cx, square)?;
            }
        }
    }
    Ok(())
}

/// zombie.iso.BentFences.addDebrisObject. A collapse without a direction has no debris to add.
fn add_debris_object(cx: &mut Cx, u: &Held, dir: Option<D>, e: &Entry) -> Result<(), Fail> {
    let wall = on_square(cx, u, |v, _, o| {
        o.sprite.is_some_and(|r| {
            let p = &v.sm.sprite(r).properties;
            [F::WallN, F::WallNTrans, F::WallW, F::WallWTrans]
                .iter()
                .any(|f| p.has(*f))
        })
    })?;
    if wall != Some(false) || e.debris.is_empty() {
        return Ok(());
    }
    let Some(name) = pick(cx, Some(e.debris.clone()))? else {
        return Ok(());
    };
    let (at, index) = (at_of(u)?, map_object(u)?.index.get());
    let to = match dir {
        Some(D::N) => (at.0, at.1 - 1, at.2),
        Some(D::W) => (at.0 - 1, at.1, at.2),
        _ => at,
    };
    let floor = view(cx, |v| {
        v.grid
            .get_grid_square(to.0, to.1, to.2)
            .is_some_and(|q| q.treat_as_solid_floor(v.alias))
    })?;
    if floor == Some(true) {
        let l = look(cx, map_object(u)?)?;
        put_object(cx, to, &name, if to == at { index as i32 } else { -1 })?;
        add_items(cx, &l, to)?;
    }
    Ok(())
}

/// The contents of a container on the fence's way fall on the floor
fn empty_container(cx: &mut Cx, u: &Held, at: At) -> Result<(), Fail> {
    let Some(c) = map_object(u)?.containers(cx.s)?.first().cloned() else {
        return Ok(());
    };
    let c: Rc<dyn Userdata> = c;
    let items: Vec<Rc<dyn Userdata>> = items_of(&c)?
        .0
        .borrow()
        .iter()
        .filter_map(|o| match o {
            Object::Userdata(i) => Some(i.clone()),
            _ => None,
        })
        .collect();
    for item in items {
        let x = cx.rand(|r| r.next_float(0.0, 0.5))?;
        let y = cx.rand(|r| r.next_float(0.0, 0.5))?;
        let q = square_object(&cx.s.state, at.0, at.1, at.2);
        add_world_inventory_item(cx.s, &q, &item, (x, y, 0.0))?;
    }
    Ok(())
}

/// zombie.iso.BentFences.collapse
fn collapse(cx: &mut Cx, u: &Held, dir: D, e: &Entry, index: i32) -> Result<(), Fail> {
    let (x0, y0, z) = at_of(u)?;
    let (rev_x, rev_y) = e.rev(dir);
    let (ox, oy) = e.collapse_corner((x0, y0), dir, index);
    let mut collapsed = e.collapsed.iter();
    let (mut trip, mut crush) = (Vec::new(), Vec::new());
    for x in 0..e.collapsed_size_x {
        for y in 0..e.collapsed_size_y {
            let square = (ox + x * rev_x, oy + y * rev_y, z);
            if !loaded(cx, square)? {
                continue;
            }
            if e.is_north() && y == 0 || !e.is_north() && x == 0 {
                let (dx, dy) = match dir {
                    D::N => (0, 1),
                    D::S => (0, -1),
                    D::E => (-1, 0),
                    D::W => (1, 0),
                    _ => (0, 0),
                };
                trip.push((ox + dx, oy + dy, z));
            }
            crush.push(square);
            let mut i = objects_of(cx, square)?.len();
            while i > 1 {
                i -= 1;
                let Some(o) = objects_of(cx, square)?.get(i).cloned() else {
                    continue;
                };
                let Ok(m) = map_object(&o) else { continue };
                let l = look(cx, m)?;
                if is_breakable(cx, &l.sprite) {
                    destroy_fence(cx, &o, dir)?;
                    continue;
                }
                let keep = on_square(cx, &o, |v, _, obj| {
                    let Some(s) = obj.sprite.map(|r| v.sm.sprite(r)) else {
                        return true;
                    };
                    let flags = [
                        F::WallN,
                        F::WallNTrans,
                        F::WallW,
                        F::WallWTrans,
                        F::solidfloor,
                    ];
                    s.name.as_ref().is_none_or(|n| {
                        v.fences.fence_map.contains_key(n) || v.fences.collapsed_tiles.contains(n)
                    }) || flags.iter().any(|f| s.properties.has(*f))
                })?;
                if keep == Some(false) {
                    empty_container(cx, &o, square)?;
                    transmit_remove(cx.s, cx.t, &held(&o)?)?;
                    add_items(cx, &l, square)?;
                }
            }
            // the sizes were checked by addFenceTiles
            let Some(name) = collapsed.next() else {
                return Ok(());
            };
            put_object(cx, square, name, -1)?;
            recalc(cx, square)?;
        }
    }
    let fence = [x0 as f32, y0 as f32];
    let zombies = cx.world().pedestrians.borrow().clone();
    for (squares, trip) in [(trip, true), (crush, false)] {
        for (x, y, z) in squares {
            for p in zombies.iter().filter(|p| {
                let at = p.at.map(|v| v.floor() as i32);
                at == [x, y, z]
            }) {
                let fall = FenceFall { fence, trip };
                cx.world().fence_falls.borrow_mut().push((p.id, fall));
            }
        }
    }
    Ok(())
}
