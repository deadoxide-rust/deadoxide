//! RBSWATStation of zombie.randomizedWorld.randomizedBuilding: rifles on the gun shelves, armor, bags and cans of
//! ammunition on the furniture of the rooms "policeswat".
//!
//! NOT PORTED: rollWeaponUpgrades.
use super::basic_building::{Run, Seen};
use super::keys::on_item;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::lua::exposed_doors::{map_object, on, At};
use crate::zombie::lua::exposer::Fail;

const RIFLES: [(&str, i32); 3] = [
    ("Base.AssaultRifle", 40),
    ("Base.JS3T_Shotgun", 80),
    ("Base.MSR7T_Rifle", 60),
];
const AMMO_CANS: [(&str, i32); 5] = [
    ("Base.Bag_AmmoBox", 20),
    ("Base.Bag_AmmoBox_45", 20),
    ("Base.Bag_AmmoBox_308", 60),
    ("Base.Bag_AmmoBox_9mm", 60),
    ("Base.Bag_AmmoBox_ShotgunShells", 80),
];

impl Run<'_, '_, '_> {
    /// zombie.util.WeightedList.getRandom
    fn weighted(&mut self, list: &[(&'static str, i32)]) -> Result<&'static str, Fail> {
        let mut roll = self.next(list.iter().map(|(_, w)| w).sum())?;
        for (item, weight) in list {
            if roll < *weight {
                return Ok(item);
            }
            roll -= weight;
        }
        Err(super::npe())
    }
    /// AddWorldInventoryItem(item, x, y, z, false, true), setWorldRotation(item, x, y, z)
    fn lay_down(
        &mut self,
        item: &str,
        at: At,
        place: [f32; 3],
        turn: [f32; 3],
    ) -> Result<(), Fail> {
        let Some(item) = self.h.cx.create_item(item)? else {
            return Ok(());
        };
        on_item(&item, |i| {
            i.world_x_rotation = turn[0];
            i.world_y_rotation = turn[1];
            i.world_z_rotation = turn[2];
        })?;
        self.put(item, at, place)
    }
    /// spawnRifle: with its magazine in
    fn lay_rifle(&mut self, at: At, place: [f32; 3], turn: [f32; 3]) -> Result<(), Fail> {
        let kind = self.weighted(&RIFLES)?;
        let Some(gun) = self.weapon(kind, false)? else {
            return Ok(());
        };
        if self.text(&gun, "magazineType")?.is_some() {
            self.call(&gun, "setContainsClip", &[Object::Boolean(true)])?;
        }
        on_item(&gun, |i| {
            i.world_x_rotation = turn[0];
            i.world_y_rotation = turn[1];
            i.world_z_rotation = turn[2];
        })?;
        self.put(gun, at, place)
    }

    pub(super) fn swat(&mut self) -> Result<(), Fail> {
        // getBuildingObjectsSimple: what is put down on the way is not looked at
        let mut all = Vec::new();
        for at in self.squares() {
            if self.room(at)?.is_some_and(|r| r.1 == "policeswat") {
                all.extend(self.look(at)?.into_iter().map(|o| (at, o)));
            }
        }
        for (at, o) in all {
            if o.name.is_none() {
                continue;
            }
            let (custom, group) = self.names(at, &o)?;
            let east = o.facing == Some(D::E);
            if custom.is_some_and(|n| n.contains("Gun")) {
                self.gun_shelf(at, east)?;
                continue;
            }
            if !self.nothing_on_it(at)? {
                continue;
            }
            let of = |kind: &str| group.as_ref().is_some_and(|g| g.contains(kind));
            if of("Oak") && self.chance(5)? {
                self.armor(at, o.facing == Some(D::S), false)?;
                continue;
            }
            if of("Smooth") {
                if self.chance(5)? {
                    self.armor(at, east, true)?;
                    continue;
                }
                if self.chance(4)? {
                    let (gun, bag, turn) = if east {
                        ([0.64, 0.52, 0.25], [0.32, 0.56, 0.25], [270.0, 0.0])
                    } else {
                        ([0.54, 0.72, 0.25], [0.52, 0.4, 0.25], [0.0, 90.0])
                    };
                    self.lay_rifle(at, gun, [0.0, 0.0, turn[0]])?;
                    self.lay_down("Base.Bag_SWAT", at, bag, [0.0, 0.0, turn[1]])?;
                    continue;
                }
            }
            if o.container.as_deref() == Some("locker") && (group.is_none() || of("Green")) {
                self.ammo_cans(at, o.facing)?;
            }
        }
        Ok(())
    }
    /// The `CustomName` and the `GroupName` of an object
    fn names(&mut self, at: At, o: &Seen) -> Result<(Option<String>, Option<String>), Fail> {
        let u = self.held(at, o)?;
        on(self.h.cx.s, map_object(&u)?, |_, o, _, t| {
            let p = o.sprite.map(|r| &t.sprites.sprite(r).properties);
            let of = |name: &str| p.and_then(|p| p.get(&t.alias, name)).map(str::to_string);
            Ok((of("CustomName"), of("GroupName")))
        })
    }
    /// validSurface
    fn nothing_on_it(&mut self, at: At) -> Result<bool, Fail> {
        for o in self.look(at)? {
            let (custom, _) = self.names(at, &o)?;
            let taken = |n: &String| ["Phone", "Lamp", "Radio"].iter().any(|t| n.contains(t));
            if custom.as_ref().is_some_and(taken) {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// doGunShelfRifles
    fn gun_shelf(&mut self, at: At, east: bool) -> Result<(), Fail> {
        let (x, y, turn) = if east {
            (0.12, 0.56, [90.0, 90.0, 180.0])
        } else {
            (0.56, 0.12, [270.0, 0.0, 0.0])
        };
        let mut z = 0.48;
        for _ in 0..4 {
            if self.next(100)? < 20 {
                self.lay_rifle(at, [x, y, z], turn)?;
                z += 0.08;
            }
        }
        Ok(())
    }
    /// doBodyArmorTable, doBodyArmorTable2 (`low`): `along`, the table faces south, or east
    fn armor(&mut self, at: At, along: bool, low: bool) -> Result<(), Fail> {
        let (vest, hat) = match (low, along) {
            (false, true) => ([0.64, 0.28], [0.32, 0.28]),
            (false, false) => ([0.42, 0.68], [0.48, 0.4]),
            (true, true) => ([0.62, 0.32], [0.32, 0.38]),
            (true, false) => ([0.32, 0.64], [0.38, 0.32]),
        };
        let z = if low { 0.25 } else { 0.33 };
        let turns = if along { [270.0, 0.0] } else { [0.0, 90.0] };
        for (item, [x, y], turn) in [
            ("Base.Vest_BulletSWAT", vest, turns[0]),
            ("Base.Hat_SWAT", hat, turns[1]),
        ] {
            for step in [0.0, 0.36] {
                let place = if along {
                    [x, y + step, z]
                } else {
                    [x + step, y, z]
                };
                self.lay_down(item, at, place, [0.0, 0.0, turn])?;
            }
        }
        Ok(())
    }
    /// doAmmoCans
    fn ammo_cans(&mut self, at: At, facing: Option<D>) -> Result<(), Fail> {
        let n = self.range(1, 7)?;
        let (mut x, mut y, turn) = match facing {
            Some(D::E) => (0.34, 0.2, 90.0),
            Some(D::W) => (0.82, 0.2, 270.0),
            Some(D::N) => (0.2, 0.82, 0.0),
            _ => (0.2, 0.34, 180.0),
        };
        for _ in 0..n {
            let can = self.weighted(&AMMO_CANS)?;
            self.lay_down(can, at, [x, y, 0.52], [0.0, 0.0, turn])?;
            if matches!(facing, Some(D::E | D::W)) {
                y += 0.14;
            } else {
                x += 0.14;
            }
        }
        Ok(())
    }
}
