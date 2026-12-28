//! What the dead survivor stories put in a building: `randomizeDeadSurvivor` of every class of
//! zombie.randomizedWorld.randomizedDeadSurvivor. RBBasic ends with one, in one building of four.
//!
//! Where the original stops with a NullPointerException (the room it wants is not there) the story stops too.
//!
//! NOT PORTED: blood and dirt on a zombie, the trails of blood, the weapon in the hand of a
//! corpse (it is among what the corpse carries), the loot of the
//! profession on the corpse of RDSSpecificProfession, `wearDownItem` and the condition of the clothes in `trashItemRats`;
//! the dead of RDSSuicidePact are dressed as zombies are. The bag of a mad scientist is not rolled a second time as a doctor's bag.
use super::basic_building::{Run, Seen};
use super::object_hits::{drop_near, look};
use super::story_host::BagRequest;
use super::zone_story_host::{method, remove};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::script_str;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::sprite_details::{
    iso_flag_type::IsoFlagType as F, iso_object_type::IsoObjectType as T,
};
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::appliances::set_auto_age_on_ground;
use crate::zombie::lua::building::change;
use crate::zombie::lua::container_items::with_script_and_all;
use crate::zombie::lua::exposed_doors::{is_barricaded, map_object, on, set_door, At};
use crate::zombie::lua::exposed_player::{with_tables, CellSquares};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_place::read_item;
use crate::zombie::population_spawn::{can_spawn_at, SpawnSquare};
use crate::zombie::randomized_world::vehicle_story::StoryRoom;
use crate::zombie::randomized_world::vehicle_story_bodies::{
    blood_splat, turned, zombie_on_square, AnimalState, EatsCorpse, StoryCorpse, StoryHost,
    StoryZombie, VehicleAsk,
};
use crate::zombie::randomized_world::zone_story_bodies::ZoneStoryHost;
use std::rc::Rc;

use super::part::Item;
use super::vehicle::VehicleObject;

const SHOES: [&str; 2] = ["Base.Shoes_Random", "Base.Shoes_TrainerTINT"];
const PANTS_MALE: [&str; 3] = [
    "Base.TrousersMesh_DenimLight",
    "Base.Trousers_DefaultTEXTURE_TINT",
    "Base.Trousers_Denim",
];
const PANTS_FEMALE: [&str; 4] = [
    "Base.Skirt_Knees",
    "Base.Skirt_Long",
    "Base.Skirt_Short",
    "Base.Skirt_Normal",
];
const TOPS: [&str; 6] = [
    "Base.Shirt_FormalWhite",
    "Base.Shirt_FormalWhite_ShortSleeve",
    "Base.Tshirt_DefaultTEXTURE_TINT",
    "Base.Tshirt_PoloTINT",
    "Base.Tshirt_WhiteLongSleeveTINT",
    "Base.Tshirt_WhiteTINT",
];
const SNACKS: [&str; 6] = [
    "Base.Crisps",
    "Base.Crisps2",
    "Base.Crisps3",
    "Base.Pop",
    "Base.Pop2",
    "Base.Pop3",
];
const BATHROOM: [&str; 10] = [
    "Base.BathTowel",
    "Base.Razor",
    "Base.Lipstick",
    "Base.Comb",
    "Base.Hairspray2",
    "Base.Toothbrush",
    "Base.Cologne",
    "Base.Perfume",
    "Base.HairDryer",
    "Base.StraightRazor",
];
const ALCOHOL: [&str; 7] = [
    "Base.Whiskey",
    "Base.WhiskeyEmpty",
    "Base.Wine",
    "Base.WineEmpty",
    "Base.Wine2",
    "Base.Wine2Empty",
    "Base.WineBox",
];
const STUDENT_DRINKS: [&str; 6] = [
    "Base.CigaretteSingle",
    "Base.Whiskey",
    "Base.Wine",
    "Base.Wine2",
    "Base.WineBox",
    "Base.CigaretteRollingPapers",
];
const STAG_DRINKS: [&str; 7] = [
    "Base.CigaretteSingle",
    "Base.Whiskey",
    "Base.Wine",
    "Base.Wine2",
    "Base.WineBox",
    "Base.Cigar",
    "Base.Cigar",
];
const STRIPPERS: [&str; 4] = [
    "NakedVeil",
    "StripperBlack",
    "StripperNaked",
    "StripperPink",
];
const RPG_THINGS: [&str; 13] = [
    "Base.Calculator",
    "Base.Eraser",
    "Base.Crisps",
    "Base.Crisps2",
    "Base.Crisps3",
    "Base.Pop",
    "Base.Pop2",
    "Base.Pop3",
    "Base.Magazine_Gaming",
    "Base.RPGmanual",
    "Base.ComicBook",
    "Base.Hat_Wizard",
    "Base.Paperback_Fantasy",
];
const DICE: [&str; 8] = [
    "Base.Dice_00",
    "Base.Dice_10",
    "Base.Dice_12",
    "Base.Dice_20",
    "Base.Dice_4",
    "Base.Dice_6",
    "Base.Dice_8",
    "Base.DiceBag",
];
const PAPER: [&str; 5] = [
    "Base.Notebook",
    "Base.SheetPaper2",
    "Base.GraphPaper",
    "Base.Journal",
    "Base.Note",
];
const INSTRUMENTS: [&str; 11] = [
    "Base.GuitarAcoustic",
    "Base.GuitarElectric",
    "Base.GuitarElectric",
    "Base.GuitarElectric",
    "Base.GuitarElectricBass",
    "Base.GuitarElectricBass",
    "Base.GuitarElectricBass",
    "Base.Harmonica",
    "Base.Microphone",
    "Base.Bag_ProtectiveCaseBulky_Audio",
    "Base.Speaker",
];
/// RandomizedBuildingBase.weaponsList: the weapon and its box of ammunition
const WEAPONS: [(&str, &str); 6] = [
    ("Base.Shotgun", "Base.ShotgunShellsBox"),
    ("Base.Pistol", "Base.Bullets9mmBox"),
    ("Base.Pistol2", "Base.Bullets45Box"),
    ("Base.Pistol3", "Base.Bullets44Box"),
    ("Base.VarmintRifle", "Base.556Box"),
    ("Base.HuntingRifle", "Base.308Box"),
];
const PROFESSIONS: [&str; 5] = ["Carpenter", "Electrician", "Farmer", "Nurse", "Chef"];

/// What a square is picked by
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fit {
    /// is1x1AreaClear
    Clear,
    /// canSpawnAt
    Spawn,
    /// is2x2AreaClear
    Clear2x2,
    /// is2x1or1x2AreaClear
    Clear2x1,
    /// isFree(false)
    Free,
    /// isFree(true)
    Unoccupied,
}

/// VirtualZombieManager.canSpawnAt, and no stairs
fn spawns(g: &CellSquares, alias: &Alias, q: &IsoGridSquare) -> bool {
    let square = |[x, y, z]: [i32; 3]| {
        let q = g.get_grid_square(x, y, z)?;
        let (_, matrix, _) = q.calculate_matrices(alias, g);
        let adjacent = [(0, -1), (0, 1), (-1, 0), (1, 0)].map(|(dx, dy)| {
            let there = g.get_grid_square(x + dx, y + dy, z);
            there.map(|_| matrix & (1 << ((1 + dx) + (1 + dy) * 3 + 9)) != 0)
        });
        Some(SpawnSquare {
            free: q.is_free(false, false),
            seen: false,
            water: false,
            adjacent,
        })
    };
    !q.has_stairs() && can_spawn_at([q.x, q.y, q.z], &square)
}
type Alias = crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;

/// RandomizedWorldBase.isSquareClear(square)
fn is_clear(g: &CellSquares, alias: &Alias, q: &IsoGridSquare) -> bool {
    spawns(g, alias, q) && !q.has_type(T::tree) && !q.has(F::bed) && !q.has(F::waterPiped)
}
/// RandomizedWorldBase.isSquareClear(square1, dir)
fn is_clear_to(g: &CellSquares, alias: &Alias, q: &IsoGridSquare, d: D) -> bool {
    g.get_grid_square(q.x + d.dx(), q.y + d.dy(), q.z)
        .is_some_and(|o| {
            is_clear(g, alias, o) && !q.is_something_to(o, g) && q.room_id == o.room_id
        })
}

impl<'r> Run<'r, '_, '_> {
    /// `randomizeDeadSurvivor(def)` of the class
    pub(super) fn dead_survivor(&mut self, class: &str) -> Result<(), Fail> {
        match class {
            "RDSTinFoilHat" => {
                let room = self.living_room_or_kitchen();
                let n = self.range(2, 5)?;
                self.zombies(n, Some("TinFoilHat"), None, room)?;
            }
            "RDSPrisonEscape" => {
                let room = self.living_room_or_kitchen();
                let n = self.range(2, 4)?;
                self.zombies(n, Some("InmateEscaped"), Some(0), room)?;
            }
            "RDSGunslinger" => self.gunslinger()?,
            "RDSBathroomZed" => {
                let Some(room) = self.room_def("bathroom") else {
                    return Ok(());
                };
                let area: i32 = room.area();
                let n = if area > 6 { self.range(1, 3)? } else { 1 };
                let outfit = ["Bathrobe", "Naked"][self.next(2)? as usize];
                self.zombies(n, Some(outfit), None, Some(room))?;
                self.scatter(Some(room), &BATHROOM, (2, 5))?;
            }
            "RDSPoliceAtHouse" => self.police(true)?,
            "RDSPrisonEscapeWithPolice" => self.police(false)?,
            "RDSSpecificProfession" => self.profession()?,
            "RDSDeadDrunk" => {
                let room = self.living_room_or_kitchen();
                if let Some((body, at)) = self.corpse_in(room, 0)? {
                    for _ in 0..self.range(2, 4)? {
                        let item = self.one_of(&ALCOHOL)?;
                        self.beside(item, at)?;
                    }
                    self.give(body, "Base.WhiskeyEmpty")?;
                }
            }
            "RDSHockeyPsycho" => {
                let room = self.living_room_or_kitchen();
                self.zombies(1, Some("HockeyPsycho"), Some(0), room)?;
                for _ in 0..10 {
                    let room = self.random_room(2, false)?;
                    let blood = self.range(5, 20)?;
                    self.corpse_in(room, blood)?;
                }
            }
            "RDSSuicidePact" => {
                let room = self.living_room_or_kitchen();
                let Some((body, at)) = self.corpse_in(room, 0)? else {
                    return Ok(());
                };
                self.h.human_corpse(body, Some("ZedDmg_HEAD_Bullet"));
                blood_splat(self.h, at, 4)?;
                if let Some(pistol) = self.weapon("Base.Pistol", true)? {
                    self.carry(body, &pistol)?;
                }
                if let Some((body, at)) = self.corpse_in(room, 0)? {
                    self.h.human_corpse(body, Some("ZedDmg_HEAD_Bullet"));
                    blood_splat(self.h, at, 4)?;
                    self.note(body, at)?;
                }
            }
            "RDSBleach" => self.bleach()?,
            "RDSZombiesEating" => {
                let Some(room) = self.living_room_or_kitchen() else {
                    return Ok(());
                };
                if !self.eaten(room)? {
                    return Ok(());
                }
                for (here, other) in [("kitchen", "livingroom"), ("livingroom", "kitchen")] {
                    if room.name == here {
                        if let Some(o) = self.room_def(other) {
                            if self.next(3)? == 0 {
                                self.eaten(o)?;
                            }
                        }
                    }
                }
            }
            "RDSCorpsePsycho" | "RDSSkeletonPsycho" => self.psycho(class == "RDSSkeletonPsycho")?,
            "RDSHouseParty" => {
                let room = self.room_def("livingroom");
                let n = self.range(5, 8)?;
                self.zombies(n, Some("Party"), None, room)?;
                self.scatter_list(room, "HousePartyClutter", (4, 7))?;
            }
            "RDSFootballNight" => {
                let room = self.room_def("livingroom");
                let n = self.range(3, 6)?;
                self.zombies(n, Some("SportsFan"), Some(10), room)?;
                self.scatter_list(room, "FootballNightSnacks", (3, 7))?;
                self.scatter_list(room, "FootballNightDrinks", (2, 6))?;
            }
            "RDSHenDo" => {
                let room = self.room_def("livingroom");
                let n = self.range(5, 7)?;
                self.zombies(n, None, Some(100), room)?;
                self.zombies(1, Some("Naked"), Some(0), room)?;
                self.scatter_list(room, "HenDoSnacks", (3, 7))?;
                self.scatter_list(room, "HenDoDrinks", (2, 6))?;
            }
            "RDSRatInfested" | "RDSRatWar" => {
                for room in &self.b.rooms {
                    self.rat_room(room)?;
                }
            }
            "RDSBedroomZed" => {
                let room = self.room_no_kids("bedroom")?;
                let two_male = self.next(7)? == 0;
                let two_female = self.next(7)? == 0;
                if two_male || two_female {
                    let chance = if two_male { 0 } else { 100 };
                    self.zombies(2, Some("Naked"), Some(chance), room)?;
                    self.clothes(room, two_male)?;
                    self.clothes(room, two_male)?;
                } else {
                    self.undressed(room)?;
                }
            }
            "RDSGrouchos" => {
                let room = self.room_def("livingroom");
                let outfit = if self.chance(2)? {
                    "Groucho_Tshirt"
                } else {
                    "Groucho"
                };
                let n = self.range(4, 6)?;
                self.zombies(n, Some(outfit), Some(50), room)?;
            }
            "RDSPokerNight" => {
                let room = self.room_def("kitchen");
                let n = self.range(3, 5)?;
                self.zombies(n, None, Some(10), room)?;
                self.zombies(1, Some("PokerDealer"), Some(0), room)?;
                self.scatter_list(room, "PokerNightClutter", (3, 7))?;
                self.scatter(room, &["Base.Money"], (8, 13))?;
                self.scatter(room, &["Base.CardDeck"], (1, 2))?;
            }
            "RDSStudentNight" => {
                let room = self.living_room_or_kitchen();
                let n = self.range(2, 5)?;
                self.zombies(n, None, None, room)?;
                let bedroom = self.room_no_kids("bedroom")?;
                if bedroom.is_some() {
                    self.undressed(bedroom)?;
                    self.scatter(room, &SNACKS, (3, 7))?;
                    self.scatter(room, &STUDENT_DRINKS, (2, 6))?;
                }
            }
            "RDSStagDo" => {
                let room = self.room_def("livingroom");
                let n = self.range(5, 7)?;
                self.zombies(n, None, Some(0), room)?;
                let outfit = self.one_of(&STRIPPERS)?;
                self.zombies(1, Some(outfit), Some(100), room)?;
                self.scatter(room, &SNACKS, (3, 7))?;
                self.scatter(room, &STAG_DRINKS, (2, 6))?;
            }
            "RDSRPGNight" => {
                let room = self.room_def("livingroom");
                let n = self.range(4, 6)?;
                self.zombies(n, Some("Hobbyist"), Some(10), room)?;
                self.scatter(room, &RPG_THINGS, (8, 13))?;
                self.scatter(room, &DICE, (8, 13))?;
                self.scatter(room, &PAPER, (4, 6))?;
                self.scatter(room, &["Base.RPGmanual"], (1, 2))?;
                self.scatter(room, &["Base.DiceBag"], (1, 2))?;
                self.scatter(room, &["Base.Pencil"], (4, 6))?;
            }
            "RDSBandPractice" => {
                let mut rooms = ["garagestorage", "shed", "garage"].into_iter();
                let room = rooms.find_map(|n| self.room_def(n));
                let n = self.range(2, 4)?;
                self.zombies(n, Some("Rocker"), Some(20), room)?;
                let at = match room {
                    Some(r) => self.square(r, Fit::Spawn)?,
                    None => None,
                };
                if let Some(at) = at {
                    self.instrument(at)?;
                    for _ in 0..2 {
                        if self.next(4)? == 0 {
                            self.instrument(at)?;
                        }
                    }
                }
                self.list_in_containers("BandPractice", 90)?;
            }
            "RDSGunmanInBathroom" => self.gunman()?,
            "RDSDevouredByRats" => {
                if let Some(room) = self.rats_room(true)? {
                    for _ in 0..self.range(1, 4)? {
                        self.skeleton_in(room)?;
                    }
                    self.rats(room, false)?;
                }
            }
            "RDSRatKing" => {
                if let Some(room) = self.rats_room(false)? {
                    if let Some(at) = self.square(room, Fit::Free)? {
                        self.on_ground(at, "Base.RatKing")?;
                    }
                    self.rats(room, true)?;
                    self.rat_room(room)?;
                    for r in &self.b.rooms {
                        self.rat_room(r)?;
                    }
                }
            }
            "RDSZombieLockedBathroom" => self.locked_bathroom()?,
            "RDSBanditRaid" => self.bandit_raid()?,
            "RDSResourceGarage" => self.resource_garage()?,
            other => self.h.not_ported(other),
        }
        Ok(())
    }

    // ---- the rooms ----

    pub(super) fn room_def(&self, name: &str) -> Option<&'r StoryRoom> {
        let mut rooms = self.b.rooms.iter();
        rooms.find(|r| r.name.eq_ignore_ascii_case(name))
    }
    pub(super) fn living_room_or_kitchen(&self) -> Option<&'r StoryRoom> {
        self.room_def("livingroom")
            .or_else(|| self.room_def("kitchen"))
    }
    fn room_no_kids(&mut self, name: &str) -> Result<Option<&'r StoryRoom>, Fail> {
        for r in &self.b.rooms {
            if r.name.eq_ignore_ascii_case(name) && !self.kids(r)? {
                return Ok(Some(r));
            }
        }
        Ok(None)
    }
    /// BuildingDef.getRandomRoom
    pub(super) fn random_room(
        &mut self,
        area: i32,
        no_kids: bool,
    ) -> Result<Option<&'r StoryRoom>, Fail> {
        let rooms = &self.b.rooms;
        if rooms.is_empty() {
            return Ok(None);
        }
        let mut room = None;
        for _ in 0..22 {
            let r = &rooms[self.range(0, rooms.len() as i32)? as usize];
            room = Some(r);
            if !(no_kids && self.kids(r)?) && r.area() >= area {
                break;
            }
        }
        Ok(room)
    }
    /// RoomDef.getRandomSquare
    fn square(&mut self, room: &StoryRoom, fit: Fit) -> Result<Option<At>, Fail> {
        let mut choices = Vec::new();
        for [x1, y1, x2, y2] in &room.rects {
            for x in *x1..*x2 {
                choices.extend((*y1..*y2).map(|y| (x, y, room.z)));
            }
        }
        self.keep(&mut choices, fit)?;
        if choices.is_empty() {
            return Ok(None);
        }
        let i = self.next(choices.len() as i32)?;
        Ok(Some(choices[i as usize]))
    }
    fn keep(&mut self, choices: &mut Vec<At>, fit: Fit) -> Result<(), Fail> {
        match fit {
            Fit::Free | Fit::Unoccupied => choices.retain(|at| {
                self.h.has_square(*at) && self.h.is_free_square(*at, fit == Fit::Unoccupied)
            }),
            _ => with_tables(self.h.cx.s, |g, t| {
                choices.retain(|(x, y, z)| {
                    let Some(q) = g.get_grid_square(*x, *y, *z) else {
                        return false;
                    };
                    let to = |d| is_clear_to(g, &t.alias, q, d);
                    match fit {
                        Fit::Clear => is_clear(g, &t.alias, q),
                        Fit::Clear2x2 => {
                            is_clear(g, &t.alias, q) && to(D::N) && to(D::W) && to(D::NW)
                        }
                        Fit::Clear2x1 => is_clear(g, &t.alias, q) && (to(D::W) || to(D::N)),
                        _ => spawns(g, &t.alias, q),
                    }
                });
                Ok(())
            })?,
        }
        Ok(())
    }
    pub(super) fn fits(&mut self, at: At, fit: Fit) -> Result<bool, Fail> {
        let mut one = vec![at];
        self.keep(&mut one, fit)?;
        Ok(!one.is_empty())
    }
    /// RoomDef.getFreeSquare
    pub(super) fn free_in(&mut self, room: &StoryRoom) -> Result<Option<At>, Fail> {
        self.square(room, Fit::Free)
    }
    /// getRandomSquareForCorpse
    pub(super) fn corpse_square(&mut self, room: &StoryRoom) -> Result<Option<At>, Fail> {
        let wide = self.square(room, Fit::Clear2x2)?;
        let narrow = self.square(room, Fit::Clear2x1)?;
        if wide.is_none() || narrow.is_some() && self.next(4)? == 0 {
            return Ok(narrow);
        }
        Ok(wide)
    }
    /// BuildingDef.getFreeSquareInRoom
    pub(super) fn free_in_building(&mut self) -> Result<Option<At>, Fail> {
        let mut choices = Vec::new();
        for r in &self.b.rooms {
            for [x1, y1, x2, y2] in &r.rects {
                for x in *x1..*x2 {
                    choices.extend((*y1..*y2).map(|y| (x, y, r.z)));
                }
            }
        }
        choices.retain(|at| self.h.has_square(*at) && self.h.is_free_square(*at, false));
        if choices.is_empty() {
            return Ok(None);
        }
        let i = self.next(choices.len() as i32)?;
        Ok(Some(choices[i as usize]))
    }

    // ---- the things ----

    fn one_of<'l>(&mut self, all: &[&'l str]) -> Result<&'l str, Fail> {
        Ok(all[self.next(all.len() as i32)? as usize])
    }
    /// addRandomItemsOnGround(room, types, Rand.Next(from, to))
    fn scatter(
        &mut self,
        room: Option<&StoryRoom>,
        items: &[&str],
        (from, to): (i32, i32),
    ) -> Result<(), Fail> {
        let count = if to - from > 1 {
            self.range(from, to)?
        } else {
            from
        };
        let Some(room) = room.filter(|_| !items.is_empty()) else {
            return Ok(());
        };
        for _ in 0..count {
            if let Some(at) = self.square(room, Fit::Spawn)? {
                let item = if items.len() > 1 {
                    self.one_of(items)?
                } else {
                    items[0]
                };
                self.on_ground(at, item)?;
            }
        }
        Ok(())
    }
    fn scatter_list(
        &mut self,
        room: Option<&StoryRoom>,
        list: &'static str,
        count: (i32, i32),
    ) -> Result<(), Fail> {
        let list = self.list(list);
        let items: Vec<&str> = list.iter().map(String::as_str).collect();
        self.scatter(room, &items, count)
    }
    /// trySpawnStoryItem(item, body.getSquare(), Rand.Next(0.5, 1), Rand.Next(0.5, 1), 0)
    fn beside(&mut self, item: &str, at: At) -> Result<(), Fail> {
        let place = [self.float(0.5, 1.0)?, self.float(0.5, 1.0)?, 0.0];
        self.try_spawn(item, at, place)
    }
    fn instrument(&mut self, at: At) -> Result<(), Fail> {
        let item = self.one_of(&INSTRUMENTS)?;
        let place = [self.float(0.0, 0.5)?, self.float(0.0, 0.5)?, 0.0];
        self.try_spawn(item, at, place)
    }
    /// addItemsOnGround of RDSBedroomZed and RDSStudentNight
    fn clothes(&mut self, room: Option<&StoryRoom>, male: bool) -> Result<(), Fail> {
        let Some(room) = room else { return Ok(()) };
        let Some(at) = self.square(room, Fit::Spawn)? else {
            return Ok(());
        };
        let pants: &[&str] = if male { &PANTS_MALE } else { &PANTS_FEMALE };
        for list in [&SHOES[..], &TOPS, pants] {
            let item = self.one_of(list)?;
            self.on_ground(at, item)?;
        }
        Ok(())
    }
    fn undressed(&mut self, room: Option<&StoryRoom>) -> Result<(), Fail> {
        self.zombies(1, Some("Naked"), Some(0), room)?;
        self.clothes(room, true)?;
        self.zombies(1, Some("Naked"), Some(100), room)?;
        self.clothes(room, false)
    }
    /// A suicide's note, on the ground or on the corpse
    fn note(&mut self, body: usize, at: At) -> Result<(), Fail> {
        if self.next(2)? != 0 {
            return Ok(());
        }
        if self.next(2)? == 0 {
            self.beside("Base.Note", at)
        } else {
            self.give(body, "Base.Note")
        }
    }

    // ---- the living and the dead ----

    /// addZombies(def, total, outfit, femaleChance, room)
    pub(super) fn zombies(
        &mut self,
        total: i32,
        outfit: Option<&str>,
        female_chance: Option<i32>,
        room: Option<&StoryRoom>,
    ) -> Result<Vec<usize>, Fail> {
        let mut made = Vec::new();
        if self.h.zombies_disabled() {
            return Ok(made);
        }
        for _ in 0..total {
            let of = match room {
                Some(r) => r,
                None => match self.random_room(6, false)? {
                    Some(r) => r,
                    None => break,
                },
            };
            let Some(at) = self.square(of, Fit::Spawn)? else {
                break;
            };
            made.extend(zombie_on_square(self.h, at, outfit, female_chance)?);
        }
        Ok(made)
    }
    /// createRandomDeadBody(room, blood)
    pub(super) fn corpse_in(
        &mut self,
        room: Option<&StoryRoom>,
        blood: i32,
    ) -> Result<Option<(usize, At)>, Fail> {
        let Some(room) = room.filter(|_| !self.h.zombies_disabled()) else {
            return Ok(None);
        };
        let Some(at) = self.corpse_square(room)? else {
            return Ok(None);
        };
        self.corpse(at, blood, 0, None)
    }
    /// createRandomDeadBody(square, null, blood, crawlerChance, outfit)
    pub(super) fn corpse(
        &mut self,
        at: At,
        blood: i32,
        crawler_chance: i32,
        outfit: Option<String>,
    ) -> Result<Option<(usize, At)>, Fail> {
        let (dir, dx, dy) = self.h.cx.rand(|r| {
            let dir = D::get_random(r);
            (dir, r.next_float(0.05, 0.95), r.next_float(0.05, 0.95))
        })?;
        if self.h.zombies_disabled() || !self.h.has_square(at) {
            return Ok(None);
        }
        let (x, y) = dir.to_vector();
        self.h.add_corpse(StoryCorpse {
            at: [at.0 as f32 + dx, at.1 as f32 + dy, at.2 as f32],
            direction: Vector2::new(x, y).get_direction(),
            align_to_square: true,
            blood,
            crawler_chance,
            outfit,
            female: None,
            skeleton: false,
            human: false,
            wound: None,
        });
        Ok(Some((self.h.last_corpse(), at)))
    }
    /// createSkeletonCorpse(room), addBloodSplat(square, Rand.Next(7, 12))
    fn skeleton_in(&mut self, room: &StoryRoom) -> Result<(), Fail> {
        let Some(at) = self.square(room, Fit::Clear2x1)? else {
            return Ok(());
        };
        self.bare_corpse(at, true)?;
        let blood = self.range(7, 12)?;
        blood_splat(self.h, at, blood)
    }
    /// createCorpseZombie(IsoDirections.getRandom()) at the corner of a square, dead
    pub(super) fn bare_corpse(&mut self, at: At, skeleton: bool) -> Result<(), Fail> {
        let dir = self.h.cx.rand(D::get_random)?;
        if self.h.zombies_disabled() {
            return Ok(());
        }
        let (x, y) = dir.to_vector();
        self.h.add_corpse(StoryCorpse {
            at: [at.0 as f32, at.1 as f32, at.2 as f32],
            direction: Vector2::new(x, y).get_direction(),
            align_to_square: true,
            blood: 0,
            crawler_chance: 0,
            outfit: None,
            female: None,
            skeleton,
            human: false,
            wound: None,
        });
        Ok(())
    }
    /// `body.getContainer().AddItem(type)`
    fn give(&mut self, body: usize, item: &str) -> Result<(), Fail> {
        match self.h.cx.create_item(item)? {
            Some(item) => self.carry(body, &item),
            None => Ok(()),
        }
    }
    pub(super) fn carry(&mut self, body: usize, item: &Item) -> Result<(), Fail> {
        self.h.give_corpse(body, item)
    }
    /// VirtualZombieManager.createEatingZombies(body, Rand.Next(1, 3)): one on its west side, one on its east side
    fn eaten(&mut self, room: &StoryRoom) -> Result<bool, Fail> {
        let blood = self.range(5, 10)?;
        let Some((corpse, square)) = self.corpse_in(Some(room), blood)? else {
            return Ok(false);
        };
        // each beside where the corpse comes to lie, which the live world knows
        for offset in [[-0.5, 0.0], [0.5, 0.0]]
            .into_iter()
            .take(self.range(1, 3)? as usize)
        {
            self.h.add_zombie(StoryZombie {
                square,
                dir: D::NW,
                outfit: None,
                female: None,
                corpse: None,
                person: Default::default(),
                eats: Some(EatsCorpse {
                    corpse,
                    offset,
                    checked: true,
                }),
            });
        }
        Ok(true)
    }

    // ---- the stories with more to them ----

    pub(super) fn call(
        &mut self,
        item: &Item,
        name: &str,
        args: &[Object],
    ) -> Result<Object, Fail> {
        method(self.h.cx, item, name, args)
    }
    fn int(&mut self, item: &Item, name: &str) -> Result<i32, Fail> {
        Ok(match self.call(item, name, &[])? {
            Object::Number(v) => v as i32,
            _ => 0,
        })
    }
    pub(super) fn text(&mut self, item: &Item, name: &str) -> Result<Option<String>, Fail> {
        let v = with_script_and_all(self.h.cx.s, item, |_, script, _| {
            script_str(script, name).map(str::to_string)
        })?;
        Ok(v.filter(|v| !v.trim().is_empty()))
    }
    /// addWeapon(type, addRandomBullets)
    pub(super) fn weapon(&mut self, item: &str, bullets: bool) -> Result<Option<Item>, Fail> {
        let Some(w) = self.h.cx.create_item(item)? else {
            return Ok(None);
        };
        if bullets {
            if self.text(&w, "magazineType")?.is_some() {
                self.call(&w, "setContainsClip", &[Object::Boolean(true)])?;
            }
            let max = self.int(&w, "getMaxAmmo")?;
            let ammo = self.range((max - 8).max(0), max - 2)?;
            self.call(&w, "setCurrentAmmoCount", &[number(ammo)])?;
        }
        Ok(Some(w))
    }
    /// addRandomRangedWeapon(body.getContainer(), true, box, parts), and `AddItem` of what it gives
    fn ranged_weapon(&mut self, body: usize, more: bool) -> Result<(), Fail> {
        let (item, ammo) = WEAPONS[self.range(0, WEAPONS.len() as i32)? as usize];
        let Some(w) = self.weapon(item, true)? else {
            return Ok(());
        };
        if more {
            self.give(body, ammo)?;
            let kind = item.trim_start_matches("Base.");
            let env = self.h.cx.s.env()?;
            let parts = KahluaTableImpl::rawget_table(&env, "WeaponUpgrades").map_err(Fail::Lua)?;
            let parts = match parts {
                Some(t) => KahluaTableImpl::rawget_table(&t, kind).map_err(Fail::Lua)?,
                None => None,
            };
            // a weapon without a list is not given at all
            let Some(parts) = parts else { return Ok(()) };
            let names: Vec<String> = (1..)
                .map_while(|i| match KahluaTableImpl::rawget_int(&parts, i) {
                    Ok(Object::String(s)) => Some(String::from_utf16_lossy(&s)),
                    _ => None,
                })
                .collect();
            let upgrades = self.range(1, names.len() as i32 + 1)?;
            for _ in 0..upgrades {
                let i = self.next(names.len() as i32)?;
                let part = self.h.cx.create_item(&names[i as usize])?;
                if let Some(part) = part {
                    self.call(&w, "attachWeaponPart", &[Object::Userdata(part)])?;
                }
            }
        }
        self.carry(body, &w)
    }
    fn gunslinger(&mut self) -> Result<(), Fail> {
        let Some(at) = self.free_in_building()? else {
            return Ok(());
        };
        // the original wants a bedroom of children, or no room: the test is the wrong way round there
        let of = self.b.rooms.iter().find(|r| r.holds(at));
        if match of {
            Some(r) => !self.kids(r)?,
            None => false,
        } {
            return Ok(());
        }
        if let Some((body, _)) = self.corpse(at, 0, 0, None)? {
            self.ranged_weapon(body, false)?;
            for _ in 0..self.range(1, 4)? {
                self.ranged_weapon(body, true)?;
            }
        }
        Ok(())
    }
    fn police(&mut self, dead: bool) -> Result<(), Fail> {
        let room = self.living_room_or_kitchen();
        let n = self.range(2, 4)?;
        let of = if dead { None } else { Some("InmateEscaped") };
        self.zombies(n, of, Some(0), room)?;
        let n = if dead {
            self.range(1, 3)?
        } else {
            self.range(2, 4)?
        };
        let mut all = self.zombies(n, Some("Police"), None, room)?;
        let Some(v) = self.car_on_nearest_nav("Base.CarLightsPolice", None)? else {
            return Ok(());
        };
        if !dead {
            v.set_alarmed(false);
        }
        let outfits = self.h.zombie_type(&v).filter(|o| !o.is_empty());
        let outfit = match outfits {
            Some(o) => o[self.next(o.len() as i32)? as usize].clone(),
            None => "Police".to_string(),
        };
        let (x, y, _) = v.square_at();
        let mut outside = Vec::new();
        let at = (x - 2, y - 2, 0);
        if self.h.has_square(at) {
            for _ in 0..if dead { 2 } else { 3 } {
                outside.extend(zombie_on_square(self.h, at, Some(&outfit), None)?);
            }
        }
        if dead {
            for _ in 0..2 {
                let blood = self.range(7, 10)?;
                self.corpse_in(room, blood)?;
            }
        }
        if !all.is_empty() {
            all.extend(outside);
            let i = self.next(all.len() as i32)?;
            self.h.give_vehicle_key(all[i as usize], &v)?;
        }
        Ok(())
    }
    fn profession(&mut self) -> Result<(), Fail> {
        let profession = self.one_of(&PROFESSIONS)?;
        let env = self.h.cx.s.env()?;
        let outfit = KahluaTableImpl::rawget_table(&env, "SuburbsDistributions")
            .map_err(Fail::Lua)?
            .and_then(|t| KahluaTableImpl::rawget_table(&t, profession).ok().flatten())
            .and_then(|t| KahluaTableImpl::rawget(&t, &Object::str("outfit")).ok())
            .and_then(|o| match o {
                Object::String(s) => Some(String::from_utf16_lossy(&s)),
                _ => None,
            });
        let Some(at) = self.free_in_building()? else {
            return Ok(());
        };
        let outfit = match outfit {
            Some(o) if self.next(2)? == 0 => Some(o),
            _ => None,
        };
        self.corpse(at, 0, 0, outfit).map(drop)
    }
    fn bleach(&mut self) -> Result<(), Fail> {
        let room = self.living_room_or_kitchen();
        let Some((body, at)) = self.corpse_in(room, 0)? else {
            return Ok(());
        };
        if self.chance(2)? {
            for _ in 0..self.range(1, 3)? {
                if let Some(b) = self.empty_bleach()? {
                    let place = [self.float(0.5, 1.0)?, self.float(0.5, 1.0)?, 0.0];
                    self.put(b, at, place)?;
                }
            }
            if let Some(b) = self.empty_bleach()? {
                self.carry(body, &b)?;
            }
        } else if let Some(p) = self.h.cx.create_item("Base.RatPoison")? {
            let max = self.int(&p, "getMaxUses")?;
            self.call(&p, "setCurrentUses", &[number(max / 2)])?;
            let place = [self.float(0.5, 1.0)?, self.float(0.5, 1.0)?, 0.0];
            self.put(p, at, place)?;
        }
        self.note(body, at)
    }
    /// emptyLiquid
    fn empty_bleach(&mut self) -> Result<Option<Item>, Fail> {
        let Some(b) = self.h.cx.create_item("Base.Bleach")? else {
            return Ok(None);
        };
        if let Object::Userdata(f) = self.call(&b, "getFluidContainer", &[])? {
            self.call(&f, "Empty", &[])?;
        }
        Ok(Some(b))
    }
    /// RDSCorpsePsycho and RDSSkeletonPsycho
    fn psycho(&mut self, skeletons: bool) -> Result<(), Fail> {
        let bedroom = self.room_no_kids("bedroom")?;
        let (kitchen, living) = (self.room_def("kitchen"), self.room_def("livingroom"));
        let room = if skeletons {
            bedroom.or(kitchen).or(living)
        } else {
            kitchen.or(living).or(bedroom)
        };
        let Some(room) = room else { return Ok(()) };
        for _ in 0..self.range(3, 7)? {
            if skeletons {
                self.skeleton_in(room)?;
                continue;
            }
            let blood = self.range(5, 10)?;
            if let Some((_, at)) = self.corpse_in(Some(room), blood)? {
                let blood = self.range(7, 12)?;
                blood_splat(self.h, at, blood)?;
            }
        }
        if self
            .zombies(1, Some("MadScientist"), None, Some(room))?
            .is_empty()
        {
            return Ok(());
        }
        let at = if skeletons {
            self.square(room, Fit::Free)?
        } else {
            self.free_in_building()?
        };
        let bag = self.h.cx.create_item("Base.Bag_DoctorBag")?;
        if let (Some(item), Some(at)) = (bag, at) {
            let offset = [self.float(0.2, 0.8)?, self.float(0.2, 0.8)?, 0.0];
            self.h.cx.world().bags.borrow_mut().push(BagRequest {
                item,
                // what it is filled with is a burglar's
                item_type: "Base.Bag_BurglarBag".into(),
                at,
                offset,
                times: 1,
                then: None,
            });
        }
        if skeletons {
            if let Some(at) = self.square(room, Fit::Free)? {
                self.on_ground(at, "Base.Fleshing_Tool")?;
            }
        }
        Ok(())
    }
    fn gunman(&mut self) -> Result<(), Fail> {
        let room = self.room_def("bathroom");
        let blood = self.range(5, 10)?;
        let Some((body, at)) = self.corpse_in(room, blood)? else {
            return Ok(());
        };
        let rifle = self.chance(5)?;
        let kind = match (rifle, self.next(100)?) {
            (true, 85..) => "Base.AssaultRifle2",
            (true, 50..) => "Base.HuntingRifle",
            (true, 20..) => "Base.Shotgun",
            (true, _) => "Base.VarmintRifle",
            (false, 95..) => "Base.Pistol3",
            (false, 85..) => "Base.Revolver_Long",
            (false, 65..) => "Base.Revolver",
            (false, 40..) => "Base.Pistol2",
            (false, 20..) => "Base.Pistol",
            (false, _) => "Base.Revolver_Short",
        };
        let Some(gun) = self.h.cx.create_item(kind)? else {
            return Ok(());
        };
        let magazine = self.text(&gun, "magazineType")?;
        if magazine.is_some() {
            self.call(&gun, "setContainsClip", &[Object::Boolean(true)])?;
        }
        let spent = ["Shotgun", "Hunting", "Varmint", "Revolver"];
        let spent = spent.iter().any(|s| kind.contains(s));
        let max = self.int(&gun, "getMaxAmmo")?;
        let (chamber, left) = if spent {
            ("setSpentRoundChambered", max - 1)
        } else {
            ("setRoundChambered", max - 2)
        };
        self.call(&gun, chamber, &[Object::Boolean(true)])?;
        self.call(&gun, "setCurrentAmmoCount", &[number(left)])?;
        let blood = self.float(0.5, 1.0)?;
        self.call(&gun, "setBloodLevel", &[Object::Number(f64::from(blood))])?;
        let ammo = self.text(&gun, "ammoBox")?;
        if self.next(100)? >= 60 {
            if let Some(ammo) = &ammo {
                self.give(body, ammo)?;
            }
        }
        if self.next(100)? >= 60 {
            match magazine {
                Some(m) => {
                    for _ in 0..self.range(1, 4)? {
                        if let Some(clip) = self.h.cx.create_item(&m)? {
                            let max = self.int(&clip, "getMaxAmmo")?;
                            self.call(&clip, "setCurrentAmmoCount", &[number(max)])?;
                            self.carry(body, &clip)?;
                        }
                    }
                }
                None => {
                    if let Some(ammo) = &ammo {
                        self.give(body, ammo)?;
                    }
                }
            }
        }
        self.carry(body, &gun)?;
        blood_splat(self.h, at, 4)
    }

    // ---- the rats ----

    /// The room of RDSDevouredByRats and RDSRatKing
    fn rats_room(&mut self, no_kids: bool) -> Result<Option<&'r StoryRoom>, Fail> {
        let first = match self.next(3)? {
            0 => "kitchen",
            1 => "livingroom",
            _ => "bedroom",
        };
        for (i, name) in [first, "kitchen", "livingroom", "bedroom"]
            .into_iter()
            .enumerate()
        {
            let room = if no_kids && (i == 0 || i == 3) {
                self.room_no_kids(name)?
            } else {
                self.room_def(name)
            };
            if room.is_some() {
                return Ok(room);
            }
        }
        Ok(None)
    }
    /// The rats of RDSDevouredByRats, the dead ones of RDSRatKing, and their dung
    fn rats(&mut self, room: &StoryRoom, dead: bool) -> Result<(), Fail> {
        let max = room.area().min(21);
        let min = (max / 2).clamp(1, 9);
        for _ in 0..self.range(min, max)? {
            if let Some(at) = self.square(room, Fit::Unoccupied)? {
                let state = if dead {
                    AnimalState::Dead
                } else {
                    AnimalState::Escaped
                };
                self.rat(at, !dead, state)?;
            }
        }
        for _ in 0..self.range(min, max)? {
            self.dung(room)?;
        }
        Ok(())
    }
    fn rat(&mut self, at: At, laboratory: bool, state: AnimalState) -> Result<(), Fail> {
        let laboratory = laboratory && self.room_def("laboratory").is_some();
        let white = laboratory && !self.chance(3)?;
        let breed = if white { "white" } else { "grey" };
        let kind = if self.chance(2)? { "rat" } else { "ratfemale" };
        self.h.add_animal(at, kind, breed, state)
    }
    fn dung(&mut self, room: &StoryRoom) -> Result<(), Fail> {
        match self.square(room, Fit::Free)? {
            Some(at) => self.on_ground(at, "Base.Dung_Rat"),
            None => Ok(()),
        }
    }
    /// zombie.randomizedWorld.randomizedDeadSurvivor.RDSRatInfested.ratRoom
    fn rat_room(&mut self, room: &StoryRoom) -> Result<(), Fail> {
        let trash = self.b.rats.min(90);
        if trash < 1 {
            return Ok(());
        }
        let [x1, y1, x2, y2] = room.bounds;
        for x in x1 - 1..x2 + 1 {
            for y in y1 - 1..y2 + 1 {
                for z in -32..31 {
                    if !self.h.has_square((x, y, z)) {
                        continue;
                    }
                    for o in self.look((x, y, z))? {
                        self.rats_at_container((x, y, z), &o, trash)?;
                    }
                }
            }
        }
        let max = (room.area() / 3).min(trash).min(10);
        let min = (max / 2).max(1);
        let max = max.max(1);
        if self.next(100)? < trash {
            for _ in 0..self.range(min, max)? {
                if let Some(at) = self.square(room, Fit::Unoccupied)? {
                    self.rat(at, true, AnimalState::Escaped)?;
                }
            }
        }
        for _ in 0..self.range(min, max)? {
            self.dung(room)?;
        }
        if self.next(200)? < trash {
            if let Some(at) = self.square(room, Fit::Unoccupied)? {
                self.rat(at, true, AnimalState::Dead)?;
            }
        }
        Ok(())
    }
    pub(super) fn container(&mut self, at: At, o: &Seen) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        if o.container.is_none() {
            return Ok(None);
        }
        let holder = self.held(at, o)?;
        Ok(match method(self.h.cx, &holder, "getContainer", &[])? {
            Object::Userdata(c) => Some(c),
            _ => None,
        })
    }
    pub(super) fn items_of(&mut self, c: &Rc<dyn Userdata>) -> Result<Vec<Item>, Fail> {
        let Object::Userdata(list) = method(self.h.cx, c, "getItems", &[])? else {
            return Ok(Vec::new());
        };
        let n = self.int(&list, "size")?;
        let mut items = Vec::new();
        for i in 0..n {
            if let Object::Userdata(item) = method(self.h.cx, &list, "get", &[number(i)])? {
                items.push(item);
            }
        }
        Ok(items)
    }
    fn rats_at_container(&mut self, at: At, o: &Seen, trash: i32) -> Result<(), Fail> {
        let Some(c) = self.container(at, o)? else {
            return Ok(());
        };
        let dung = [Object::str("Base.Dung_Rat")];
        if !matches!(o.container.as_deref(), Some("fridge" | "freezer")) {
            if self.not_filled(at) && self.emptied.insert((at, o.index)) {
                method(self.h.cx, &c, "removeAllItems", &[])?;
            }
            // `obj.getSquare().getRoom().getRoomDef()`, which can be another room than the one of the rats
            let own = self.b.rooms.iter().find(|r| r.holds(at));
            // the dung that comes on the way is not looked at again: nothing is done with it
            for item in self.items_of(&c)? {
                let Some(own) = own else { break };
                if self.next(100)? >= trash {
                    continue;
                }
                let floor = self.square(own, Fit::Free)?;
                let (eaten, food) = read_item(&item, |i| {
                    let food = matches!(i.kind, ItemKind::Food(_));
                    let clothes = matches!(i.kind, ItemKind::Clothing(..));
                    let rats = ["Base.DeadRat", "Base.Dung_Rat"].contains(&i.full_type.as_str());
                    Ok(((food || clothes) && !rats, food))
                })?;
                let Some(floor) = floor.filter(|_| eaten) else {
                    continue;
                };
                if food {
                    self.nibble(&item)?;
                }
                if self.chance(2)? {
                    method(self.h.cx, &c, "Remove", &[Object::Userdata(item.clone())])?;
                    let place = [self.float(0.2, 0.8)?, self.float(0.2, 0.8)?, 0.0];
                    self.put(item, floor, place)?;
                }
                if self.chance(2)? {
                    method(self.h.cx, &c, "AddItem", &dung)?;
                }
            }
        }
        if self.next(100)? < trash {
            method(self.h.cx, &c, "AddItem", &dung)?;
        }
        if self.next(200)? < trash {
            let args = [Object::str("Base.DeadRat")];
            if let Object::Userdata(rat) = method(self.h.cx, &c, "AddItem", &args)? {
                set_auto_age_on_ground(self.h.cx.s, &rat)?;
            }
        }
        Ok(())
    }
    /// The food of ItemPickerJava.trashItemRats: canned food that cannot be eaten is left
    pub(super) fn nibble(&mut self, item: &Item) -> Result<(), Fail> {
        let shut = with_script_and_all(self.h.cx.s, item, |_, script, _| {
            use crate::zombie::inventory::item_picker_roll::script_bool;
            script_bool(script, "cannedFood") && script_bool(script, "cantEat")
        })?;
        if shut {
            return Ok(());
        }
        let mut hunger = f64::MAX;
        for of in ["getBaseHunger", "getHungerChange"] {
            if let Object::Number(v) = self.call(item, of, &[])? {
                hunger = hunger.min(f64::from(-(v as f32 * 100.0)) + 0.1);
            }
        }
        let left = if hunger >= 4.0 {
            match self.next(8)? {
                0 => 0.75,
                1 | 2 => 0.5,
                _ => 0.25,
            }
        } else if hunger >= 2.0 {
            0.5
        } else {
            return Ok(());
        };
        self.call(item, "multiplyFoodValues", &[Object::Number(left)])
            .map(drop)
    }

    // ---- doors, windows and a car ----

    fn locked_bathroom(&mut self) -> Result<(), Fail> {
        for room in &self.b.rooms {
            if room.name != "bathroom" {
                continue;
            }
            let [x1, y1, x2, y2] = room.bounds;
            // the free square is of the room at the corner of its bounds
            let corner = self.b.rooms.iter().find(|r| r.holds((x1, y1, room.z)));
            if let Some(corner) = corner {
                if let Some(at) = self.square(corner, Fit::Unoccupied)? {
                    zombie_on_square(self.h, at, None, None)?;
                }
            }
            for x in x1 - 1..x2 + 1 {
                for y in y1 - 1..y2 + 1 {
                    let at = (x, y, room.z);
                    let Some((o, north)) = self.door(at)? else {
                        continue;
                    };
                    let (ox, oy) = if north { (x, y - 1) } else { (x - 1, y) };
                    let other = (ox, oy, room.z);
                    if !self.h.has_square(other) || room.holds(at) == room.holds(other) {
                        continue;
                    }
                    let door = self.held(at, &o)?;
                    set_door(self.h.cx.s, map_object(&door)?, |d| d.open = false)?;
                    let outside = match self.room(at)? {
                        Some((_, name)) if name == "bathroom" => other,
                        Some(_) => at,
                        // the original stops: `sq.getRoom().def`
                        None => return Ok(()),
                    };
                    self.board_up(at, &o, room.holds(at), 1, false)?;
                    let blood = self.range(5, 10)?;
                    if let Some((body, _)) = self.corpse(outside, blood, 0, None)? {
                        if let Some(pistol) = self.weapon("Base.Pistol", true)? {
                            self.carry(body, &pistol)?;
                        }
                        return Ok(());
                    }
                    // `break` goes on with the next row
                    break;
                }
            }
            return Ok(());
        }
        Ok(())
    }
    /// getIsoDoor
    fn door(&mut self, at: At) -> Result<Option<(Seen, bool)>, Fail> {
        let Some(o) = self.look(at)?.into_iter().find(|o| o.door) else {
            return Ok(None);
        };
        let door = self.held(at, &o)?;
        let north = on(self.h.cx.s, map_object(&door)?, |_, o, _, _| {
            Ok(matches!(&o.kind, ObjectKind::IsoDoor(d) if d.north))
        })?;
        Ok(Some((o, north)))
    }

    fn bandit_raid(&mut self) -> Result<(), Fail> {
        let van = if self.next(2)? == 0 {
            self.car_on_nearest_nav("Base.VanSeats", None)?
        } else {
            None
        };
        let [x1, y1, x2, y2] = self.b.bounds;
        for x in x1 - 1..x2 + 1 {
            for y in y1 - 1..y2 + 1 {
                for z in -32..31 {
                    let at = (x, y, z);
                    if !self.h.has_square(at) {
                        continue;
                    }
                    let mut i = 0;
                    while let Some(o) = self.look(at)?.into_iter().nth(i) {
                        // the object after a door that goes is passed over, as in the original
                        i += 1;
                        self.raid(at, &o)?;
                    }
                }
            }
        }
        let room = self.living_room_or_kitchen();
        let outfit = if self.chance(3)? {
            "PrivateMilitia"
        } else {
            "Bandit"
        };
        let n = self.range(2, 4)?;
        let bandits = self.zombies(n, Some(outfit), None, room)?;
        // the original stops when there is none: `zombies.getFirst()`
        let Some(first) = bandits.first() else {
            return Ok(());
        };
        if let Some(v) = &van {
            self.h.give_vehicle_key(*first, v)?;
        }
        self.raided(room)?;
        let size = self.b.rooms.len() as i32;
        if size > 5 {
            let room = self.random_room(6, true)?;
            let n = self.range(2, 4)?;
            self.zombies(n, Some(outfit), None, room)?;
            let room = self.random_room(6, false)?;
            self.raided(room)?;
            let more = (size / 10).min(10);
            // the corpses count with the number of the round itself: with 50 rooms the original never ends. DEVIATION: no
            // more than `more` rounds
            let mut i = 0;
            for _ in 0..more {
                if i >= more {
                    break;
                }
                let room = self.random_room(6, true)?;
                let n = self.range(2, 4)?;
                self.zombies(n, Some(outfit), None, room)?;
                let room = self.random_room(6, true)?;
                if room.is_some() {
                    i = self.raided(room)?;
                }
                i += 1;
            }
        }
        Ok(())
    }
    /// The dead of a raid
    fn raided(&mut self, room: Option<&StoryRoom>) -> Result<i32, Fail> {
        let n = self.range(2, 4)?;
        let Some(room) = room else { return Ok(n) };
        for _ in 0..n {
            self.dead_in(room)?;
        }
        Ok(n)
    }
    /// createRandomDeadBody(getRandomSquareForCorpse(room), null, Rand.Next(5, 10), 5, null)
    pub(super) fn dead_in(&mut self, room: &StoryRoom) -> Result<(), Fail> {
        if let Some(at) = self.corpse_square(room)? {
            let blood = self.range(5, 10)?;
            self.corpse(at, blood, 5, None)?;
        }
        Ok(())
    }
    /// What the bandits do to an object
    fn raid(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let breaks = self.next(100)? <= 85;
        if o.door {
            let door = self.held(at, o)?;
            let m = map_object(&door)?;
            let s = self.h.cx.s;
            if breaks && !on(s, m, |q, o, g, _| Ok(is_barricaded(q, o, g)))? {
                return self.destroy_door(at, o, &door);
            }
            set_door(s, m, |d| d.locked = false)?;
        }
        if self.next(100)? <= 85 && o.window {
            self.smash_window(at, o)?;
            if let Some(own) = self.outer_side(at, o)?.filter(|_| at.2 == 0) {
                if self.takes_boards(at, o, own)? {
                    let planks = self.range(0, 4)?;
                    self.board_up(at, o, own, planks, false)?;
                }
            }
        }
        if self.not_filled(at) {
            return self.empty(at, o);
        }
        self.rob(at, o)
    }
    fn empty(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        if let Some(c) = self.container(at, o)? {
            method(self.h.cx, &c, "removeAllItems", &[])?;
        }
        Ok(())
    }
    /// What the looters of RBLooted do to an object
    pub(super) fn loot(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        if o.door {
            let door = self.held(at, o)?;
            let exterior = method(self.h.cx, &door, "isExterior", &[])?;
            let m = map_object(&door)?;
            let s = self.h.cx.s;
            if matches!(exterior, Object::Boolean(true))
                && self.next(100)? >= 85
                && !on(s, m, |q, o, g, _| Ok(is_barricaded(q, o, g)))?
            {
                return self.destroy_door(at, o, &door);
            }
            set_door(s, m, |d| d.locked = false)?;
        }
        if self.next(100)? >= 85 && o.window {
            self.smash_window(at, o)?;
        }
        // an empty container is not marked as explored: it gets its loot after the story
        if self.not_filled(at) {
            return Ok(());
        }
        self.rob(at, o)
    }
    /// smashWindow(true, false): without its noise
    pub(super) fn smash_window(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let window = self.held(at, o)?;
        change(self.h.cx.s, map_object(&window)?, |o| {
            if let ObjectKind::IsoWindow(w) = &mut o.kind {
                if !w.smashed {
                    w.smashed = true;
                    o.sprite = w.smashed_sprite;
                }
            }
            Ok(())
        })
    }
    /// Four of five things of a container are gone
    fn rob(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        match self.container(at, o)? {
            Some(c) => self.rob_container(&c),
            None => Ok(()),
        }
    }
    pub(super) fn rob_container(&mut self, c: &Rc<dyn Userdata>) -> Result<(), Fail> {
        for item in self.items_of(c)? {
            if self.next(100)? < 80 {
                method(self.h.cx, c, "Remove", &[Object::Userdata(item)])?;
            }
        }
        Ok(())
    }
    /// zombie.iso.objects.IsoDoor.destroy
    pub(super) fn destroy_door(
        &mut self,
        at: At,
        o: &Seen,
        door: &Rc<dyn Userdata>,
    ) -> Result<(), Fail> {
        if !o.garage_door {
            let l = look(self.h.cx, map_object(door)?)?;
            let of = |m: &str| l.properties.get(m).filter(|v| !v.is_empty());
            let materials: Vec<_> = ["Material", "Material2", "Material3"]
                .into_iter()
                .filter_map(of)
                .collect();
            let floor = |run: &mut Self, item: &str| run.try_spawn(item, at, [0.0; 3]);
            if materials.is_empty() {
                for _ in 0..self.next(2)? + 1 {
                    floor(self, "Base.Plank")?;
                }
            }
            // IsoObject.addItemsFromProperties
            let made_of = |m: &str| materials.iter().any(|v| *v == m);
            if made_of("Wood") {
                drop_near(self.h.cx, at, "Base.UnusableWood")?;
                if self.chance(5)? {
                    drop_near(self.h.cx, at, "Base.UnusableWood")?;
                }
            }
            for (material, chance, item) in [
                ("MetalBars", 2, "Base.MetalBar"),
                ("MetalPlates", 2, "Base.SheetMetal"),
                ("MetalPipe", 2, "Base.MetalPipe"),
                ("MetalWire", 3, "Base.Wire"),
                ("Nails", 2, "Base.Nails"),
                ("Screws", 2, "Base.Screws"),
            ] {
                if made_of(material) && self.chance(chance)? {
                    drop_near(self.h.cx, at, item)?;
                }
            }
            if let Some(knob) = self.h.cx.create_item("Base.Doorknob")? {
                let key = method(self.h.cx, door, "checkKeyId", &[])?;
                method(self.h.cx, &knob, "setKeyId", &[key])?;
                self.put(knob, at, [0.0; 3])?;
            }
            for _ in 0..self.next(3)? {
                floor(self, "Base.Hinge")?;
            }
            let curtain = method(self.h.cx, door, "HasCurtains", &[])?;
            if matches!(curtain, Object::Userdata(_)) {
                floor(self, "Base.Sheet")?;
            }
        }
        remove(self.h.cx, at, door)
    }

    /// spawnCarOnNearestNav(carName, def, distribution)
    pub(super) fn car_on_nearest_nav(
        &mut self,
        script: &str,
        distribution: Option<&'static str>,
    ) -> Result<Option<Rc<VehicleObject>>, Fail> {
        let [x1, y1, x2, y2] = self.b.bounds;
        let (cx, cy) = ((x1 + x2) / 2, (y1 + y2) / 2);
        for (i, (dx, dy)) in [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().enumerate() {
            let along = (0..20).map(|n| (cx + dx * n, cy + dy * n, 0));
            let free = |at: &At| {
                self.h.has_square(*at)
                    && self.h.cx.zone_type(at.0, at.1, 0).as_deref() == Some("Nav")
                    && !self.h.has_vehicle(*at)
                    && self.h.is_free_square(*at, false)
            };
            let Some(at) = along.into_iter().find(free) else {
                continue;
            };
            // the south, and the north with a distribution, have the vehicle of a story
            if i != 2 && !(i == 3 && distribution.is_some()) {
                return self.h.spawn_car(script, at, i == 3).map(Some);
            }
            let direction = self.h.cx.rand(|r| {
                let dir = D::get_random(r);
                turned(dir, 0.5, r)
            })?;
            return self.h.add_vehicle(VehicleAsk {
                at: [at.0 as f32, at.1 as f32, at.2 as f32],
                direction,
                zone_name: None,
                script_name: Some(script),
                specific_container: distribution,
                crashed: i == 3,
                flipped: false,
            });
        }
        Ok(None)
    }
}

pub(super) fn number(v: i32) -> Object {
    Object::Number(f64::from(v))
}
