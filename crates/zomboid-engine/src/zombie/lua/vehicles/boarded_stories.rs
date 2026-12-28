//! The planks, the sheet metal and the sheets the stories put on doors and windows, and the buildings that are mostly
//! that: RBPoliceSiege, RBGunstoreSiege and RBJackieJaye of zombie.randomizedWorld.randomizedBuilding.
//!
//! NOT PORTED: a barricade with no plank
//! (RDSBanditRaid draws 0 to 3) is not put up: it is nothing to see, and a save with one does not load.
use super::basic_building::{Run, Seen};
use super::object_hits::objects_of;
use super::zone_story_host::method;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoBarricade, IsoCurtain, IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::{
    iso_flag_type::IsoFlagType as F, iso_object_type::IsoObjectType as T,
};
use crate::zombie::lua::building::{add_object, change};
use crate::zombie::lua::exposed_doors::{map_object, north_of, on, toggle_curtain_silent, At};
use crate::zombie::lua::exposed_player::{
    square_is_outside, square_object, with_tables, MapObjectObject,
};
use crate::zombie::lua::exposed_sprites::with_sprites;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::randomized_world::zone_story_bodies::{ItemName, ZoneStoryHost};
use std::rc::Rc;

const BAGS: [&str; 5] = [
    "Base.Bag_WeaponBag",
    "Base.Bag_SurvivorBag",
    "Base.Bag_FoodCanned",
    "Base.Bag_MedicalBag",
    "Base.Bag_ProtectiveCaseBulkyAmmo",
];

fn curtain_of(dir: D) -> T {
    match dir {
        D::N => T::curtainN,
        D::S => T::curtainS,
        D::W => T::curtainW,
        _ => T::curtainE,
    }
}

impl Run<'_, '_, '_> {
    /// `isNorth`, and the square of `getOppositeSquare`
    pub(super) fn across(&mut self, at: At, o: &Seen) -> Result<(bool, At), Fail> {
        let u = self.held(at, o)?;
        let north = on(self.h.cx.s, map_object(&u)?, |_, o, _, _| Ok(north_of(o)))?;
        let north = north.ok_or_else(super::npe)?;
        let (x, y, z) = at;
        let other = if north { (x, y - 1, z) } else { (x - 1, y, z) };
        Ok((north, other))
    }
    /// The side of a door or a window that is out of the building: `Some(true)`, its own square
    pub(super) fn outer_side(&mut self, at: At, o: &Seen) -> Result<Option<bool>, Fail> {
        if self.room(at)?.is_none() {
            return Ok(Some(true));
        }
        let (_, other) = self.across(at, o)?;
        Ok((self.has(other) && self.room(other)?.is_none()).then_some(false))
    }
    /// AddBarricadeToObject gives a barricade: the square it goes on is there
    pub(super) fn takes_boards(&mut self, at: At, o: &Seen, opposite: bool) -> Result<bool, Fail> {
        let (_, other) = self.across(at, o)?;
        Ok(self.has(if opposite { other } else { at }))
    }
    /// IsoBarricade.AddBarricadeToObject(object, addOpposite), then addPlank(null, null) or addMetal(null, null)
    pub(super) fn board_up(
        &mut self,
        at: At,
        o: &Seen,
        opposite: bool,
        planks: i32,
        metal: bool,
    ) -> Result<(), Fail> {
        let (north, other) = self.across(at, o)?;
        let (to, dir) = match (north, opposite) {
            (true, false) => (at, D::N),
            (true, true) => (other, D::S),
            (false, false) => (at, D::W),
            (false, true) => (other, D::E),
        };
        if !self.has(to) || planks <= 0 && !metal {
            return Ok(());
        }
        // GetBarricadeOnSquare, and getNewBarricadeIndex on the other square
        let (old, place) = with_tables(self.h.cx.s, |g, t| {
            let q = g.get_grid_square(to.0, to.1, to.2);
            let objects = q.map_or(&[][..], |q| &q.objects[..]);
            let old = objects.iter().enumerate().find_map(|(i, o)| match &o.kind {
                ObjectKind::IsoBarricade(b) if b.direction == dir => Some((i, b.clone())),
                _ => None,
            });
            let curtain = objects.iter().position(|o| {
                matches!(o.kind, ObjectKind::IsoCurtain(_))
                    && o.get_type(&t.sprites) == curtain_of(dir)
            });
            let floor = || {
                let of = |o: &IsoObject| o.has_property(&t.sprites, F::solidfloor);
                objects.iter().rposition(of).map(|i| i + 1)
            };
            Ok((old, curtain.or_else(floor)))
        })?;
        let index = old.as_ref().map(|(i, _)| *i);
        let mut b = old.map_or(
            IsoBarricade {
                direction: dir,
                plank_health: [0; 4],
                metal_health: 0,
                metal_bar_health: 0,
            },
            |(_, b)| b,
        );
        if metal {
            if b.num_planks() == 0 && b.metal_health <= 0 {
                b.metal_health = 5000;
            }
        } else if b.is_wooden() {
            let free = b.plank_health.iter_mut().filter(|h| **h <= 0);
            free.take(planks as usize).for_each(|h| *h = 1000);
        }
        let Some(name) = b.sprite_name() else {
            return Ok(());
        };
        let s = self.h.cx.s;
        let sprite = with_sprites(s, |t| Ok(t.sprites.get_sprite(&name)))?;
        if let Some(i) = index {
            let all = objects_of(self.h.cx, to)?;
            let u = all.get(i).ok_or_else(super::npe)?;
            return change(s, map_object(u)?, |o| {
                o.kind = ObjectKind::IsoBarricade(b);
                o.sprite = Some(sprite);
                Ok(())
            });
        }
        let place = if to == at { Some(o.index + 1) } else { place };
        let object = IsoObject::new(ObjectKind::IsoBarricade(b), Some(sprite));
        self.add_special(to, "zombie.iso.objects.IsoBarricade", object, place)?;
        Ok(())
    }
    pub(super) fn add_special(
        &mut self,
        at: At,
        class: &'static str,
        object: IsoObject,
        index: Option<usize>,
    ) -> Result<Rc<MapObjectObject>, Fail> {
        let u = MapObjectObject::loose(at, class);
        *u.loose.object.borrow_mut() = Some(Box::new(object));
        let q = square_object(&self.h.cx.s.state, at.0, at.1, at.2);
        let held: Rc<dyn Userdata> = u.clone();
        let index = index.map_or(-1, |i| i as i32);
        add_object(self.h.cx.s, &q, &held, index, true)?;
        Ok(u)
    }
    /// `window.addSheet(null); window.HasCurtains().ToggleDoor(null)`: a new sheet hangs open, and is closed then; one
    /// that hung there already changes
    pub(super) fn sheet(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let (north, other) = self.across(at, o)?;
        let inside = self.room(at)?.is_some();
        let (to, dir, sprite) = match (north, inside) {
            (true, true) => (at, D::N, 22),
            (true, false) => (other, D::S, 23),
            (false, true) => (at, D::W, 20),
            (false, false) => (other, D::E, 21),
        };
        if !self.has(to) {
            return Ok(());
        }
        let s = self.h.cx.s;
        let there = with_tables(s, |g, t| {
            let q = g.get_grid_square(to.0, to.1, to.2);
            Ok(q.is_some_and(|q| {
                q.objects.iter().any(|o| {
                    o.special
                        && matches!(o.kind, ObjectKind::IsoCurtain(_))
                        && o.get_type(&t.sprites) == curtain_of(dir)
                })
            }))
        })?;
        if !there {
            let (closed_sprite, open_sprite) = with_sprites(s, |t| {
                let mut of = |n: i32| {
                    let name = format!("fixtures_windows_curtains_01_{n}");
                    Some(t.sprites.get_sprite(&name))
                };
                Ok((of(sprite - 4), of(sprite)))
            })?;
            let kind = ObjectKind::IsoCurtain(IsoCurtain {
                north,
                open: true,
                closed_sprite,
                open_sprite,
            });
            let object = IsoObject::new(kind, open_sprite);
            self.add_special(to, "zombie.iso.objects.IsoCurtain", object, None)?;
        }
        let window = self.held(at, o)?;
        if let Object::Userdata(c) = method(self.h.cx, &window, "HasCurtains", &[])? {
            toggle_curtain_silent(s, map_object(&c)?)?;
        }
        Ok(())
    }

    /// The doors and the windows of RBPoliceSiege and RBGunstoreSiege
    fn besiege(&mut self, police: bool) -> Result<(), Fail> {
        for at in self.squares() {
            self.each(at, |run, o| {
                if o.door && !o.many_squares_door && !run.b.spawn {
                    if let Some(own) = run.outer_side(at, o)? {
                        run.siege_boards(at, o, own)?;
                    }
                }
                if !o.window {
                    return Ok(true);
                }
                if police {
                    if run.next(100)? > 85 {
                        return Ok(true);
                    }
                    run.smash_window(at, o)?;
                }
                match run.outer_side(at, o)? {
                    // the police board them up inside, the others outside
                    Some(own) if at.2 == 0 => run.siege_boards(at, o, own == police)?,
                    _ if !police => run.sheet(at, o)?,
                    _ => {}
                }
                Ok(true)
            })?;
        }
        Ok(())
    }
    fn siege_boards(&mut self, at: At, o: &Seen, opposite: bool) -> Result<(), Fail> {
        if !self.takes_boards(at, o, opposite)? {
            return Ok(());
        }
        if self.next(2)? == 0 {
            let planks = self.range(1, 4)?;
            self.board_up(at, o, opposite, planks, false)
        } else {
            self.board_up(at, o, opposite, 0, true)
        }
    }
    pub(super) fn siege(&mut self, police: bool) -> Result<(), Fail> {
        self.besiege(police)?;
        let made = if police {
            let n = self.next(4)? + 1;
            self.zombies(n, Some("Police"), Some(50), None)?
        } else {
            let outfit = ["Hunter", "Survivalist03", "Veteran"][self.next(3)? as usize];
            self.zombies(1, Some(outfit), Some(0), None)?
        };
        for (i, bag) in BAGS.into_iter().enumerate() {
            if i == 0 || self.next(2)? == 0 {
                let at = self.free_in_building()?;
                self.bag_on_ground(bag, at)?;
            }
        }
        let car = if police {
            ["Base.CarLightsPolice", "Base.PickUpVanLightsPolice"][self.next(2)? as usize]
        } else if self.next(2)? == 0 {
            [
                "Base.OffRoad",
                "Base.PickUpVan",
                "Base.PickUpVanLightsFire",
                "Base.PickUpTruck",
                "Base.PickUpTruckLightsRanger",
                "Base.StepVan",
                "Base.SUV",
                "Base.Van",
                "Base.VanSeats",
            ][self.next(9)? as usize]
        } else {
            return Ok(());
        };
        if let Some(v) = self.car_on_nearest_nav(car, (!police).then_some("Survivalist"))? {
            v.set_alarmed(false);
            self.key_to_one(&made, &v)?;
        }
        Ok(())
    }
    pub(super) fn jackie_jaye(&mut self) -> Result<(), Fail> {
        for at in self.squares() {
            let room = self.room(at)?;
            if room.as_ref().is_some_and(|r| r.1 == "jackiejayestudio") {
                self.office(at)?;
            }
            self.each(at, |run, o| {
                if o.window {
                    let (_, other) = run.across(at, o)?;
                    let far = run.has(other);
                    let sheet = if room.is_some() {
                        far && run.outside(other)?
                    } else {
                        run.outside(at)? && far && run.room(other)?.is_some()
                    };
                    if sheet {
                        run.sheet(at, o)?;
                    }
                }
                Ok(true)
            })?;
        }
        let Some(room) = self.room_def("jackiejayestudio") else {
            return Ok(());
        };
        let made = self.zombies(1, Some("Jackie_Jaye"), Some(100), Some(room))?;
        if let Some(z) = made.first() {
            self.is_called(*z, ("Jackie", "Jaye"));
            if let Some(at) = self.free_in(room)? {
                for item in ["Base.Microphone", "Base.Notepad", "Base.Pen"] {
                    self.on_ground(at, item)?;
                }
                let press = ItemName::Person("Jackie", "Jaye");
                self.h.give_item(*z, "Base.PressID", press)?;
                let bed = (12482, 3910, 0);
                if self.has(bed) {
                    self.sleeping_bag_west_east(bed)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn has(&self, at: At) -> bool {
        use crate::zombie::randomized_world::vehicle_story_bodies::StoryHost;
        self.h.has_square(at)
    }
    fn outside(&mut self, at: At) -> Result<bool, Fail> {
        square_is_outside(self.h.cx.s, at)
    }
}
