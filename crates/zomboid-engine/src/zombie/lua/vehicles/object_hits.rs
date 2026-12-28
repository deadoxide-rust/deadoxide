//! What a vehicle does to the objects it hits: zombie.iso.IsoObject.Hit and HitByVehicle, zombie.iso.objects.IsoTree's
//! own, and zombie.iso.BrokenFences.destroyFence. The fences that bend are in `fences_bent.rs`.
//!
//! The session's squares change, and the world scene follows through its requests (`building.rs`).
//! NOT PORTED: the tile type a damaged sprite takes, `triggerMusicIntensityEvent`.
use std::collections::HashMap;
use std::rc::Rc;

use super::fences_bent;
use super::sounds::play_world_sound;
use super::{Cx, HitObject};
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::iso_tree_jumbo::JUMBOS;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::lua::building::{add_object, change, new_object};
use crate::zombie::lua::exposed_doors::{map_object, on, At};
use crate::zombie::lua::exposed_player::{square_object, IsoPlayerObject, MapObjectObject};
use crate::zombie::lua::exposed_sprites::{with_erosion, with_sprites};
use crate::zombie::lua::exposed_world::{the, BrokenFencesObject};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::transmit_remove;

/// `IsoObject.damage` of the objects hit so far (100 before), by square and sprite.
/// shortcut: two objects of one sprite on a square share it; keep it on the object when something else damages them
pub type Damages = HashMap<(At, String), i16>;

/// A hit: the object, the damage, and the place of the vehicle
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectHit {
    pub object: HitObject,
    pub damage: f32,
    pub from: [f32; 2],
    /// getCurrentSpeedKmHour of the vehicle
    pub speed: f32,
    /// IsoObject.Collision (driving into it) rather than IsoObject.Hit (damageObjects)
    pub collision: bool,
    /// getDriverRegardlessOfTow is the player
    pub driver: bool,
}

pub(super) type Held = Rc<dyn Userdata>;

/// The square's objects, in their order
pub(super) fn objects_of(cx: &Cx, (x, y, z): At) -> Result<Vec<Held>, Fail> {
    let list = square_object(&cx.s.state, x, y, z).objects(cx.s)?;
    let list = list.0.borrow();
    let held = list.iter().filter_map(|o| match o {
        Object::Userdata(u) => Some(u.clone()),
        _ => None,
    });
    Ok(held.collect())
}

/// What the hits read of the object's sprite
pub(super) struct Look {
    pub(super) sprite: String,
    pub(super) north: bool,
    pub(super) west: bool,
    thumpable: bool,
    tree: Option<(i32, i32)>,
    pub(super) properties: HashMap<&'static str, String>,
    /// IsoFlagType.attachedN, W, S or E: a sign on a fence
    pub(super) attached: bool,
}

const READ: [&str; 8] = [
    "DamagedSprite",
    "ThumpSound",
    "HitByCar",
    "Material",
    "Material2",
    "Material3",
    "CornerNorthWall",
    "CornerWestWall",
];

pub(super) fn look(cx: &Cx, o: &MapObjectObject) -> Result<Look, Fail> {
    on(cx.s, o, |_, obj, _, t| {
        let mut l = Look {
            sprite: String::new(),
            north: false,
            west: false,
            thumpable: matches!(obj.kind, ObjectKind::IsoThumpable(_)),
            tree: match &obj.kind {
                ObjectKind::IsoTree(t) => Some((t.damage, t.log_yield)),
                _ => None,
            },
            properties: HashMap::new(),
            attached: false,
        };
        if let Some(s) = obj.sprite.map(|r| t.sprites.sprite(r)) {
            l.sprite = s.name.clone().unwrap_or_default();
            l.north = s.properties.has(F::collideN);
            l.west = s.properties.has(F::collideW);
            l.attached = [F::attachedN, F::attachedW, F::attachedS, F::attachedE]
                .iter()
                .any(|f| s.properties.has(*f));
            for name in READ {
                if let Some(v) = s.properties.get(&t.alias, name) {
                    l.properties.insert(name, v.to_owned());
                }
            }
        }
        Ok(l)
    })
}

/// The hits of the frame, one after the other, as each vehicle's update made them.
pub fn apply_object_hits(cx: &mut Cx) {
    let hits = std::mem::take(&mut *cx.world().object_hits.borrow_mut());
    for h in hits {
        let at = h.object.square;
        if !cx.has_squares_around(at) {
            let chunk = (at.0.div_euclid(8), at.1.div_euclid(8));
            if cx.world().chunks.borrow().contains(&chunk) {
                cx.world().object_hits.borrow_mut().push(h);
            }
            continue;
        }
        if let Err(e) = hit(cx, &h) {
            let line = format!("IsoObject.HitByVehicle {:?}: {e:?}", h.object.square);
            cx.world().log.borrow_mut().push(line);
        }
    }
}

/// zombie.iso.IsoObject.Hit(Vector2, IsoObject, float), and the end of Collision, which is the same for a fence that
/// does not bend
fn hit(cx: &mut Cx, h: &ObjectHit) -> Result<(), Fail> {
    let at = h.object.square;
    let Some(u) = objects_of(cx, at)?.get(h.object.index).cloned() else {
        return Ok(());
    };
    let l = look(cx, map_object(&u)?)?;
    // an earlier hit of the frame changed the square
    if h.object.sprite.as_ref().is_some_and(|s| *s != l.sprite) {
        return Ok(());
    }
    let [x, y] = h.object.center();
    let sound =
        |cx: &Cx, name: &str| play_world_sound(cx, name, [x, y, at.2 as f32], Some(h.speed));
    if let Some((damage, _)) = l.tree {
        // IsoTree.HitByVehicle: `Damage(this.damage)`
        sound(cx, "VehicleHitTree");
        cx.world().add_world_sound([at.0, at.1, at.2], 20, 20);
        let left = (damage as f32 - damage as f32 * 0.05) as i32;
        change(cx.s, map_object(&u)?, |o| {
            if let ObjectKind::IsoTree(t) = &mut o.kind {
                t.damage = left;
            }
            Ok(())
        })?;
        return if left <= 0 {
            topple_tree(cx, &u, None)
        } else {
            Ok(())
        };
    }
    let key = (at, l.sprite.clone());
    let previous = *cx.world().object_damage.borrow().get(&key).unwrap_or(&100);
    // `this.damage -= (short)(amount * 0.1)`
    let mut damage = previous.wrapping_sub((f64::from(h.damage) * 0.1) as i32 as i16);
    cx.world()
        .object_damage
        .borrow_mut()
        .insert(key.clone(), damage);
    sound(cx, "VehicleHitObject");
    // IsoObject.HitByVehicle: triggerMusicIntensityEvent
    if h.driver {
        cx.world().music.borrow_mut().push("VehicleHitObject");
    }
    cx.world().add_world_sound([at.0, at.1, at.2], 20, 20);
    let mut sprite = l.sprite.clone();
    let hit_by_car = l.properties.contains_key("HitByCar");
    let damaged = l.properties.get("DamagedSprite").filter(|s| !s.is_empty());
    if let (true, Some(to)) = (hit_by_car && damage <= 90 && previous > 90, damaged) {
        let r = with_sprites(cx.s, |t| Ok(t.sprites.get_sprite(to)))?;
        change(cx.s, map_object(&u)?, |o| {
            o.sprite = Some(r);
            if let ObjectKind::IsoThumpable(t) = &mut o.kind {
                t.block_all_the_square = false;
            }
            Ok(())
        })?;
        recalc(cx, at)?;
        damage = 50;
        sprite.clone_from(to);
        let mut all = cx.world().object_damage.borrow_mut();
        all.remove(&key);
        all.insert((at, sprite.clone()), damage);
    }
    let breakable = is_breakable(cx, &sprite);
    // HitByVehicle's removal
    if damage <= 40 && hit_by_car && !breakable && !fences_bent::is_bendable(cx, &u)? {
        cx.world().object_damage.borrow_mut().remove(&(at, sprite));
        return transmit_remove(cx.s, cx.t, &held(&u)?);
    }
    if damage > 0 {
        return Ok(());
    }
    // the end of Collision (breakable only) or of Hit (breakable or unbent)
    let (bends, destroys) = if h.collision {
        let bendable = breakable && fences_bent::is_bendable(cx, &u)?;
        (bendable, breakable)
    } else {
        let unbent = fences_bent::is_unbent(cx, &u)?;
        (unbent, breakable || unbent)
    };
    if !bends && !destroys {
        return Ok(());
    }
    let [vx, vy] = h.from;
    let l = look(cx, map_object(&u)?)?;
    let dir = if l.north {
        if vy >= at.1 as f32 {
            D::N
        } else {
            D::S
        }
    } else if vx >= at.0 as f32 {
        D::W
    } else {
        D::E
    };
    if !bends {
        cx.world().object_damage.borrow_mut().remove(&(at, sprite));
        return destroy_fence(cx, &u, dir);
    }
    if fences_bent::bend_stage(cx, &u)? == 0 {
        cx.world()
            .object_damage
            .borrow_mut()
            .insert((at, sprite), 50);
        fences_bent::bend(cx, &u, dir)
    } else {
        fences_bent::smash(cx, &u, dir, -1)
    }
}

/// The square's own object as the removal wants it
pub(super) fn held(u: &Held) -> Result<Rc<MapObjectObject>, Fail> {
    map_object(u)?.weak().upgrade().ok_or_else(super::npe)
}

fn with_fences<R>(
    cx: &Cx,
    f: impl FnOnce(&crate::zombie::iso::broken_fences::BrokenFences) -> R,
) -> Option<R> {
    let Object::Userdata(u) = the(cx.s, "zombie.iso.BrokenFences") else {
        return None;
    };
    let b = u.as_any().downcast_ref::<BrokenFencesObject>()?;
    let b = b.0.borrow();
    Some(f(&b))
}

/// zombie.iso.BrokenFences.isBreakableObject
pub(super) fn is_breakable(cx: &Cx, sprite: &str) -> bool {
    with_fences(cx, |b| b.is_breakable_sprite(sprite)).unwrap_or(false)
}

/// PZArrayUtil.pickRandom(List): a draw only for a list with something in it
pub(super) fn pick(cx: &mut Cx, all: Option<Vec<String>>) -> Result<Option<String>, Fail> {
    let Some(all) = all.filter(|a| !a.is_empty()) else {
        return Ok(None);
    };
    let i = cx.rand(|r| r.next(all.len() as i32))?;
    Ok(all.get(i as usize).cloned())
}

pub(super) fn recalc(cx: &Cx, at: At) -> Result<(), Fail> {
    let grid =
        cx.s.state
            .world_grid
            .borrow()
            .clone()
            .ok_or_else(super::npe)?;
    with_sprites(cx.s, |t| {
        if let Some(q) = grid.borrow_mut().square_mut(at) {
            q.recalc_properties(&t.sprites);
        }
        Ok(())
    })
}

fn step((x, y, z): At, d: D) -> At {
    match d {
        D::N => (x, y - 1, z),
        D::S => (x, y + 1, z),
        D::W => (x - 1, y, z),
        _ => (x + 1, y, z),
    }
}

/// zombie.iso.BrokenFences.destroyFence
pub(super) fn destroy_fence(cx: &mut Cx, u: &Held, dir: D) -> Result<(), Fail> {
    let mut u = u.clone();
    let l = look(cx, map_object(&u)?)?;
    if !is_breakable(cx, &l.sprite) {
        return Ok(());
    }
    let (at, index) = (map_object(&u)?.at, map_object(&u)?.index.get());
    let wood = l
        .properties
        .get("ThumpSound")
        .is_some_and(|s| s == "ZombieThumpWood");
    // getBreakSound of a construction is "BreakObject" too, until a script changes it
    let sound = if wood {
        "ZombieThumpWoodCollapse"
    } else {
        "BreakObject"
    };
    let place = [at.0 as f32 + 0.5, at.1 as f32 + 0.5, at.2 as f32];
    play_world_sound(cx, sound, place, None);
    if l.thumpable {
        transmit_remove(cx.s, cx.t, &held(&u)?)?;
        u = put_object(cx, at, &l.sprite, index as i32)?;
    }
    add_debris(cx, &u, &l, dir)?;
    // setDestroyed: RemoveAttachedAnims, removeBlood, updateSprite
    change(cx.s, map_object(&u)?, |o| {
        o.attached_anim_sprite = None;
        if let Some(save) = &mut o.save {
            save.wall_blood_splats.clear();
        }
        Ok(())
    })?;
    update_sprite(cx, &u, true, true)?;
    let beside: &[D] = match (l.north, l.west) {
        (true, true) => &[D::S, D::E],
        (true, false) => &[D::W, D::E],
        (false, true) => &[D::N, D::S],
        (false, false) => &[],
    };
    for d in beside {
        damage_adjacent(cx, at, *d, dir)?;
    }
    recalc(cx, at)
}

/// `IsoObject.getNew(square, sprite, null, false)` put on its square; -1: last
pub(super) fn put_object(cx: &mut Cx, at: At, sprite: &str, index: i32) -> Result<Held, Fail> {
    let q = square_object(&cx.s.state, at.0, at.1, at.2);
    let square: Held = q.clone();
    let o: Held = new_object(
        cx.s,
        &square,
        "zombie.iso.IsoObject",
        sprite,
        None,
        false,
        None,
    )?;
    add_object(cx.s, &q, &o, index, false)?;
    Ok(o)
}

/// zombie.iso.BrokenFences.updateSprite
pub(super) fn update_sprite(cx: &mut Cx, u: &Held, left: bool, right: bool) -> Result<(), Fail> {
    let o = map_object(u)?;
    let now = look(cx, o)?.sprite;
    let choices = with_fences(cx, |b| {
        let t = b.all_map.get(&now)?.borrow();
        match (left, right) {
            (true, true) => t.self_.clone(),
            (true, false) => t.left.clone(),
            (false, true) => t.right.clone(),
            (false, false) => None,
        }
    });
    if let Some(name) = pick(cx, choices.flatten())? {
        let r = with_sprites(cx.s, |t| Ok(t.sprites.get_sprite(&name)))?;
        change(cx.s, o, |o| {
            o.sprite = Some(r);
            Ok(())
        })?;
        recalc(cx, o.at)?;
    }
    Ok(())
}

/// zombie.iso.BrokenFences.damageAdjacent
fn damage_adjacent(cx: &mut Cx, at: At, d: D, dir: D) -> Result<(), Fail> {
    let north = matches!(d, D::W | D::E);
    // getBreakableObject
    for u in objects_of(cx, step(at, d))? {
        let Ok(o) = map_object(&u) else { continue };
        let l = look(cx, o)?;
        if !is_breakable(cx, &l.sprite) || !(if north { l.north } else { l.west }) {
            continue;
        }
        let left = matches!(d, D::N | D::E);
        let right = matches!(d, D::S | D::W);
        if l.north && l.west && matches!(d, D::S | D::E) {
            return Ok(());
        }
        let broken = with_fences(cx, |b| {
            (
                b.broken_left_map.contains_key(&l.sprite),
                b.broken_right_map.contains_key(&l.sprite),
            )
        });
        let (broken_left, broken_right) = broken.unwrap_or_default();
        return if left && broken_right || right && broken_left {
            destroy_fence(cx, &u, dir)
        } else {
            update_sprite(cx, &u, left, right)
        };
    }
    Ok(())
}

/// zombie.iso.BrokenFences.addDebrisObject
fn add_debris(cx: &mut Cx, u: &Held, l: &Look, dir: D) -> Result<(), Fail> {
    let (at, index) = (map_object(u)?.at, map_object(u)?.index.get());
    let choices = with_fences(cx, |b| {
        let t = b.all_map.get(&l.sprite)?.borrow();
        match dir {
            D::N => t.debris_n.clone(),
            D::S => t.debris_s.clone(),
            D::W => t.debris_w.clone(),
            _ => t.debris_e.clone(),
        }
    });
    let name = pick(cx, choices.flatten())?;
    let to = if matches!(dir, D::N | D::W) {
        step(at, dir)
    } else {
        at
    };
    let Some(name) = name else { return Ok(()) };
    let grid =
        cx.s.state
            .world_grid
            .borrow()
            .clone()
            .ok_or_else(super::npe)?;
    let floor = with_sprites(cx.s, |t| {
        let mut grid = grid.borrow_mut();
        Ok(grid
            .square_mut(to)
            .is_some_and(|q| q.treat_as_solid_floor(&t.alias)))
    })?;
    if floor {
        put_object(cx, to, &name, if to == at { index as i32 } else { -1 })?;
        add_items(cx, l, to)?;
    }
    Ok(())
}

/// `square.AddWorldInventoryItem(CreateItem(type), Rand.Next(0, 0.5), Rand.Next(0, 0.5), 0)`
pub(super) fn drop_near(cx: &mut Cx, at: At, item: &str) -> Result<(), Fail> {
    let Some(item) = cx.create_item(item)? else {
        return Ok(());
    };
    let x = cx.rand(|r| r.next_float(0.0, 0.5))?;
    let y = cx.rand(|r| r.next_float(0.0, 0.5))?;
    let q = square_object(&cx.s.state, at.0, at.1, at.2);
    crate::zombie::lua::floor_items::add_world_inventory_item(cx.s, &q, &item, (x, y, 0.0))
}

/// zombie.iso.BrokenFences.addItems
pub(super) fn add_items(cx: &mut Cx, l: &Look, at: At) -> Result<(), Fail> {
    let made_of = |what: &str| {
        let all = ["Material", "Material2", "Material3"];
        all.iter()
            .any(|m| l.properties.get(m).is_some_and(|v| v == what))
    };
    if made_of("Wood") {
        drop_near(cx, at, "Base.UnusableWood")?;
        if cx.rand(|r| r.next_bool(5))? {
            drop_near(cx, at, "Base.UnusableWood")?;
        }
    }
    let rest: [(&str, i32, &[&str]); 6] = [
        ("MetalBars", 2, &["Base.MetalBar"]),
        ("MetalWire", 3, &["Base.Wire"]),
        ("MetalPlates", 2, &["Base.SheetMetal", "Base.NutsBolts"]),
        ("MetalScrap", 2, &["Base.SteelChunk", "Base.SteelPiece"]),
        ("Nails", 2, &["Base.Nails"]),
        ("Screws", 2, &["Base.Screws"]),
    ];
    for (material, chance, items) in rest {
        if made_of(material) && cx.rand(|r| r.next_bool(chance))? {
            for item in items {
                drop_near(cx, at, item)?;
            }
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoTree.toppleTree(owner). The light and the sight of the place follow the changed square
pub(in crate::zombie::lua) fn topple_tree(
    cx: &mut Cx,
    u: &Held,
    owner: Option<&Rc<IsoPlayerObject>>,
) -> Result<(), Fail> {
    let l = look(cx, map_object(u)?)?;
    let at = map_object(u)?.at;
    transmit_remove(cx.s, cx.t, &held(u)?)?;
    if let Some(p) = owner {
        crate::zombie::lua::timed_action::play_sound(cx.s, p, "FallingTree".into())?;
    }
    drop_wood(cx, at, &l)?;
    // CellLoader.DoTileObjectCreation of a sprite without a class of its own
    if let Some(tree) = JUMBOS.get(&l.sprite) {
        put_object(cx, at, &tree.stump, -1)?;
        recalc(cx, at)?;
    }
    cx.trigger("OnContainerUpdate", &[])
}

/// zombie.iso.objects.IsoTree.dropWood
fn drop_wood(cx: &mut Cx, at: At, l: &Look) -> Result<(), Fail> {
    let name = l.sprite.as_str();
    let lower = name.to_lowercase();
    let is = |all: &[&str]| all.contains(&name);
    let acorn = lower.contains("oak")
        || is(&[
            "vegetation_trees_01_13",
            "vegetation_trees_01_14",
            "vegetation_trees_01_15",
        ]);
    let pinecone = lower.contains("pine")
        || is(&[
            "vegetation_trees_01_08",
            "vegetation_trees_01_09",
            "vegetation_trees_01_010",
            "vegetation_trees_01_011",
        ]);
    let holly = lower.contains("holly") && {
        let season = with_erosion(cx.s, |m| Ok(m.season.get_season_name().to_owned()))?;
        season == "Autumn" || season == "Winter"
    };
    let planks = l.tree.map_or(0, |t| t.1);
    let roll = (6 - planks).min(4);
    let drop = |cx: &mut Cx, item: &str| match cx.create_item(item)? {
        Some(i) => cx.drop_item(at, &i),
        None => Ok(()),
    };
    if planks == 1 {
        drop(cx, "Base.TreeBranch2")?;
    }
    if planks == 2 {
        drop(cx, "Base.Sapling")?;
        drop(cx, "Base.Log")?;
    }
    if planks > 2 {
        for i in 0..planks - 1 {
            drop(cx, "Base.Log")?;
            let more = [
                (i > 2, roll, "Base.LargeBranch"),
                (i > 2, roll / 2, "Base.Sapling"),
                (acorn, roll * 2, "Base.Acorn"),
                (pinecone, roll, "Base.Pinecone"),
                (holly, roll * 2, "Base.HollyBerry"),
            ];
            for (may, chance, item) in more {
                if may && cx.rand(|r| r.next_bool(chance))? {
                    drop(cx, item)?;
                }
            }
        }
    }
    for _ in 0..planks {
        if cx.rand(|r| r.next_bool(roll))? {
            drop(cx, "Base.TreeBranch2")?;
        }
        if cx.rand(|r| r.next_bool(roll))? {
            drop(cx, "Base.Twigs")?;
        }
    }
    drop(cx, "Base.Splinters")
}
