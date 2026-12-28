//! The session as the live animals see it: [`AnimalGround`] over the loaded squares, the Lua values of the items, the
//! vehicles and the player.
//!
//! Known differences: the session has one player and no zombie as an object, so `people` is the player; a blow on a
//! fence leaves it standing (NOT PORTED: IsoThumpable.animalHit and IsoObject.Damage by an animal); a closed door on
//! a path stops the animal; an animal hears the sounds the session registers for its vehicles and devices, whose
//! source is not kept, so it takes all of them for those of a place.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::super::exposed_doors::{as_player, map_object, object_at, on};
use super::super::exposed_methods::npe;
use super::super::exposed_player::{
    square_object, with_tables, CellSquares, IsoPlayerObject, MapObjectObject,
};
use super::super::exposer::{Fail, JavaStatics};
use super::super::item_place::{
    add_item, container_of, item_of, loose_item, read_item, remove, remove_from_hands, values_of,
};
use super::super::world_init_host::ChunkTables;
use super::super::world_object::call;
use super::super::{floor_items, fluid_container, new_game_player};
use super::objects;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::animals::animal_gene::Rand;
use crate::zombie::characters::animals::animal_zone::AnimalZone;
use crate::zombie::characters::animals::live::ground::*;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_meta_grid::AnimalZoneRef;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

/// `IsoMetaGrid`'s animal zones as the live animals read them: a copy, taken again when their number changes
#[derive(Default)]
pub struct ZoneCopy {
    pub zones: Vec<AnimalZone>,
    pub by_id: HashMap<(i64, i64), AnimalZoneRef>,
}

/// The items the animals hold on to, by their id
#[derive(Default)]
pub struct Items(RefCell<HashMap<ItemKey, Rc<dyn Userdata>>>);

impl Items {
    /// The key of an item, whose Lua value is kept
    pub fn key(&self, item: &Rc<dyn Userdata>) -> Result<ItemKey, Fail> {
        let key = i64::from(super::super::item_place::id_of(item)?);
        self.0.borrow_mut().insert(key, item.clone());
        Ok(key)
    }
    pub fn get(&self, key: ItemKey) -> Option<Rc<dyn Userdata>> {
        self.0.borrow().get(&key).cloned()
    }
    pub fn all(&self) -> Vec<(ItemKey, Rc<dyn Userdata>)> {
        let all = self.0.borrow();
        all.iter().map(|(k, u)| (*k, u.clone())).collect()
    }
    /// Forgets the items for which `used` is false
    pub fn retain(&self, used: impl Fn(ItemKey) -> bool) {
        self.0.borrow_mut().retain(|k, _| used(*k));
    }
}

pub struct SessionGround<'a> {
    pub s: &'a Rc<JavaStatics>,
    pub t: RefCell<&'a mut KahluaThread>,
    pub items: &'a Items,
    pub zones: Rc<ZoneCopy>,
    /// What failed in a method that has no way to say so
    pub trouble: RefCell<Vec<String>>,
    /// The rustling plants of this tick (`ObjectRenderEffects`): a draw for each new one
    pub rustling: &'a RefCell<Vec<(Square, usize)>>,
    /// IsoPlayer.callOut and isLuringAnimals
    pub player: &'a Cell<PlayerCalls>,
}

/// The fields of IsoPlayer only the animals read
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerCalls {
    pub call_out: bool,
    pub luring: bool,
}

pub fn text(e: Fail) -> String {
    format!("{e:?}")
}

/// `IsoGridSquare.getFloor`: the last object with solidfloor
fn floor<'q>(q: &'q IsoGridSquare, t: &ChunkTables) -> Option<(usize, &'q IsoObject)> {
    let floor = |o: &IsoObject| o.has_property(&t.sprites, F::solidfloor);
    q.objects.iter().enumerate().rev().find(|(_, o)| floor(o))
}

/// zombie.iso.IsoGridSquare.checkHaveGrass, with the `grassFloor` its callers ask for too
fn grass(q: &IsoGridSquare, t: &ChunkTables) -> Option<usize> {
    let (index, floor) = floor(q, t)?;
    let sprite = t.sprites.sprite(floor.sprite?);
    sprite.properties.get(&t.alias, "grassFloor")?;
    let grazed = floor.attached_anim_sprite.iter().flatten().any(|a| {
        let s = t.sprites.sprite(*a);
        s.name.as_deref() == Some("blends_natural_01_87")
    });
    (!grazed).then_some(index)
}

/// zombie.iso.IsoGridSquare.checkHaveGrass alone: a floor without a sprite has it
pub fn have_grass(s: &JavaStatics, at: Square) -> Result<bool, Fail> {
    with_tables(s, |g, t| {
        let Some((_, o)) = g
            .get_grid_square(at.0, at.1, at.2)
            .and_then(|q| floor(q, t))
        else {
            return Ok(false);
        };
        let grass = o.sprite.is_none_or(|sprite| {
            let sprite = t.sprites.sprite(sprite);
            sprite.properties.get(&t.alias, "grassFloor").is_some()
        });
        let grazed = o.attached_anim_sprite.iter().flatten().any(|a| {
            let s = t.sprites.sprite(*a);
            s.name.as_deref() == Some("blends_natural_01_87")
        });
        Ok(grass && !grazed)
    })
}

impl SessionGround<'_> {
    fn sq<R>(
        &self,
        at: Square,
        or: R,
        f: impl FnOnce(&IsoGridSquare, &CellSquares, &ChunkTables) -> R,
    ) -> R {
        let r = with_tables(self.s, |g, t| {
            let q = g.get_grid_square(at.0, at.1, at.2);
            Ok(q.map(|q| f(q, g, t)))
        });
        r.ok().flatten().unwrap_or(or)
    }
    fn two(
        &self,
        a: Square,
        b: Square,
        f: impl FnOnce(&IsoGridSquare, &IsoGridSquare, &CellSquares, &ChunkTables) -> bool,
    ) -> bool {
        self.sq(a, false, |q, g, t| {
            let to = g.get_grid_square(b.0, b.1, b.2);
            to.is_some_and(|to| f(q, to, g, t))
        })
    }
    fn note<R>(&self, r: Result<R, Fail>) -> Option<R> {
        r.map_err(|e| self.trouble.borrow_mut().push(text(e))).ok()
    }
    /// A Java method of an item (or any Lua value)
    pub fn ask(
        &self,
        u: &Rc<dyn Userdata>,
        name: &'static str,
        args: &[Object],
    ) -> Result<Object, Fail> {
        let mut all = vec![Object::Userdata(u.clone())];
        all.extend_from_slice(args);
        let mut t = self.t.borrow_mut();
        call(self.s, &mut t, u.class().name, name, &all)
    }
    fn number(&self, u: &Rc<dyn Userdata>, name: &'static str) -> f32 {
        match self.note(self.ask(u, name, &[])) {
            Some(Object::Number(v)) => v as f32,
            _ => 0.0,
        }
    }
    fn string(&self, u: &Rc<dyn Userdata>, name: &'static str) -> Option<String> {
        match self.note(self.ask(u, name, &[]))? {
            Object::String(v) => Some(String::from_utf16_lossy(&v)),
            _ => None,
        }
    }
    fn player(&self) -> Option<Rc<IsoPlayerObject>> {
        match self.s.state.iso_players.borrow()[0].as_ref()? {
            Object::Userdata(u) => as_player(u).ok()?.inventory.owner.upgrade(),
            _ => None,
        }
    }
    /// The IsoWorldInventoryObject an item lies as
    fn world_item(&self, item: &Rc<dyn Userdata>) -> Option<Rc<MapObjectObject>> {
        let o = item_of(item).ok()?;
        let w = o.world_item.borrow();
        w.as_ref()?.upgrade()
    }
    pub fn trough(&self, at: Square) -> Option<Rc<dyn Userdata>> {
        self.note(objects::object_of(self.s, at, "IsoFeedingTrough"))?
    }
    fn vehicle(&self, id: i32) -> Option<Rc<super::super::vehicles::vehicle::VehicleObject>> {
        self.s.state.vehicles.by_id(i16::try_from(id).ok()?)
    }
    fn part_container(&self, vehicle: i32, part: &str) -> Option<Rc<dyn Userdata>> {
        let c = self.vehicle(vehicle)?.part(part)?.get_item_container()?;
        Some(c)
    }
    /// `InventoryItemFactory.CreateItem`
    fn create(&mut self, kind: &str) -> Result<Option<Rc<dyn Userdata>>, String> {
        let mut t = self.t.borrow_mut();
        let item = new_game_player::create_item(self.s, &mut t, kind).map_err(text)?;
        item.map(loose_item).transpose().map_err(text)
    }
    fn put_down(&self, item: &Rc<dyn Userdata>, sq: Square, at: (f32, f32)) -> Result<(), Fail> {
        let q = square_object(&self.s.state, sq.0, sq.1, sq.2);
        floor_items::add_world_inventory_item(self.s, &q, item, (at.0, at.1, 0.0))
    }
    /// The special object of IsoGridSquare.testCollideSpecialObjects
    fn special_between(&self, from: Square, to: Square) -> Option<(Square, usize)> {
        self.sq(from, None, |q, g, t| {
            let to = g.get_grid_square(to.0, to.1, to.2);
            let o = q.test_collide_special_objects(&t.sprites, &t.alias, to, g)?;
            Some(((o.0, o.1, o.2), o.3))
        })
    }
}

impl AnimalGround for SessionGround<'_> {
    fn loaded(&self, sq: Square) -> bool {
        self.sq(sq, false, |_, _, _| true)
    }
    fn chunk_loaded(&self, x: i32, y: i32) -> bool {
        self.loaded((x, y, 0))
    }
    fn is_free(&self, sq: Square, count_characters: bool) -> bool {
        // the moving objects of a square: the player
        let there = count_characters
            && self
                .person(Who::Player(0))
                .is_some_and(|p| p.square == Some(sq));
        self.sq(sq, false, |q, _, _| q.is_free(count_characters, there))
    }
    fn have_roof(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, _| q.have_roof)
    }
    fn has_smoke(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, _| q.has(F::smoke))
    }
    fn has_water(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, t| {
            let water = |o: &IsoObject| o.has_property(&t.sprites, F::water);
            q.objects.iter().any(water)
        })
    }
    fn has_puddle(&self, sq: Square) -> bool {
        // getPuddleFloor: an object with solidfloor whose `hasWater()` holds
        let count = self.sq(sq, 0, |q, _, _| q.objects.len());
        (0..count).any(|i| {
            let solid = self.sq(sq, false, |q, _, t| {
                let o = q.objects.get(i);
                o.is_some_and(|o| o.has_property(&t.sprites, F::solidfloor))
            });
            let o = solid.then(|| self.note(object_at(self.s, sq, Some(i))));
            match o.flatten() {
                Some(Object::Userdata(u)) => {
                    matches!(self.ask(&u, "hasWater", &[]), Ok(Object::Boolean(true)))
                }
                _ => false,
            }
        })
    }
    fn has_grass(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, t| grass(q, t).is_some())
    }
    fn remove_grass(&mut self, sq: Square) {
        let Some(floor) = self.sq(sq, None, |q, _, t| grass(q, t)) else {
            return;
        };
        let r = object_at(self.s, sq, Some(floor)).and_then(|o| match o {
            Object::Userdata(u) => objects::graze(self.s, map_object(&u)?),
            _ => Err(npe()),
        });
        self.note(r);
        // the objects with canBeRemoved go too
        loop {
            let next = self.sq(sq, None, |q, _, t| {
                let gone = |o: &IsoObject| o.has_property(&t.sprites, F::canBeRemoved);
                q.objects.iter().position(gone)
            });
            let Some(i) = next else { break };
            let r = object_at(self.s, sq, Some(i)).and_then(|o| match o {
                Object::Userdata(u) => {
                    let q = square_object(&self.s.state, sq.0, sq.1, sq.2);
                    let mut t = self.t.borrow_mut();
                    floor_items::transmit_remove_from(self.s, &mut t, &q, &u)
                }
                _ => Err(npe()),
            });
            if self.note(r).is_none() {
                break;
            }
        }
    }
    fn is_blocked_to(&self, sq: Square, to: Square) -> bool {
        self.two(sq, to, |a, b, g, _| a.is_blocked_to(b, g))
    }
    fn is_wall_to(&self, sq: Square, to: Square) -> bool {
        self.two(sq, to, |a, b, g, _| a.is_wall_to(b, g))
    }
    fn is_window_to(&self, sq: Square, to: Square) -> bool {
        self.two(sq, to, |a, b, g, _| a.is_window_to(b, g))
    }
    fn is_hoppable_to(&self, sq: Square, to: Square) -> bool {
        self.two(sq, to, |_, _, g, t| {
            super::super::traps::is_hoppable_to(g, t, sq, to)
        })
    }
    fn solid_floor(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, t| q.treat_as_solid_floor(&t.alias))
    }
    fn stairs(&self, sq: Square, to: Square) -> Option<bool> {
        self.sq(sq, None, |q, g, _| {
            q.has_stairs().then(|| q.is_same_staircase(g, to))
        })
    }
    fn apparent_z(&self, sq: Square) -> f32 {
        self.sq(sq, sq.2 as f32, |q, _, t| {
            q.get_apparent_z(&t.alias, 0.5, 0.5, true)
        })
    }
    fn hoppable(&self, sq: Square, west: bool) -> bool {
        let flag = if west { F::HoppableW } else { F::HoppableN };
        self.sq(sq, false, |q, _, _| q.has(flag))
    }
    fn door_or_window_stops(&mut self, from: Square, to: Square) -> bool {
        self.special_between(from, to).is_some()
    }
    fn in_building(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, _| {
            super::super::exposed_doors::room_index(q).is_some()
        })
    }
    fn movement_mod(
        &mut self,
        sq: Option<Square>,
        feeler: Option<Square>,
        z: f32,
        rand: &mut Rand,
    ) -> f32 {
        let Some(sq) = sq else { return 1.0 };
        if z - (pz_math::fastfloor(z) as f32) < 0.5f32 {
            let next = feeler.filter(|f| *f != sq);
            for at in std::iter::once(sq).chain(next) {
                let plants = self.sq(at, Vec::new(), |q, _, t| {
                    let bush = |o: &IsoObject| {
                        o.sprite.is_some_and(|s| {
                            let sprite = t.sprites.sprite(s);
                            sprite.tileset_name.as_deref() == Some("f_bushes_1")
                                || sprite.properties.get(&t.alias, "Bush").is_some()
                        })
                    };
                    if !q.has_type(T::tree) && !q.objects.iter().any(bush) {
                        return Vec::new();
                    }
                    let all = q.objects.iter().enumerate().skip(1);
                    all.filter(|(_, o)| matches!(o.kind, ObjectKind::IsoTree(_)) || bush(o))
                        .map(|(i, _)| i)
                        .collect()
                });
                let mut rustling = self.rustling.borrow_mut();
                for i in plants {
                    if !rustling.contains(&(at, i)) {
                        // ObjectRenderEffects.getNew
                        rand.next_float(45.0, 60.0);
                        rustling.push((at, i));
                    }
                }
            }
        }
        if self.sq(sq, false, |q, _, _| q.has_stairs()) {
            0.75
        } else {
            1.0
        }
    }
    fn settle(
        &self,
        last: Option<Square>,
        current: Option<Square>,
        at: (f32, f32, f32),
    ) -> (f32, f32, f32) {
        let settled = with_tables(self.s, |g, t| Ok(settle(g, t, last, current, at)));
        settled.unwrap_or(at)
    }
    fn animal_zone(&self, id: (i64, i64)) -> Option<&AnimalZone> {
        self.zone_by_ref(*self.zones.by_id.get(&id)?)
    }
    fn zone_by_ref(&self, zone: AnimalZoneRef) -> Option<&AnimalZone> {
        self.zones.zones.get(zone.0 as usize)
    }
    fn collides(&self, sq: Square, dx: i32, dy: i32, dz: i32) -> bool {
        self.sq(sq, true, |q, g, t| {
            // IsoMetaGrid.isValidChunk: the loaded squares are all inside the map
            q.test_collide_adjacent_simple(&t.sprites, &t.alias, g, dx, dy, dz, |_, _| true)
        })
    }
    fn line_collides(&self, from: (f32, f32), to: (f32, f32), z: i32, flags: i32) -> bool {
        let ground = self.s.state.vehicles.ground.borrow().clone();
        let Some(ground) = ground else { return false };
        // LineClearCollide's own flags: 1 ignore doors, 2 close to walls, as `vehicles::Ground` takes them
        match ground.line_clear_collide([from.0, from.1], [to.0, to.1], z, flags & 3) {
            Ok(blocked) => blocked,
            Err(e) => {
                self.trouble.borrow_mut().push(e);
                false
            }
        }
    }
    fn slide_along_vehicles(&self, _at: (f32, f32, f32), next: (f32, f32)) -> (f32, f32) {
        // NOT PORTED: PolygonalMap2.resolveCollision of an animal (it walks through a parked vehicle)
        next
    }
    fn can_attach_animal(&self, sq: Square) -> bool {
        self.sq(sq, false, |q, _, t| {
            q.objects.iter().any(|o| {
                matches!(o.kind, ObjectKind::IsoTree(_))
                    || o.has_property_str(&t.sprites, &t.alias, "CanAttachAnimal")
            })
        })
    }
    fn thumpable_between(&self, from: Square, to: Square) -> Option<ThumpTarget> {
        let (square, index) = self.special_between(from, to)?;
        let is_thumpable = self.sq(square, None, |q, _, _| match q.objects.get(index)?.kind {
            ObjectKind::IsoThumpable(_) => Some(true),
            ObjectKind::IsoDoor(_) => Some(false),
            _ => None,
        })?;
        Some(ThumpTarget {
            square,
            index: index as i32,
            is_thumpable,
        })
    }
    fn thump(&mut self, target: ThumpTarget, _damage: f32) -> Thumped {
        let open = self.sq(target.square, None, |q, _, _| {
            let o = q.objects.get(target.index as usize)?;
            Some(match &o.kind {
                ObjectKind::IsoDoor(d) => d.open,
                ObjectKind::IsoThumpable(t) => t.is_door && t.open,
                _ => false,
            })
        });
        match open {
            None => Thumped::Destroyed,
            Some(true) => Thumped::Open,
            Some(false) => Thumped::Standing,
        }
    }

    fn person(&self, who: Who) -> Option<Person> {
        if who != Who::Player(0) {
            return None;
        }
        let p = self.player()?;
        let (x, y, z, sneaking) = {
            let player = p.player.try_borrow().ok()?;
            let m = &player.character.moving;
            (m.x, m.y, m.z, player.character.sneaking)
        };
        let floor = pz_math::fastfloor;
        let square = Some((floor(x), floor(y), floor(z))).filter(|q| self.loaded(*q));
        let outside = square.is_some_and(|q| self.sq(q, false, |q, _, _| q.has(F::exterior)));
        let (moving, running, sprinting) = p.motion.get();
        let calls = self.player.get();
        let level = |perk| new_game_player::perk_level(&p, perk);
        Some(Person {
            x,
            y,
            z,
            square,
            dead: super::super::ingame_time::is_dead(&p),
            exists: true,
            in_vehicle: self.s.state.vehicles.player_vehicle.borrow().is_some(),
            online_id: -1,
            moving,
            running,
            sprinting,
            sneaking,
            outside,
            call_out: calls.call_out,
            luring: calls.luring,
            width: 0.3,
            perks: Perks {
                tracking: level("Tracking"),
                sneak: level("Sneak"),
                lightfoot: level("Lightfoot"),
                nimble: level("Nimble"),
                husbandry: level("Husbandry"),
                aiming: level("Aiming"),
            },
            ..Person::default()
        })
    }
    fn people(&self) -> Vec<Who> {
        self.player()
            .map_or_else(Vec::new, |_| vec![Who::Player(0)])
    }
    fn can_see(&self, from: (f32, f32, f32), who: Who) -> bool {
        use crate::zombie::iso::iso_grid_square::{line_clear, TestResults};
        let Some(p) = self.person(who) else {
            return false;
        };
        let f = pz_math::fastfloor;
        // LosUtil.lineClear(cell, x, y, z, x1, y1, z1, false) != Blocked
        let r = with_tables(self.s, |g, t| {
            let (a, b) = ((f(from.0), f(from.1), f(from.2)), (f(p.x), f(p.y), f(p.z)));
            Ok(line_clear(
                &t.sprites, &t.alias, g, a.0, a.1, a.2, b.0, b.1, b.2, false, 10_000, false,
            ))
        });
        r.is_ok_and(|r| r != TestResults::Blocked)
    }

    fn item(&self, item: ItemKey, milk_type: Option<&str>) -> Option<ItemFacts> {
        let u = self.items.get(item)?;
        let full_type = read_item(&u, |i| Ok(i.full_type.clone())).ok()?;
        let class = u.class().name;
        let kind = if class.ends_with(".Food") {
            let rotten = matches!(self.ask(&u, "isRotten", &[]), Ok(Object::Boolean(true)));
            ItemKind::Food {
                food_type: self.string(&u, "getFoodType"),
                rotten,
                hunger_change: self.number(&u, "getHungerChange"),
                hung_change: self.number(&u, "getHungChange"),
                thirst_change: self.number(&u, "getThirstChange"),
            }
        } else if class.ends_with(".DrainableComboItem") {
            let uses = self.number(&u, "getCurrentUses") as i32;
            ItemKind::Drainable { uses }
        } else {
            ItemKind::Other
        };
        let live = self.note(fluid_container::live_of(self.s, &u)).flatten();
        let only = |name: &str| {
            let names = live.as_ref().map(|l| l.fluid_names());
            names.is_some_and(|n| n.len() == 1 && n[0].eq_ignore_ascii_case(name))
        };
        let milk = if milk_type.is_some_and(only) {
            live.as_ref().map_or(0.0, |l| l.amount())
        } else {
            0.0
        };
        Some(ItemFacts {
            full_type,
            feed_type: self.string(&u, "getAnimalFeedType"),
            kind,
            // isPureWater(true): water, tainted or not, and nothing else
            pure_water: live.as_ref().is_some_and(|l| {
                let names = l.fluid_names();
                let water = |n: &String| n == "Water" || n == "TaintedWater";
                !names.is_empty() && names.iter().all(water)
            }),
            square: self.world_item(&u).map(|w| w.at),
            milk,
        })
    }
    fn items_in(&self, store: Store) -> Option<Vec<ItemKey>> {
        let c: Rc<dyn Userdata> = match store {
            Store::Trough(at) => {
                let u = self.trough(at)?;
                let all = map_object(&u).ok()?.containers(self.s);
                self.note(all)?.first()?.clone()
            }
            Store::Vehicle(id) => self.part_container(id, "TrailerAnimalFood")?,
        };
        let items = self.note(values_of(&c))?;
        items.iter().map(|i| self.items.key(i).ok()).collect()
    }
    fn trough_of(&self, item: ItemKey) -> Option<Square> {
        let u = self.items.get(item)?;
        let c = container_of(item_of(&u).ok()?).ok()??;
        let o = super::super::exposed_item_container::parent_object(&c)?;
        let is = on(self.s, &o, |_, o, _, _| {
            Ok(matches!(o.kind, ObjectKind::IsoFeedingTrough))
        });
        is.is_ok_and(|b| b).then_some(o.at)
    }
    fn remove_fluid(&mut self, item: ItemKey, amount: f32) {
        let Some(u) = self.items.get(item) else {
            return;
        };
        let r = fluid_container::live_of(self.s, &u).and_then(|l| {
            let mut l = l.ok_or_else(npe)?;
            l.remove(amount);
            fluid_container::store(self.s, &l, &u)
        });
        self.note(r);
    }
    fn set_food(&mut self, item: ItemKey, hung_change: f32, thirst_change: f32) {
        let Some(u) = self.items.get(item) else {
            return;
        };
        let set = |name, v: f32| self.note(self.ask(&u, name, &[Object::Number(f64::from(v))]));
        set("setHungChange", hung_change);
        set("setThirstChange", thirst_change);
    }
    fn use_drainable(&mut self, item: ItemKey) -> Result<(), String> {
        let u = self.items.get(item).ok_or("the item is gone")?;
        self.ask(&u, "Use", &[]).map(drop).map_err(text)
    }
    fn eat_up(&mut self, item: ItemKey, on_ground: bool, by: Replacement) -> Result<(), String> {
        let u = self.items.get(item).ok_or("the item is gone")?;
        let name = match by {
            Replacement::OnUse => "getReplaceOnUse",
            Replacement::OnDeplete => "getReplaceOnDeplete",
        };
        let instead = if u.class().name.ends_with(".DrainableComboItem") || by == Replacement::OnUse
        {
            self.string(&u, name).filter(|n| !n.is_empty())
        } else {
            None
        };
        let instead = match instead {
            Some(kind) => {
                let module = read_item(&u, |i| Ok(i.full_type.clone())).map_err(text)?;
                let module = module.split('.').next().unwrap_or("Base").to_string();
                let kind = if kind.contains('.') {
                    kind
                } else {
                    format!("{module}.{kind}")
                };
                self.create(&kind)?
            }
            None => None,
        };
        let done = || -> Result<(), Fail> {
            let mut t = self.t.borrow_mut();
            if on_ground {
                let w = self.world_item(&u).ok_or_else(npe)?;
                let at = w.at;
                floor_items::transmit_remove(self.s, &mut t, &w)?;
                drop(t);
                if let Some(new) = &instead {
                    self.put_down(new, at, (0.0, 0.0))?;
                }
                return Ok(());
            }
            if let Some(p) = self.player() {
                remove_from_hands(self.s, &mut t, &p, &u)?;
            }
            if let Some(c) = container_of(item_of(&u)?)? {
                remove(self.s, &mut t, &c, &u)?;
                if let Some(new) = &instead {
                    add_item(self.s, &mut t, &c, new)?;
                }
            }
            Ok(())
        };
        done().map_err(text)
    }
    fn trough_eaten(&mut self, trough: Square) {
        if let Some(u) = self.trough(trough) {
            let r = map_object(&u).and_then(|o| objects::check_overlay(self.s, o));
            self.note(r);
        }
    }
    fn trough_water(&self, trough: Square) -> f32 {
        let Some(u) = self.trough(trough) else {
            return 0.0;
        };
        let live = self.note(fluid_container::live_of(self.s, &u)).flatten();
        live.map_or(0.0, |l| l.amount())
    }
    fn trough_drink(&mut self, trough: Square, amount: f32) {
        let Some(u) = self.trough(trough) else { return };
        let r = objects::trough_remove_water(self.s, &u, amount);
        self.note(r);
    }
    fn trough_north(&self, trough: Square) -> bool {
        let Some(u) = self.trough(trough) else {
            return false;
        };
        let north = map_object(&u).and_then(|o| objects::trough_save(self.s, o));
        north.is_ok_and(|v| v.north)
    }

    fn drop_item(
        &mut self,
        kind: &str,
        weight: Option<f32>,
        sq: Square,
        at: (f32, f32),
    ) -> Result<(), String> {
        let Some(u) = self.create(kind)? else {
            return Ok(());
        };
        if let Some(weight) = weight {
            // the script's weight times the animal's
            let Object::Number(w) = self.ask(&u, "getWeight", &[]).map_err(text)? else {
                return Err("getWeight gave no number".into());
            };
            let w = [Object::Number(f64::from(w as f32 * weight))];
            self.ask(&u, "setWeight", &w).map_err(text)?;
            self.ask(&u, "setActualWeight", &w).map_err(text)?;
            self.ask(&u, "setCustomWeight", &[Object::Boolean(true)])
                .map_err(text)?;
        }
        self.put_down(&u, sq, at).map_err(text)
    }
    fn create_egg(&mut self, kind: &str) -> Result<Option<ItemKey>, String> {
        let egg = self.create(kind)?;
        egg.map(|u| self.items.key(&u)).transpose().map_err(text)
    }
    fn fertilize_egg(&mut self, egg: ItemKey, hatch: &FertileEgg) -> Result<(), String> {
        let u = self.items.get(egg).ok_or("the egg is gone")?;
        super::egg::fertilize(self.s, &u, hatch).map_err(text)
    }
    fn egg_in_container(&mut self, egg: ItemKey, animal_id: i32) -> Result<(), String> {
        let u = self.items.get(egg).ok_or("the egg is gone")?;
        let holder = super::inventory::item_of_animal(self.s, animal_id);
        let holder = holder.ok_or("the animal's item is not in the session")?;
        let c = item_of(&holder).and_then(container_of).map_err(text)?;
        let c = c.ok_or("java.lang.NullPointerException: ItemContainer")?;
        let mut t = self.t.borrow_mut();
        add_item(self.s, &mut t, &c, &u).map(drop).map_err(text)
    }
    fn drop_egg(&mut self, egg: ItemKey, sq: Square, at: (f32, f32)) -> Result<(), String> {
        let u = self.items.get(egg).ok_or("the egg is gone")?;
        self.put_down(&u, sq, at).map_err(text)
    }
    fn egg_in_vehicle(&mut self, egg: ItemKey, vehicle: i32) -> Result<bool, String> {
        let u = self.items.get(egg).ok_or("the egg is gone")?;
        let c = self
            .part_container(vehicle, "TrailerAnimalEggs")
            .or_else(|| self.part_container(vehicle, "TrailerAnimalFood"));
        let Some(c) = c else { return Ok(false) };
        let mut t = self.t.borrow_mut();
        add_item(self.s, &mut t, &c, &u).map_err(text)?;
        Ok(true)
    }
    fn update_egg(&mut self, egg: ItemKey) -> Result<Option<EggHatch>, String> {
        let u = self.items.get(egg).ok_or("the egg is gone")?;
        super::egg::check(self.s, &u).map_err(text)
    }

    fn vehicle_speed(&self, vehicle: i32) -> f32 {
        let v = self.vehicle(vehicle);
        v.map_or(0.0, |v| v.get_current_speed_km_hour())
    }
    fn vehicle_square(&self, vehicle: i32) -> Option<Square> {
        let v = self.vehicle(vehicle)?;
        let m = v.moving.try_borrow().ok()?;
        let f = pz_math::fastfloor;
        Some((f(m.x), f(m.y), f(m.z))).filter(|q| self.loaded(*q))
    }

    fn zone_square(&self, sq: Square) -> Option<ZoneSquare> {
        let (have_roof, kinds) = self.sq(sq, None, |q, _, t| {
            let kinds: Vec<_> = q
                .objects
                .iter()
                .map(|o| objects::zone_object(o, t))
                .collect();
            Some((q.have_roof, kinds))
        })?;
        let mut out = ZoneSquare {
            have_roof,
            ..ZoneSquare::default()
        };
        for (i, kind) in kinds.into_iter().enumerate() {
            match kind {
                objects::ZoneKind::Item => {
                    let item = object_at(self.s, sq, Some(i)).and_then(|o| match o {
                        Object::Userdata(u) => objects::ground_item(self.s, &u, self.items),
                        _ => Err(npe()),
                    });
                    out.objects.extend(self.note(item).flatten());
                }
                objects::ZoneKind::Is(o) => out.objects.push(o),
                objects::ZoneKind::Other => {}
            }
        }
        out.corpses = super::corpse::animal_corpses(self.s, sq);
        Some(out)
    }
    fn sound_heard(&self, at: (f32, f32, f32), wild: bool) -> Option<HeardSound> {
        let bonus = if wild { 3.0f32 } else { 1.0 };
        let mut loudest = None;
        let mut loudest_volume = 0.0f32;
        for sound in self.s.state.vehicles.world_sounds.borrow().iter() {
            let [x, y, z] = sound.at;
            let (dx, dy) = (at.0 - x as f32, at.1 - y as f32);
            let dz = at.2 * 3.0 - z as f32 * 3.0;
            let dist_sq = dx * dx + dy * dy + dz * dz;
            let radius = sound.radius as f32 * bonus;
            if dist_sq > radius * radius || sound.radius == 0 {
                continue;
            }
            let volume = sound.volume as f32 * (1.0 - dist_sq / (radius * radius));
            if volume > loudest_volume {
                loudest_volume = volume;
                // getSoundAttractAnimal (`zombieIgnoreDist` is 0)
                let mut delta = dist_sq / (radius * radius);
                let room = |q: Square| {
                    self.sq(q, None, |q, _, _| {
                        Some(super::super::exposed_doors::room_index(q))
                    })
                };
                let f = pz_math::fastfloor;
                if let (Some(a), Some(b)) = (room((x, y, z)), room((f(at.0), f(at.1), f(at.2)))) {
                    if a != b {
                        delta *= 1.2;
                        if a.is_none() || b.is_none() {
                            delta *= 1.4;
                        }
                    }
                }
                loudest = Some(HeardSound {
                    x,
                    y,
                    radius: sound.radius,
                    attract: sound.volume as f32 * (1.0 - delta).clamp(0.0, 1.0),
                    from_device: false,
                    from_vehicle: false,
                    player: None,
                });
            }
        }
        loudest
    }
}

/// zombie.iso.IsoMovingObject.doStairs, then handleSlopedSurface: the height of the staircase under it, the whole
/// level after a top stair, and off the open side of a stairwell.
fn settle(
    g: &CellSquares,
    t: &ChunkTables,
    last: Option<Square>,
    current: Option<Square>,
    (mut px, mut py, mut pz): (f32, f32, f32),
) -> (f32, f32, f32) {
    let sq = |x: i32, y: i32, z: i32| g.get_grid_square(x, y, z);
    let here = current.and_then(|q| sq(q.0, q.1, q.2));
    let before = last.and_then(|q| sq(q.0, q.1, q.2));
    let top = |s: &IsoGridSquare| s.has_type(T::stairsTN) || s.has_type(T::stairsTW);
    let has = |s: Option<&IsoGridSquare>, kind: T| s.is_some_and(|s| s.has_type(kind));
    let round = |v: f32| (f64::from(v) + 0.5).floor() as f32;
    let frac = |v: f32| f64::from(v) - f64::from(v).floor();
    let (low, high) = (f64::from(0.2f32), f64::from(0.8f32));
    if let (Some(mut cur), Some(last)) = (here, before) {
        if top(cur) && pz - (pz_math::fastfloor(pz) as f32) < 0.1f32 {
            if let Some(below) = sq(cur.x, cur.y, cur.z - 1).filter(|b| top(b)) {
                cur = below;
            }
        }
        if top(last) {
            pz = round(pz);
        }
        let mut z = pz;
        if cur.has_stairs() {
            z = cur.get_apparent_z(&t.alias, px - cur.x as f32, py - cur.y as f32, true);
        }
        let up = sq(last.x, last.y, last.z + 1);
        if last.has_type(T::stairsTN) && up.is_some_and(|u| u.has(F::WallN)) {
            if frac(px) > high && !has(sq(last.x + 1, last.y, last.z), T::stairsTN) {
                px = px.floor() + 0.8f32;
            }
            if !cur.has_stairs() {
                py = round(py);
            }
        }
        if last.has_type(T::stairsTW) && up.is_some_and(|u| u.has(F::WallW)) {
            if frac(py) > high && !has(sq(last.x, last.y + 1, last.z), T::stairsTW) {
                py = py.floor() + 0.8f32;
            }
            if !cur.has_stairs() {
                px = round(px);
            }
        }
        let down = |dx: i32, dy: i32| sq(cur.x + dx, cur.y + dy, cur.z - 1);
        if cur.has(F::WallN) && has(down(0, 0), T::stairsTN) {
            if frac(px) > high && !has(down(1, 0), T::stairsTN) {
                px = px.floor() + 0.8f32;
            }
            if frac(px) < low && !has(down(-1, 0), T::stairsTN) {
                px = px.floor() + 0.2f32;
            }
        }
        if cur.has(F::WallW) && has(down(0, 0), T::stairsTW) {
            if frac(py) > high && !has(down(0, 1), T::stairsTW) {
                py = py.floor() + 0.8f32;
            }
            if frac(py) < low && !has(down(0, -1), T::stairsTW) {
                py = py.floor() + 0.2f32;
            }
        }
        if (z - pz).abs() < 0.95f32 {
            pz = z;
        }
    }
    // handleSlopedSurface
    if let Some(cur) = here {
        if last != current {
            if let Some(last) = before {
                if last.has_sloped_surface(&t.alias)
                    && last.get_sloped_surface_height_max(&t.alias) == 1.0f32
                {
                    pz = round(pz);
                }
            }
        }
        let dz = cur.get_sloped_surface_height_at(&t.alias, px % 1.0f32, py % 1.0f32);
        if dz > 0.0 {
            pz = cur.z as f32 + dz;
        }
    }
    (px, py, pz)
}
