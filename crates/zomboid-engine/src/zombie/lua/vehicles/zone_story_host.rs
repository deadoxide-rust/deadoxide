//! The running game as the world of the zone stories (`randomized_world::zone_story_bodies::ZoneStoryHost`): the squares
//! that are cleaned, the dirt, the tents and the fires, and the items made before they are put down.
//!
//! NOT PORTED: the two `randomizeCondition` of the clothing of
//! RZSMurderScene. A bag comes to the ground when its loot is ready, some frames after the rest of the story: a square
//! cleaned after it does not lose it, as in the original, where ground items stay.
use std::rc::Rc;

use super::object_hits::{objects_of, put_object, recalc, Held};
use super::part::Item;
use super::story_host::{put_down, BagRequest, SessionStoryHost, StoryPeople};
use super::vehicle::VehicleObject;
use super::Cx;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::lua::animals::{self, corpse::take_away};
use crate::zombie::lua::building::{add_object, change, is_multi_square, new_object};
use crate::zombie::lua::container_items::{function_object, inner};
use crate::zombie::lua::corpse_object::on_square;
use crate::zombie::lua::crafting::{game_entity_script, item_ops};
use crate::zombie::lua::exposed_doors::{map_object, object_at, on, At};
use crate::zombie::lua::exposed_methods::translator_get_text;
use crate::zombie::lua::exposed_player::{square_object, with_tables};
use crate::zombie::lua::exposed_sprites::{sprite_object, with_sprites};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::{remove_tile_object, transmit_remove_from};
use crate::zombie::lua::item_place::read_item;
use crate::zombie::lua::map_load::new_and_load_square;
use crate::zombie::lua::new_game_player::add_item_type;
use crate::zombie::lua::world_object::sprite_grid_objects;
use crate::zombie::randomized_world::vehicle_story_bodies::EatsCorpse;
use crate::zombie::randomized_world::zone_story_bodies::{
    ItemEdit, ItemName, PutDown, StoryObject, StoryPerson, ZoneStoryHost,
};

/// `f(args)`; an error of it is an error here
fn call(cx: &mut Cx, f: &Object, args: &[Object]) -> Result<Object, Fail> {
    let r = cx.t.pcall_args(f, args).map_err(Fail::Lua)?;
    if matches!(r.first(), Some(Object::Boolean(true))) {
        return Ok(r.get(1).cloned().unwrap_or(Object::Nil));
    }
    let why = r.get(1).map(Object::java_to_string).unwrap_or_default();
    Err(Fail::Lua(Throwable::runtime(why)))
}

/// A method of an item as Lua has it
pub(super) fn method(
    cx: &mut Cx,
    item: &Item,
    name: &str,
    args: &[Object],
) -> Result<Object, Fail> {
    let this = Object::Userdata(item.clone());
    let f =
        cx.t.tableget(&this, &Object::str(name))
            .map_err(Fail::Lua)?;
    let args: Vec<_> = std::iter::once(this).chain(args.iter().cloned()).collect();
    call(cx, &f, &args)
}

fn int(o: &Object) -> i32 {
    match o {
        Object::Number(v) => *v as i32,
        _ => 0,
    }
}

/// A square of the session as it is now: the scene's own follows a frame later
fn read<R>(cx: &Cx, (x, y, z): At, f: impl FnOnce(&IsoGridSquare) -> R) -> Option<R> {
    let r = with_tables(cx.s, |g, _| Ok(g.get_grid_square(x, y, z).map(f)));
    r.ok().flatten()
}

/// zombie.iso.IsoGridSquare.RemoveTileObject(obj), with the parts of an object on several squares
/// (IsoObjectUtils.getSpriteGridMultiTileObjects: none is removed when one is missing)
pub(super) fn remove(cx: &mut Cx, at: At, u: &Held) -> Result<(), Fail> {
    if !is_multi_square(cx.s, u)? {
        let q = square_object(&cx.s.state, at.0, at.1, at.2);
        return remove_tile_object(cx.s, cx.t, &q, u).map(drop);
    }
    let m = map_object(u)?;
    let parts = sprite_grid_objects(cx.s, m)?;
    let size = on(cx.s, m, |_, o, _, t| {
        let grid = o.sprite.and_then(|r| t.sprites.sprite(r).sprite_grid);
        let grid = grid.map(|g| t.sprites.grid(g));
        Ok(grid.map_or(0, |g| g.get_width() * g.get_height() * g.get_levels()))
    })?;
    if (parts.len() as i32) < size || size == 0 {
        return Ok(());
    }
    // the objects first: their places change with each that goes
    let mut objects = Vec::new();
    for (at, i) in parts {
        if let Object::Userdata(o) = object_at(cx.s, at, Some(i))? {
            objects.push((at, o));
        }
    }
    for (at, o) in objects {
        let q = square_object(&cx.s.state, at.0, at.1, at.2);
        transmit_remove_from(cx.s, cx.t, &q, &o)?;
        recalc(cx, at)?;
    }
    Ok(())
}

/// Changes the floor of a square
fn change_floor(
    cx: &mut Cx,
    at: At,
    sprite: &str,
    f: impl FnOnce(&mut IsoObject, crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef),
) -> Result<(), Fail> {
    let i = with_tables(cx.s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(q.and_then(|q| q.get_floor(&t.sprites)))
    })?;
    let Object::Userdata(floor) = object_at(cx.s, at, i)? else {
        return Ok(());
    };
    let r = with_sprites(cx.s, |t| Ok(t.sprites.get_sprite(sprite)))?;
    change(cx.s, map_object(&floor)?, |o| {
        f(o, r);
        Ok(())
    })?;
    recalc(cx, at)
}

impl ZoneStoryHost for SessionStoryHost<'_, '_> {
    type Item = Item;

    fn is_free_square(&self, at: At, people: bool) -> bool {
        let someone = people
            && self.cx.world().pedestrians.borrow().iter().any(|p| {
                let [x, y, z] = p.at.map(crate::zombie::core::math::pz_math::fastfloor);
                (x, y, z) == at
            });
        // what this story made is not among them yet
        let just_made = |p: &StoryPeople| {
            let living = p.zombies.iter().filter(|(z, _)| z.corpse.is_none());
            living.map(|(z, _)| z.square).any(|q| q == at)
        };
        let someone = someone
            || people
                && (just_made(&self.cx.world().story_people.borrow())
                    || animals::on_all(self.cx.s, |l| {
                        l.iter().any(|(_, a)| a.current == Some(at))
                    })
                    .unwrap_or(false));
        !someone && read(self.cx, at, |q| q.is_free(false, false)).unwrap_or(false)
    }
    fn object_count(&self, at: At) -> usize {
        // a bag that waits for its loot lies there already
        let bags = self.cx.world().bags.borrow();
        let bags = bags.iter().filter(|b| b.at == at).count();
        read(self.cx, at, |q| q.objects.len()).unwrap_or(0) + bags
    }
    fn floor_without_stairs(&self, at: At) -> bool {
        self.floor(at).is_some() && read(self.cx, at, |q| !q.has_stairs()).unwrap_or(false)
    }
    fn floor(&self, (x, y, z): At) -> Option<String> {
        let name = with_tables(self.cx.s, |g, t| {
            let floor = g.get_grid_square(x, y, z).and_then(|q| {
                let i = q.get_floor(&t.sprites)?;
                let sprite = t.sprites.sprite(q.objects[i].sprite?);
                Some(sprite.name.clone().unwrap_or_default())
            });
            Ok(floor)
        });
        name.ok().flatten()
    }

    fn clean_square(&mut self, at: At, vegetation: bool) -> Result<(), Fail> {
        if self.cx.square(at.0, at.1, at.2).is_some() {
            super::super::floor_blood::remove_blood(self.cx.s, at, false);
        }
        // the objects that go: an unnamed sprite is a ground item's
        let gone = with_tables(self.cx.s, |g, t| {
            let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
                return Ok(Vec::new());
            };
            let floor = q.get_floor(&t.sprites);
            let goes = |(i, o): (usize, &IsoObject)| {
                let sprite = o.sprite.map(|r| t.sprites.sprite(r));
                let name = sprite.and_then(|p| p.name.as_deref());
                let ground = matches!(o.kind, ObjectKind::IsoWorldInventoryObject);
                let plant = name.is_some_and(|n| n.contains("vegetation"))
                    || sprite.is_some_and(|p| p.properties.has_str(&t.alias, "tree"));
                let listed = if vegetation { plant } else { name.is_some() };
                (!ground && (o.special || (floor != Some(i) && listed))).then_some(i)
            };
            Ok(q.objects.iter().enumerate().filter_map(goes).collect())
        })?;
        if !gone.is_empty() {
            let objects = objects_of(self.cx, at)?;
            for i in gone.into_iter().rev() {
                // one that went with another part of it is on no square
                let Some(o) = objects.get(i) else { continue };
                if map_object(o)?.index.get() != usize::MAX {
                    if let Err(e) = remove(self.cx, at, o) {
                        let line = format!("cleaning {at:?} for a story: {e:?}");
                        self.cx.world().log.borrow_mut().push(line);
                    }
                }
            }
        }
        let there = |[x, y, z]: [f32; 3]| (x as i32, y as i32, z as i32) == at;
        let mut people = self.cx.world().story_people.borrow_mut();
        people.corpses.retain(|(c, _)| !there(c.at));
        drop(people);
        for body in on_square(self.cx.s, at) {
            take_away(self.cx.s, self.cx.t, &Object::Userdata(body))?;
        }
        Ok(())
    }
    fn set_floor(&mut self, at: At, sprite: &str) -> Result<(), Fail> {
        change_floor(self.cx, at, sprite, |o, r| {
            o.attached_anim_sprite = None;
            if let Some(save) = &mut o.save {
                save.attached.clear();
            }
            o.sprite = Some(r);
        })
    }
    fn overlay_floor(&mut self, at: At, sprite: &str) -> Result<(), Fail> {
        change_floor(self.cx, at, sprite, |o, r| {
            // the writer wants the saved values of all the attached sprites or of none
            if let Some(save) = &mut o.save {
                save.attached.clear();
            }
            o.attached_anim_sprite.get_or_insert_with(Vec::new).push(r);
        })
    }

    fn put_object(
        &mut self,
        at: At,
        object: StoryObject,
        sprite: &str,
        callbacks: bool,
    ) -> Result<(), Fail> {
        let class = match object {
            StoryObject::Plain => None,
            StoryObject::Fireplace => Some("IsoFireplace.new"),
            StoryObject::Radio => Some("IsoRadio.new"),
            StoryObject::Barbecue => Some("IsoBarbecue.new"),
        };
        match class {
            None => drop(put_object(self.cx, at, sprite, -1)?),
            Some(new) => {
                let o = self.new_of(new, at, sprite)?;
                let q = square_object(&self.cx.s.state, at.0, at.1, at.2);
                add_object(self.cx.s, &q, &o, -1, false)?;
            }
        }
        if callbacks {
            // MapObjects logs what its functions throw
            if let Err(e) = new_and_load_square(self.cx.s, self.cx.t, at) {
                let line = format!("MapObjects of {sprite} at {at:?}: {e:?}");
                self.cx.world().log.borrow_mut().push(line);
            }
        }
        Ok(())
    }
    fn put_entity(&mut self, at: At, script: &str, sprite: &str) -> Result<(), Fail> {
        let script = game_entity_script(self.cx.s, script)?;
        if script.is_nil() {
            return Ok(());
        }
        let o = self.new_of("IsoBarbecue.new", at, sprite)?;
        let create = function_object(self.cx.s, "GameEntityFactory.CreateIsoObjectEntity")?;
        let create = create.ok_or_else(super::npe)?;
        let args = [Object::Userdata(o.clone()), script, Object::Boolean(true)];
        call(self.cx, &create, &args)?;
        let q = square_object(&self.cx.s.state, at.0, at.1, at.2);
        add_object(self.cx.s, &q, &o, -1, true)
    }

    fn make_item(&mut self, item: &str) -> Result<Option<Item>, Fail> {
        self.cx.create_item(item)
    }
    fn fill(&mut self, container: &Item, item: &str) -> Result<(), Fail> {
        let c = inner(container)?;
        add_item_type(self.cx.s, self.cx.t, &c, item).map(drop)
    }
    fn edit(&mut self, item: &Item, edit: ItemEdit) -> Result<bool, Fail> {
        let (weapon, drainable) = read_item(item, |i| {
            Ok((
                matches!(i.kind, ItemKind::Weapon(..)),
                i.item_type == ItemType::Drainable,
            ))
        })?;
        if weapon && edit != ItemEdit::HalfUsed {
            method(self.cx, item, "setBloodLevel", &[Object::Number(1.0)])?;
            // randomizeGeneralCondition
            method(self.cx, item, "randomizeCondition", &[])?;
            if item_ops::has_head_condition(item)? {
                let max = int(&method(self.cx, item, "getConditionMax", &[])?);
                let v = self.cx.rand(|r| r.next(max + 1))?.max(1);
                let args = [Object::Number(f64::from(v)), Object::Boolean(false)];
                method(self.cx, item, "setCondition", &args)?;
            }
            if item_ops::has_sharpness(item)? {
                let max = item_ops::max_sharpness(item)?;
                let v = self.cx.rand(|r| r.next_float(0.0, max))?;
                item_ops::set_sharpness(item, v)?;
            }
        }
        if drainable && edit != ItemEdit::BloodyWeapon {
            let max = int(&method(self.cx, item, "getMaxUses", &[])?);
            let uses = match edit {
                ItemEdit::Murder => self.cx.rand(|r| r.next_range(1, max - 1))?,
                _ => max / 2,
            };
            method(
                self.cx,
                item,
                "setCurrentUses",
                &[Object::Number(f64::from(uses))],
            )?;
        }
        Ok(match edit {
            ItemEdit::Murder => true,
            ItemEdit::BloodyWeapon => weapon,
            ItemEdit::HalfUsed => drainable,
        })
    }
    fn put_down(&mut self, item: Item, at: At, offset: [f32; 2], how: PutDown) -> Result<(), Fail> {
        let offset = [offset[0], offset[1], 0.0];
        if !read_item(&item, |i| Ok(matches!(i.kind, ItemKind::Container(_))))? {
            return put_down(self.cx, &item, at, offset);
        }
        let item_type = read_item(&item, |i| Ok(i.full_type.clone()))?;
        self.cx.world().bags.borrow_mut().push(BagRequest {
            item,
            item_type,
            at,
            offset,
            times: 1 + i32::from(how.again),
            then: how.then,
        });
        Ok(())
    }

    fn person(&mut self, zombie: usize, p: StoryPerson) {
        let mut people = self.cx.world().story_people.borrow_mut();
        people.zombies[zombie].0.person = p;
    }
    fn give_item(&mut self, zombie: usize, item: &str, name: ItemName) -> Result<(), Fail> {
        let Some(item) = self.make_item(item)? else {
            return Ok(());
        };
        let name = match name {
            ItemName::Person(forename, surname) => {
                let kind = method(self.cx, &item, "getDisplayName", &[])?.java_to_string();
                format!("{kind}: {forename} {surname}")
            }
            ItemName::Text(key) => translator_get_text(self.cx.s, key, &[])?,
        };
        method(self.cx, &item, "setName", &[Object::str(&name)])?;
        let item = read_item(&item, |i| Ok(i.clone()))?;
        let mut people = self.cx.world().story_people.borrow_mut();
        people.zombies[zombie].1.push(item);
        Ok(())
    }
    fn eats_last_corpse(&mut self, zombie: usize) {
        let mut people = self.cx.world().story_people.borrow_mut();
        let corpse = people.corpses.len() - 1;
        people.zombies[zombie].0.eats = Some(EatsCorpse {
            corpse,
            offset: [1.0, 0.0],
            checked: false,
        });
    }

    fn unlock_first_door(&mut self, v: &Rc<VehicleObject>) {
        let door = v.get_passenger_door(0);
        if let Some(door) = door.and_then(|p| p.door.borrow().clone()) {
            door.locked.set(false);
        }
    }
    fn add_key_to_glove_box(&mut self, v: &Rc<VehicleObject>) -> Result<(), Fail> {
        v.add_key_to_glove_box(self.cx)
    }
    fn set_hotwired(&mut self, v: &Rc<VehicleObject>) {
        v.hotwired.set(true);
    }
    fn set_alarmed(&mut self, v: &Rc<VehicleObject>, alarmed: bool) {
        v.set_alarmed(alarmed);
    }
}

impl SessionStoryHost<'_, '_> {
    /// `ScriptManager.instance.getGameEntityScript(name)`
    pub(super) fn entity_script(&mut self, name: &str) -> Result<Option<Object>, Fail> {
        let script = game_entity_script(self.cx.s, name)?;
        Ok((!script.is_nil()).then_some(script))
    }
    /// zombie.iso.IsoGridSquare.addWorkstationEntity(script, sprite)
    pub(super) fn put_workstation(
        &mut self,
        at: At,
        script: &str,
        sprite: &str,
    ) -> Result<(), Fail> {
        let Some(script) = self.entity_script(script)? else {
            return Ok(());
        };
        let q = square_object(&self.cx.s.state, at.0, at.1, at.2);
        let square: Held = q.clone();
        // its health is the most it can have already, its break sound "BreakObject"
        let class = "zombie.iso.objects.IsoThumpable";
        let o: Held = new_object(self.cx.s, &square, class, sprite, None, false, None)?;
        let create = function_object(self.cx.s, "GameEntityFactory.CreateIsoObjectEntity")?;
        let create = create.ok_or_else(super::npe)?;
        let args = [Object::Userdata(o.clone()), script, Object::Boolean(true)];
        call(self.cx, &create, &args)?;
        add_object(self.cx.s, &q, &o, -1, true)
    }
    /// `new <class>(getCell(), square, IsoSpriteManager.instance.getSprite(sprite))`
    fn new_of(&mut self, class: &str, at: At, sprite: &str) -> Result<Held, Fail> {
        let new = function_object(self.cx.s, class)?.ok_or_else(super::npe)?;
        let q: Rc<dyn Userdata> = square_object(&self.cx.s.state, at.0, at.1, at.2);
        let r = with_sprites(self.cx.s, |t| Ok(t.sprites.get_sprite(sprite)))?;
        let sprite = sprite_object(self.cx.s, r, "zombie.iso.sprite.IsoSprite");
        match call(self.cx, &new, &[Object::Nil, Object::Userdata(q), sprite])? {
            Object::Userdata(o) => Ok(o),
            _ => Err(super::npe()),
        }
    }
}
