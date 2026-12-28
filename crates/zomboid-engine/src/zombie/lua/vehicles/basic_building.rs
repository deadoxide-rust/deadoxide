//! zombie.randomizedWorld.randomizedBuilding.RBBasic.randomizeBuilding: what nearly every building of a new part of the
//! map gets. Inside doors left open, a window or a curtain moved, food in the oven, and things on the counters, the
//! sinks, the beds and the desks.
//!
//! The containers have their loot already (the original fills them after its stories): the microwave with the coffee is
//! emptied, the oven's food is added to what is in it.
//!
//! NOT PORTED: `alarmed = false` of a building with a window moved,
//! the plank stash (one building in a hundred, on a few floors), `randomizeFirearmAsLoot`, `getOnCooked` of a cooked food,
//! `unsealIfNotFull`.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::fixed_stories::is_removed;
use super::keys::on_item;
use super::object_hits::objects_of;
use super::part::Item;
use super::place_stories::is_place_story;
use super::story_host::{clutter_table, put_down, BagRequest, SessionStoryHost};
use super::zone_story_host::method;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{has_tag, script_complex, script_str};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::lua::appliances::set_auto_age_on_ground;
use crate::zombie::lua::building::change;
use crate::zombie::lua::container_items::{inner, with_script_and_all};
use crate::zombie::lua::crafting::item_ops::{has_head_condition, max_sharpness, set_sharpness};
use crate::zombie::lua::exposed_doors::{
    can_stand, is_barricaded, map_object, on, room_index, set_door, toggle_curtain_silent, At,
};
use crate::zombie::lua::exposed_player::with_tables;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_place::read_item;
use crate::zombie::randomized_world::registry::MAXIMUM_ROOM_COUNT;
use crate::zombie::randomized_world::vehicle_story::{StoryBuilding, StoryRoom};
use crate::zombie::randomized_world::vehicle_story_bodies::{ItemChange, StoryHost};
use crate::zombie::randomized_world::zone_story_bodies::ZoneStoryHost;

/// What the story reads of an object of a square
pub(super) struct Seen {
    pub index: usize,
    pub door: bool,
    pub window: bool,
    radio: bool,
    television: bool,
    stove: bool,
    /// The name of its sprite
    pub name: Option<String>,
    /// getSurfaceOffsetNoTable
    pub surface: f32,
    /// isTableSurface
    pub table: bool,
    /// It has a `BedType`
    pub bed: bool,
    /// The type of its container
    pub container: Option<String>,
    pub facing: Option<D>,
    /// getSpriteGridPosX / Y
    pub grid: Option<(i32, i32)>,
    pub many_squares_door: bool,
    pub garage_door: bool,
    pub trash_can: bool,
    toilet: bool,
}

impl Seen {
    fn named(&self, part: &str) -> bool {
        self.name.as_ref().is_some_and(|n| n.contains(part))
    }
    fn holds(&self, kind: &str) -> bool {
        self.container.as_deref() == Some(kind)
    }
    pub fn z(&self) -> f32 {
        self.surface / 96.0
    }
}

pub(super) struct Run<'r, 'a, 'c> {
    pub h: &'r mut SessionStoryHost<'a, 'c>,
    pub b: &'r StoryBuilding,
    /// The containers without loot the rats were in
    pub emptied: HashSet<(At, usize)>,
    lists: HashMap<&'static str, Rc<Vec<String>>>,
    /// `doneTable`: the building has its table story
    table_done: bool,
}

/// zombie.iso.RoomDef.isKidsRoom: the furniture that makes a bedroom one
const KIDS_TILES: [(&str, i32, i32); 6] = [
    ("furniture_bedding_01_", 36, 36),
    ("furniture_bedding_01_", 38, 38),
    ("furniture_seating_indoor_02_", 12, 15),
    ("walls_decoration_01_", 50, 51),
    ("location_community_school_01_", 62, 63),
    ("floors_rugs_01_", 63, 71),
];

fn is_kids_tile(name: &str) -> bool {
    KIDS_TILES.iter().any(|(sheet, from, to)| {
        let number = name.strip_prefix(sheet).and_then(|n| n.parse().ok());
        number.is_some_and(|n: i32| (*from..=*to).contains(&n))
    })
}

/// `randomizeBuilding(def)` of RBBasic, or `randomizeDeadSurvivor(def)` of a class of dead survivor story
pub(super) fn randomize_building(
    h: &mut SessionStoryHost<'_, '_>,
    class: &str,
    b: &StoryBuilding,
) -> Result<(), Fail> {
    let lists = HashMap::new();
    let mut run = Run {
        h,
        b,
        emptied: HashSet::new(),
        lists,
        table_done: false,
    };
    match class {
        "RBBasic" => run.basic(),
        _ if is_place_story(class) => run.place_story(class),
        _ => run.dead_survivor(class),
    }
}

impl Run<'_, '_, '_> {
    pub(super) fn next(&mut self, max: i32) -> Result<i32, Fail> {
        self.h.cx.rand(|r| r.next(max))
    }
    pub(super) fn range(&mut self, from: i32, to: i32) -> Result<i32, Fail> {
        self.h.cx.rand(|r| r.next_range(from, to))
    }
    pub(super) fn chance(&mut self, one_in: i32) -> Result<bool, Fail> {
        self.h.cx.rand(|r| r.next_bool(one_in))
    }
    pub(super) fn float(&mut self, from: f32, to: f32) -> Result<f32, Fail> {
        self.h.cx.rand(|r| r.next_float(from, to))
    }
    pub(super) fn list(&mut self, name: &'static str) -> Rc<Vec<String>> {
        if let Some(l) = self.lists.get(name) {
            return l.clone();
        }
        let l = Rc::new(clutter_table(self.h.cx, name));
        self.lists.insert(name, l.clone());
        l
    }
    /// getClutterItem
    pub(super) fn pick(&mut self, name: &'static str) -> Result<Option<String>, Fail> {
        let list = self.list(name);
        if list.is_empty() {
            return Ok(None);
        }
        let i = self.next(list.len() as i32)?;
        Ok(Some(list[i as usize].clone()))
    }

    /// getKidClutterItem
    fn kid_item(&mut self) -> Result<Option<String>, Fail> {
        if self.chance(100)? {
            return Ok(Some("Base.SpiffoBig".into()));
        }
        self.pick("KidClutter")
    }

    /// The containers here have no loot yet in the original: it fills the part of the map that completes the building
    /// after the story, but for what the story marked as explored
    pub(super) fn not_filled(&self, (x, y, _): At) -> bool {
        self.b.completed_by == (x.div_euclid(8), y.div_euclid(8))
    }
    pub(super) fn look(&mut self, (x, y, z): At) -> Result<Vec<Seen>, Fail> {
        with_tables(self.h.cx.s, |g, t| {
            let Some(q) = g.get_grid_square(x, y, z) else {
                return Ok(Vec::new());
            };
            let seen = q.objects.iter().enumerate().map(|(index, o)| {
                let sprite = o.sprite.map(|r| (r, t.sprites.sprite(r)));
                let p = sprite.map(|(_, s)| &s.properties);
                let has = |k: &str| p.is_some_and(|p| p.has_str(&t.alias, k));
                let get = |k: &str| p.and_then(|p| p.get(&t.alias, k));
                let saved = o.save.as_ref().and_then(|s| s.containers.first());
                let loot = o.containers.first().map(|c| c.type_name.clone());
                Seen {
                    index,
                    door: matches!(o.kind, ObjectKind::IsoDoor(_)),
                    window: matches!(o.kind, ObjectKind::IsoWindow(_)),
                    radio: matches!(o.kind, ObjectKind::IsoRadio),
                    television: matches!(o.kind, ObjectKind::IsoTelevision),
                    stove: matches!(o.kind, ObjectKind::IsoStove),
                    name: sprite.and_then(|(_, s)| s.name.clone()),
                    surface: p.map_or(0, |p| p.get_surface(&t.alias) + p.get_item_height(&t.alias))
                        as f32
                        + o.render_y_offset,
                    table: o.is_table_surface(&t.sprites, &t.alias),
                    bed: has("BedType"),
                    container: saved.map(|c| c.r#type.clone()).or(loot),
                    facing: match get("Facing") {
                        Some("N") => Some(D::N),
                        Some("S") => Some(D::S),
                        Some("W") => Some(D::W),
                        Some("E") => Some(D::E),
                        _ => None,
                    },
                    grid: sprite.and_then(|(r, s)| {
                        let g = t.sprites.grid(s.sprite_grid?);
                        Some((g.get_sprite_grid_pos_x(r), g.get_sprite_grid_pos_y(r)))
                    }),
                    many_squares_door: has("DoubleDoor") || has("GarageDoor"),
                    garage_door: has("GarageDoor"),
                    trash_can: has("IsTrashCan"),
                    toilet: get("CustomName").is_some_and(|n| n.contains("Toilet")),
                }
            });
            Ok(seen.collect())
        })
    }

    /// `square.getRoom()`: its number and its name
    pub(super) fn room(&mut self, (x, y, z): At) -> Result<Option<(usize, String)>, Fail> {
        let i = with_tables(self.h.cx.s, |g, _| {
            Ok(g.get_grid_square(x, y, z).and_then(room_index))
        })?;
        let grid = self.h.cx.s.state.world_grid.borrow().clone();
        Ok(i.and_then(|i| Some((i, grid?.borrow().rooms.get(i)?.name.clone()))))
    }
    /// `square.hasWater() || object.hasFluid()`
    pub(super) fn wet(&mut self, at: At, o: &Seen) -> Result<bool, Fail> {
        for (i, u) in objects_of(self.h.cx, at)?.into_iter().enumerate() {
            let asks = if i == o.index { "hasFluid" } else { "hasWater" };
            if matches!(method(self.h.cx, &u, asks, &[])?, Object::Boolean(true)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// zombie.iso.IsoGridSquare.hasAdjacentCanStandSquare
    pub(super) fn can_stand_beside(&mut self, (x, y, z): At) -> Result<bool, Fail> {
        with_tables(self.h.cx.s, |g, t| {
            let beside = (0..8).map(D::from_index);
            let mut squares = beside.filter_map(|d| g.get_grid_square(x + d.dx(), y + d.dy(), z));
            Ok(squares.any(|q| can_stand(q, g, &t.alias)))
        })
    }

    /// The end of a spawn with checks: the condition of what has one, a closed bag
    fn checked(&mut self, item: &Item) -> Result<(), Fail> {
        let s = self.h.cx.s;
        let (food, weapon, bag) = read_item(item, |i| {
            Ok((
                matches!(i.kind, ItemKind::Food(_)),
                i.item_type == ItemType::Weapon,
                matches!(i.kind, ItemKind::Container(_)),
            ))
        })?;
        let (cooked, shown, sharp) = with_script_and_all(s, item, |_, script, _| {
            (
                has_tag(script, "base:spawncooked"),
                has_tag(script, "base:showcondition"),
                script_complex(script, "sharpness").is_some(),
            )
        })?;
        if food && cooked {
            method(self.h.cx, item, "setCooked", &[Object::Boolean(true)])?;
        }
        if weapon {
            // `Rand.Next(100) < 90`: randomizeFirearmAsLoot
            self.next(100)?;
        }
        if shown || weapon || sharp {
            self.general_condition(item, weapon, sharp)?;
        }
        if bag {
            let c: Rc<dyn Userdata> = inner(item)?;
            method(self.h.cx, &c, "setExplored", &[Object::Boolean(true)])?;
        }
        Ok(())
    }
    /// zombie.inventory.InventoryItem.randomizeGeneralCondition: the head's draw sets the condition too, as in the original
    fn general_condition(&mut self, item: &Item, weapon: bool, sharp: bool) -> Result<(), Fail> {
        let s = self.h.cx.s;
        let body =
            with_script_and_all(s, item, |_, i, _| script_str(i, "physicsObject").is_some())?;
        let max = read_item(item, |i| Ok(i.condition_max))?;
        let head = has_head_condition(item)?;
        for draws in [!weapon || body, head] {
            if draws {
                let v = self.next(max + 1)?.max(1).min(max);
                on_item(item, |i| i.condition = v)?;
            }
        }
        if sharp {
            let max = max_sharpness(item)?;
            let v = self.float(0.0, max)?;
            set_sharpness(item, v)?;
        }
        Ok(())
    }
    /// ItemSpawner.spawnItem(item, square, x, y, z)
    pub(super) fn put(&mut self, item: Item, at: At, place: [f32; 3]) -> Result<(), Fail> {
        let (item_type, bag) = read_item(&item, |i| {
            let bag = matches!(i.kind, ItemKind::Container(_));
            Ok((i.full_type.clone(), bag))
        })?;
        if !bag {
            return put_down(self.h.cx, &item, at, place);
        }
        self.h.cx.world().bags.borrow_mut().push(BagRequest {
            item,
            item_type,
            at,
            offset: place,
            times: 1,
            then: None,
        });
        Ok(())
    }
    /// trySpawnStoryItem(type, square, x, y, z)
    pub(super) fn try_spawn(&mut self, item: &str, at: At, place: [f32; 3]) -> Result<(), Fail> {
        if is_removed(self.h.cx, item)? {
            return Ok(());
        }
        match self.h.cx.create_item(item)? {
            Some(item) => self.put(item, at, place),
            None => Ok(()),
        }
    }
    /// The item of addWorldItem before it is put down
    pub(super) fn world_item(&mut self, item: &str, rotation: i32) -> Result<Option<Item>, Fail> {
        if is_removed(self.h.cx, item)? {
            return Ok(None);
        }
        let Some(item) = self.h.cx.create_item(item)? else {
            return Ok(None);
        };
        on_item(&item, |i| i.world_z_rotation = rotation as f32)?;
        self.checked(&item)?;
        Ok(Some(item))
    }
    /// addWorldItem(type, square, x, y, z, rotation)
    pub(super) fn add_world_item(
        &mut self,
        item: &str,
        at: At,
        place: [f32; 3],
        rotation: i32,
    ) -> Result<(), Fail> {
        match self.world_item(item, rotation)? {
            Some(item) => self.put(item, at, place),
            None => Ok(()),
        }
    }
    /// addWorldItem(type, square, x, y, z, true)
    pub(super) fn add_turned(&mut self, item: &str, at: At, place: [f32; 3]) -> Result<(), Fail> {
        let rotation = self.next(360)?;
        self.add_world_item(item, at, place, rotation)
    }
    /// trySpawnStoryItem(type, object, true): IsoObject.addItemToObjectSurface
    pub(super) fn on_surface(
        &mut self,
        item: Option<String>,
        at: At,
        o: &Seen,
    ) -> Result<(), Fail> {
        let Some(item) = item else { return Ok(()) };
        if is_removed(self.h.cx, &item)? {
            return Ok(());
        }
        let (x, y) = match o.facing {
            Some(D::E) => (self.float(0.4, 0.42)?, self.float(0.19, 0.34)?),
            Some(D::W) => (self.float(0.6, 0.64)?, self.float(0.19, 0.34)?),
            Some(D::N) => (self.float(0.44, 0.64)?, 0.67),
            Some(_) => (self.float(0.44, 0.64)?, 0.42),
            None => (self.float(0.4, 0.8)?, self.float(0.4, 0.8)?),
        };
        // the original turns the item before it looks whether there is one: the story ends there
        let made = self.h.cx.create_item(&item)?.ok_or_else(super::npe)?;
        // IsoWorldInventoryObject draws a rotation too
        self.range(0, 360)?;
        let turn = self.next(360)?;
        on_item(&made, |i| i.world_z_rotation = turn as f32)?;
        self.checked(&made)?;
        self.put(made, at, [x, y, o.z()])
    }

    fn basic(&mut self) -> Result<(), Fail> {
        // doPlankStash
        self.chance(100)?;
        self.pet_dish()?;
        let houses = self.h.cx.sandbox_int("SurvivorHouseChance").unwrap_or(3) != 1;
        let mut room_def = None;
        let mut kids_room = false;
        let mut fireplace = false;
        let [x1, y1, x2, y2] = self.b.bounds;
        for x in x1 - 1..x2 + 1 {
            for y in y1 - 1..y2 + 1 {
                for z in -32..31 {
                    let at = (x, y, z);
                    if !self.h.has_square(at) {
                        continue;
                    }
                    let mut objects = self.look(at)?;
                    if !fireplace && objects.iter().any(|o| o.holds("fireplace")) {
                        for item in ["Base.Tongs", "Base.Bellows", "Base.FireplacePoker"] {
                            if self.chance(4)? {
                                self.on_ground(at, item)?;
                                fireplace = true;
                            }
                        }
                        // what is put down here comes in its turn, as in the original
                        objects = self.look(at)?;
                    }
                    let mut i = 0;
                    while let Some(o) = objects.get(i) {
                        self.object(at, o, houses)?;
                        i += 1;
                        if self.h.object_count(at) != objects.len() {
                            objects = self.look(at)?;
                        }
                    }
                    let Some((room, name)) = self.room(at)?.filter(|_| houses) else {
                        continue;
                    };
                    if room_def.is_none() {
                        room_def = Some(room);
                    } else if room_def != Some(room) {
                        room_def = Some(room);
                        kids_room = match name.as_str() {
                            "kidsbedroom" => true,
                            "bedroom" => self.is_kids_room(at)?,
                            _ => false,
                        };
                    }
                    if kids_room {
                        self.bedroom(at, true)?;
                    } else {
                        self.room_things(at, &name)?;
                    }
                }
            }
        }
        // the dead survivor story is drawn with the building's (`ChunkStories::dead_survivors`)
        Ok(())
    }

    /// addItemOnGround(square, type)
    pub(super) fn on_ground(&mut self, at: At, item: &str) -> Result<(), Fail> {
        if is_removed(self.h.cx, item)? {
            return Ok(());
        }
        // the place is drawn before the item is made
        let place = [self.float(0.2, 0.8)?, self.float(0.2, 0.8)?];
        self.h
            .spawn_item(item, at, Some(place), ItemChange::Nothing)
    }

    /// The dish of a cat or a dog, and one of its things
    fn pet_dish(&mut self) -> Result<(), Fail> {
        let room = |name: &str| {
            let of = |r: &StoryRoom| r.name.eq_ignore_ascii_case(name);
            self.b.rooms.iter().find(|r| of(r))
        };
        let (kitchen, hall) = (room("kitchen"), room("hall"));
        if !((kitchen.is_none() || hall.is_none()) && self.chance(20)?) {
            return Ok(());
        }
        let first = if self.chance(2)? { hall } else { None };
        let Some(room) = first.or(kitchen) else {
            return Ok(());
        };
        let Some(at) = self.extra_free(room)? else {
            return Ok(());
        };
        self.on_ground(at, "Base.WaterDish")?;
        if self.chance(3)? {
            if let Some(at) = self.extra_free(room)? {
                let i = self.next(6)?;
                let item = [
                    "Base.CatFoodBag",
                    "Base.CatTreats",
                    "Base.DogChew",
                    "Base.DogFoodBag",
                    "Base.Leash",
                    "Base.DogTag_Pet",
                ][i as usize];
                self.on_ground(at, item)?;
            }
        }
        Ok(())
    }
    /// zombie.iso.IsoGridSquare.isExtraFreeSquare
    pub(super) fn is_extra_free(&self, at: At) -> bool {
        self.h.has_square(at)
            && self.h.is_free_square(at, false)
            && self.h.object_count(at) < 2
            && self.h.floor_without_stairs(at)
    }
    /// zombie.iso.RoomDef.getExtraFreeSquare
    pub(super) fn extra_free(&mut self, room: &StoryRoom) -> Result<Option<At>, Fail> {
        let mut choices = Vec::new();
        for [x1, y1, x2, y2] in &room.rects {
            for x in *x1..*x2 {
                for y in *y1..*y2 {
                    let at = (x, y, room.z);
                    if self.is_extra_free(at) {
                        choices.push(at);
                    }
                }
            }
        }
        if choices.is_empty() {
            return Ok(None);
        }
        let i = self.next(choices.len() as i32)?;
        Ok(Some(choices[i as usize]))
    }
    /// zombie.iso.RoomDef.isKidsRoom of the room the square is in
    fn is_kids_room(&mut self, (x, y, z): At) -> Result<bool, Fail> {
        let mut rooms = self.b.rooms.iter();
        match rooms.find(|r| r.holds((x, y, z))) {
            Some(room) => self.kids(room),
            None => Ok(false),
        }
    }
    /// zombie.iso.RoomDef.isKidsRoom
    pub(super) fn kids(&mut self, room: &StoryRoom) -> Result<bool, Fail> {
        if room.name == "kidsbedroom" {
            return Ok(true);
        }
        if self.b.rooms.len() as i32 > MAXIMUM_ROOM_COUNT {
            return Ok(false);
        }
        let ([x1, y1, x2, y2], z) = (room.bounds, room.z);
        for x in x1..x2 {
            for y in y1..y2 {
                let found = with_tables(self.h.cx.s, |g, t| {
                    let q = g.get_grid_square(x, y, z);
                    let mut sprites = q.iter().flat_map(|q| &q.objects).filter_map(|o| o.sprite);
                    Ok(sprites
                        .any(|r| (t.sprites.sprite(r).name.as_deref()).is_some_and(is_kids_tile)))
                })?;
                if found {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The doors, the windows, the oven and the tables
    fn object(&mut self, at: At, o: &Seen, houses: bool) -> Result<(), Fail> {
        if self.next(100)? <= 65 && o.door && !o.many_squares_door {
            self.open_door(at, o)?;
        }
        if o.window {
            // the alarm, which this window would set off, is switched off: NOT PORTED (it is the scene's)
            if self.chance(80)? {
                self.toggle_window(at, o)?;
            }
            if let Some(curtain) = self.curtain(at, o)? {
                if self.chance(15)? {
                    toggle_curtain_silent(self.h.cx.s, map_object(&curtain)?)?;
                }
            }
        }
        if !houses {
            return Ok(());
        }
        if self.next(100)? < 15 && o.holds("stove") {
            if let Some(food) = self.pick("OvenFoodClutter")? {
                self.in_container(at, o, &food)?;
            }
        }
        if o.table && o.container.is_none() && !self.table_done && self.can_stand_beside(at)? {
            // checkForTableSpawn
            if let Some((_, room)) = self.room(at)? {
                if self.chance(10)? {
                    self.table_done = self.table_story(at, o, &room)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn held(&mut self, at: At, o: &Seen) -> Result<Rc<dyn Userdata>, Fail> {
        let objects = objects_of(self.h.cx, at)?;
        objects.get(o.index).cloned().ok_or_else(super::npe)
    }
    /// IsoDoor.ToggleDoorSilent of an inside door
    fn open_door(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let door = self.held(at, o)?;
        let exterior = method(self.h.cx, &door, "isExterior", &[])?;
        let m = map_object(&door)?;
        let s = self.h.cx.s;
        if matches!(exterior, Object::Boolean(true))
            || on(s, m, |q, o, g, _| Ok(is_barricaded(q, o, g)))?
        {
            return Ok(());
        }
        set_door(s, m, |d| d.open = !d.open)
    }
    /// IsoWindow.ToggleWindow(null)
    fn toggle_window(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let window = self.held(at, o)?;
        let m = map_object(&window)?;
        let s = self.h.cx.s;
        change(s, m, |o| {
            let ObjectKind::IsoWindow(w) = &mut o.kind else {
                return Ok(());
            };
            if w.perma_locked || w.smashed {
                return Ok(());
            }
            w.locked = false;
            w.open = !w.open;
            o.sprite = if w.open {
                w.open_sprite
            } else {
                w.closed_sprite
            };
            Ok(())
        })
    }
    fn curtain(&mut self, at: At, o: &Seen) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        let window = self.held(at, o)?;
        Ok(match method(self.h.cx, &window, "HasCurtains", &[])? {
            Object::Userdata(u) => Some(u),
            _ => None,
        })
    }
    /// `container.AddItem(type)` of a cooked food
    fn in_container(&mut self, at: At, o: &Seen, food: &str) -> Result<(), Fail> {
        let stove = self.held(at, o)?;
        let Object::Userdata(c) = method(self.h.cx, &stove, "getContainer", &[])? else {
            return Ok(());
        };
        let made = method(self.h.cx, &c, "AddItem", &[Object::str(food)])?;
        let Object::Userdata(item) = made else {
            return Ok(());
        };
        if read_item(&item, |i| Ok(matches!(i.kind, ItemKind::Food(_))))? {
            method(self.h.cx, &item, "setCooked", &[Object::Boolean(true)])?;
            set_auto_age_on_ground(self.h.cx.s, &item)?;
        }
        Ok(())
    }

    fn room_things(&mut self, at: At, name: &str) -> Result<(), Fail> {
        match name {
            "kitchen" => self.kitchen(at),
            "barcountertwiggy" => self.desks(at, "TwiggyClutter", (50, 30, 1), "counter"),
            "bathroom" => self.bathroom(at),
            "bedroom" => self.bedroom(at, false),
            "cafe" => self.cafe(at),
            "gigamart" | "grocery" => self.grocery(at),
            "livingroom" => self.living_room(at),
            "office" | "jackiejayestudio" | "mayorwestpointoffice" => self.office(at),
            "judgematthassset" => self.desks(at, "JudgeClutter", (80, 50, 2), "desk"),
            "nolansoffice" => self.desks(at, "OfficeCarDealerClutter", (80, 50, 2), "desk"),
            "woodcraftset" => self.desks(at, "WoodcraftClutter", (80, 50, 2), "desk"),
            "laundry" => self.laundry(at),
            "hall" => self.general(at, "HallClutter"),
            "garageStorage" | "garage" => self.general(at, "GarageStorageClutter"),
            _ => Ok(()),
        }
    }

    /// trySpawnStoryItem(a thing of the list, square, 0.4..0.8, 0.4..0.8, the surface)
    fn on_top(&mut self, at: At, o: &Seen, list: &'static str) -> Result<(), Fail> {
        let item = self.pick(list)?;
        let (x, y) = (self.float(0.4, 0.8)?, self.float(0.4, 0.8)?);
        match item {
            Some(item) => self.try_spawn(&item, at, [x, y, o.z()]),
            None => Ok(()),
        }
    }
    /// doTwiggyStuff, doJudgeStuff, doNolansOfficeStuff, doWoodcraftStuff: one thing, then `more` others
    pub(super) fn desks(
        &mut self,
        at: At,
        list: &'static str,
        (first, then, more): (i32, i32, i32),
        kind: &str,
    ) -> Result<(), Fail> {
        for o in self.look(at)? {
            if o.table
                && self.next(100)? < first
                && !o.bed
                && (o.container.is_none() || o.holds(kind))
            {
                self.on_top(at, &o, list)?;
                if self.next(100)? < then {
                    for _ in 0..more {
                        self.on_top(at, &o, list)?;
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn office(&mut self, at: At) -> Result<(), Fail> {
        for o in self.look(at)? {
            if o.table
                && self.chance(2)?
                && self.h.object_count(at) == 2
                && !o.bed
                && (o.container.is_none() || o.holds("desk"))
            {
                for (list, chance) in [
                    ("OfficePenClutter", 66),
                    ("OfficePaperworkClutter", 66),
                    ("OfficeOtherClutter", 66),
                    ("OfficeTreatClutter", 20),
                ] {
                    if self.next(100)? < chance {
                        self.on_top(at, &o, list)?;
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn cafe(&mut self, at: At) -> Result<(), Fail> {
        for o in self.look(at)? {
            if !o.table {
                continue;
            }
            if self.chance(3)? {
                let (x, y) = (self.float(0.4, 0.8)?, self.float(0.4, 0.8)?);
                self.try_spawn("Base.MugWhite", at, [x, y, o.z()])?;
            }
            if self.next(100)? < 40
                && self.h.object_count(at) == 2
                && !o.bed
                && (o.container.is_none() || o.holds("desk"))
            {
                self.on_top(at, &o, "CafeClutter")?;
                if self.next(100)? < 40 {
                    self.on_top(at, &o, "CafeClutter")?;
                }
            }
        }
        Ok(())
    }
    fn grocery(&mut self, at: At) -> Result<(), Fail> {
        for o in self.look(at)? {
            if o.table
                && self.next(100)? < 20
                && self.h.object_count(at) == 2
                && o.container.is_some()
            {
                self.on_top(at, &o, "GroceryClutter")?;
                if self.next(100)? < 40 {
                    self.on_top(at, &o, "GroceryClutter")?;
                }
            }
        }
        Ok(())
    }
    /// doGeneralRoom
    fn general(&mut self, at: At, list: &'static str) -> Result<(), Fail> {
        for o in self.look(at)? {
            if o.table && self.h.object_count(at) <= 3 && self.chance(3)? {
                let item = self.pick(list)?;
                self.on_surface(item, at, &o)?;
            }
        }
        Ok(())
    }
    fn living_room(&mut self, at: At) -> Result<(), Fail> {
        if !self.can_stand_beside(at)? {
            return Ok(());
        }
        let objects = self.look(at)?;
        let mut to_add = None;
        for o in &objects {
            if o.radio || o.television {
                return Ok(());
            }
            if !o.bed && o.surface > 0.0 && o.surface < 30.0 && self.chance(5)? {
                to_add = Some(o);
            }
        }
        if let Some(o) = to_add {
            let item = self.pick("LivingroomClutter")?;
            self.on_surface(item, at, o)?;
        }
        Ok(())
    }

    /// doBedroomStuff and doKidsBedroomStuff
    fn bedroom(&mut self, at: At, kids: bool) -> Result<(), Fail> {
        for o in self.look(at)? {
            if o.name.is_none() {
                continue;
            }
            let bed = o.named("bedding") && o.bed;
            let pillow = bed
                && matches!(
                    (o.facing, o.grid),
                    (Some(D::E), Some((0, 0 | 1)))
                        | (Some(D::W), Some((1, 0 | 1)))
                        | (Some(D::N), Some((0 | 1, 1)))
                        | (Some(D::S), Some((0 | 1, 0)))
                );
            if bed && self.chance(if pillow { 3 } else { 7 })? {
                if !pillow {
                    let mut item = self.pick("BedClutter")?;
                    if kids && self.chance(3)? {
                        item = self.kid_item()?;
                    }
                    return self.on_surface(item, at, &o);
                }
                let mut item = Some("Base.Pillow".to_string());
                if self.chance(if kids { 20 } else { 100 })? {
                    item = if kids {
                        self.kid_item()?
                    } else {
                        self.pick("PillowClutter")?
                    };
                }
                let across = if kids { (0.34, 0.74) } else { (0.19, 0.34) };
                let (x, y, turn) = match o.facing {
                    Some(D::E) => (0.42, self.float(across.0, across.1)?, (85, 95)),
                    Some(D::W) => (0.64, self.float(across.0, across.1)?, (265, 275)),
                    Some(D::N) => (self.float(0.44, 0.64)?, 0.67, (355, 365)),
                    _ => (self.float(0.44, 0.64)?, 0.42, (175, 185)),
                };
                let turn = self.range(turn.0, turn.1)?;
                let Some(item) = item else { return Ok(()) };
                return self.add_world_item(&item, at, [x, y, o.z()], turn);
            } else if o.holds("sidetable") && self.chance(7)? {
                let item = if kids {
                    self.kid_item()?
                } else if self.chance(10)? {
                    self.pick("WatchClutter")?
                } else {
                    self.pick("SidetableClutter")?
                };
                if item.is_some() && o.facing.is_some() {
                    return self.on_surface(item, at, &o);
                }
            }
        }
        Ok(())
    }

    /// Nothing else stands on this counter
    fn bare_counter(objects: &[Seen]) -> bool {
        !objects
            .iter()
            .any(|o| o.named("sink") || o.stove || o.radio)
    }
    fn kitchen(&mut self, at: At) -> Result<(), Fail> {
        let counters = self.list("KitchenCounterClutter");
        let mut sinks = self.list("KitchenSinkClutter").to_vec();
        let stoves = self.list("KitchenStoveClutter");
        if self.chance(100)? {
            sinks.push("Base.PotScrubberFrog".into());
        }
        let (mut sink, mut counter, mut microwave) = (false, false, false);
        let objects = self.look(at)?;
        for o in &objects {
            if o.name.is_none() {
                continue;
            }
            if !microwave && o.holds("microwave") && self.chance(4)? {
                self.coffee(at, o)?;
                microwave = true;
            }
            if !sink && o.named("sink") && self.chance(4)? {
                if let Some(facing) = o.facing {
                    if self.chance(100)? {
                        self.sink_clutter(facing, o, at, &sinks)?;
                    }
                    sink = true;
                }
            } else if !counter && o.holds("counter") && self.chance(6)? {
                if let Some(facing) = o.facing.filter(|_| Self::bare_counter(&objects)) {
                    self.counter_clutter(facing, o, at, &counters)?;
                    counter = true;
                }
            } else if o.stove && o.holds("stove") && self.chance(4)? {
                if let Some(facing) = o.facing {
                    self.stove_clutter(facing, o, at, &stoves)?;
                }
            }
        }
        Ok(())
    }
    /// A forgotten mug of coffee in the microwave
    fn coffee(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let oven = self.held(at, o)?;
        let Object::Userdata(c) = method(self.h.cx, &oven, "getContainer", &[])? else {
            return Ok(());
        };
        method(self.h.cx, &c, "removeAllItems", &[])?;
        let Some(mug) = self.h.cx.create_item("Base.Mugl")? else {
            return Ok(());
        };
        if let Object::Userdata(f) = method(self.h.cx, &mug, "getFluidContainer", &[])? {
            let all = method(self.h.cx, &f, "getCapacity", &[])?;
            method(self.h.cx, &f, "addFluid", &[Object::str("Coffee"), all])?;
        }
        method(self.h.cx, &c, "AddItem", &[Object::Userdata(mug)]).map(drop)
    }
    fn bathroom(&mut self, at: At) -> Result<(), Fail> {
        let clutter = self.list("BathroomSinkClutter");
        let (mut sink, mut counter) = (false, false);
        let objects = self.look(at)?;
        for o in &objects {
            if o.name.is_none() {
                continue;
            }
            if o.toilet && self.chance(5)? {
                let mut item = "Base.Plunger";
                if self.chance(2)? {
                    item = "Base.ToiletBrush";
                }
                if self.chance(10)? {
                    item = "Base.ToiletPaper";
                }
                if let Some(facing) = o.facing {
                    let place = match facing {
                        D::E => [0.16, 0.84],
                        D::S => [0.84, 0.16],
                        _ => {
                            let side = if self.chance(2)? { 0.84 } else { 0.16 };
                            if facing == D::W {
                                [0.84, side]
                            } else {
                                [side, 0.84]
                            }
                        }
                    };
                    return self.try_spawn(item, at, [place[0], place[1], 0.0]);
                }
            }
            let none = !sink && !counter;
            if none && o.named("sink") && self.chance(5)? && o.surface > 0.0 {
                if let Some(facing) = o.facing {
                    self.sink_clutter(facing, o, at, &clutter)?;
                    sink = true;
                }
            } else if none && o.holds("counter") && self.chance(5)? {
                if let Some(facing) = o.facing.filter(|_| Self::bare_counter(&objects)) {
                    self.counter_clutter(facing, o, at, &clutter)?;
                    counter = true;
                }
            }
        }
        Ok(())
    }
    fn laundry(&mut self, at: At) -> Result<(), Fail> {
        let clutter = self.list("LaundryRoomClutter");
        let (mut sink, mut counter) = (false, false);
        let objects = self.look(at)?;
        for o in &objects {
            if o.name.is_none() {
                continue;
            }
            let is_counter = o.holds("counter");
            if !sink && o.named("sink") && self.chance(4)? {
                if let Some(facing) = o.facing {
                    self.sink_clutter(facing, o, at, &clutter)?;
                    sink = true;
                }
            } else if !counter && is_counter && self.chance(6)? {
                if let Some(facing) = o.facing.filter(|_| Self::bare_counter(&objects)) {
                    self.counter_clutter(facing, o, at, &clutter)?;
                    counter = true;
                }
            } else if !is_counter && o.table && self.h.object_count(at) <= 3 && self.chance(3)? {
                let item = self.pick("LaundryRoomClutter")?;
                self.on_surface(item, at, o)?;
            }
        }
        Ok(())
    }

    fn stove_clutter(&mut self, facing: D, o: &Seen, at: At, list: &[String]) -> Result<(), Fail> {
        let far = self.range(1, 3)? == 2;
        // `Rand.Next(1, size)`: not the last of the list
        let i = self.range(1, list.len() as i32)?;
        let Some(item) = list.get(i as usize - 1) else {
            return Ok(());
        };
        let (x, y) = match (facing, far) {
            (D::W, false) => (0.570_312_5, 0.804_687_5),
            (D::W, true) => (0.570_312_5, 0.257_812_5),
            (D::E, false) => (0.5, 0.789_062_5),
            (D::E, true) => (0.5, 0.187_5),
            (D::S, false) => (0.312_5, 0.531_25),
            (D::S, true) => (0.875, 0.531_25),
            (_, false) => (0.3203, 0.523_475),
            (_, true) => (0.8907, 0.523_475),
        };
        self.add_turned(item, at, [x, y, o.z()])
    }
    /// The places and the things of generateCounterClutter and generateSinkClutter, no place and no thing twice
    fn places(&mut self, most: i32, list: &[String]) -> Result<Vec<i32>, Fail> {
        let max = most.min(list.len() as i32 + 1);
        let mut places = Vec::new();
        for _ in 0..self.range(1, max)? {
            let mut place = self.range(1, 5)?;
            while places.contains(&place) {
                place = self.range(1, 5)?;
            }
            places.push(place);
        }
        Ok(places)
    }
    fn another<'l>(
        &mut self,
        list: &'l [String],
        already: &mut Vec<&'l String>,
    ) -> Result<&'l String, Fail> {
        loop {
            let i = self.range(1, list.len() as i32 + 1)?;
            let item = &list[i as usize - 1];
            if !already.contains(&item) {
                already.push(item);
                return Ok(item);
            }
        }
    }
    fn counter_clutter(
        &mut self,
        facing: D,
        o: &Seen,
        at: At,
        list: &[String],
    ) -> Result<(), Fail> {
        if list.is_empty() {
            return Ok(());
        }
        let mut already = Vec::new();
        for place in self.places(5, list)? {
            let item = self.another(list, &mut already)?;
            let i = place as usize - 1;
            let z = o.z();
            match facing {
                D::S => {
                    let y = self.float(0.2, 0.523)?;
                    let x = [0.138, 0.383, 0.633, 0.78][i];
                    self.add_turned(item, at, [x, y, z])?;
                }
                D::N => {
                    let y = self.float(0.531_25, 0.937_5)?;
                    let x = [0.133, 0.38, 0.625, 0.92][i];
                    self.try_spawn(item, at, [x, y, z])?;
                }
                D::E => {
                    let x = self.float(0.226, 0.593)?;
                    let y = [0.14, 0.33, 0.64, 0.92][i];
                    self.try_spawn(item, at, [x, y, z])?;
                }
                _ => {
                    let x = self.float(0.585_937_5, 0.9)?;
                    let y = [0.218_75, 0.421_875, 0.71, 0.9175][i];
                    self.try_spawn(item, at, [x, y, z])?;
                }
            }
        }
        Ok(())
    }
    fn sink_clutter(&mut self, facing: D, o: &Seen, at: At, list: &[String]) -> Result<(), Fail> {
        if list.is_empty() {
            return Ok(());
        }
        let spots: [(f32, f32); 4] = match facing {
            D::S => [
                (0.718_75, 0.125),
                (0.0935, 0.218_75),
                (0.132_812_5, 0.589_375),
                (0.789_062_5, 0.589_375),
            ],
            D::N => [
                (0.921_875, 0.921_875),
                (0.164_062_5, 0.898_437_5),
                (0.021_875, 0.5),
                (0.867_187_5, 0.5),
            ],
            D::E => [
                (0.234_375, 0.859_375),
                (0.593_75, 0.875),
                (0.531_25, 0.125),
                (0.210_937, 0.132_812_5),
            ],
            _ => [
                (0.515_625, 0.109_375),
                (0.578_125, 0.890_625),
                (0.882_812_5, 0.898_437_5),
                (0.867_187_5, 0.165_312_5),
            ],
        };
        let mut already = Vec::new();
        for place in self.places(4, list)? {
            let item = self.another(list, &mut already)?;
            let (x, y) = spots[place as usize - 1];
            self.add_turned(item, at, [x, y, o.z()])?;
        }
        Ok(())
    }
}
