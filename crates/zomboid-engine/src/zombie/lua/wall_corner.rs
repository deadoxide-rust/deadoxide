//! The wall that stays when a sledgehammer takes one side of a corner: `IsoObject.getNew`, a new object with the sprite
//! of the other side, and the overlays (vines, cracks) that go to it.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::building::{change, save};
use super::exposed_doors::{map_object, on};
use super::exposed_methods::{
    bool_arg, npe, ret, string_arg, type_error, want_args, ArrayListObject,
};
use super::exposed_player::{square_arg, xyz, MapObjectObject};
use super::exposed_sprites::{sprite_object, sprite_ref, with_sprites, SPRITE};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use super::world_object::SpriteInstance;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef;

type Held = Rc<dyn Userdata>;
type List = Rc<ArrayListObject>;

const OBJECT: &str = "zombie.iso.IsoObject";

/// `attachedAnimSprite` of the objects that are on no square yet, as the list Lua gave them and may still add to
#[derive(Default)]
pub struct AttachedLists(RefCell<Vec<(Weak<MapObjectObject>, List)>>);

impl AttachedLists {
    fn of(&self, o: &MapObjectObject) -> Option<List> {
        let all = self.0.borrow();
        let own = all.iter().find(|(w, _)| std::ptr::eq(w.as_ptr(), o));
        own.map(|(_, l)| l.clone())
    }
}

/// The parent sprites of a list of IsoSpriteInstances
fn sprites_of(l: &ArrayListObject) -> Result<Vec<SpriteRef>, Fail> {
    let all = l.0.borrow();
    let one = |o: &Object| {
        if let Object::Userdata(u) = o {
            if let Some(i) = u.as_any().downcast_ref::<SpriteInstance>() {
                return sprite_ref(&i.0);
            }
        }
        sprite_ref(o)
    };
    all.iter().map(one).collect()
}

/// The object goes on its square: the overlays Lua gave it are its own now.
pub(super) fn take_attached(
    s: &JavaStatics,
    o: &MapObjectObject,
    object: &mut IsoObject,
) -> Result<(), Fail> {
    if let Some(l) = s.state.attached_lists.of(o) {
        object.attached_anim_sprite = Some(sprites_of(&l)?);
        let mut all = s.state.attached_lists.0.borrow_mut();
        all.retain(|(w, _)| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), o));
    }
    Ok(())
}

fn this(cf: &FrameRef) -> Result<Held, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // IsoObject.getNew(IsoGridSquare, String spriteName, String name, boolean bShareTilesWithMap): the objects the
        // original keeps to use again are empty ones, so a new one is the same. NOT PORTED: with a sprite of its own
        (OBJECT, "getNew") => |s, _, cf, n| {
            want_args(n, false, 4)?;
            let square = square_arg(cf, 0)?;
            let (sprite, called) = (string_arg(cf, 1)?, string_arg(cf, 2)?);
            if bool_arg(cf, 3)? {
                return Err(not_ported("IsoObject.getNew with bShareTilesWithMap"));
            }
            let object = with_sprites(s, |t| {
                let sprite = sprite.and_then(|n| t.sprites.named_map.get(&n).copied());
                let mut o = IsoObject::new(ObjectKind::IsoObject, sprite);
                if let Some(r) = sprite {
                    save(&mut o).sprite_id = t.sprites.sprite(r).id;
                }
                save(&mut o).name = called;
                Ok(o)
            })?;
            let o = MapObjectObject::loose(xyz(&square)?, OBJECT);
            *o.loose.object.borrow_mut() = Some(Box::new(object));
            ret(cf, Object::Userdata(o))
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // IsoObject.setAttachedAnimSprite: for an object on a square the port keeps what the list holds now
        (OBJECT, "setAttachedAnimSprite") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this(cf)?;
            let o = map_object(&u)?;
            let list = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(l) => {
                    let l = l
                        .as_any_rc()
                        .and_then(|l| l.downcast::<ArrayListObject>().ok());
                    Some(l.ok_or_else(|| type_error("ArrayList", &cf.get(1)))?)
                }
                v => return Err(type_error("ArrayList", &v)),
            };
            if o.loose.object.borrow().is_none() {
                let sprites = list.as_deref().map(sprites_of).transpose()?;
                change(s, o, |o| {
                    o.attached_anim_sprite = sprites;
                    save(o).attached.clear();
                    Ok(())
                })?;
                return Ok(0);
            }
            let mut all = s.state.attached_lists.0.borrow_mut();
            all.retain(|(w, _)| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), o));
            if let Some(l) = list {
                all.push((o.weak(), l));
            }
            Ok(0)
        },
        (OBJECT, "getAttachedAnimSprite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this(cf)?;
            let o = map_object(&u)?;
            if let Some(l) = s.state.attached_lists.of(o) {
                return ret(cf, Object::Userdata(l));
            }
            let now = o
                .loose
                .object
                .borrow()
                .as_deref()
                .map(|o| o.attached_anim_sprite.clone());
            let now = match now {
                Some(v) => v,
                None => on(s, o, |_, o, _, _| Ok(o.attached_anim_sprite.clone()))?,
            };
            let list = now.map(|all| {
                let one = |r| SpriteInstance(sprite_object(s, r, SPRITE));
                let all = all.into_iter().map(|r| Object::Userdata(Rc::new(one(r))));
                Object::Userdata(Rc::new(ArrayListObject(RefCell::new(all.collect()))))
            });
            ret(cf, list.unwrap_or(Object::Nil))
        },
        // IsoSprite.newInstance: IsoSpriteInstance.get(this)
        (SPRITE, "newInstance") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            sprite_ref(&cf.get(0))?;
            ret(cf, Object::Userdata(Rc::new(SpriteInstance(cf.get(0)))))
        },
        _ => return None,
    })
}
