//! What the stories of a kind of place put in it: `randomizeBuilding` of the classes `RB*` of
//! zombie.randomizedWorld.randomizedBuilding that paint nothing (shops, bars, schools, offices, the
//! houses that were looted, the people with a name).
//!
//! NOT PORTED: the empty pockets of the firemen of RBBurntFireman, `updateOverlaySprite` of a container that is emptied.
use super::basic_building::{Run, Seen};
use super::fixed_stories::is_removed;
use super::keys::{is_shop_room, on_item};
use super::story_host::BagRequest;
use super::vehicle::VehicleObject;
use super::zone_story_host::method;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::lua::exposed_doors::At;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::fire::burn_walls;
use crate::zombie::randomized_world::vehicle_story::StoryRoom;
use crate::zombie::randomized_world::vehicle_story_bodies::{
    zombie_on_square, StoryHost, ZombieCorpse,
};
use crate::zombie::randomized_world::zone_story_bodies::{ItemName, StoryPerson, ZoneStoryHost};
use std::rc::Rc;

/// The rooms that make a building one to loot, with those of `RoomDef.isShop`
const LOOTED_SHOPS: [&str; 47] = [
    "conveniencestore",
    "warehouse",
    "medclinic",
    "grocery",
    "zippeestore",
    "gigamart",
    "fossoil",
    "spiffo_dining",
    "pizzawhirled",
    "bookstore",
    "grocers",
    "library",
    "toolstore",
    "bar",
    "pharmacy",
    "gunstore",
    "mechanic",
    "bakery",
    "aesthetic",
    "clothesstore",
    "restaurant",
    "poststorage",
    "generalstore",
    "furniturestore",
    "fishingstorage",
    "cornerstore",
    "housewarestore",
    "shoestore",
    "sportstore",
    "giftstore",
    "candystore",
    "toystore",
    "electronicsstore",
    "sewingstore",
    "medical",
    "medicaloffice",
    "jewelrystore",
    "musicstore",
    "departmentstore",
    "gasstore",
    "gardenstore",
    "farmstorage",
    "hunting",
    "camping",
    "butcher",
    "optometrist",
    "knoxbutcher",
];
const SCHOOL_PENS: [&str; 7] = [
    "Pen",
    "Pencil",
    "Crayons",
    "RedPen",
    "BluePen",
    "Eraser",
    "CorrectionFluid",
];
const SCHOOL_BOOKS: [&str; 4] = [
    "DoodleKids",
    "Book_SchoolTextbook",
    "Notebook",
    "SheetPaper2",
];
const SCHOOL_FLOOR: [&str; 10] = [
    "DoodleKids",
    "Book_SchoolTextbook",
    "Notebook",
    "SheetPaper2",
    "Pen",
    "Pencil",
    "Crayons",
    "RedPen",
    "BluePen",
    "Eraser",
];

/// Is there a `randomizeBuilding` here for the class?
pub(crate) fn is_place_story(class: &str) -> bool {
    !rooms_of(class).is_empty()
        || [
            "RBOther",
            "RBPoliceSiege",
            "RBSafehouse",
            "RBTrashed",
            "RBKateAndBaldspot",
            "RBSWATStation",
            "RBGunstoreSiege",
            "RBJackieJaye",
            "RBBurnt",
            "RBBurntCorpse",
            "RBBurntFireman",
            "RBHeatBreakAfternoon",
            "RBLooted",
            "RBStripclub",
            "RBShopLooted",
        ]
        .contains(&class)
}
/// roomValid
fn rooms_of(class: &str) -> &'static [&'static str] {
    match class {
        "RBCafe" => &["cafe"],
        "RBOffice" => &["office", "cardealershipoffice"],
        "RBHairSalon" => &["aesthetic"],
        "RBPizzaWhirled" => &["pizzawhirled", "italianrestaurant"],
        "RBMayorWestPoint" => &["mayorwestpointoffice"],
        "RBNolans" => &["nolansoffice"],
        "RBClinic" => &["hospitalroom", "clinic", "medical"],
        "RBPileOCrepe" => &["pileocrepe", "kitchen_crepe"],
        "RBReverend" => &["church"],
        "RBJudge" => &["judgematthassset"],
        "RBTwiggy" => &["barcountertwiggy"],
        "RBWoodcraft" => &["woodcraftset"],
        "RBJoanHartford" => &["joanstudio"],
        "RBSpiffo" => &["spiffo_dining", "burgerkitchen"],
        "RBBarn" => &["barn", "stables", "farmstorage"],
        "RBBar" => &["bar"],
        "RBDorm" => &["livingroom"],
        "RBSchool" => &["classroom"],
        _ => &[],
    }
}

impl<'r> Run<'r, '_, '_> {
    /// `randomizeBuilding(def)` of the class
    pub(super) fn place_story(&mut self, class: &str) -> Result<(), Fail> {
        let rooms = rooms_of(class);
        if !rooms.is_empty() {
            for at in self.squares() {
                let name = self.room(at)?.map(|r| r.1);
                let Some(name) = name.filter(|n| rooms.contains(&n.as_str())) else {
                    continue;
                };
                self.place_square(class, at, &name)?;
            }
        }
        match class {
            "RBMayorWestPoint" => {
                let name = ("Richard", "Rosenwald");
                self.named("Mayor_West_point", 0, None, name, None)?;
            }
            "RBNolans" => self.named("Nolan", 0, None, ("Nolan", "Nolan"), None)?,
            "RBReverend" => {
                if let Some(z) = self.somebody("Rev_Peter_Watts", 0, None)? {
                    self.is_called(z, ("Peter", "Watts"));
                    self.at_death(z, "Base.Book_Bible")?;
                    let at = self.h.zombie_square(z);
                    self.somewhere("Goblet", at, (0.4, 0.8), 0.0)?;
                }
            }
            "RBJudge" => self.named(
                "Judge_Matt_Hass",
                0,
                Some("judgematthassset"),
                ("Matt", "Hass"),
                Some(("Base.Revolver_Long", None)),
            )?,
            "RBTwiggy" => self.named(
                "Sir_Twiggy",
                0,
                Some("barcountertwiggy"),
                ("Ted", "Wigginton"),
                Some((
                    "Base.OfficialDocument",
                    Some(ItemName::Text("IGUI_Document_Twiggys")),
                )),
            )?,
            "RBWoodcraft" => {
                if self.room_def("woodcraftset").is_some() {
                    self.named(
                        "Woodcut",
                        0,
                        Some("woodcraftset"),
                        ("Jeremiah", "H. Wutkrafft"),
                        Some(("Base.Hammer", None)),
                    )?;
                }
            }
            "RBJoanHartford" => {
                let press = ItemName::Person("Joan", "Hartford");
                self.named(
                    "Joan",
                    100,
                    Some("joanstudio"),
                    ("Joan", "Hartford"),
                    Some(("Base.PressID", Some(press))),
                )?;
            }
            "RBOther" => self.toilet_paper()?,
            "RBKateAndBaldspot" => self.kate_and_baldspot()?,
            "RBSWATStation" => self.swat()?,
            "RBTrashed" => self.trashed()?,
            "RBSafehouse" => self.safehouse()?,
            "RBPoliceSiege" => self.siege(true)?,
            "RBGunstoreSiege" => self.siege(false)?,
            "RBJackieJaye" => self.jackie_jaye()?,
            "RBBurnt" => self.burn(90)?,
            "RBBurntCorpse" => {
                self.burn(60)?;
                let n = self.range(3, 7)?;
                for z in self.zombies(n, None, None, None)? {
                    let c = ZombieCorpse {
                        skeleton: true,
                        crawler: false,
                    };
                    self.h.zombie_corpse(z, c);
                }
            }
            "RBBurntFireman" => self.firemen()?,
            "RBHeatBreakAfternoon" => self.bank()?,
            "RBLooted" => self.looted()?,
            "RBStripclub" => self.strip_club()?,
            "RBShopLooted" => self.looted_shop()?,
            _ => {}
        }
        Ok(())
    }

    /// The squares of the building and of those around it that are there
    pub(super) fn squares(&self) -> Vec<At> {
        let [x1, y1, x2, y2] = self.b.bounds;
        let mut all = Vec::new();
        for x in x1 - 1..x2 + 1 {
            for y in y1 - 1..y2 + 1 {
                all.extend((-32..31).map(|z| (x, y, z)));
            }
        }
        all.retain(|at| self.h.has_square(*at));
        all
    }
    /// `for (i < sq.getObjects().size())`: what is put down here comes in its turn
    pub(super) fn each(
        &mut self,
        at: At,
        mut then: impl FnMut(&mut Self, &Seen) -> Result<bool, Fail>,
    ) -> Result<(), Fail> {
        let mut objects = self.look(at)?;
        let mut i = 0;
        while let Some(o) = objects.get(i) {
            if !then(self, o)? {
                break;
            }
            i += 1;
            if self.h.object_count(at) != objects.len() {
                objects = self.look(at)?;
            }
        }
        Ok(())
    }

    fn place_square(&mut self, class: &str, at: At, room: &str) -> Result<(), Fail> {
        match class {
            "RBCafe" => self.cafe(at),
            "RBOffice" | "RBMayorWestPoint" | "RBJoanHartford" => self.office(at),
            "RBNolans" => self.desks(at, "OfficeCarDealerClutter", (80, 50, 2), "desk"),
            "RBReverend" | "RBWoodcraft" => self.desks(at, "WoodcraftClutter", (80, 50, 2), "desk"),
            "RBJudge" => self.desks(at, "JudgeClutter", (80, 50, 2), "desk"),
            "RBTwiggy" => self.desks(at, "TwiggyClutter", (50, 30, 1), "counter"),
            "RBHairSalon" => self.each(at, |run, o| {
                if run.chance(3)? && o.surface > 0.0 && !run.wet(at, o)? && !o.bed {
                    if let Some(item) = run.stand_and_pick(at, "HairSalonClutter")? {
                        run.try_spawn(&item, at, [0.5, 0.5, o.z()])?;
                    }
                }
                Ok(true)
            }),
            "RBClinic" => self.each(at, |run, o| {
                if run.chance(2)?
                    && o.surface > 0.0
                    && o.container.is_none()
                    && !run.wet(at, o)?
                    && run.can_stand_beside(at)?
                {
                    for _ in 0..run.range(1, 3)? {
                        if let Some(item) = run.pick("MedicalClutter")? {
                            run.somewhere(&item, at, (0.4, 0.6), o.z())?;
                        }
                    }
                }
                Ok(true)
            }),
            "RBPizzaWhirled" => self.each(at, |run, o| {
                if run.chance(2)? && run.table_for_items(at, o)? {
                    // `trySpawnStoryItem(type, square, object)` puts a plastic fork whatever the type: the original's error
                    run.served("PlasticFork", at, o)?;
                    for _ in 0..2 {
                        if run.chance(3)? {
                            run.served("PlasticFork", at, o)?;
                        }
                    }
                }
                Ok(true)
            }),
            "RBPileOCrepe" => self.each(at, |run, o| {
                if run.chance(3)? && run.table_for_items(at, o)? {
                    let pancakes = run.float(0.0, 100.0)? <= 58.54;
                    let dish = if pancakes {
                        "PancakesRecipe"
                    } else {
                        "WafflesRecipe"
                    };
                    run.served(dish, at, o)?;
                    for item in ["Fork", "ButterKnife"] {
                        if run.chance(3)? {
                            run.served(item, at, o)?;
                        }
                    }
                }
                Ok(true)
            }),
            "RBSpiffo" => self.each(at, |run, o| {
                if !(run.chance(2)? && run.table_for_items(at, o)?) {
                    return Ok(true);
                }
                for (item, one_in) in [
                    ("Burger", 2),
                    ("Fries", 2),
                    ("Ketchup", 2),
                    ("PlasticFork", 3),
                    ("PlasticKnife", 3),
                ] {
                    if run.chance(one_in)? {
                        run.served(item, at, o)?;
                    }
                }
                Ok(false)
            }),
            "RBBarn" => {
                let list = if room == "farmstorage" {
                    "FarmStorageClutter"
                } else {
                    "BarnClutter"
                };
                if self.h.object_count(at) > 3 {
                    return Ok(());
                }
                self.each(at, |run, o| {
                    if o.table && run.h.object_count(at) <= 3 && run.chance(3)? {
                        let item = run.pick(list)?;
                        run.on_surface(item, at, o)?;
                    }
                    Ok(true)
                })
            }
            "RBBar" => self.bar(at),
            "RBDorm" => {
                if self.h.object_count(at) > 3 {
                    return Ok(());
                }
                self.each(at, |run, o| {
                    if o.table && run.h.object_count(at) <= 3 && run.chance(3)? {
                        run.dorm_item(at, o)?;
                        if run.chance(3)? {
                            run.dorm_item(at, o)?;
                        }
                    }
                    Ok(true)
                })
            }
            "RBSchool" => self.classroom(at),
            _ => Ok(()),
        }
    }

    // ---- the things ----

    /// trySpawnStoryItem(type, square, Rand.Next(from, to), Rand.Next(from, to), z)
    fn somewhere(
        &mut self,
        item: &str,
        at: At,
        (from, to): (f32, f32),
        z: f32,
    ) -> Result<(), Fail> {
        let place = [self.float(from, to)?, self.float(from, to)?, z];
        self.try_spawn(item, at, place)
    }
    fn stand_and_pick(&mut self, at: At, list: &'static str) -> Result<Option<String>, Fail> {
        if self.can_stand_beside(at)? {
            self.pick(list)
        } else {
            Ok(None)
        }
    }
    /// isTableFor3DItems
    fn table_for_items(&mut self, at: At, o: &Seen) -> Result<bool, Fail> {
        Ok(self.can_stand_beside(at)?
            && o.surface > 0.0
            && o.container.is_none()
            && !self.wet(at, o)?
            && !o.bed)
    }
    /// addWorldItem(type, square, object)
    fn served(&mut self, item: &str, at: At, o: &Seen) -> Result<(), Fail> {
        if self.can_stand_beside(at)? {
            self.somewhere(item, at, (0.3, 0.9), o.z())?;
        }
        Ok(())
    }
    /// addWorldItem(type, square, object, true)
    fn served_turned(&mut self, item: &str, at: At, o: &Seen) -> Result<(), Fail> {
        if !self.can_stand_beside(at)? {
            return Ok(());
        }
        let turn = self.next(360)?;
        let Some(item) = self.h.cx.create_item(item)? else {
            return Ok(());
        };
        on_item(&item, |i| i.world_z_rotation = turn as f32)?;
        let place = [self.float(0.3, 0.9)?, self.float(0.3, 0.9)?, o.z()];
        self.put(item, at, place)
    }
    fn dorm_item(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let Some(item) = self.pick("DormClutter")? else {
            return Ok(());
        };
        let (x, y) = match o.facing {
            Some(D::E) => (0.42, self.float(0.34, 0.74)?),
            Some(D::W) => (0.64, self.float(0.34, 0.74)?),
            Some(D::N) => (self.float(0.44, 0.64)?, 0.67),
            Some(_) => (self.float(0.44, 0.64)?, 0.42),
            None => (self.float(0.4, 0.8)?, self.float(0.4, 0.8)?),
        };
        self.try_spawn(&item, at, [x, y, o.z()])
    }
    fn bar(&mut self, at: At) -> Result<(), Fail> {
        if self.h.object_count(at) == 1 {
            if self.chance(160)? && self.can_stand_beside(at)? {
                self.somewhere("Dart", at, (0.3, 0.9), 0.0)?;
            }
            return Ok(());
        }
        self.each(at, |run, o| {
            let pool = ["recreational_01_6", "recreational_01_7"];
            if o.name.as_deref().is_some_and(|n| pool.contains(&n)) {
                for item in ["PoolBall", "Poolcue"] {
                    if run.chance(3)? {
                        run.served(item, at, o)?;
                    }
                }
            } else if o.table && run.chance(2)? {
                if run.chance(3)? {
                    run.served_turned("CigaretteSingle", at, o)?;
                    if run.chance(2)? {
                        run.served_turned("Matches", at, o)?;
                    } else if run.chance(2)? {
                        run.served_turned("LighterDisposable", at, o)?;
                    }
                }
                let drinks = ["Whiskey", "Wine", "Wine2", "BeerCan", "BeerBottle"];
                if let Some(item) = drinks.get(run.next(7)? as usize) {
                    run.served_turned(item, at, o)?;
                }
                if run.chance(3)? {
                    let food = [
                        "Crisps",
                        "Crisps2",
                        "Crisps3",
                        "Crisps4",
                        "Peanuts",
                        "ScratchTicket_Loser",
                    ];
                    if let Some(item) = food.get(run.next(7)? as usize) {
                        run.served_turned(item, at, o)?;
                    }
                }
                if run.chance(4)? {
                    run.served_turned("CardDeck", at, o)?;
                }
            }
            Ok(true)
        })
    }
    fn classroom(&mut self, at: At) -> Result<(), Fail> {
        self.each(at, |run, o| {
            if run.chance(3)? && run.table_for_items(at, o)? {
                for (list, of) in [(&SCHOOL_PENS[..], 8), (&SCHOOL_BOOKS[..], 6)] {
                    if let Some(item) = list.get(run.range(0, of)? as usize) {
                        run.somewhere(item, at, (0.4, 0.8), o.z())?;
                    }
                }
            }
            Ok(true)
        })?;
        if self.can_stand_beside(at)? {
            if self.chance(50)? {
                let item = SCHOOL_FLOOR[self.range(0, 10)? as usize];
                self.somewhere(item, at, (0.4, 0.8), 0.0)?;
            }
            if self.chance(120)? {
                self.somewhere("Bag_Schoolbag_Kids", at, (0.4, 0.8), 0.0)?;
            }
        }
        Ok(())
    }

    // ---- the people ----

    /// addItemToSpawnAtDeath
    pub(super) fn at_death(&mut self, zombie: usize, item: &str) -> Result<(), Fail> {
        match self.h.cx.create_item(item)? {
            Some(item) => self.h.give_zombie(zombie, &item),
            None => Ok(()),
        }
    }
    /// The one zombie of a building that has a name
    fn somebody(
        &mut self,
        outfit: &str,
        female_chance: i32,
        room: Option<&StoryRoom>,
    ) -> Result<Option<usize>, Fail> {
        let made = self.zombies(1, Some(outfit), Some(female_chance), room)?;
        Ok(made.first().copied())
    }
    fn named(
        &mut self,
        outfit: &str,
        female_chance: i32,
        room: Option<&str>,
        name: (&'static str, &'static str),
        item: Option<(&str, Option<ItemName>)>,
    ) -> Result<(), Fail> {
        let room = room.and_then(|r| self.room_def(r));
        let Some(z) = self.somebody(outfit, female_chance, room)? else {
            return Ok(());
        };
        self.is_called(z, name);
        match item {
            Some((item, Some(name))) => self.h.give_item(z, item, name),
            Some((item, None)) => self.at_death(z, item),
            None => Ok(()),
        }
    }
    /// setSkinTextureIndex(1), and the name of `getDescriptor()`
    pub(super) fn is_called(&mut self, zombie: usize, name: (&'static str, &'static str)) {
        let person = StoryPerson {
            skin: Some(1),
            name: Some(name),
            ..StoryPerson::default()
        };
        self.h.person(zombie, person);
    }

    // ---- the buildings where something happened ----

    /// `if (Rand.Next(100) < chance) square.Burn(false)`
    fn burn(&mut self, chance: i32) -> Result<(), Fail> {
        for at in self.squares() {
            if self.next(100)? < chance {
                burn_walls(self.h.cx.s, self.h.cx.t, at, false)?;
            }
        }
        Ok(())
    }
    fn firemen(&mut self) -> Result<(), Fail> {
        let n = self.range(1, 4)?;
        self.burn(70)?;
        let car = if self.chance(2)? {
            "Base.PickUpVanLightsFire"
        } else {
            "Base.PickUpTruckLightsFire"
        };
        let v = self.car_on_nearest_nav(car, None)?;
        let mut outfit = "FiremanFullSuit".to_string();
        if let Some(v) = &v {
            v.set_alarmed(false);
            if let Some(o) = self.h.zombie_type(v).and_then(|o| o.into_iter().next()) {
                outfit = o;
            }
        }
        let room = self.living_room_or_kitchen();
        let made = self.zombies(n, Some(&outfit), Some(35), room)?;
        v.map_or(Ok(()), |v| self.key_to_one(&made, &v))
    }
    /// `zeds.get(Rand.Next(zeds.size())).addItemToSpawnAtDeath(v.createVehicleKey())`
    pub(super) fn key_to_one(
        &mut self,
        zombies: &[usize],
        v: &Rc<VehicleObject>,
    ) -> Result<(), Fail> {
        if zombies.is_empty() {
            return Ok(());
        }
        let i = self.next(zombies.len() as i32)?;
        self.h.give_vehicle_key(zombies[i as usize], v)
    }
    fn toilet_paper(&mut self) -> Result<(), Fail> {
        for at in self.squares() {
            for o in self.look(at)? {
                if let Some(c) = self.container(at, &o)? {
                    // where the loot comes after the story it is added to the paper
                    if !self.not_filled(at) {
                        method(self.h.cx, &c, "removeAllItems", &[])?;
                    }
                    let n = self.range(10, 30)?;
                    for _ in 0..n {
                        let paper = [Object::str("Base.ToiletPaper")];
                        method(self.h.cx, &c, "AddItem", &paper)?;
                    }
                }
            }
        }
        Ok(())
    }
    /// addItemOnGround(square, bag) of a bag filled by its own list
    pub(super) fn bag_on_ground(&mut self, bag: &str, at: Option<At>) -> Result<(), Fail> {
        if is_removed(self.h.cx, bag)? {
            return Ok(());
        }
        let (Some(item), Some(at)) = (self.h.cx.create_item(bag)?, at) else {
            return Ok(());
        };
        let offset = [self.float(0.2, 0.8)?, self.float(0.2, 0.8)?, 0.0];
        self.h.cx.world().bags.borrow_mut().push(BagRequest {
            item,
            item_type: bag.into(),
            at,
            offset,
            times: 1,
            then: None,
        });
        Ok(())
    }
    fn bank(&mut self) -> Result<(), Fail> {
        if let Some(room) = self.room_def("bank") {
            let outfit = if self.chance(2)? {
                "BankRobberSuit"
            } else {
                "BankRobber"
            };
            let n = self.range(3, 5)?;
            self.zombies(n, Some(outfit), Some(0), Some(room))?;
            for i in 0..4 {
                if i == 0 || self.next(2)? == 0 {
                    let at = self.free_in(room)?;
                    self.bag_on_ground("Base.Bag_MoneyBag", at)?;
                }
            }
            let n = self.range(2, 4)?;
            self.zombies(n, Some("Police"), None, Some(room))?;
        }
        let Some(v) = self.car_on_nearest_nav("Base.StepVan_LouisvilleSWAT", None)? else {
            return Ok(());
        };
        v.set_alarmed(false);
        let (x, y, _) = v.square_at();
        let at = (x - 2, y - 2, 0);
        let mut made = Vec::new();
        if self.h.has_square(at) && !self.h.zombies_disabled() {
            for _ in 0..self.range(3, 6)? {
                made.extend(zombie_on_square(self.h, at, Some("Police_SWAT"), None)?);
            }
        }
        self.key_to_one(&made, &v)
    }
    fn looted(&mut self) -> Result<(), Fail> {
        for at in self.squares() {
            let mut i = 0;
            while let Some(o) = self.look(at)?.into_iter().nth(i) {
                // the object after a door that goes is passed over, as in the original
                i += 1;
                self.loot(at, &o)?;
            }
        }
        Ok(())
    }
    fn strip_club(&mut self) -> Result<(), Fail> {
        let male = self.chance(20)?;
        let mut already = Vec::new();
        for at in self.squares() {
            self.each(at, |run, o| {
                let name = o.name.clone().unwrap_or_default();
                if run.chance(2)? && name == "location_restaurant_pizzawhirled_01_16" {
                    for _ in 0..run.range(1, 4)? {
                        let item = if run.chance(8)? {
                            "MoneyBundle"
                        } else {
                            "Money"
                        };
                        run.somewhere(item, at, (0.0, 0.5), 0.0)?;
                    }
                    run.stage_clothes(at, male, &mut already)?;
                }
                let tables = ["_16", "_17", "_18"];
                let table = name.strip_prefix("furniture_tables_high_01");
                if table.is_some_and(|n| tables.contains(&n)) && run.can_stand_beside(at)? {
                    for _ in 0..run.range(1, 4)? {
                        run.somewhere("Money", at, (0.5, 1.0), o.z())?;
                    }
                    if run.chance(3)? {
                        run.served("CigaretteSingle", at, o)?;
                        if run.chance(2)? {
                            run.served("Lighter", at, o)?;
                        }
                    }
                    let drinks = [
                        "Whiskey",
                        "Champagne",
                        "Champagne",
                        "BeerImported",
                        "BeerBottle",
                    ];
                    if let Some(item) = drinks.get(run.next(7)? as usize) {
                        run.somewhere(item, at, (0.5, 1.0), o.z())?;
                    }
                }
                Ok(true)
            })?;
        }
        let room = self.room_def("stripclub");
        let (staff, guests) = if male { (0, 100) } else { (100, 0) };
        let n = self.range(2, 4)?;
        self.zombies(n, Some("WaiterStripper"), Some(staff), room)?;
        if male {
            for outfit in ["PoliceStripper", "FiremanStripper", "CowboyStripper"] {
                self.zombies(1, Some(outfit), Some(staff), room)?;
            }
        } else {
            for outfit in ["StripperNaked", "StripperBlack", "StripperWhite"] {
                let n = self.range(2, 5)?;
                self.zombies(n, Some(outfit), Some(staff), room)?;
            }
        }
        let n = self.range(9, 15)?;
        self.zombies(n, None, Some(guests), room)?;
        Ok(())
    }
    /// The clothes on the stage: a kind (1 to 6) comes once in the building, but the sixth is nothing and can come again
    fn stage_clothes(&mut self, at: At, male: bool, already: &mut Vec<i32>) -> Result<(), Fail> {
        for _ in 0..self.range(1, 4)? {
            let mut kind = self.range(1, 7)?;
            while already.contains(&kind) {
                kind = self.range(1, 7)?;
            }
            let item = match (kind, male) {
                (1, true) => Some("Trousers"),
                (1, false) => Some("TightsFishnet_Ground"),
                (2, _) => Some("Vest_DefaultTEXTURE_TINT"),
                (3, true) => Some("Jacket_Fireman"),
                (3, false) => Some("BunnySuitBlack"),
                (4, true) => Some("Hat_Cowboy"),
                (4, false) => Some("Garter"),
                (5, false) => Some("StockingsBlack"),
                _ => None,
            };
            if let Some(item) = item {
                self.somewhere(item, at, (0.0, 0.5), 0.0)?;
            }
            if kind < 6 {
                already.push(kind);
            }
        }
        Ok(())
    }
    fn looted_shop(&mut self) -> Result<(), Fail> {
        let mut rooms = self.b.rooms.iter();
        let cx = &*self.h.cx;
        let shop =
            |r: &&StoryRoom| LOOTED_SHOPS.contains(&r.name.as_str()) || is_shop_room(cx, &r.name);
        let Some(room) = rooms.find(shop) else {
            return Ok(());
        };
        let outfit = if self.chance(3)? {
            "PrivateMilitia"
        } else {
            "Bandit_Early"
        };
        for _ in 0..self.range(3, 8)? {
            self.some_in(room, 1, outfit)?;
        }
        self.some_in(room, 2, "Police")?;
        for _ in 0..self.range(3, 8)? {
            self.dead_in(room)?;
        }
        Ok(())
    }
    /// addZombiesOnSquare(total, outfit, null, room.getFreeSquare())
    fn some_in(&mut self, room: &StoryRoom, total: i32, outfit: &str) -> Result<(), Fail> {
        let at = self.free_in(room)?;
        if let Some(at) = at.filter(|_| !self.h.zombies_disabled()) {
            for _ in 0..total {
                zombie_on_square(self.h, at, Some(outfit), None)?;
            }
        }
        Ok(())
    }
}
