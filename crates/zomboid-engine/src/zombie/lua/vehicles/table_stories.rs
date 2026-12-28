//! zombie.randomizedWorld.randomizedBuilding.TableStories: a meal, a drink or some work left on a table of a living room, a
//! kitchen, a hall or a bedroom (`RBTableStoryBase` and its nine stories). `RBBasic` gives a building one at most.
use super::basic_building::{Run, Seen};
use super::zone_story_host::method;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::lua::exposed_doors::{map_object, At};
use crate::zombie::lua::exposed_player::{square_object, with_tables};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::world_object::sprite_grid_objects;

#[derive(Clone, Copy, PartialEq)]
enum Story {
    Breakfast,
    Dinner,
    Soup,
    Sewing,
    Electronics,
    FoodPreparation,
    Butcher,
    Sandwich,
    Drink,
}
use Story::*;

/// RBTableStoryBase.initStories, with the weights
const ALL: [(Story, i32); 9] = [
    (Breakfast, 10),
    (Dinner, 10),
    (Soup, 10),
    (Sewing, 5),
    (Electronics, 5),
    (FoodPreparation, 8),
    (Butcher, 3),
    (Sandwich, 10),
    (Drink, 7),
];

impl Story {
    fn rooms(self) -> &'static [&'static str] {
        match self {
            Sewing | Electronics => &["livingroom", "kitchen", "bedroom", "hall"],
            _ => &["livingroom", "kitchen", "hall"],
        }
    }
    fn needs_two(self) -> bool {
        matches!(self, Breakfast | Dinner | Soup)
    }
    fn not_at_a_wall(self) -> bool {
        !matches!(self, Sewing | Electronics | Drink)
    }
}

/// The tables of a story: their squares and the height of their tops
struct Tables {
    first: (At, f32),
    second: Option<(At, f32)>,
    /// The second is west or east of the first
    west: bool,
}

/// A place at the dinner table: x, y and the rotations of what lies there
struct Setting {
    plate: (f32, f32, i32, i32),
    glass: (f32, f32),
    knife: (f32, f32, i32, i32),
    fork: (f32, f32, i32, i32),
    fork_first: bool,
}

const fn setting(
    plate: (f32, f32, i32, i32),
    glass: (f32, f32),
    knife: (f32, f32, i32, i32),
    fork: (f32, f32, i32, i32),
    fork_first: bool,
) -> Setting {
    Setting {
        plate,
        glass,
        knife,
        fork,
        fork_first,
    }
}

/// The two places of the first table, then those of the second
const DINNER_WEST: [Setting; 4] = [
    setting(
        (0.6875, 0.8437, 80, 105),
        (0.406, 0.656),
        (0.3359, 0.9765, 260, 275),
        (0.851, 0.96265, 260, 275),
        false,
    ),
    setting(
        (0.5519, 0.4531, 240, 285),
        (0.523, 0.57),
        (0.305, 0.2656, 75, 95),
        (0.704, 0.265, 75, 95),
        false,
    ),
    setting(
        (0.6484, 0.8353, 80, 105),
        (0.429, 0.632),
        (0.851, 0.96265, 260, 275),
        (0.234, 0.92, 260, 275),
        true,
    ),
    setting(
        (0.5859, 0.3941, 240, 285),
        (0.71, 0.539),
        (0.851, 0.3, 75, 95),
        (0.195, 0.21, 75, 95),
        true,
    ),
];
const DINNER_NORTH: [Setting; 4] = [
    setting(
        (0.343, 0.562, 0, 15),
        (0.469, 0.469),
        (0.281, 0.843, 0, 15),
        (0.234, 0.298, 0, 15),
        false,
    ),
    setting(
        (0.867, 0.695, 165, 185),
        (0.648, 0.383),
        (0.945, 0.304, 165, 185),
        (0.945, 0.96, 165, 185),
        false,
    ),
    setting(
        (0.35, 0.617, 0, 15),
        (0.46, 0.476),
        (0.265, 0.828, 0, 15),
        (0.25, 0.34, 0, 15),
        false,
    ),
    setting(
        (0.89, 0.6, 165, 185),
        (0.648, 0.638),
        (0.937, 0.281, 165, 185),
        (0.945, 0.835, 165, 185),
        false,
    ),
];

/// The bowls of the breakfast and of the soup, and the spoon beside each: x, y, rotations
type Bowls = [((f32, f32), (f32, f32, i32, i32)); 4];
const BREAKFAST_WEST: Bowls = [
    ((0.6875, 0.7437), (0.3359, 0.8765, 260, 275)),
    ((0.6719, 0.4531), (0.375, 0.2656, 75, 95)),
    ((0.6484, 0.7353), (0.8468, 0.7906, 260, 275)),
    ((0.5859, 0.3941), (0.7965, 0.2343, 75, 95)),
];
const SOUP_WEST: Bowls = [
    ((0.6875, 0.8437), (0.3359, 0.9765, 260, 275)),
    ((0.6719, 0.4531), (0.375, 0.2656, 75, 95)),
    ((0.6484, 0.8353), (0.8468, 0.8906, 260, 275)),
    ((0.5859, 0.3941), (0.7965, 0.2343, 75, 95)),
];
const BOWLS_NORTH: Bowls = [
    ((0.906, 0.718), (0.945, 0.336, 165, 185)),
    ((0.406, 0.562), (0.265, 0.299, 0, 15)),
    ((0.929, 0.726), (0.976, 0.46, 165, 185)),
    ((0.382, 0.78), (0.273, 0.82, 0, 15)),
];

impl Run<'_, '_, '_> {
    /// RBBasic.checkForTableSpawn, after its draw; true when the building has its table story
    pub(super) fn table_story(&mut self, at: At, table: &Seen, room: &str) -> Result<bool, Fail> {
        // WeightedList.getRandom
        let mut roll = self.next(ALL.iter().map(|(_, w)| w).sum())?;
        let picked = ALL.iter().find(|(_, w)| {
            roll -= w;
            roll < 0
        });
        let story = picked.map_or(Drink, |(s, _)| *s);
        let t = self.tables(story, at, table)?;
        let valid = story.rooms().contains(&room)
            && (!story.needs_two() || t.second.is_some())
            && (!story.not_at_a_wall() || !self.wall_full(at)?);
        if valid {
            self.lay(story, &t)?;
        }
        Ok(valid)
    }

    fn wall_full(&mut self, (x, y, z): At) -> Result<bool, Fail> {
        let q: super::part::Item = square_object(&self.h.cx.s.state, x, y, z);
        let full = method(self.h.cx, &q, "getWallFull", &[])?;
        Ok(matches!(full, Object::Boolean(true)))
    }

    /// RBTableStoryBase.initTables, getSecondTable, checkForTable
    fn tables(&mut self, story: Story, at: At, table: &Seen) -> Result<Tables, Fail> {
        let mut t = Tables {
            first: (at, table.z()),
            second: None,
            west: true,
        };
        if story.not_at_a_wall() && self.wall_full(at)? {
            return Ok(t);
        }
        let grid = if table.grid.is_some() {
            let o = self.held(at, table)?;
            sprite_grid_objects(self.h.cx.s, map_object(&o)?)?
        } else {
            Vec::new()
        };
        // without the table itself (getSpriteGridObjects)
        let rest = grid.iter().any(|g| *g != (at, table.index));
        for (d, west) in [(D::W, true), (D::E, true), (D::N, false), (D::S, false)] {
            t.west = west;
            let to = (at.0 + d.dx(), at.1 + d.dy(), at.2);
            let open = with_tables(self.h.cx.s, |g, _| {
                let from = g.get_grid_square(at.0, at.1, at.2);
                let other = g.get_grid_square(to.0, to.1, to.2);
                Ok(from
                    .zip(other)
                    .is_some_and(|(q, o)| !o.is_something_to(q, g)))
            })?;
            if !open {
                continue;
            }
            let objects = self.look(to)?;
            let second = objects.iter().find(|o| {
                (!rest || grid.contains(&(to, o.index))) && o.table && o.container.is_none()
            });
            if let Some(o) = second {
                if !(story.not_at_a_wall() && self.wall_full(to)?) {
                    t.second = Some((to, o.z()));
                }
                break;
            }
        }
        Ok(t)
    }

    /// The story's `randomizeBuilding`
    fn lay(&mut self, story: Story, t: &Tables) -> Result<(), Fail> {
        let (one, z) = t.first;
        let two = t.second.map_or(one, |(at, _)| at);
        match story {
            Breakfast => self.breakfast(one, two, z, t.west),
            Soup => self.soup(one, two, z, t.west),
            Dinner => self.dinner(t, one, two, z),
            Butcher => {
                let (animal, food) = match self.next(4)? {
                    0 => ("Base.DeadBird", "Base.Smallbirdmeat"),
                    1 => ("Base.DeadSquirrel", "Base.Smallanimalmeat"),
                    2 => ("Base.BaitFish", "Base.FishFillet"),
                    _ => ("Base.DeadRabbit", "Base.Rabbitmeat"),
                };
                self.add_world_item(animal, one, [0.453, 0.64, z], 1)?;
                self.add_world_item(food, one, [0.835, 0.851, z], 0)?;
                self.add_world_item("Base.KitchenKnife", one, [0.742, 0.445, z], 0)
            }
            Drink => self.drink(one, z),
            Electronics => {
                let i = self.next(4)?;
                let magazine = ["2", "3", "5", "1"][i as usize];
                let magazine = format!("Base.ElectronicsMag{magazine}");
                self.add_world_item(&magazine, one, [0.36, 0.789, z], 0)?;
                self.add_world_item("Base.ElectronicsScrap", one, [0.71, 0.82, z], 0)?;
                self.add_world_item("Base.Screwdriver", one, [0.36, 0.421, z], 0)?;
                let i = self.next(8)?;
                let item = [
                    "Base.Torch",
                    "Base.Remote",
                    "Base.VideoGame",
                    "Base.CordlessPhone",
                    "Base.Headphones",
                    "Base.HairDryer",
                    "Base.HomeAlarm",
                    "Base.CDplayer",
                ][i as usize];
                self.add_world_item(item, one, [0.695, 0.43, z], 0)
            }
            FoodPreparation => {
                self.add_world_item("Base.BakingTray", one, [0.695, 0.648, z], 1)?;
                let i = self.range(0, 4)?;
                let meat = [
                    "Base.Steak",
                    "Base.MuttonChop",
                    "Base.Smallbirdmeat",
                    "Base.Chicken",
                ][i as usize];
                self.add_world_item(meat, one, [0.531, 0.625, z], 0)?;
                self.add_world_item(meat, one, [0.836, 0.627, z], 0)?;
                let spice = self.either(2, "Base.Pepper", "Base.Salt")?;
                self.add_world_item(spice, one, [0.492, 0.94, z], 0)?;
                self.add_world_item("Base.KitchenKnife", one, [0.492, 0.29, z], 1)?;
                let i = self.range(0, 4)?;
                let food = [
                    "Base.BellPepper",
                    "Base.Broccoli",
                    "Base.Carrots",
                    "Base.Tomato",
                ][i as usize];
                self.add_world_item(food, one, [0.77, 0.97, z], 70)
            }
            Sandwich => {
                self.add_world_item("Base.Bread", one, [0.804, 0.726, z], 0)?;
                self.add_world_item("Base.BreadSlices", one, [0.546, 0.703, z], 0)?;
                self.add_between("Base.BreadKnife", one, [0.648, 0.414, z], 0, 30)?;
                self.add_world_item("Base.PeanutButter", one, [0.453, 0.484, z], 0)?;
                let jam = self.either(2, "Base.JamFruit", "Base.JamMarmalade")?;
                self.add_world_item(jam, one, [0.351, 0.836, z], 0)
            }
            Sewing => self.sewing(one, z),
        }
    }

    /// `Rand.NextBool(one_in) ? a : b`
    fn either(
        &mut self,
        one_in: i32,
        a: &'static str,
        b: &'static str,
    ) -> Result<&'static str, Fail> {
        Ok(if self.chance(one_in)? { a } else { b })
    }
    /// addWorldItem(…, Rand.Next(from, to))
    fn add_between(
        &mut self,
        item: &str,
        at: At,
        place: [f32; 3],
        from: i32,
        to: i32,
    ) -> Result<(), Fail> {
        let rotation = self.range(from, to)?;
        self.add_world_item(item, at, place, rotation)
    }

    fn spoon(&mut self, at: At, s: (f32, f32, i32, i32), z: f32) -> Result<(), Fail> {
        if self.chance(3)? {
            self.add_between("Base.Spoon", at, [s.0, s.1, z], s.2, s.3)?;
        }
        Ok(())
    }

    fn breakfast(&mut self, one: At, two: At, z: f32, west: bool) -> Result<(), Fail> {
        let places = if west { BREAKFAST_WEST } else { BOWLS_NORTH };
        for (i, ((x, y), spoon)) in places.into_iter().enumerate() {
            if i >= 2 && self.next(100)? >= [70, 50][i - 2] {
                continue;
            }
            // getBowlOrMug
            let mut bowl = "Base.Bowl";
            if self.chance(2)? {
                bowl = self.either(4, "Base.Bowl", "Base.CerealBowl")?;
            }
            let at = if i < 2 { one } else { two };
            if west && i == 0 {
                self.try_spawn(bowl, at, [x, y, z])?;
            } else {
                self.add_world_item(bowl, at, [x, y, z], 0)?;
            }
            self.spoon(at, spoon, z)?;
        }
        let (cereal, milk, fruit) = if west {
            (
                [0.3281, 0.6406],
                (one, [0.96, 0.694]),
                (two, [0.6328, 0.6484]),
            )
        } else {
            ([0.7, 0.273], (two, [0.648, 0.539]), (one, [0.703, 0.765]))
        };
        self.add_between("Base.Cereal", two, [cereal[0], cereal[1], z], 0, 360)?;
        self.add_between("Base.Milk", milk.0, [milk.1[0], milk.1[1], z], 0, 360)?;
        if self.chance(0)? {
            let i = self.range(0, 4)?;
            let item = ["Base.Orange", "Base.Banana", "Base.Apple", "Base.Coffee2"][i as usize];
            self.add_between(item, fruit.0, [fruit.1[0], fruit.1[1], z], 0, 360)?;
        }
        Ok(())
    }

    fn soup(&mut self, one: At, two: At, z: f32, west: bool) -> Result<(), Fail> {
        let places = if west { SOUP_WEST } else { BOWLS_NORTH };
        for (i, ((x, y), spoon)) in places.into_iter().enumerate() {
            if i >= 2 && self.next(100)? >= [70, 50][i - 2] {
                continue;
            }
            let bowl = self.either(2, "Base.SoupBowl", "Base.Bowl")?;
            let at = if i < 2 { one } else { two };
            self.add_world_item(bowl, at, [x, y, z], 0)?;
            self.spoon(at, spoon, z)?;
        }
        let (pot, spoon, salad) = if west {
            ([0.289, 0.585], (0.132, 0.835, 0, 35), [0.992, 0.726])
        } else {
            ([0.679, 0.289], (0.937, 0.187, 85, 110), [0.679, 0.882])
        };
        let food = self.either(2, "Base.PotOfSoup", "Base.PotOfStew")?;
        self.add_world_item(food, two, [pot[0], pot[1], z], 0)?;
        self.add_between("Base.Spoon", two, [spoon.0, spoon.1, z], spoon.2, spoon.3)?;
        if self.chance(3)? {
            self.add_world_item("Base.Salad", one, [salad[0], salad[1], z], 0)?;
        }
        Ok(())
    }

    fn dinner(&mut self, t: &Tables, one: At, two: At, z: f32) -> Result<(), Fail> {
        let (places, spice, sauce, bottle, empty) = if t.west {
            let empty = (one, [0.96, 0.6, z]);
            (
                &DINNER_WEST,
                [0.984, 0.734, z],
                [0.46, 0.664, z],
                [0.228, 0.593, z],
                empty,
            )
        } else {
            let empty = (two, [0.851, 0.15, z]);
            (
                &DINNER_NORTH,
                [0.656, 0.718, z],
                [0.61, 0.328, z],
                [0.468, 0.09, z],
                empty,
            )
        };
        for (i, s) in places.iter().enumerate() {
            if i >= 2 && self.next(100)? >= [70, 50][i - 2] {
                continue;
            }
            let at = if i < 2 { one } else { two };
            // the forks of the second table lie on it, all else is as high as the first
            let fork_z = match t.second {
                Some((_, z)) if i >= 2 && !t.west => z,
                _ => z,
            };
            self.place(at, s, z, fork_z)?;
        }
        if self.chance(2)? {
            let item = self.either(2, "Base.Salt", "Base.Pepper")?;
            self.add_between(item, one, spice, 0, 360)?;
        }
        let i = self.range(0, 5)? as usize;
        if let Some(item) = ["Base.Mustard", "Base.Ketchup", "Base.Marinara"].get(i) {
            self.add_between(item, two, sauce, 0, 360)?;
        }
        let i = self.range(0, 4)? as usize;
        let item = [
            "Base.Wine",
            "Base.Wine2",
            "Base.WaterBottle",
            "Base.BeerBottle",
        ][i];
        self.add_between(item, two, bottle, 0, 360)?;
        if self.chance(3)? {
            let i = self.range(0, 5)? as usize;
            let item = [
                "Base.WineEmpty",
                "Base.Wine2Empty",
                "Base.WaterBottleEmpty",
                "Base.BeerEmpty",
                "Base.BeerCan",
            ][i];
            self.add_between(item, empty.0, empty.1, 0, 360)?;
        }
        Ok(())
    }
    fn place(&mut self, at: At, s: &Setting, z: f32, fork_z: f32) -> Result<(), Fail> {
        // generateFood
        let mut food = "Base.TVDinner";
        let (x, y, from, to) = s.plate;
        if !self.chance(4)? {
            let i = self.next(7)?;
            food = [
                "Base.Chicken",
                "Base.PorkChop",
                "Base.Steak",
                "Base.Salmon",
                "Base.Pizza",
                "Base.MuttonChop",
                "Base.FishFillet",
            ][i as usize];
            self.add_between("Base.Plate", at, [x, y, z], from, to)?;
        }
        let rotation = self.range(from, to)?;
        if let Some(food) = self.world_item(food, rotation)? {
            method(self.h.cx, &food, "setCooked", &[Object::Boolean(true)])?;
            self.put(food, at, [x, y, z + 0.01])?;
        }
        let glass = self.either(2, "Base.GlassWine", "Base.GlassTumbler")?;
        self.add_between(glass, at, [s.glass.0, s.glass.1, z], 0, 15)?;
        for fork in [s.fork_first, !s.fork_first] {
            if fork {
                let (x, y, from, to) = s.fork;
                self.add_between("Base.Fork", at, [x, y, fork_z], from, to)?;
            } else {
                let (x, y, from, to) = s.knife;
                let knife = self.either(3, "Base.KitchenKnife", "Base.ButterKnife")?;
                self.add_between(knife, at, [x, y, z], from, to)?;
            }
        }
        Ok(())
    }

    fn drink(&mut self, at: At, z: f32) -> Result<(), Fail> {
        let cups = [
            (0.539, 0.742),
            (0.734, 0.797),
            (0.554, 0.57),
            (0.695, 0.336),
            (0.875, 0.687),
            (0.476, 0.273),
        ];
        for (i, (x, y)) in cups.into_iter().enumerate() {
            // `Rand.Next(70) < 100`: always
            if i > 0 {
                self.next(70)?;
            }
            self.add_turned("Base.PlasticCup", at, [x, y, z])?;
        }
        self.add_turned("Base.PlasticCup", at, [0.843, 0.531, z])?;
        if self.chance(3)? {
            let i = self.range(0, 4)?;
            let crisps = [
                "Base.Crisps2",
                "Base.Crisps3",
                "Base.Crisps4",
                "Base.Crisps",
            ][i as usize];
            self.add_turned(crisps, at, [0.87, 0.86, z])?;
        }
        for (x, y) in [(0.406, 0.843), (0.578, 0.953)] {
            self.next(70)?;
            self.add_turned("Base.CigaretteSingle", at, [x, y, z])?;
        }
        Ok(())
    }

    fn sewing(&mut self, at: At, z: f32) -> Result<(), Fail> {
        if self.range(0, 2)? == 0 {
            for (i, (x, y)) in [(0.476, 0.767), (0.656, 0.775), (0.437, 0.469)]
                .into_iter()
                .enumerate()
            {
                if i < 2 || self.chance(3)? {
                    let socks = self.either(2, "Base.Socks_Ankle", "Base.Socks_Long")?;
                    self.add_world_item(socks, at, [x, y, z], 0)?;
                }
            }
            self.add_between("Base.SewingKit", at, [0.835, 0.476, z], 75, 95)?;
            for (item, x, y) in [
                ("Base.Scissors", 0.945, 0.586),
                ("Base.Thread", 0.899, 0.914),
                ("Base.Needle", 0.945, 0.586),
            ] {
                if self.chance(2)? {
                    self.add_between(item, at, [x, y, z], 75, 95)?;
                }
            }
            return Ok(());
        }
        let i = self.range(0, 4)?;
        let jumper = [
            "Base.Jumper_TankTopDiamondTINT",
            "Base.Jumper_PoloNeck",
            "Base.Jumper_VNeck",
            "Base.Jumper_RoundNeck",
        ][i as usize];
        self.add_world_item("Base.KnittingNeedles", at, [0.531, 0.625, z], 0)?;
        self.add_world_item(jumper, at, [0.687, 0.687, z], 0)?;
        self.add_world_item("Base.Yarn", at, [0.633, 0.96, z], 0)?;
        self.add_world_item("Base.RippedSheets", at, [0.875, 0.91, z], 1)
    }
}
