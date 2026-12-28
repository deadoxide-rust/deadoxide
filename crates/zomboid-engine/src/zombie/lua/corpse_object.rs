//! zombie.iso.objects.IsoDeadBody as a Lua value of the menu session. The world scene owns the corpses (it makes, saves
//! and loads them with their chunks) and tells the session those near the player; what Lua takes from one goes back as
//! `WorldRequest::Corpse`. Ownership restructured: in the original both are the one IsoWorld.
//! What an animal's has besides is in `animals::corpse`.
//! NOT PORTED: a person's corpse as an item (carrying, burying, burning it), Say, and its mod data's way back.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_doors::{map_object, WorldRequest};
use super::exposed_item_container::{parent_object, MapContainerObject};
use super::exposed_methods::{
    float_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, want_args, ArrayListObject,
};
use super::exposed_player::{square_xyz, IsoPlayerObject, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::floor_items::with_factory;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::objects::animal_body::AnimalBody;
use crate::zombie::iso::objects::iso_dead_body::{IsoDeadBody, ItemPlace};

/// The corpses near the player, by chunk, in the order of their squares' `staticMovingObjects`.
pub type NearCorpses = std::collections::HashMap<(i32, i32), Vec<Rc<MapObjectObject>>>;

pub struct CorpseFields {
    /// As the world scene has it; its container is the object's own
    body: IsoDeadBody,
    /// `wornItems` and `attachedItems`: the item by its id
    worn: Vec<ItemPlace>,
    attached: Vec<ItemPlace>,
    /// The world scene was asked for the loot: the items there were
    asked: RefCell<Option<Vec<i32>>>,
    /// What an animal's corpse changes: `body` has it as it was made
    pub(super) animal: RefCell<Option<Box<AnimalBody>>>,
    pub(super) animal_rot_stage_at_death: Cell<i32>,
    pub(super) death_time: Cell<f32>,
    /// `x`, `y`, `z`
    pub(super) pos: Cell<[f32; 3]>,
    pub(super) on_hook: Cell<bool>,
    /// `createdCorpseItem`
    pub(super) item: RefCell<Option<Rc<dyn crate::se::krka::kahlua::vm::object::Userdata>>>,
}

fn ids(c: &MapContainerObject) -> Vec<i32> {
    c.c.borrow().items.iter().map(|i| i.id).collect()
}

impl CorpseFields {
    pub(super) fn body(&self) -> &IsoDeadBody {
        &self.body
    }
    /// IsoDeadBody.place of the corpse where it lies now
    pub(super) fn place(&self) -> [f32; 4] {
        let [x, y, z] = self.pos.get();
        [x, y, z, self.body.angle]
    }
    /// `body` with what changed since, but for its container and its mod data
    pub(super) fn now(&self) -> IsoDeadBody {
        let mut body = self.body.clone();
        body.animal.clone_from(&self.animal.borrow());
        body.animal_rot_stage_at_death = self.animal_rot_stage_at_death.get();
        body.death_time = self.death_time.get();
        [body.moving.x, body.moving.y, body.moving.z] = self.pos.get();
        body
    }
    /// Nothing of the corpse goes to the world scene while that makes its loot.
    pub(super) fn waits(&self) -> bool {
        self.asked.borrow().is_some()
    }
    /// The corpse with `c` as its container (IsoDeadBody.checkClothing: what was worn and left it is worn no more).
    pub(super) fn request(
        &self,
        s: &JavaStatics,
        at: (i32, i32, i32),
        c: &MapContainerObject,
        not_written: &mut Vec<String>,
    ) -> Result<WorldRequest, Fail> {
        let mut body = self.now();
        with_factory(s, |factory| {
            let c = c.c.borrow();
            body.set_container(&c, &self.worn, &self.attached, factory, not_written)
        })?;
        Ok(WorldRequest::Corpse {
            at,
            body: Box::new(body),
        })
    }
    /// The world scene's corpse holds the loot asked for. What Lua took meanwhile stays taken.
    fn take_loot(&self, mine: &MapContainerObject, now: &IsoDeadBody) -> bool {
        let Some(from) = now.container.as_ref().filter(|c| c.explored) else {
            return false;
        };
        let Some(before) = self.asked.borrow_mut().take() else {
            return false;
        };
        let left = ids(mine);
        let mut c = from.clone();
        c.items
            .retain(|i| left.contains(&i.id) || !before.contains(&i.id));
        mine.changed.set(c.items.len() != from.items.len());
        *mine.c.borrow_mut() = c;
        mine.lists.borrow_mut().clear();
        true
    }
}

fn floor(v: f32) -> i32 {
    v.floor() as i32
}

pub(super) fn made(body: IsoDeadBody) -> Rc<MapObjectObject> {
    let m = &body.moving;
    let at = (floor(m.x), floor(m.y), floor(m.z));
    MapObjectObject::corpse(
        at,
        CorpseFields {
            worn: body.places(&body.worn_items),
            attached: body.places(&body.attached_items),
            animal: RefCell::new(body.animal.clone()),
            animal_rot_stage_at_death: Cell::new(body.animal_rot_stage_at_death),
            death_time: Cell::new(body.death_time),
            pos: Cell::new([body.moving.x, body.moving.y, body.moving.z]),
            on_hook: Cell::new(false),
            item: RefCell::new(None),
            body,
            asked: RefCell::new(None),
        },
    )
}

/// `staticMovingObjects` of a square.
pub(super) fn on_square(s: &JavaStatics, at: (i32, i32, i32)) -> Vec<Rc<MapObjectObject>> {
    let key = (at.0.div_euclid(8), at.1.div_euclid(8));
    let near = s.state.corpses.borrow();
    let here = near.get(&key).into_iter().flatten();
    here.filter(|o| o.at == at).cloned().collect()
}

impl MenuSession {
    /// The corpses of the chunks near the player that changed, as the world scene has them. An object Lua knows stays the
    /// same one, with what Lua did to its container.
    pub fn follow_corpses(&self, chunks: Vec<((i32, i32), Vec<IsoDeadBody>)>) {
        let s = &self.lm.statics;
        let mut dirty = false;
        for (chunk, bodies) in chunks {
            let mut near = s.state.corpses.borrow_mut();
            let mut before = near.remove(&chunk).unwrap_or_default();
            let mut now = Vec::new();
            for body in bodies {
                let same = |o: &Rc<MapObjectObject>| {
                    (o.corpse.as_ref()).is_some_and(|c| c.place() == body.place())
                };
                let Some(i) = before.iter().position(same) else {
                    dirty = true;
                    now.push(made(body));
                    continue;
                };
                let o = before.remove(i);
                if let (Some(c), Ok(own)) = (&o.corpse, o.containers(s)) {
                    dirty |= own.first().is_some_and(|m| c.take_loot(m, &body));
                }
                now.push(o);
            }
            dirty |= !before.is_empty();
            near.insert(chunk, now);
        }
        if let Some(p) = self.world_load.player0.as_ref().filter(|_| dirty) {
            p.inv_page_dirty.set(true);
        }
    }
}

/// ItemPickerJava.fillContainer of a corpse's container: the loot tables and the draws are the world scene's, whose
/// corpse comes back filled. NOT PORTED: the other containers, which are filled before their chunk is saved.
pub(super) fn fill_container(s: &JavaStatics, container: &Object) -> Result<(), Fail> {
    let Object::Userdata(u) = container else {
        return Ok(());
    };
    let Some(o) = parent_object(u) else {
        return Ok(());
    };
    let (Some(corpse), Some(m)) = (&o.corpse, u.as_any().downcast_ref::<MapContainerObject>())
    else {
        return Ok(());
    };
    if corpse.body.was_skeleton || m.c.borrow().explored || corpse.waits() {
        return Ok(());
    }
    *corpse.asked.borrow_mut() = Some(ids(m));
    s.state
        .world_requests
        .borrow_mut()
        .push(WorldRequest::FillCorpse {
            at: o.at,
            place: corpse.place(),
        });
    Ok(())
}

/// The corpse a method is called on.
fn receiver<R>(
    cf: &FrameRef,
    f: impl FnOnce(&MapObjectObject, &IsoDeadBody) -> R,
) -> Result<R, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    let o = map_object(&u)?;
    Ok(f(o, &o.corpse.as_ref().ok_or_else(npe)?.body))
}

fn position(cf: &FrameRef) -> Result<[f32; 3], Fail> {
    let at = receiver(cf, |o, _| o.corpse.as_ref().map(|c| c.pos.get()))?;
    at.ok_or_else(npe)
}

macro_rules! getter {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = receiver(cf, |_, b| $f(b))?;
            $ret(cf, v)
        }
    };
}

/// zombie.iso.IsoMovingObject.DistToSquared(IsoMovingObject) and (float, float)
fn dist_to_squared(cf: &FrameRef, n: i32) -> Ret {
    let (x, y) = if n == 2 {
        let Object::Userdata(u) = cf.get(1) else {
            return Err(npe());
        };
        if let Some(p) = u.as_any().downcast_ref::<IsoPlayerObject>() {
            let p = p.player.borrow();
            (p.character.moving.x, p.character.moving.y)
        } else {
            let o = map_object(&u)?;
            let [x, y, _] = o.corpse.as_ref().ok_or_else(npe)?.pos.get();
            (x, y)
        }
    } else {
        want_args(n, true, 2)?;
        (float_arg(cf, 1)?, float_arg(cf, 2)?)
    };
    let [bx, by, _] = position(cf)?;
    let (dx, dy) = (bx - x, by - y);
    ret_float(cf, dx * dx + dy * dy)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.iso.IsoGridSquare" {
        return square_method(name);
    }
    if class != "zombie.iso.objects.IsoDeadBody" {
        return None;
    }
    Some(match name {
        // IsoMovingObject.getX / getY / getZ
        "getX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, position(cf)?[0])
        },
        "getY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, position(cf)?[1])
        },
        "getZ" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, position(cf)?[2])
        },
        "isFemale" => getter!(ret_bool, |b: &IsoDeadBody| b.female),
        // IsoDeadBody.isZombie: `wasZombie`
        "isZombie" => getter!(ret_bool, |b: &IsoDeadBody| b.was_zombie),
        "isCrawling" => getter!(ret_bool, |b: &IsoDeadBody| b.crawling),
        "isFakeDead" => getter!(ret_bool, |b: &IsoDeadBody| b.fake_dead),
        "isFallOnFront" => getter!(ret_bool, |b: &IsoDeadBody| b.fall_on_front),
        "getAngle" => getter!(ret_float, |b: &IsoDeadBody| b.angle),
        "getOutfitName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = receiver(cf, |_, b| b.outfit.clone())?;
            ret_str(cf, v.as_deref())
        },
        // IsoMovingObject.getStaticMovingObjectIndex: its place in the square's list, -1 once it is gone
        "getStaticMovingObjectIndex" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let i = receiver(cf, |o, _| {
                let all = on_square(s, o.at);
                all.iter().position(|v| std::ptr::eq(v.as_ref(), o))
            })?;
            ret_int(cf, i.map_or(-1, |i| i as i32))
        },
        "DistToSquared" => |_, _, cf, n| dist_to_squared(cf, n),
        _ => return super::corpse_drag::body_method(name),
    })
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGridSquare.getStaticMovingObjects
        // shortcut: a new list per call where Java returns the square's own; one list per square once a caller keeps it
        "getStaticMovingObjects" | "getDeadBodys" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = on_square(s, square_xyz(cf)?);
            let l = ArrayListObject::default();
            l.0.borrow_mut()
                .extend(all.into_iter().map(|o| Object::Userdata(o)));
            ret(cf, Object::Userdata(Rc::new(l)))
        },
        // IsoGridSquare.getDeadBody: the first
        "getDeadBody" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let first = on_square(s, square_xyz(cf)?).into_iter().next();
            ret(cf, first.map_or(Object::Nil, |o| Object::Userdata(o)))
        },
        _ => return None,
    })
}
