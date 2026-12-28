//! zombie.iso.objects.IsoBarricade as the scripts work on it (ISBarricadeAction, ISUnbarricadeAction, the build
//! recipes): boards, bars and sheets of metal put on and taken off a door, a window or a frame.
use std::rc::Rc;

use super::building::{add_object, change};
use super::crafting::item_ops;
use super::exposed_doors::{
    as_player, beyond, map_object, north_of, object_at, on, player_arg, receiver, At,
};
use super::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_int, type_error, want_args, ArrayListObject,
};
use super::exposed_player::{square_object, with_tables, IsoPlayerObject, MapObjectObject};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::item_place::{loose_item, read_item};
use super::new_game_player::{create_item, perk_level};
use super::object_state::method;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoBarricade, IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

const BARRICADE: &str = "zombie.iso.objects.IsoBarricade";

type Held = Rc<dyn Userdata>;

/// The levels 2 to 10 of zombie.characters.IsoGameCharacter.getBarricadeStrengthMod
fn level_mod(level: i32) -> Option<f32> {
    const MODS: [f32; 9] = [1.1, 1.14, 1.18, 1.22, 1.26, 1.3, 1.34, 1.4, 1.5];
    usize::try_from(level - 2)
        .ok()
        .and_then(|i| MODS.get(i))
        .copied()
}

/// zombie.characters.IsoGameCharacter.getBarricadeStrengthMod
fn strength_mod(p: &IsoPlayerObject) -> f32 {
    level_mod(perk_level(p, "Woodwork")).unwrap_or(1.0)
}

/// zombie.characters.IsoGameCharacter.getMetalBarricadeStrengthMod
fn metal_strength_mod(p: &IsoPlayerObject) -> f32 {
    level_mod(perk_level(p, "MetalWelding")).unwrap_or_else(|| strength_mod(p))
}

fn barricade(s: &JavaStatics, u: &Held) -> Result<IsoBarricade, Fail> {
    on(s, map_object(u)?, |_, o, _, _| match &o.kind {
        ObjectKind::IsoBarricade(b) => Ok(b.clone()),
        _ => Err(npe()),
    })
}

/// The changed health, and with `sprite` zombie.iso.objects.IsoBarricade.updateSprite
fn put(s: &JavaStatics, u: &Held, b: IsoBarricade, sprite: bool) -> Result<(), Fail> {
    let name = b.sprite_name();
    let r = with_sprites(s, |t| Ok(name.map(|n| t.sprites.get_sprite(&n))))?;
    change(s, map_object(u)?, |o| {
        o.kind = ObjectKind::IsoBarricade(b);
        if sprite {
            o.sprite = r;
        }
        Ok(())
    })
}

/// `(int)((float)item.getCondition() / item.getConditionMax() * full)`, `full_new` without an item, then the
/// character's part
fn health_of(
    item: Option<&Held>,
    full_new: i32,
    full: f32,
    strength: Option<f32>,
) -> Result<i32, Fail> {
    let mut health = full_new;
    if let Some(item) = item {
        let (condition, max) = item_ops::conditions(item)?;
        health = (condition as f32 / max as f32 * full) as i32;
    }
    if let Some(m) = strength {
        health = (health as f32 * m) as i32;
    }
    Ok(health)
}

/// zombie.iso.objects.IsoBarricade.addPlank(chr, plank)
fn add_plank(
    s: &JavaStatics,
    u: &Held,
    p: Option<&IsoPlayerObject>,
    plank: Option<&Held>,
) -> Result<(), Fail> {
    let mut b = barricade(s, u)?;
    if !(b.is_wooden() && b.num_planks() < 4) {
        return Ok(());
    }
    let health = health_of(plank, 1000, 1000.0, p.map(strength_mod))?;
    if let Some(h) = b.plank_health.iter_mut().find(|h| **h <= 0) {
        *h = health;
    }
    put(s, u, b, true)
}

/// zombie.iso.objects.IsoBarricade.addMetalBar: 3000 for a new one, but a used bar counts out of 5000
fn add_metal_bar(
    s: &JavaStatics,
    u: &Held,
    p: Option<&IsoPlayerObject>,
    bar: Option<&Held>,
) -> Result<(), Fail> {
    let mut b = barricade(s, u)?;
    if b.num_planks() > 0 || b.metal_health > 0 || b.metal_bar_health > 0 {
        return Ok(());
    }
    b.metal_bar_health = health_of(bar, 3000, 5000.0, p.map(metal_strength_mod))?;
    put(s, u, b, true)
}

/// zombie.iso.objects.IsoBarricade.addMetal
fn add_metal(
    s: &JavaStatics,
    u: &Held,
    p: Option<&IsoPlayerObject>,
    metal: Option<&Held>,
) -> Result<(), Fail> {
    let mut b = barricade(s, u)?;
    if b.num_planks() > 0 || b.metal_health > 0 {
        return Ok(());
    }
    b.metal_health = health_of(metal, 5000, 5000.0, p.map(metal_strength_mod))?;
    put(s, u, b, true)
}

/// `InventoryItemFactory.CreateItem(type)`
fn new_item(s: &Rc<JavaStatics>, t: &mut KahluaThread, name: &str) -> Result<Held, Fail> {
    loose_item(create_item(s, t, name)?.ok_or_else(npe)?)
}

/// `square.RemoveTileObject(this)`
fn off_square(s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Held) -> Result<(), Fail> {
    let (x, y, z) = map_object(u)?.at;
    let q = square_object(&s.state, x, y, z);
    super::floor_items::remove_tile_object(s, t, &q, u).map(drop)
}

/// zombie.iso.objects.IsoBarricade.removePlank: the last plank, in the state it is
fn remove_plank(s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Held) -> Result<Option<Held>, Fail> {
    let mut b = barricade(s, u)?;
    let Some(i) = b.plank_health.iter().rposition(|h| *h > 0) else {
        return Ok(None);
    };
    let f = (b.plank_health[i] as f32 / 1000.0).min(1.0);
    let item = new_item(s, t, "Base.Plank")?;
    let max = item_ops::conditions(&item)?.1;
    item_ops::set_condition(s, t, &item, (max as f32 * f).max(1.0) as i32, true)?;
    b.plank_health[i] = 0;
    let none = b.num_planks() == 0;
    // before the removal, whose events a script may answer by asking the barricade
    put(s, u, b, !none)?;
    if none {
        off_square(s, t, u)?;
    }
    Ok(Some(item))
}

/// zombie.iso.objects.IsoBarricade.removeMetalBar (its item has a condition of at most 1, as in the original) and
/// removeMetal
fn remove_metal(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Held,
    bar: bool,
) -> Result<Option<Held>, Fail> {
    let mut b = barricade(s, u)?;
    let health = if bar {
        &mut b.metal_bar_health
    } else {
        &mut b.metal_health
    };
    if *health <= 0 {
        return Ok(None);
    }
    let f = (*health as f32 / if bar { 3000.0 } else { 5000.0 }).min(1.0);
    *health = 0;
    put(s, u, b, false)?;
    let item = new_item(
        s,
        t,
        if bar {
            "Base.MetalBar"
        } else {
            "Base.SheetMetal"
        },
    )?;
    let of_max = item_ops::conditions(&item)?.1 as f32 * f;
    let condition = if bar {
        of_max.min(1.0)
    } else {
        of_max.max(1.0)
    };
    item_ops::set_condition(s, t, &item, condition as i32, true)?;
    off_square(s, t, u)?;
    Ok(Some(item))
}

/// zombie.iso.objects.IsoBarricade.getHealth: the planks' is an average in whole numbers
fn health(b: &IsoBarricade) -> i32 {
    if b.metal_health > 0 {
        return b.metal_health;
    }
    if b.metal_bar_health > 0 {
        return b.metal_bar_health;
    }
    let planks = b.plank_health.iter().filter(|h| **h > 0);
    match b.num_planks() as i32 {
        0 => 0,
        n => planks.sum::<i32>() / n,
    }
}

/// zombie.iso.objects.IsoBarricade.getMaxHealth
fn max_health(b: &IsoBarricade) -> i32 {
    if b.metal_health > 0 {
        5000
    } else if b.metal_bar_health > 0 {
        3000
    } else if b.num_planks() > 0 {
        1000
    } else {
        5000
    }
}

/// zombie.iso.objects.IsoBarricade.GetBarricadeOnSquare
pub(super) fn on_square<G: GetSquare>(g: &G, at: At, dir: D) -> Option<(At, usize)> {
    let q = g.get_grid_square(at.0, at.1, at.2)?;
    let i = q.objects.iter().position(|o| {
        o.special && matches!(&o.kind, ObjectKind::IsoBarricade(b) if b.direction == dir)
    })?;
    Some((at, i))
}

fn curtain_of(dir: D) -> Option<T> {
    match dir {
        D::W => Some(T::curtainW),
        D::N => Some(T::curtainN),
        D::E => Some(T::curtainE),
        D::S => Some(T::curtainS),
        _ => None,
    }
}

/// zombie.iso.objects.IsoBarricade.AddBarricadeToObject(to, addOpposite), with getNewBarricadeIndex
fn add_to_object(
    s: &Rc<JavaStatics>,
    to: &MapObjectObject,
    opposite: bool,
) -> Result<Object, Fail> {
    let own = to.at;
    let (at, dir, old, index) = on(s, to, |_, o, g, t| {
        let north = north_of(o).ok_or_else(npe)?;
        let (at, dir) = match (north, opposite) {
            (true, false) => (own, D::N),
            (true, true) => (beyond(own, true), D::S),
            (false, false) => (own, D::W),
            (false, true) => (beyond(own, false), D::E),
        };
        let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
            return Ok((at, dir, None, None));
        };
        let index = if at == own {
            // `indexOf(object) + 1`
            to.index.get().wrapping_add(1) as i32
        } else {
            let curtain = q.objects.iter().position(|o| {
                matches!(o.kind, ObjectKind::IsoCurtain(_))
                    && Some(o.get_type(&t.sprites)) == curtain_of(dir)
            });
            let floor = || {
                let is = |o: &IsoObject| o.has_property(&t.sprites, F::solidfloor);
                q.objects.iter().rposition(is).map(|i| i + 1)
            };
            curtain.or_else(floor).map_or(-1, |i| i as i32)
        };
        Ok((at, dir, on_square(g, at, dir), Some(index)))
    })?;
    if old.is_some() {
        return object_at(s, at, old.map(|(_, i)| i));
    }
    let Some(index) = index else {
        return Ok(Object::Nil);
    };
    let b = IsoBarricade {
        direction: dir,
        plank_health: [0; 4],
        metal_health: 0,
        metal_bar_health: 0,
    };
    let u = MapObjectObject::loose(at, BARRICADE);
    let object = IsoObject::new(ObjectKind::IsoBarricade(b), None);
    *u.loose.object.borrow_mut() = Some(Box::new(object));
    let held: Held = u;
    let q = square_object(&s.state, at.0, at.1, at.2);
    add_object(s, &q, &held, index, true)?;
    Ok(Object::Userdata(held))
}

/// zombie.iso.objects.IsoBarricade.AddBarricadeToObject(to, chr): on the side the character is
fn add_for(s: &Rc<JavaStatics>, to: &MapObjectObject, p: &IsoPlayerObject) -> Result<Object, Fail> {
    let (x, y) = {
        let p = p.player.borrow();
        (p.character.moving.x, p.character.moving.y)
    };
    let north = on(s, to, |_, o, _, _| north_of(o).ok_or_else(npe))?;
    let opposite = if north {
        y < to.at.1 as f32
    } else {
        x < to.at.0 as f32
    };
    add_to_object(s, to, opposite)
}

/// The InventoryItem at argument `i`; None for nil
fn item_arg(cf: &FrameRef, i: i32) -> Result<Option<Held>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            super::item_place::item_of(&u)?;
            Ok(Some(u))
        }
        o => Err(type_error("InventoryItem", &o)),
    }
}

fn give(cf: &FrameRef, item: Option<Held>) -> Ret {
    ret(cf, item.map_or(Object::Nil, Object::Userdata))
}

type Adder = fn(&JavaStatics, &Held, Option<&IsoPlayerObject>, Option<&Held>) -> Result<(), Fail>;

fn add_with(s: &JavaStatics, cf: &FrameRef, n: i32, f: Adder) -> Ret {
    want_args(n, true, 2)?;
    let u = receiver(cf)?;
    let p = player_arg(cf, 1)?;
    let p = p.as_ref().map(as_player).transpose()?;
    f(s, &u, p, item_arg(cf, 2)?.as_ref())?;
    Ok(0)
}

/// zombie.iso.objects.IsoBarricade.addFromCraftRecipe
fn add_from_craft_recipe(
    s: &JavaStatics,
    u: &Held,
    p: Option<&IsoPlayerObject>,
    items: &[Object],
) -> Result<(), Fail> {
    for item in items {
        let Object::Userdata(item) = item else {
            return Err(npe());
        };
        match read_item(item, |i| Ok(i.full_type.clone()))?.as_str() {
            "Base.Plank" => add_plank(s, u, p, Some(item))?,
            "Base.MetalBar" | "Base.IronBar" | "Base.SteelBar" => {
                add_metal_bar(s, u, p, Some(item))?;
            }
            "Base.SheetMetal" => add_metal(s, u, p, Some(item))?,
            _ => {}
        }
    }
    Ok(())
}

fn barricade_method(name: &str) -> Option<Imp> {
    Some(match name {
        // addPlank(chr) makes a plank of its own
        "addPlank" => |s, t, cf, n| {
            if n == 3 {
                return add_with(s, cf, n, add_plank);
            }
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let p = player_arg(cf, 1)?;
            let p = p.as_ref().map(as_player).transpose()?;
            let plank = new_item(s, t, "Base.Plank")?;
            add_plank(s, &u, p, Some(&plank))?;
            Ok(0)
        },
        "addMetal" => |s, _, cf, n| add_with(s, cf, n, add_metal),
        "addMetalBar" => |s, _, cf, n| add_with(s, cf, n, add_metal_bar),
        "removePlank" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = remove_plank(s, t, &receiver(cf)?)?;
            give(cf, item)
        },
        "removeMetal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = remove_metal(s, t, &receiver(cf)?, false)?;
            give(cf, item)
        },
        "removeMetalBar" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = remove_metal(s, t, &receiver(cf)?, true)?;
            give(cf, item)
        },
        "getHealth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = barricade(s, &receiver(cf)?)?;
            ret_int(cf, health(&b))
        },
        "getMaxHealth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = barricade(s, &receiver(cf)?)?;
            ret_int(cf, max_health(&b))
        },
        // IsoBarricade.setHealth: what stands on it, held to its highest; the sprite stays
        "setHealth" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            let u = receiver(cf)?;
            let mut b = barricade(s, &u)?;
            if b.metal_health > 0 {
                b.metal_health = v.clamp(0, 5000);
            } else if b.metal_bar_health > 0 {
                b.metal_bar_health = v.clamp(0, 3000);
            } else {
                for h in b.plank_health.iter_mut().filter(|h| **h > 0) {
                    *h = v.clamp(0, 1000);
                }
            }
            put(s, &u, b, false)?;
            Ok(0)
        },
        "addFromCraftRecipe" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let p = player_arg(cf, 1)?;
            let p = p.as_ref().map(as_player).transpose()?;
            let items = list_arg(cf, 2)?;
            add_from_craft_recipe(s, &u, p, &values(&items))?;
            Ok(0)
        },
        _ => return None,
    })
}

/// A java.util.ArrayList
fn list_arg(cf: &FrameRef, i: i32) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<ArrayListObject>() => Ok(u),
        Object::Nil => Err(npe()),
        o => Err(type_error("ArrayList", &o)),
    }
}

fn values(u: &Held) -> Vec<Object> {
    let list = u.as_any().downcast_ref::<ArrayListObject>();
    list.map_or_else(Vec::new, |l| l.0.borrow().clone())
}

/// zombie.iso.objects.interfaces.BarricadeAble.addBarricadesFromCraftRecipe(chr, items, craftRecipeData, opposite):
/// a build cheat brings no items, and the recipe then says what to make
fn add_barricades_from_craft_recipe(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Ret {
    want_args(n, true, 4)?;
    let u = receiver(cf)?;
    let p = player_arg(cf, 1)?;
    let p = p.as_ref().map(as_player).transpose()?;
    let list = list_arg(cf, 2)?;
    if values(&list).is_empty() {
        let Object::Userdata(data) = cf.get(3) else {
            return Err(npe());
        };
        let recipe = match method(s, t, &data, "getRecipe", &[])? {
            Object::Userdata(r) => r,
            _ => return Err(npe()),
        };
        let mut can = |name: &str| {
            let v = method(s, t, &recipe, "canUseItem", &[Object::str(name)])?;
            Ok::<_, Fail>(matches!(v, Object::Boolean(true)))
        };
        let kind = if can("Base.SheetMetal")? {
            "Base.SheetMetal"
        } else if can("Base.MetalBar")? {
            "Base.MetalBar"
        } else {
            "Base.Plank"
        };
        let item = new_item(s, t, kind)?;
        if let Some(l) = list.as_any().downcast_ref::<ArrayListObject>() {
            l.0.borrow_mut().push(Object::Userdata(item));
        }
    }
    let made = add_to_object(s, map_object(&u)?, bool_arg(cf, 4)?)?;
    if let Object::Userdata(b) = &made {
        add_from_craft_recipe(s, b, p, &values(&list))?;
    }
    ret(cf, made)
}

/// The barricade on one side of a door, a window, a frame or an IsoThumpable
fn on_side(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, opposite: bool) -> Ret {
    want_args(n, true, 0)?;
    let u = receiver(cf)?;
    let own = map_object(&u)?.at;
    let found = on(s, map_object(&u)?, |_, o, g, _| {
        let north = north_of(o).ok_or_else(npe)?;
        Ok(match (north, opposite) {
            (true, false) => on_square(g, own, D::N),
            (false, false) => on_square(g, own, D::W),
            (true, true) => on_square(g, beyond(own, true), D::S),
            (false, true) => on_square(g, beyond(own, false), D::E),
        })
    })?;
    let v = match found {
        Some((at, i)) => object_at(s, at, Some(i))?,
        None => Object::Nil,
    };
    ret(cf, v)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    let class = class.strip_prefix("zombie.iso.objects.")?;
    if class == "IsoBarricade" {
        return barricade_method(name);
    }
    if !matches!(
        class,
        "IsoDoor" | "IsoWindow" | "IsoWindowFrame" | "IsoThumpable"
    ) {
        return None;
    }
    Some(match name {
        "getBarricadeOnSameSquare" => |s, _, cf, n| on_side(s, cf, n, false),
        "getBarricadeOnOppositeSquare" => |s, _, cf, n| on_side(s, cf, n, true),
        "addBarricadesFromCraftRecipe" => add_barricades_from_craft_recipe,
        _ => return None,
    })
}

/// The object at argument `i` and whether it is one that can be barricaded
fn target(cf: &FrameRef, i: i32) -> Result<Option<Held>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            map_object(&u)?;
            Ok(Some(u))
        }
        o => Err(type_error("BarricadeAble", &o)),
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != BARRICADE {
        return None;
    }
    Some(match name {
        // AddBarricadeToObject(to, boolean) and (to, chr)
        "AddBarricadeToObject" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let to = target(cf, 0)?;
            let v = if let Object::Boolean(opposite) = cf.get(1) {
                add_to_object(s, map_object(&to.ok_or_else(npe)?)?, opposite)?
            } else {
                match (to, player_arg(cf, 1)?) {
                    (Some(to), Some(p)) => add_for(s, map_object(&to)?, as_player(&p)?)?,
                    _ => Object::Nil,
                }
            };
            ret(cf, v)
        },
        // GetBarricadeForCharacter and GetBarricadeOppositeCharacter (obj, chr)
        "GetBarricadeForCharacter" => |s, _, cf, n| beside(s, cf, n, false),
        "GetBarricadeOppositeCharacter" => |s, _, cf, n| beside(s, cf, n, true),
        _ => return None,
    })
}

/// zombie.iso.objects.IsoBarricade.GetBarricadeForCharacter; `other`: GetBarricadeOppositeCharacter
fn beside(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, other: bool) -> Ret {
    want_args(n, false, 2)?;
    let Some(to) = target(cf, 0)? else {
        return ret(cf, Object::Nil);
    };
    let m = map_object(&to)?;
    let north = on(s, m, |_, o, _, _| north_of(o).ok_or_else(npe))?;
    let across = match player_arg(cf, 1)? {
        Some(p) => {
            let p = as_player(&p)?.player.borrow();
            if north {
                p.character.moving.y < m.at.1 as f32
            } else {
                p.character.moving.x < m.at.0 as f32
            }
        }
        None => false,
    };
    let (at, dir) = match (across != other, north) {
        (true, true) => (beyond(m.at, true), D::S),
        (true, false) => (beyond(m.at, false), D::E),
        (false, true) => (m.at, D::N),
        (false, false) => (m.at, D::W),
    };
    let found = with_tables(s, |g, _| Ok(on_square(g, at, dir)))?;
    let v = match found {
        Some((at, i)) => object_at(s, at, Some(i))?,
        None => Object::Nil,
    };
    ret(cf, v)
}
