//! RBTrashed and RBSafehouse of zombie.randomizedWorld.randomizedBuilding: the looted and painted houses, and those
//! somebody boarded up to live in.
//!
//! NOT PORTED: the condition and the dirt of the clothes thrown on the ground,
//! `randomizeUses` of what is used up in part, updateOverlaySprite. The row of a neighbour's rooms along the walls of a
//! house is left as it is (the original trashes it too), and one corpse in twenty plays dead, not one in ten.
use super::basic_building::{Run, Seen};
use super::dead_survivor_stories::{number, Fit};
use super::keys::on_item;
use super::object_hits::{objects_of, put_object, recalc};
use super::part::Item;
use super::zone_story_host::{method, remove};
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{has_tag, script_str};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::lua::building::change;
use crate::zombie::lua::container_items::with_script_and_all;
use crate::zombie::lua::crafting::item_ops::{
    has_head_condition, head_condition_max, max_sharpness, set_head_condition, set_sharpness,
};
use crate::zombie::lua::exposed_doors::{is_barricaded, map_object, north_of, on, set_door, At};
use crate::zombie::lua::exposed_player::{square_is_outside, with_tables};
use crate::zombie::lua::exposed_sprites::with_sprites;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_place::read_item;
use crate::zombie::randomized_world::vehicle_story::StoryRoom;
use crate::zombie::randomized_world::vehicle_story_bodies::{blood_splat, zombie_on_square};
use crate::zombie::randomized_world::zone_story_bodies::ZoneStoryHost;
use std::rc::Rc;

/// What a door or a window is like
struct Shut {
    locked: bool,
    open: bool,
    barricaded: bool,
}

impl<'r> Run<'r, '_, '_> {
    fn trash_factor(&self) -> i32 {
        (40 + self.b.looted).min(90)
    }
    fn shut(&mut self, u: &Rc<dyn Userdata>) -> Result<Shut, Fail> {
        on(self.h.cx.s, map_object(u)?, |q, o, g, _| {
            let (locked, open) = match &o.kind {
                ObjectKind::IsoDoor(d) => (d.locked, d.open),
                ObjectKind::IsoWindow(w) => (w.locked, w.open),
                _ => (false, false),
            };
            Ok(Shut {
                locked,
                open,
                barricaded: is_barricaded(q, o, g),
            })
        })
    }
    /// The room of the building the square is in
    fn own_room(&self, at: At) -> Option<(usize, &'r StoryRoom)> {
        let b = self.b;
        b.rooms.iter().enumerate().find(|(_, r)| r.holds(at))
    }
    /// isValidGraffSquare(square, north, false); `kids`: it is in a kids' room
    fn takes_graffiti(&mut self, at: At, north: bool, kids: bool) -> Result<bool, Fail> {
        if kids || self.room(at)?.is_none() || square_is_outside(self.h.cx.s, at)? {
            return Ok(false);
        }
        with_tables(self.h.cx.s, |g, t| {
            let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
                return Ok(false);
            };
            let (wanted, unwanted) = if north {
                (
                    [F::WallN, F::WallNTrans],
                    [F::HoppableN, F::DoorWallN, F::WindowN],
                )
            } else {
                (
                    [F::WallW, F::WallWTrans],
                    [F::HoppableW, F::DoorWallW, F::WindowW],
                )
            };
            let opening = |o: &IsoObject| {
                matches!(o.kind, ObjectKind::IsoDoor(_) | ObjectKind::IsoWindow(_))
                    && north_of(o) == Some(north)
            };
            Ok(wanted.into_iter().all(|f| q.has(f))
                && !unwanted.into_iter().any(|f| q.has(f))
                && q.objects.len() <= 2
                && q.get_wall(&t.sprites, north).is_some()
                && !q.objects.iter().any(opening))
        })
    }
    fn graffiti(&mut self, at: At, kids: bool, factor: i32) -> Result<(), Fail> {
        for north in [true, false] {
            if self.takes_graffiti(at, north, kids)? && self.next(500)? <= factor {
                self.paint(at, north)?;
            }
        }
        Ok(())
    }
    /// graffSquare(square, north)
    fn paint(&mut self, (x, y, z): At, north: bool) -> Result<(), Fail> {
        let numbers: &[i32] = if north { &[103] } else { &[10, 85, 86] };
        let number = numbers[self.next(numbers.len() as i32)? as usize];
        let at = if number == 85 {
            (x, y + 1, z)
        } else {
            (x, y, z)
        };
        if !self.has(at) {
            return Ok(());
        }
        let s = self.h.cx.s;
        let sprite = with_sprites(s, |t| {
            let name = format!("overlay_graffiti_wall_01_{number}");
            let found = t.sprites.named_map.get(&name).copied();
            Ok(found.filter(|r| {
                let p = &t.sprites.sprite(*r).properties;
                p.has(F::WallOverlay) && p.has(if north { F::attachedN } else { F::attachedW })
            }))
        })?;
        let wall = with_tables(s, |g, t| {
            let q = g.get_grid_square(at.0, at.1, at.2);
            Ok(q.and_then(|q| q.get_wall(&t.sprites, north)))
        })?;
        if let (Some(sprite), Some(wall)) = (sprite, wall) {
            let all = objects_of(self.h.cx, at)?;
            change(s, map_object(all.get(wall).ok_or_else(super::npe)?)?, |o| {
                o.attached_anim_sprite
                    .get_or_insert_with(Vec::new)
                    .push(sprite);
                Ok(())
            })?;
        }
        recalc(self.h.cx, at)
    }
    /// trashSquare(square) of a square that is in no kids' room
    fn trash_on(&mut self, at: At) -> Result<(), Fail> {
        let roll = self.next(51)?;
        let roll = if roll > 12 { roll + 12 } else { roll };
        put_object(self.h.cx, at, &format!("trash_01_{roll}"), -1).map(drop)
    }
    /// `window.smashWindow(true, false); window.addBrokenGlass(Rand.NextBool(2))`
    fn break_window(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        self.smash_window(at, o)?;
        let (_, other) = self.across(at, o)?;
        let to = if self.chance(2)? { other } else { at };
        if !self.has(to) || !self.h.is_free_square(to, false) {
            return Ok(());
        }
        let there = with_tables(self.h.cx.s, |g, _| {
            let q = g.get_grid_square(to.0, to.1, to.2);
            let glass = |o: &IsoObject| matches!(o.kind, ObjectKind::IsoBrokenGlass);
            Ok(q.is_some_and(|q| q.objects.iter().any(glass)))
        })?;
        if there {
            return Ok(());
        }
        let name = format!("brokenglass_1_{}", self.next(4)?);
        let sprite = with_sprites(self.h.cx.s, |t| Ok(t.sprites.get_sprite(&name)))?;
        let glass = IsoObject::new(ObjectKind::IsoBrokenGlass, Some(sprite));
        self.add_special(to, "zombie.iso.objects.IsoBrokenGlass", glass, None)
            .map(drop)
    }
    fn trash_door(&mut self, at: At, o: &Seen, factor: i32) -> Result<(), Fail> {
        let door = self.held(at, o)?;
        let is = self.shut(&door)?;
        if is.open {
            return Ok(());
        }
        if o.many_squares_door {
            if o.garage_door && is.locked {
                self.destroy_door(at, o, &door)?;
            }
            return Ok(());
        }
        if is.barricaded {
            return Ok(());
        }
        if at.2 == 0 && is.locked || self.next(200)? <= factor {
            return self.destroy_door(at, o, &door);
        }
        let opens = self.next(10)? <= factor;
        set_door(self.h.cx.s, map_object(&door)?, |d| {
            d.open |= opens;
            d.locked = false;
        })
    }
    fn trash_window(&mut self, at: At, o: &Seen, factor: i32, room: bool) -> Result<(), Fail> {
        let window = self.held(at, o)?;
        let is = self.shut(&window)?;
        let locked = at.2 == 0 && is.locked && !is.open;
        if !room && locked || self.next(100)? <= factor && !is.open {
            return self.break_window(at, o);
        }
        if locked {
            change(self.h.cx.s, map_object(&window)?, |o| {
                if let ObjectKind::IsoWindow(w) = &mut o.kind {
                    w.locked = false;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    /// getFloorSquare
    fn floor_for(&mut self, at: At, room: &StoryRoom) -> Result<Option<At>, Fail> {
        if !self.chance(3)? {
            return self.beside_in_room(at);
        }
        if !self.chance(5)? {
            return self.in_any_room();
        }
        self.extra_free(room)
    }
    /// `building.getRandomRoom().getRoomDef().getExtraFreeSquare()`
    fn in_any_room(&mut self) -> Result<Option<At>, Fail> {
        let b = self.b;
        let i = self.next(b.rooms.len() as i32)?;
        self.extra_free(&b.rooms[i as usize])
    }
    /// zombie.iso.IsoGridSquare.getRandomAdjacentFreeSameRoom
    fn beside_in_room(&mut self, at: At) -> Result<Option<At>, Fail> {
        let room = self.room(at)?.map(|(i, _)| i);
        let mut choices = Vec::new();
        for d in (0..8).map(D::from_index) {
            let to = (at.0 + d.dx(), at.1 + d.dy(), at.2);
            if self.is_extra_free(to) && self.room(to)?.map(|(i, _)| i) == room {
                choices.push(to);
            }
        }
        if choices.is_empty() {
            return Ok(None);
        }
        let i = self.next(choices.len() as i32)?;
        Ok(Some(choices[i as usize]))
    }
    fn indoors(&mut self, at: Option<At>) -> Result<Option<At>, Fail> {
        let Some(at) = at else { return Ok(None) };
        let inside = !square_is_outside(self.h.cx.s, at)? && self.room(at)?.is_some();
        Ok(inside.then_some(at))
    }
    /// What is left of a container: its things used, thrown about, or left in it
    fn trash_container(
        &mut self,
        at: At,
        c: &Rc<dyn Userdata>,
        room: &StoryRoom,
        factor: i32,
    ) -> Result<(), Fail> {
        let mut thrown = Vec::new();
        for item in self.items_of(c)? {
            let (kind, moveable) = read_item(&item, |i| {
                let moveable = matches!(i.kind, ItemKind::Moveable(_) | ItemKind::Radio(..));
                Ok((i.full_type.clone(), moveable))
            })?;
            let gone = if self.next(200)? < factor && !kind.ends_with(".VHS_Home") {
                self.leftover(at, &item, room)?;
                true
            } else if self.next(100)? < factor && !moveable {
                let to = self.floor_for(at, room)?;
                match self.indoors(to)? {
                    Some(to) => {
                        self.looted_item(&item)?;
                        thrown.push((to, item.clone()));
                        true
                    }
                    None => false,
                }
            } else {
                false
            };
            if gone {
                method(self.h.cx, c, "Remove", &[Object::Userdata(item)])?;
            }
        }
        for (to, item) in thrown {
            let place = [self.float(0.2, 0.8)?, self.float(0.2, 0.8)?, 0.0];
            self.put(item, to, place)?;
        }
        Ok(())
    }
    /// The empty can or bottle of something somebody used
    fn leftover(&mut self, at: At, item: &Item, room: &StoryRoom) -> Result<(), Fail> {
        let (used, empty) = with_script_and_all(self.h.cx.s, item, |_, script, _| {
            let full = |field: &str| {
                let name = script_str(script, field)?;
                Some(if name.contains('.') {
                    name.to_string()
                } else {
                    format!("{}.{name}", script.module)
                })
            };
            (full("replaceOnUse"), full("replaceOnDeplete"))
        })?;
        let drainable = item.class().name.ends_with(".DrainableComboItem");
        let (to, left) = if let Some(left) = used {
            let mut to = self.beside_in_room(at)?;
            if to.is_none() || self.chance(3)? {
                to = self.extra_free(room)?;
            }
            if to.is_none() || self.chance(5)? {
                to = self.in_any_room()?;
            }
            (to, left)
        } else if let Some(left) = empty.filter(|_| drainable) {
            (self.floor_for(at, room)?, left)
        } else {
            return Ok(());
        };
        match self.indoors(to)? {
            Some(to) => self.on_ground(to, &left),
            None => Ok(()),
        }
    }
    /// zombie.inventory.ItemPickerJava.trashItemLooted
    fn looted_item(&mut self, item: &Item) -> Result<(), Fail> {
        let s = self.h.cx.s;
        let (weapon, food) = read_item(item, |i: &InventoryItem| {
            let food = matches!(i.kind, ItemKind::Food(_));
            Ok((i.item_type == ItemType::Weapon, food))
        })?;
        let (shown, thrown, sharp, vermin, raw) = with_script_and_all(s, item, |_, script, _| {
            use crate::zombie::inventory::item_picker_roll::{script_bool, script_complex};
            (
                has_tag(script, "base:showcondition"),
                script_str(script, "physicsObject").is_some(),
                script_complex(script, "sharpness").is_some(),
                has_tag(script, "base:vermin"),
                script_bool(script, "dangerousUncooked"),
            )
        })?;
        if (shown || weapon && !thrown) && self.next(100)? < 50 {
            on_item(item, |i| i.condition = 1)?;
        }
        if has_head_condition(item)? {
            let max = head_condition_max(item)?;
            let v = self.range(1, max)?;
            set_head_condition(s, self.h.cx.t, item, v)?;
        }
        if sharp {
            let max = max_sharpness(item)?;
            let v = self.float(0.0, max)?;
            set_sharpness(item, v)?;
        }
        if item.class().name.ends_with(".DrainableComboItem") && self.next(100)? < 75 {
            method(self.h.cx, item, "setCurrentUses", &[number(1)])?;
        }
        if food {
            let cooked = method(self.h.cx, item, "isCooked", &[])?;
            let gross = vermin || raw && !matches!(cooked, Object::Boolean(true));
            if !gross && self.next(100)? < 75 {
                self.nibble(item)?;
            }
        }
        Ok(())
    }
    /// zombie.iso.IsoGridSquare.addCorpse()
    fn dead_on(&mut self, at: At) -> Result<(), Fail> {
        let since = self.h.cx.sandbox_int("TimeSinceApo").unwrap_or(1);
        let skeleton = self.next(15 - since)? == 0;
        let mut amount = 14;
        if self.next(10)? == 0 {
            amount = 50;
        }
        if self.next(40)? == 0 {
            amount = 100;
        }
        blood_splat(self.h, at, amount)?;
        self.bare_corpse(at, skeleton)
    }

    /// trashHouse(def)
    pub(super) fn trashed(&mut self) -> Result<(), Fail> {
        let base = self.trash_factor();
        let painted = self.chance(2)?;
        let mut bar_there = true;
        let b = self.b;
        let kids = b.rooms.iter().map(|r| self.kids(r));
        let kids = kids.collect::<Result<Vec<_>, _>>()?;
        for at in self.squares() {
            let z = at.2;
            let factor = if z < 0 { base / (1 - z) } else { base };
            let own = self.own_room(at);
            let room = self.room(at)?;
            let for_kids = own.is_some_and(|(i, _)| kids[i]);
            if painted {
                self.graffiti(at, for_kids, factor)?;
            }
            let outside = square_is_outside(self.h.cx.s, at)?;
            let mut can_trash = false;
            if room.is_none() {
                if z == 0 {
                    self.each(at, |run, o| {
                        if o.door {
                            run.trash_door(at, o, factor)?;
                        }
                        if o.window {
                            run.trash_window(at, o, factor, false)?;
                        }
                        Ok(true)
                    })?;
                }
            } else if let Some((_, own)) = own.filter(|_| !for_kids) {
                can_trash = self.fits(at, Fit::Clear)? && self.floor_there(at)? && !outside;
                if painted {
                    self.graffiti(at, false, factor)?;
                }
                self.each(at, |run, o| {
                    if o.door {
                        run.trash_door(at, o, factor)?;
                        return Ok(true);
                    }
                    if o.window {
                        run.trash_window(at, o, factor, true)?;
                        return Ok(true);
                    }
                    if let Some(c) = run.container(at, o)?.filter(|_| !o.trash_can) {
                        if run.not_filled(at) {
                            method(run.h.cx, &c, "removeAllItems", &[])?;
                        } else {
                            run.trash_container(at, &c, own, factor)?;
                        }
                        method(run.h.cx, &c, "setExplored", &[Object::Boolean(true)])?;
                    }
                    let holder = run.held(at, o)?;
                    let second = [number(1)];
                    let c = method(run.h.cx, &holder, "getContainerByIndex", &second)?;
                    if let Object::Userdata(c) = c {
                        if run.not_filled(at) {
                            method(run.h.cx, &c, "removeAllItems", &[])?;
                        } else {
                            run.rob_container(&c)?;
                        }
                        // else the first look into it fills it
                        method(run.h.cx, &c, "setExplored", &[Object::Boolean(true)])?;
                    }
                    let bars = ["location_shop_mall_01_18", "location_shop_mall_01_19"];
                    if bar_there && z == 0 && o.name.as_deref().is_some_and(|n| bars.contains(&n)) {
                        remove(run.h.cx, at, &holder)?;
                        recalc(run.h.cx, at)?;
                        if let Some(w) = run.look(at)?.iter().find(|o| o.window) {
                            run.smash_window(at, w)?;
                        }
                        bar_there = false;
                    }
                    Ok(true)
                })?;
            }
            if can_trash {
                if self.next(500)? <= factor {
                    self.trash_on(at)?;
                }
            } else if z == 0
                && outside
                && self.fits(at, Fit::Clear)?
                && self.next(2000)? <= factor
                && !for_kids
            {
                self.trash_on(at)?;
            }
            if z == 0 && outside && self.fits(at, Fit::Clear2x2)? && self.next(10000)? <= factor {
                self.dead_on(at)?;
            }
        }
        for r in &b.rooms {
            if let Some(at) = self.extra_free(r)? {
                // the original's chance is the factor whatever the size of the room is: max(min(factor, size), factor)
                if self.next(1000)? <= base && self.fits(at, Fit::Clear2x2)? {
                    self.dead_on(at)?;
                }
            }
        }
        self.gang(painted)
    }
    /// The armed people one trashed building in a hundred has
    fn gang(&mut self, painted: bool) -> Result<(), Fail> {
        let b = self.b;
        let Some(room) = self.random_room(4, true)? else {
            return Ok(());
        };
        let Some(at) = self.corpse_square(room)? else {
            return Ok(());
        };
        let area: i32 = b.rooms.iter().map(StoryRoom::area).sum();
        if b.rooms.len() <= 2 || area < 100 || !self.chance(100)? {
            return Ok(());
        }
        let outfit = if !painted && self.chance(3)? {
            "PrivateMilitia"
        } else if !painted && self.chance(3)? {
            self.survivalist()?
        } else {
            "Bandit"
        };
        let mut dead = self.chance(2)?;
        self.one_of_gang(at, outfit, dead, true)?;
        for r in &b.rooms {
            let Some(at) = self.extra_free(r)? else {
                continue;
            };
            if self.chance(100)? && self.fits(at, Fit::Clear2x2)? {
                if self.chance(10)? {
                    dead = self.chance(2)?;
                }
                self.one_of_gang(at, outfit, dead, false)?;
            }
        }
        Ok(())
    }
    fn survivalist(&mut self) -> Result<&'static str, Fail> {
        Ok([
            "Survivalist",
            "Survivalist02",
            "Survivalist03",
            "Survivalist04",
            "Survivalist05",
        ][self.next(5)? as usize])
    }
    fn one_of_gang(&mut self, at: At, outfit: &str, dead: bool, key: bool) -> Result<(), Fail> {
        let key = if key { self.house_key(at)? } else { None };
        if dead {
            let made = self.corpse(at, 0, 0, Some(outfit.to_string()))?;
            if let (Some((body, _)), Some(key)) = (made, key) {
                self.carry(body, &key)?;
            }
            return Ok(());
        }
        let made = zombie_on_square(self.h, at, Some(outfit), None)?;
        if let (Some(z), Some(key)) = (made, key) {
            self.h.give_zombie(z, &key)?;
        }
        Ok(())
    }
    /// A `Base.Key1` with the key id of the building
    fn house_key(&mut self, at: At) -> Result<Option<Item>, Fail> {
        let room = self.room(at)?;
        let grid = self.h.cx.s.state.world_grid.borrow().clone();
        let own = room.zip(grid).and_then(|((i, _), g)| {
            let g = g.borrow();
            g.rooms.get(i).map(|r| r.building_key)
        });
        let key = self.h.cx.create_item("Base.Key1")?;
        if let (Some(key), Some(own)) = (&key, own) {
            on_item(key, |i| i.key_id = own)?;
        }
        Ok(key)
    }

    /// RBSafehouse.randomizeBuilding(def)
    pub(super) fn safehouse(&mut self) -> Result<(), Fail> {
        let factor = self.trash_factor();
        let mean = self.chance(8)?;
        let trash = mean || self.chance(2)?;
        let b = self.b;
        let kids = b.rooms.iter().map(|r| self.kids(r));
        let kids = kids.collect::<Result<Vec<_>, _>>()?;
        for at in self.squares() {
            let for_kids = self.own_room(at).is_some_and(|(i, _)| kids[i]);
            let can_trash = trash
                && !for_kids
                && self.look(at)?.len() < 2
                && self.floor_there(at)?
                && !square_is_outside(self.h.cx.s, at)?;
            self.each(at, |run, o| {
                let door = o.door && !o.many_squares_door && !b.spawn;
                if door || o.window {
                    match run.outer_side(at, o)? {
                        Some(own) if door || at.2 == 0 => {
                            if run.takes_boards(at, o, !own)? {
                                let planks = run.range(1, 4)?;
                                run.board_up(at, o, !own, planks, false)?;
                            }
                        }
                        _ if o.window => run.sheet(at, o)?,
                        _ => {}
                    }
                }
                if !for_kids {
                    run.safehouse_loot(at, o)?;
                }
                if mean {
                    run.graffiti(at, for_kids, factor)?;
                }
                if can_trash && run.next(1000)? <= factor {
                    run.trash_on(at)?;
                }
                Ok(true)
            })?;
        }
        let mean = mean && !self.chance(2)?;
        // addZombies(def, 0, outfit, null, null)
        let outfit = if mean {
            Some("Bandit")
        } else if self.chance(2)? {
            Some("Evacuee")
        } else {
            None
        };
        self.crowd(outfit)?;
        if self.next(5)? == 0 {
            let outfit = if mean { "Bandit" } else { self.survivalist()? };
            self.zombies(1, Some(outfit), None, None)?;
        }
        for _ in 0..2 {
            if self.next(100)? <= 60 {
                let blood = self.range(3, 7)?;
                self.corpse_in(self.living_room_or_kitchen(), blood)?;
            }
        }
        Ok(())
    }
    /// addZombies(def, 0, outfit, null, null): how many is the size of a room, and the sandbox's
    fn crowd(&mut self, outfit: Option<&str>) -> Result<(), Fail> {
        let Some(room) = self
            .random_room(6, false)?
            .filter(|_| self.h.zombies_option != 6)
        else {
            return Ok(());
        };
        let more = match self.h.zombies_option {
            1 => 4,
            2 => 3,
            3 => 2,
            5 => -4,
            _ => 0,
        };
        let most = (room.area() / 2 + more).min(8);
        let most = if most < 2 { 3 } else { most };
        let n = self.range(2, most)?;
        self.zombies(1, outfit, None, Some(room))?;
        self.zombies(n - 1, outfit, None, None).map(drop)
    }
    fn floor_there(&mut self, (x, y, z): At) -> Result<bool, Fail> {
        with_tables(self.h.cx.s, |g, _| {
            Ok(g.get_grid_square(x, y, z)
                .is_some_and(|q| q.has(F::solidfloor)))
        })
    }
}
