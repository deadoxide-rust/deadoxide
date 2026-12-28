//! What the zone stories (camps, parties, dumps...) put in their zone: `randomizeZoneStory` of every class of
//! zombie.randomizedWorld.randomizedZoneStory, with the helpers of RandomizedZoneStoryBase and RandomizedWorldBase they
//! use. The things themselves are made by the `ZoneStoryHost`.
//!
//! Where the original stops with a NullPointerException (a square of the zone that is not there) the story stops too.
use super::story::{JavaValue, RandomizedStory};
use super::vehicle_story_bodies::{
    blood_splat, clutter_item, zombie_on_square, zombies_on_vehicle, AnimalState, Clutter,
    ItemChange, StoryCorpse, StoryHost, VehicleAsk,
};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::iso::zones::zone::Zone;

type At = (i32, i32, i32);

/// The class of an object a story puts on a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryObject {
    /// `IsoObject.getNew(square, sprite, null, false)`
    Plain,
    Fireplace,
    Radio,
    /// In `getObjects()` only, without what AddTileObject does besides
    Barbecue,
}

/// What a story does with an item it made, before it is put down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemEdit {
    /// RZSMurderScene: a weapon full of blood in any condition, a drainable with uses left at random
    Murder,
    /// `if (item instanceof HandWeapon)`: setBloodLevel(1), randomizeGeneralCondition
    BloodyWeapon,
    /// `setCurrentUses(getMaxUses() / 2)`
    HalfUsed,
}

/// How an item goes to the ground: ItemSpawner.spawnItem fills a bag once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PutDown {
    /// ItemPickerJava.rollContainerItem once more
    pub again: bool,
    /// An item added to the bag at the end
    pub then: Option<&'static str>,
}

/// What a story changes on a zombie it made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoryPerson {
    /// `getHumanVisual().setSkinTextureIndex`
    pub skin: Option<i32>,
    /// `getDescriptor()`: setForename, setSurname
    pub name: Option<(&'static str, &'static str)>,
    /// addRandomVisualDamages
    pub damaged: bool,
    /// LuaManager.GlobalObject.addZombiesInOutfit: `lunger = true` and `setHealth`
    pub health: Option<f32>,
    /// The people of RBKateAndBaldspot
    pub look: Option<&'static StoryLook>,
}

/// The hair, the colours of the clothes and the wounds a story gives a zombie of its own.
#[derive(Debug, PartialEq)]
pub struct StoryLook {
    /// setHairModel, setHairColor
    pub hair: &'static str,
    pub hair_color: [f32; 3],
    /// setBeardModel
    pub beard: Option<&'static str>,
    /// `itemVisual.setTint` of the garment with this clothing item's name
    pub tints: &'static [(&'static str, [f32; 3])],
    /// addBlood(LowerLeg_L, true, true, true) twice, then UpperLeg_L
    pub bloody_leg: bool,
    /// setCrawler(true), setCanWalk(false), setCrawlerType(1)
    pub crawler: bool,
}

/// The name of an item a zombie carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemName {
    /// nameAfterDescriptor
    Person(&'static str, &'static str),
    /// `setName(Translator.getText(key))`
    Text(&'static str),
}

/// The world a zone story makes its things in.
pub trait ZoneStoryHost: StoryHost {
    type Item;

    /// `square.isFree(people)`
    fn is_free_square(&self, at: At, people: bool) -> bool;
    /// `square.getObjects().size()`
    fn object_count(&self, at: At) -> usize;
    /// `!square.HasStairs() && square.hasFloor()`
    fn floor_without_stairs(&self, at: At) -> bool;
    /// The sprite name of `square.getFloor()`; `None` without a floor
    fn floor(&self, at: At) -> Option<String>;
    /// The square loses its blood, its objects but the floor (`vegetation`: only the plants and the trees, and the special
    /// objects) and its corpses
    fn clean_square(&mut self, at: At, vegetation: bool) -> Result<(), Self::Error>;
    /// `getFloor()`: setAttachedAnimSprite(null), setOverlaySprite(null), setSpriteFromName(sprite)
    fn set_floor(&mut self, at: At, sprite: &str) -> Result<(), Self::Error>;
    /// `getFloor()`: setOverlaySprite(sprite), and once more among its attached sprites
    fn overlay_floor(&mut self, at: At, sprite: &str) -> Result<(), Self::Error>;
    /// AddTileObject; `callbacks`: MapObjects.newGridSquare and loadGridSquare after it
    fn put_object(
        &mut self,
        at: At,
        object: StoryObject,
        sprite: &str,
        callbacks: bool,
    ) -> Result<(), Self::Error>;
    /// An IsoBarbecue with the components of an entity script, AddSpecialObject
    fn put_entity(&mut self, at: At, script: &str, sprite: &str) -> Result<(), Self::Error>;

    /// InventoryItemFactory.CreateItem
    fn make_item(&mut self, item: &str) -> Result<Option<Self::Item>, Self::Error>;
    /// `container.getItemContainer().AddItem(item)`
    fn fill(&mut self, container: &Self::Item, item: &str) -> Result<(), Self::Error>;
    /// Whether the change was for this kind of item
    fn edit(&mut self, item: &Self::Item, edit: ItemEdit) -> Result<bool, Self::Error>;
    fn put_down(
        &mut self,
        item: Self::Item,
        at: At,
        offset: [f32; 2],
        how: PutDown,
    ) -> Result<(), Self::Error>;

    fn person(&mut self, zombie: usize, p: StoryPerson);
    /// `addItemToSpawnAtDeath`
    fn give_item(&mut self, zombie: usize, item: &str, name: ItemName) -> Result<(), Self::Error>;
    /// The zombie eats the last corpse the story made, from its east side
    fn eats_last_corpse(&mut self, zombie: usize);

    /// `getPassengerDoor(0).getDoor().setLocked(false)`
    fn unlock_first_door(&mut self, v: &Self::Vehicle);
    fn add_key_to_glove_box(&mut self, v: &Self::Vehicle) -> Result<(), Self::Error>;
    fn set_hotwired(&mut self, v: &Self::Vehicle);
    fn set_alarmed(&mut self, v: &Self::Vehicle, alarmed: bool);
}

/// RZSBurntWreck.getForestClutter
const BURNT_WRECK_FOREST: [&str; 3] = ["Base.BeerCanEmpty", "Base.BeerEmpty", "Base.SmashedBottle"];
/// RZSFishingTrip.getFishes
const FISHING_TRIP_FISHES: [&str; 12] = [
    "Base.BlueCatfish",
    "Base.ChannelCatfish",
    "Base.FlatheadCatfish",
    "Base.LargemouthBass",
    "Base.SmallmouthBass",
    "Base.WhiteBass",
    "Base.StripedBass",
    "Base.SpottedBass",
    "Base.YellowPerch",
    "Base.WhiteCrappie",
    "Base.BlackCrappie",
    "Base.BaitFish",
];
/// RZSFishingTrip.getFishingTools
const FISHING_TRIP_TOOLS: [&str; 19] = [
    "Base.Bobber",
    "Base.Bobber",
    "Base.JigLure",
    "Base.JigLure",
    "Base.MinnowLure",
    "Base.MinnowLure",
    "Base.FishingHook",
    "Base.FishingHook",
    "Base.FishingHookBox",
    "Base.FishingLine",
    "Base.FishingLine",
    "Base.PremiumFishingLine",
    "Base.FishingNet",
    "Base.FishingNet",
    "Base.Worm",
    "Base.Worm",
    "Base.Worm",
    "Base.Worm",
    "Base.Worm",
];
/// RZSForestCamp.getForestClutter
const FOREST_CAMP_FOREST: [&str; 23] = [
    "Base.Crisps",
    "Base.Crisps2",
    "Base.Crisps3",
    "Base.Crisps4",
    "Base.Pop",
    "Base.Pop2",
    "Base.WaterBottle",
    "Base.CannedSardines",
    "Base.CannedChili",
    "Base.CannedBolognese",
    "Base.CannedCornedBeef",
    "Base.TinnedSoup",
    "Base.TinnedBeans",
    "Base.TunaTin",
    "Base.Whiskey",
    "Base.BeerBottle",
    "Base.BeerCan",
    "Base.BeerCan",
    "Base.Lantern_Propane",
    "Base.Bag_PicnicBasket",
    "Base.GuitarAcoustic",
    "Base.HandAxe",
    "Base.FirewoodBundle",
];
/// RZSForestCamp.getCoolerClutter
const FOREST_CAMP_COOLER: [&str; 14] = [
    "Base.Pop",
    "Base.Pop2",
    "Base.BeefJerky",
    "Base.Ham",
    "Base.WaterBottle",
    "Base.BeerCan",
    "Base.BeerCan",
    "Base.BeerCan",
    "Base.BeerCan",
    "Base.Smore",
    "Base.WineBox",
    "Base.Marshmallows",
    "Base.HotdogPack",
    "Base.BunsHotdog",
];
/// RZSForestCamp.getFireClutter
const FOREST_CAMP_FIRE: [&str; 5] = [
    "Base.WaterPotRice",
    "Base.Pot",
    "Base.WaterSaucepanRice",
    "Base.WaterSaucepanPasta",
    "Base.PotOfStew",
];
/// RZSHermitCamp.getForestClutter, with both instruments
const HERMIT_CAMP_FOREST: [&str; 18] = [
    "Base.TinCanEmpty",
    "Base.TreeBranch2",
    "Base.Log",
    "Base.Twigs",
    "Base.DoubleBarrelShotgun",
    "Base.WhiskeyEmpty",
    "Base.Hat_Raccoon",
    "Base.DeadRabbit",
    "Base.DeadSquirrel",
    "Base.KnifePocket",
    "Base.BucketWaterFull",
    "Base.CraftedFishingRodTwineLine",
    "Base.Lantern_Hurricane",
    "Base.MetalCup",
    "Base.Broom_Twig",
    "Base.Violin",
    "Base.Banjo",
    "Base.FirewoodBundle",
];
/// RZSHermitCamp.getBagClutter
const HERMIT_CAMP_BAG: [&str; 20] = [
    "Base.Matches",
    "Base.Matchbox",
    "Base.TinnedBeans",
    "Base.Dogfood",
    "Base.Acorn",
    "Base.Dandelions",
    "Base.Nettles",
    "Base.Thistle",
    "Base.Rosehips",
    "Base.TinOpener",
    "Base.Twigs",
    "Base.Whiskey",
    "Base.DeadRabbit",
    "Base.DeadSquirrel",
    "Base.KnifePocket",
    "Base.CigaretteRolled",
    "Base.CigaretteRollingPapers",
    "Base.TobaccoLoose",
    "Base.HerbalistMag",
    "Base.Twine",
];
/// RZSHermitCamp.getFireClutter
const HERMIT_CAMP_FIRE: [&str; 8] = [
    "Base.WaterPot",
    "Base.PotForged",
    "Base.PotOfStew",
    "Base.OpenBeans",
    "Base.DogfoodOpen",
    "Base.PanForged",
    "Base.PotForged",
    "Base.PanForged",
];
/// RZSHillbillyHoedown.getBagClutter
const HILLBILLY_HOEDOWN_BAG: [&str; 6] = [
    "Base.Whiskey",
    "Base.BeerCan",
    "Base.BeerBottle",
    "Base.CigaretteSingle",
    "Base.Matches",
    "Base.ChickenFried",
];
/// RZSHunterCamp.getForestClutter
const HUNTER_CAMP_FOREST: [&str; 16] = [
    "Base.VarmintRifle",
    "Base.556Box",
    "Base.HuntingRifle",
    "Base.308Box",
    "Base.Shotgun",
    "Base.ShotgunShellsBox",
    "Base.DoubleBarrelShotgun",
    "Base.AssaultRifle",
    "Base.556Box",
    "Base.Lantern_Propane",
    "Base.Bag_RifleCaseCloth",
    "Base.Bag_RifleCaseCloth2",
    "Base.Bag_ShotgunCaseCloth",
    "Base.RifleCase4",
    "Base.Bag_AmmoBox_Hunting",
    "Base.HandAxe",
];
/// RZSRockerParty.getForestClutter
const ROCKER_PARTY_FOREST: [&str; 13] = [
    "Base.Whiskey",
    "Base.BeerBottle",
    "Base.BeerCan",
    "Base.HottieZ",
    "Base.WhiskeyEmpty",
    "Base.BeerCanEmpty",
    "Base.BeerEmpty",
    "Base.PlasticCup",
    "Base.SmashedBottle",
    "Base.CigaretteSingle",
    "Base.GuitarAcoustic",
    "Base.Cooler_Beer",
    "Base.CanPipe",
];
/// RZSRockerParty.getBagClutter
const ROCKER_PARTY_BAG: [&str; 6] = [
    "Base.Whiskey",
    "Base.BeerCan",
    "Base.BeerBottle",
    "Base.CigaretteSingle",
    "Base.LighterDisposable",
    "Base.CigaretteRollingPapers",
];
/// RZSRockerParty.getFireClutter
const ROCKER_PARTY_FIRE: [&str; 3] = ["Base.BeerCanEmpty", "Base.BeerEmpty", "Base.SmashedBottle"];
/// RZSSadCamp.getOutfits
const SAD_CAMP_OUTFITS: [&str; 8] = [
    "Evacuee",
    "Retiree",
    "Student",
    "Generic01",
    "Generic02",
    "Generic03",
    "Generic04",
    "Generic05",
];
/// RZSTrapperCamp.getTrapList
const TRAPPER_CAMP_TRAPS: [&str; 7] = [
    "constructedobjects_01_3",
    "constructedobjects_01_4",
    "constructedobjects_01_7",
    "constructedobjects_01_8",
    "constructedobjects_01_11",
    "constructedobjects_01_13",
    "constructedobjects_01_16",
];
/// RZSVanCamp.getBriefcaseClutter
const VAN_CAMP_BRIEFCASE: [&str; 24] = [
    "Base.HottieZ",
    "Base.Socks_Ankle_Black",
    "Base.Boxers_White",
    "Base.Whiskey",
    "Base.BeerCan",
    "Base.BeerBottle",
    "Base.BeefJerky",
    "Base.TVDinner",
    "Base.BeefJerky",
    "Base.Hotdog",
    "Base.Burger",
    "Base.BaloneySlice",
    "Base.Mustard",
    "Base.Coffee2",
    "Base.Suit_Jacket",
    "Base.Suit_JacketTINT",
    "Base.Trousers_Suit",
    "Base.Tie_Full",
    "Base.ToiletPaper",
    "Base.Shirt_FormalWhite_ShortSleeve",
    "Base.Shirt_FormalWhite",
    "Base.Paperwork",
    "Base.Paperback_SelfHelp",
    "Base.PokerChips",
];

/// RZSAttachedAnimal.getBreeds with breedFemale and breedMale; the farm of the escaped ones has two more, first.
const BREEDS: [(&str, &str, &str); 10] = [
    ("rhodeisland", "hen", "cockerel"),
    ("leghorn", "hen", "cockerel"),
    ("angus", "cow", "bull"),
    ("simmental", "cow", "bull"),
    ("holstein", "cow", "bull"),
    ("landrace", "sow", "boar"),
    ("largeblack", "sow", "boar"),
    ("suffolk", "ewe", "ram"),
    ("rambouillet", "ewe", "ram"),
    ("friesian", "ewe", "ram"),
];

/// IsoGridSquare.hasSand and hasDirt of a floor's sprite
fn is_sand_or_dirt(name: &str) -> bool {
    if !name.contains("blends_natural_01") && !name.contains("floors_exterior_natural_01") {
        return false;
    }
    matches!(
        name,
        "blends_natural_01_0"
            | "blends_natural_01_5"
            | "blends_natural_01_6"
            | "blends_natural_01_7"
            | "blends_natural_01_64"
            | "blends_natural_01_69"
            | "blends_natural_01_70"
            | "blends_natural_01_71"
            | "blends_natural_01_80"
            | "blends_natural_01_85"
            | "blends_natural_01_86"
            | "blends_natural_01_87"
    )
}

fn step((x, y, z): At, d: D) -> At {
    (x + d.dx(), y + d.dy(), z)
}

struct Run<'a, H: ZoneStoryHost> {
    h: &'a mut H,
    zone: &'a Zone,
    /// `minZoneWidth / 2`, `minZoneHeight / 2`
    half: (i32, i32),
    /// rvsVehicleKeyAddedToZombie
    key_given: bool,
}

/// zombie.randomizedWorld.randomizedZoneStory.*.randomizeZoneStory(Zone)
pub fn randomize_zone_story<H: ZoneStoryHost>(
    story: &mut RandomizedStory,
    host: &mut H,
    zone: &Zone,
) -> Result<(), H::Error> {
    let class = story.class_name().to_string();
    let half = story
        .zone()
        .map_or((0, 0), |z| (z.min_zone_width / 2, z.min_zone_height / 2));
    let mut run = Run {
        h: host,
        zone,
        half,
        key_given: story.base.rvs_vehicle_key_added_to_zombie,
    };
    let r = run.story(&class, story);
    story.base.rvs_vehicle_key_added_to_zombie = run.key_given;
    r
}

impl<H: ZoneStoryHost> Run<'_, H> {
    fn next(&mut self, n: i32) -> Result<i32, H::Error> {
        self.h.rand(|r| r.next(n))
    }
    fn range(&mut self, a: i32, b: i32) -> Result<i32, H::Error> {
        self.h.rand(|r| r.next_range(a, b))
    }
    fn chance(&mut self, n: i32) -> Result<bool, H::Error> {
        self.h.rand(|r| r.next_bool(n))
    }
    fn pick<'l>(&mut self, list: &[&'l str]) -> Result<&'l str, H::Error> {
        let i = self.next(list.len() as i32)?;
        Ok(list[i as usize])
    }
    fn clutter(&mut self, list: Clutter) -> Result<Option<String>, H::Error> {
        clutter_item(self.h, list)
    }

    /// getSq
    fn sq(&self, x: i32, y: i32) -> Option<At> {
        self.there((x, y, self.zone.z))
    }
    fn there(&self, at: At) -> Option<At> {
        self.h.has_square(at).then_some(at)
    }
    fn mid(&self) -> Option<At> {
        self.sq(
            self.zone.picked_x_for_zone_story,
            self.zone.picked_y_for_zone_story,
        )
    }
    /// getRandomFreeSquare, getRandomExtraFreeSquare (`extra`: less than two objects) and their Unoccupied ones
    fn free(&mut self, people: bool, extra: bool) -> Result<Option<At>, H::Error> {
        let (x, y) = (
            self.zone.picked_x_for_zone_story,
            self.zone.picked_y_for_zone_story,
        );
        for _ in 0..1000 {
            let x = self.range(x - self.half.0, x + self.half.0)?;
            let y = self.range(y - self.half.1, y + self.half.1)?;
            if let Some(at) = self.sq(x, y) {
                if self.h.is_free_square(at, people)
                    && (!extra || self.h.object_count(at) < 2)
                    && !self.h.has_vehicle(at)
                {
                    return Ok(Some(at));
                }
            }
        }
        Ok(None)
    }
    fn extra_free(&mut self) -> Result<Option<At>, H::Error> {
        self.free(false, true)
    }
    fn unoccupied(&mut self) -> Result<Option<At>, H::Error> {
        self.free(true, true)
    }
    /// getRandomFreeSquareFullZone
    fn free_in_zone(&mut self) -> Result<Option<At>, H::Error> {
        let z = self.zone;
        for _ in 0..1000 {
            let x = self.range(z.x, z.x + z.w)?;
            let y = self.range(z.y, z.y + z.h)?;
            if let Some(at) = self.sq(x, y) {
                if self.h.is_free_square(at, false) {
                    return Ok(Some(at));
                }
            }
        }
        Ok(None)
    }
    /// `square.getAdjacentSquare(IsoDirections.getRandom())`
    fn beside(&mut self, at: At) -> Result<Option<At>, H::Error> {
        let d = self.h.rand(D::get_random)?;
        Ok(self.there(step(at, d)))
    }
    /// IsoGridSquare.getRandomAdjacent
    fn random_adjacent(&mut self, at: At) -> Result<Option<At>, H::Error> {
        let near: Vec<At> = (0..8)
            .filter_map(|i| self.there(step(at, D::from_index(i))))
            .filter(|q| {
                self.h.is_free_square(*q, false)
                    && self.h.object_count(*q) < 2
                    && self.h.floor_without_stairs(*q)
            })
            .collect();
        if near.is_empty() {
            return Ok(None);
        }
        let i = self.next(near.len() as i32)?;
        Ok(Some(near[i as usize]))
    }
    /// IsoGridSquare.isAdjacentTo
    fn adjacent(a: At, b: Option<At>) -> bool {
        b.is_some_and(|b| a.2 == b.2 && (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1)
    }

    /// cleanAreaForStory
    fn clean_area(&mut self) -> Result<(), H::Error> {
        let (px, py) = (
            self.zone.picked_x_for_zone_story,
            self.zone.picked_y_for_zone_story,
        );
        for x in px - self.half.0 - 1..px + self.half.0 + 1 {
            for y in py - self.half.1 - 1..py + self.half.1 + 1 {
                if let Some(at) = self.sq(x, y) {
                    self.h.clean_square(at, true)?;
                }
            }
        }
        Ok(())
    }
    /// cleanSquareForStory
    fn clean(&mut self, at: Option<At>) -> Result<(), H::Error> {
        match at {
            Some(at) => self.h.clean_square(at, false),
            None => Ok(()),
        }
    }
    /// cleanSquareAndNeighbors
    fn clean_around(&mut self, at: At) -> Result<(), H::Error> {
        self.clean(Some(at))?;
        for d in [D::S, D::SE, D::E, D::NE, D::N, D::NW, D::W, D::SW] {
            self.clean(self.there(step(at, d)))?;
        }
        Ok(())
    }
    /// zombie.iso.IsoGridSquare.dirtStamp
    fn dirt_stamp(&mut self, at: At) -> Result<(), H::Error> {
        if self.h.floor(at).is_none_or(|n| is_sand_or_dirt(&n)) {
            return Ok(());
        }
        let mut tile = "blends_natural_01_64".to_string();
        if !self.chance(4)? {
            tile = format!("blends_natural_01_{}", 69 + self.next(3)?);
        }
        self.h.set_floor(at, &tile)?;
        for (d, one, other) in [
            (D::N, 75, 79),
            (D::S, 72, 76),
            (D::E, 73, 77),
            (D::W, 74, 78),
        ] {
            let Some(near) = self.there(step(at, d)) else {
                continue;
            };
            if self.h.floor(near).is_none_or(|n| is_sand_or_dirt(&n)) {
                continue;
            }
            self.clean(Some(near))?;
            let n = if self.chance(4)? { one } else { other };
            self.h
                .overlay_floor(near, &format!("blends_natural_01_{n}"))?;
        }
        Ok(())
    }
    fn dirt_bomb(&mut self, at: At) -> Result<(), H::Error> {
        self.clean_around(at)?;
        self.dirt_stamp(at)
    }

    /// addTileObject(square, object, dirt)
    fn object(
        &mut self,
        at: Option<At>,
        object: StoryObject,
        sprite: &str,
        dirt: bool,
    ) -> Result<(), H::Error> {
        let Some(at) = at else { return Ok(()) };
        self.clean(Some(at))?;
        if dirt {
            self.dirt_stamp(at)?;
        }
        self.h.put_object(at, object, sprite, true)
    }
    /// addTileObject(square, spriteName, dirt)
    fn tile(&mut self, at: Option<At>, sprite: &str, dirt: bool) -> Result<(), H::Error> {
        self.object(at, StoryObject::Plain, sprite, dirt)
    }
    fn tile_at(&mut self, x: i32, y: i32, sprite: &str, dirt: bool) -> Result<(), H::Error> {
        self.tile(self.sq(x, y), sprite, dirt)
    }

    fn sleeping_bag_or_tent_ns(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        if self.chance(2)? {
            self.tent_ns(x, y)
        } else {
            self.sleeping_bag_ns(x, y + 1)
        }
    }
    fn sleeping_bag_or_tent_we(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        if self.chance(2)? {
            self.tent_we(x, y)
        } else {
            self.sleeping_bag_we(x + 1, y)
        }
    }
    /// addRandomTentNorthSouth
    fn tent_ns(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        if self.chance(5)? {
            self.tile_at(x, y - 2, "camping_01_1", false)?;
            return self.tile_at(x, y - 1, "camping_01_0", false);
        }
        let first = self.next(4)? * 32;
        for i in 0..8 {
            let at = (x - 1 + i / 4, y - i % 4);
            self.tile_at(at.0, at.1, &format!("camping_04_{}", first + i), false)?;
        }
        Ok(())
    }
    /// addRandomTentWestEast
    fn tent_we(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        if self.chance(5)? {
            self.tile_at(x - 2, y, "camping_01_2", false)?;
            return self.tile_at(x - 1, y, "camping_01_3", false);
        }
        let first = self.next(4)? * 32 + 16;
        for i in 0..8 {
            let at = (x - 3 + i % 4, y - 1 + i / 4);
            self.tile_at(at.0, at.1, &format!("camping_04_{}", first + i), false)?;
        }
        Ok(())
    }
    fn shelter_or_tent_ns(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        if self.chance(2)? {
            self.sleeping_bag_or_tent_ns(x, y)
        } else {
            self.shelter_we(x, y)
        }
    }
    fn shelter_or_tent_we(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        if self.chance(2)? {
            self.sleeping_bag_or_tent_we(x, y)
        } else {
            self.shelter_ns(x, y)
        }
    }
    fn sleeping_bag_ns(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        let mut i = self.next(10)? * 8 + 3;
        if self.chance(2)? {
            i += 4;
        }
        self.tile_at(x, y - 1, &format!("camping_02_{i}"), false)?;
        self.tile_at(x, y, &format!("camping_02_{}", i - 1), false)
    }
    fn sleeping_bag_we(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        let mut i = self.next(10)? * 8;
        if self.chance(2)? {
            i += 4;
        }
        self.tile_at(x - 1, y, &format!("camping_02_{i}"), false)?;
        self.tile_at(x, y, &format!("camping_02_{}", i + 1), false)
    }
    /// addShelterNorthSouth
    fn shelter_ns(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        let (dx, dy, first, second) = match self.next(3)? {
            0 => (0, -1, 5, 4),
            1 => (0, -1, 13, 12),
            _ => (-1, 0, 26, 27),
        };
        self.tile_at(x + dx, y + dy, &format!("camping_03_{first}"), true)?;
        self.tile_at(x, y, &format!("camping_03_{second}"), true)
    }
    /// addShelterWestEast
    fn shelter_we(&mut self, x: i32, y: i32) -> Result<(), H::Error> {
        let (dx, dy, first, second) = match self.next(3)? {
            0 => (-1, 0, 2, 3),
            1 => (-1, 0, 14, 15),
            _ => (0, -1, 25, 24),
        };
        self.tile_at(x + dx, y + dy, &format!("camping_03_{first}"), true)?;
        self.tile_at(x, y, &format!("camping_03_{second}"), true)
    }

    /// addCampfire
    fn campfire(&mut self, at: At) -> Result<(), H::Error> {
        self.dirt_stamp(at)?;
        self.tile(Some(at), "camping_01_6", true)
    }
    /// addSimpleCookingPit, addCookingPit
    fn cooking_pit(&mut self, at: At, simple: bool) -> Result<(), H::Error> {
        self.dirt_stamp(at)?;
        let sprite = if simple {
            "camping_03_16"
        } else {
            "camping_03_19"
        };
        self.object(Some(at), StoryObject::Fireplace, sprite, true)
    }
    /// addSimpleFire
    fn simple_fire(&mut self, at: At) -> Result<(), H::Error> {
        if self.next(2)? == 0 {
            self.campfire(at)
        } else {
            self.cooking_pit(at, true)
        }
    }
    /// addRandomFirepit: whether it is the big one
    fn random_firepit(&mut self, at: At) -> Result<bool, H::Error> {
        let roll = self.next(3)?;
        match roll {
            0 => self.campfire(at)?,
            _ => self.cooking_pit(at, roll == 1)?,
        }
        Ok(roll == 2)
    }
    /// addCampfireOrPit
    fn campfire_or_pit(&mut self, at: At) -> Result<(), H::Error> {
        if self.next(2)? == 0 {
            self.campfire(at)
        } else {
            self.cooking_pit(at, false)
        }
    }

    /// addItemOnGround(square, type)
    fn item(&mut self, at: Option<At>, item: &str) -> Result<(), H::Error> {
        let Some(at) = at else { return Ok(()) };
        let offset = self
            .h
            .rand(|r| [r.next_float(0.2, 0.8), r.next_float(0.2, 0.8)])?;
        self.h
            .spawn_item(item, at, Some(offset), ItemChange::Nothing)
    }
    fn clutter_on(&mut self, at: Option<At>, list: Clutter) -> Result<(), H::Error> {
        match self.clutter(list)? {
            Some(item) => self.item(at, &item),
            None => Ok(()),
        }
    }
    /// addItemOnGround(square, item)
    fn made_item(
        &mut self,
        at: Option<At>,
        item: Option<H::Item>,
        how: PutDown,
    ) -> Result<(), H::Error> {
        let (Some(at), Some(item)) = (at, item) else {
            return Ok(());
        };
        let offset = self
            .h
            .rand(|r| [r.next_float(0.2, 0.8), r.next_float(0.2, 0.8)])?;
        self.h.put_down(item, at, offset, how)
    }
    /// A container with `Rand.Next(from, to)` items of a list
    fn filled(
        &mut self,
        container: &str,
        (from, to): (i32, i32),
        list: &[&str],
    ) -> Result<Option<H::Item>, H::Error> {
        let made = self.h.make_item(container)?;
        for _ in 0..self.range(from, to)? {
            let item = self.pick(list)?;
            if let Some(c) = &made {
                self.h.fill(c, item)?;
            }
        }
        Ok(made)
    }
    /// `Rand.Next(from, to)` times an item of a list, each on a square of its own
    fn scatter(
        &mut self,
        (from, to): (i32, i32),
        extra: bool,
        list: &[&str],
    ) -> Result<(), H::Error> {
        for _ in 0..self.range(from, to)? {
            let at = self.free(false, extra)?;
            let item = self.pick(list)?;
            self.item(at, item)?;
        }
        Ok(())
    }
    fn scatter_clutter(&mut self, count: i32, list: Clutter) -> Result<(), H::Error> {
        for _ in 0..count {
            let at = self.extra_free()?;
            self.clutter_on(at, list)?;
        }
        Ok(())
    }

    /// addZombiesOnSquare
    fn zombies(
        &mut self,
        count: i32,
        outfit: Option<&str>,
        female_chance: Option<i32>,
        at: Option<At>,
    ) -> Result<Vec<usize>, H::Error> {
        let mut made = Vec::new();
        if let Some(at) = at {
            for _ in 0..count {
                made.extend(zombie_on_square(self.h, at, outfit, female_chance)?);
            }
        }
        Ok(made)
    }
    /// The one zombie of a story that is someone
    fn someone(
        &mut self,
        outfit: &str,
        female_chance: i32,
        at: Option<At>,
        skin: i32,
        name: (&'static str, &'static str),
        damaged: bool,
    ) -> Result<Option<usize>, H::Error> {
        let made = self.zombies(1, Some(outfit), Some(female_chance), at)?;
        let Some(zombie) = made.first().copied() else {
            return Ok(None);
        };
        self.h.person(
            zombie,
            StoryPerson {
                skin: Some(skin),
                name: Some(name),
                damaged,
                health: None,
                look: None,
            },
        );
        Ok(Some(zombie))
    }
    /// createRandomDeadBody(square, null, blood, crawlerChance, outfit): whether there is one
    fn corpse(
        &mut self,
        at: Option<At>,
        blood: i32,
        crawler_chance: i32,
        outfit: Option<&str>,
    ) -> Result<bool, H::Error> {
        let Some((x, y, z)) = at else {
            return Ok(false);
        };
        let dir = self.h.rand(D::get_random)?;
        let [dx, dy] = self
            .h
            .rand(|r| [r.next_float(0.05, 0.95), r.next_float(0.05, 0.95)])?;
        self.lay(
            [x as f32 + dx, y as f32 + dy, z as f32],
            dir,
            (blood, crawler_chance),
            outfit,
            None,
        )
    }
    fn lay(
        &mut self,
        at: [f32; 3],
        dir: D,
        (blood, crawler_chance): (i32, i32),
        outfit: Option<&str>,
        female: Option<bool>,
    ) -> Result<bool, H::Error> {
        if self.h.zombies_disabled() {
            return Ok(false);
        }
        let (x, y) = dir.to_vector();
        self.h.add_corpse(StoryCorpse {
            at,
            direction: Vector2::new(x, y).get_direction(),
            align_to_square: true,
            blood,
            crawler_chance,
            outfit: outfit.map(str::to_string),
            female,
            skeleton: false,
            human: false,
            wound: None,
        });
        Ok(true)
    }

    /// addVehicle(zone, square, null, zoneName, scriptName, null, null, specificContainer)
    fn vehicle(
        &mut self,
        at: Option<At>,
        zone_name: Option<&str>,
        script_name: Option<&str>,
        specific_container: Option<&str>,
    ) -> Result<Option<H::Vehicle>, H::Error> {
        let Some((x, y, z)) = at else { return Ok(None) };
        let (vx, vy) = self.h.rand(D::get_random)?.to_vector();
        let mut angle = Vector2::new(vx, vy);
        angle.rotate(self.h.rand(|r| r.next_float(-0.5, 0.5))?);
        self.h.add_vehicle(VehicleAsk {
            at: [x as f32, y as f32, z as f32],
            direction: angle.get_direction(),
            zone_name,
            script_name,
            specific_container,
            crashed: false,
            flipped: false,
        })
    }
    /// One of the four corners of the zone
    fn corner(&mut self) -> Result<Option<At>, H::Error> {
        let (mut x, mut y) = (self.zone.x, self.zone.y);
        if self.next(2)? == 0 {
            x += self.zone.w;
        }
        if self.next(2)? == 0 {
            y += self.zone.h;
        }
        Ok(self.sq(x, y))
    }

    /// addSimpleFire and what the camps have before it: the square in the middle, cleaned
    fn cleaned_middle(&mut self) -> Result<Option<At>, H::Error> {
        let mid = self.mid();
        self.clean_area()?;
        if let Some(mid) = mid {
            self.clean_around(mid)?;
        }
        Ok(mid)
    }
    /// The two or three tents of RZSForestCamp, RZSHunterCamp and RZSTrapperCamp
    fn tents(&mut self, (x, y, _): At, third: bool) -> Result<(), H::Error> {
        let dx = self.range(-1, 2)?;
        let dy = self.range(-1, 2)?;
        self.tent_we(x + dx - 2, y + dy)?;
        if self.next(100)? < 70 {
            self.tent_ns(x + dx, y + dy - 2)?;
        }
        if third && self.next(100)? < 30 {
            self.tent_ns(x + dx + 3, y + dy - 2)?;
        }
        Ok(())
    }
    /// The shelter of RZSHermitCamp, RZSSurvivalistCamp and RZSOldShelter; of RZSDean without the tents
    fn shelter(&mut self, tents: bool) -> Result<(), H::Error> {
        let (x, y) = (
            self.zone.picked_x_for_zone_story,
            self.zone.picked_y_for_zone_story,
        );
        let dx = self.range(0, 1)?;
        let dy = self.range(0, 1)?;
        let we = self.chance(2)?;
        match (we, tents) {
            (true, true) => self.shelter_or_tent_we(x + dx - 2, y + dy),
            (true, false) => self.shelter_we(x + dx - 2, y + dy),
            (false, true) => self.shelter_or_tent_ns(x + dx, y + dy - 2),
            (false, false) => self.shelter_ns(x + dx, y + dy - 2),
        }
    }

    fn animal(
        &mut self,
        at: At,
        kind: &str,
        breed: &str,
        state: AnimalState,
    ) -> Result<(), H::Error> {
        self.h.add_animal(at, kind, breed, state)
    }
    /// A breed, and `breedFemale.get(breed)` or once in five the male
    fn farm_animal(&mut self, first: usize) -> Result<(&'static str, &'static str), H::Error> {
        let i = self.next((BREEDS.len() - first) as i32)?;
        let (breed, female, male) = BREEDS[first + i as usize];
        let kind = if self.next(5)? == 0 { male } else { female };
        Ok((kind, breed))
    }
    fn hog(&mut self, at: At) -> Result<(), H::Error> {
        let breed = if self.next(2)? == 0 {
            "landrace"
        } else {
            "largeblack"
        };
        let kind = if self.next(2)? == 0 { "sow" } else { "boar" };
        self.animal(at, kind, breed, AnimalState::Live)?;
        let n = self.range(7, 12)?;
        blood_splat(self.h, at, n)
    }

    fn story(&mut self, class: &str, story: &RandomizedStory) -> Result<(), H::Error> {
        let (x, y) = (
            self.zone.picked_x_for_zone_story,
            self.zone.picked_y_for_zone_story,
        );
        let zone = self.zone;
        match class {
            "RZJackieJaye" => {
                let at = self.extra_free()?;
                let name = ("Jackie", "Jaye");
                if let Some(z) = self.someone("Jackie_Jaye", 100, at, 1, name, false)? {
                    let name = ItemName::Person(name.0, name.1);
                    self.h.give_item(z, "Base.PressID", name)?;
                }
            }
            "RZSAttachedAnimal" => {
                let (kind, breed) = self.farm_animal(2)?;
                let at = self.unoccupied()?;
                let stake = self.unoccupied()?;
                if let (Some(at), Some(stake)) = (at, stake) {
                    self.animal(at, kind, breed, AnimalState::Tied((stake.0, stake.1)))?;
                    self.tile(Some(stake), "location_community_cemetary_01_31", false)?;
                }
            }
            "RZSBBQParty" => {
                let Some(mid) = self.mid() else { return Ok(()) };
                if self.chance(2)? {
                    self.h.put_object(
                        mid,
                        StoryObject::Barbecue,
                        "appliances_cooking_01_35",
                        false,
                    )?;
                } else {
                    self.clean_around(mid)?;
                    self.cooking_pit(mid, false)?;
                }
                for _ in 0..self.range(1, 4)? {
                    let at = self.extra_free()?;
                    let n = self.range(16, 20)?;
                    self.tile(at, &format!("furniture_seating_outdoor_01_{n}"), false)?;
                }
                let cooler = self.filled("Base.Cooler", (4, 8), &FOREST_CAMP_COOLER)?;
                let at = self.extra_free()?;
                self.made_item(at, cooler, PutDown::default())?;
                let n = self.range(3, 7)?;
                self.scatter_clutter(n, Clutter::Bbq)?;
                for _ in 0..self.range(2, 7)? {
                    let at = self.extra_free()?;
                    self.zombies(1, Some("Tourist"), None, at)?;
                }
                let at = self.extra_free()?;
                self.zombies(1, Some("Meat_Master"), None, at)?;
            }
            "RZSBaseball" => {
                const TEAMS: [&str; 3] = [
                    "BaseballPlayer_KY",
                    "BaseballPlayer_Rangers",
                    "BaseballPlayer_Z",
                ];
                let one = self.range(0, 3)?;
                let mut two = self.range(0, 3)?;
                while one == two {
                    two = self.range(0, 3)?;
                }
                for _ in 0..20 {
                    if self.chance(4)? {
                        let at = self.free(false, false)?;
                        self.item(at, "Base.BaseballBat")?;
                    }
                    if self.chance(6)? {
                        let at = self.free(false, false)?;
                        self.item(at, "Base.Baseball")?;
                    }
                }
                for _ in 0..=9 {
                    for team in [one, two] {
                        let at = self.free(false, false)?;
                        self.zombies(1, Some(TEAMS[team as usize]), Some(0), at)?;
                    }
                }
            }
            "RZSBeachParty" => self.beach_party()?,
            "RZSBurntWreck" => {
                self.clean_area()?;
                let at = self.corner()?;
                self.vehicle(at, Some("normalburnt"), None, None)?;
                if self.next(2)? == 0 {
                    self.scatter((2, 5), true, &BURNT_WRECK_FOREST)?;
                }
            }
            "RZSBuryingCamp" => self.burying_camp()?,
            "RZSCampsite" => self.campsite()?,
            "RZSCharcoalBurner" => self.charcoal_burner()?,
            "RZSDean" => {
                self.clean_area()?;
                let Some(mid) = self.mid() else { return Ok(()) };
                self.clean_around(mid)?;
                self.cooking_pit(mid, true)?;
                self.item(Some(mid), "Base.TinCanEmpty")?;
                let pot = self.pick(&["Base.PanForged", "Base.PotForged", "Base.MetalCup"])?;
                self.item(Some(mid), pot)?;
                self.shelter(false)?;
                for _ in 0..2 {
                    let at = self.free(false, false)?;
                    self.clutter_on(at, Clutter::OldShelter)?;
                }
                let at = self.extra_free()?;
                self.someone("Dean", 0, at, 1, ("Dean", "Porch"), false)?;
            }
            "RZSDuke" => {
                let at = self.extra_free()?;
                self.someone("Duke", 0, at, 4, ("Duke", "Redding"), false)?;
            }
            "RZSEscapedAnimal" => {
                let (kind, breed) = self.farm_animal(0)?;
                if let Some(at) = self.unoccupied()? {
                    self.animal(at, kind, breed, AnimalState::Escaped)?;
                }
            }
            "RZSEscapedHerd" => {
                let i = self.next(BREEDS.len() as i32)?;
                let (breed, female, male) = BREEDS[i as usize];
                let Some(at) = self.unoccupied()? else {
                    return Ok(());
                };
                self.animal(at, male, breed, AnimalState::Live)?;
                for _ in 0..self.range(1, 6)? {
                    let Some(at) = self.unoccupied()? else {
                        return Ok(());
                    };
                    self.animal(at, female, breed, AnimalState::Herd)?;
                }
            }
            "RZSFishingTrip" => {
                self.clean_area()?;
                let at = self.sq(zone.x, zone.y);
                self.vehicle(at, None, Some("Base.PickUpTruck"), Some("Fisherman"))?;
                for _ in 0..self.range(1, 3)? {
                    let at = self.extra_free()?;
                    let n = self.range(16, 20)?;
                    self.tile(at, &format!("furniture_seating_outdoor_01_{n}"), false)?;
                }
                let cooler = self.filled("Base.Cooler", (4, 10), &FISHING_TRIP_FISHES)?;
                let at = self.extra_free()?;
                self.made_item(at, cooler, PutDown::default())?;
                let tools = self.filled("Base.Tacklebox", (3, 8), &FISHING_TRIP_TOOLS)?;
                let at = self.extra_free()?;
                self.made_item(at, tools, PutDown::default())?;
                for _ in 0..self.range(2, 5)? {
                    let at = self.extra_free()?;
                    self.item(at, "FishingRod")?;
                }
                let n = self.range(2, 5)?;
                let at = self.extra_free()?;
                self.zombies(n, Some("Fisherman"), Some(0), at)?;
            }
            "RZSForestCamp" => {
                let Some(mid) = self.cleaned_middle()? else {
                    return Ok(());
                };
                self.campfire_or_pit(mid)?;
                let pot = self.pick(&FOREST_CAMP_FIRE)?;
                self.item(Some(mid), pot)?;
                self.tents(mid, true)?;
                self.tile_at(x + 2, y, "furniture_seating_outdoor_01_19", false)?;
                self.camp_things()?;
                let outfit = self.camper()?;
                let n = self.range(1, 3)?;
                let at = self.extra_free()?;
                self.zombies(n, Some(outfit), None, at)?;
            }
            "RZSForestCampEaten" => self.forest_camp_eaten()?,
            "RZSFrankHemingway" | "RZSKirstyKormick" => {
                let at = self.extra_free()?;
                let n = self.range(15, 20)?;
                self.zombies(n, None, None, at)?;
                if class == "RZSFrankHemingway" {
                    self.someone("FrankHemingway", 0, at, 1, ("Frank", "Hemingway"), true)?;
                } else {
                    let name = ("Kirsty", "Cormick");
                    let kirsty = self.someone("KirstyKormick", 100, at, 4, name, true)?;
                    if let Some(kirsty) = kirsty {
                        let name = ItemName::Person(name.0, name.1);
                        self.h.give_item(kirsty, "Base.PressID", name)?;
                    }
                }
            }
            "RZSHermitCamp" => {
                let mut clutter = HERMIT_CAMP_FOREST.to_vec();
                // getForestClutter: one of the two instruments
                let other = if self.next(2)? == 0 {
                    "Base.Banjo"
                } else {
                    "Base.Violin"
                };
                clutter.retain(|i| *i != other);
                let Some(mid) = self.cleaned_middle()? else {
                    return Ok(());
                };
                self.simple_fire(mid)?;
                let pot = self.pick(&HERMIT_CAMP_FIRE)?;
                self.item(Some(mid), pot)?;
                if self.next(10)? == 0 {
                    self.item(Some(mid), "Base.FireplacePoker")?;
                }
                self.shelter(true)?;
                self.scatter((2, 5), false, &clutter)?;
                let at = self.free(false, false)?;
                self.zombies(1, Some("Hobbo"), None, at)?;
                let bag = self.filled("Base.EmptySandbag", (2, 5), &HERMIT_CAMP_BAG)?;
                let at = self.extra_free()?;
                self.made_item(at, bag, PutDown::default())?;
            }
            "RZSHillbillyHoedown" => {
                let Some(mid) = self.cleaned_middle()? else {
                    return Ok(());
                };
                self.simple_fire(mid)?;
                for _ in 0..self.range(1, 3)? {
                    let at = self.extra_free()?;
                    self.tile(at, "location_restaurant_bar_01_26", false)?;
                }
                let n = self.range(3, 7)?;
                self.scatter_clutter(n, Clutter::Hoedown)?;
                let n = self.range(3, 5)?;
                let at = self.extra_free()?;
                self.zombies(n, Some("Farmer"), None, at)?;
                if self.next(2)? == 0 {
                    let bag = self.filled("Base.EmptySandbag", (2, 5), &HILLBILLY_HOEDOWN_BAG)?;
                    let at = self.extra_free()?;
                    self.made_item(at, bag, PutDown::default())?;
                }
                if self.next(2)? == 0 {
                    let at = self.corner()?;
                    if let Some(v) = self.vehicle(at, None, Some("Base.PickUpTruck"), None)? {
                        self.h.add_key_to_glove_box(&v)?;
                        self.h.add_key_to_world(&v)?;
                        self.h.set_alarmed(&v, false);
                    }
                }
            }
            "RZSHogWild" => {
                self.clean_area()?;
                let Some(at) = self.extra_free()? else {
                    return Ok(());
                };
                self.skeleton(at)?;
                self.hog(at)?;
                if self.next(3)? == 0 {
                    let Some(second) = self.beside(at)? else {
                        return Ok(());
                    };
                    if self.h.is_free_square(second, true) {
                        self.hog(second)?;
                    }
                    if self.next(4)? == 0 {
                        let Some(third) = self.beside(at)? else {
                            return Ok(());
                        };
                        if self.h.is_free_square(third, true) {
                            self.hog(third)?;
                        }
                    }
                }
            }
            "RZSHunterCamp" => {
                let Some(mid) = self.cleaned_middle()? else {
                    return Ok(());
                };
                self.simple_fire(mid)?;
                let script = self.pick(&[
                    "Base.OffRoad",
                    "Base.PickUpVan",
                    "Base.PickUpTruck",
                    "Base.PickUpVan_Camo",
                    "Base.PickUpTruck_Camo",
                ])?;
                // getSq(x2, y2, 0): the only one that does not take the zone's floor
                let at = self.corner()?.map(|(x, y, _)| (x, y, 0));
                if let Some(v) = self.vehicle(at, None, Some(script), Some("Hunter"))? {
                    self.h.unlock_first_door(&v);
                    self.h.add_key_to_world(&v)?;
                    self.h.set_alarmed(&v, false);
                }
                self.tents(mid, true)?;
                self.scatter((2, 5), true, &HUNTER_CAMP_FOREST)?;
                let n = self.range(2, 5)?;
                let at = self.extra_free()?;
                self.zombies(n, Some("Hunter"), Some(0), at)?;
                if self.next(2)? == 0 {
                    if let Some(at) = self.extra_free()? {
                        let (breed, female, male) = if self.next(2)? == 0 {
                            ("whitetailed", "doe", "buck")
                        } else {
                            ("meleagris", "turkeyhen", "gobblers")
                        };
                        let kind = if self.next(2)? == 0 { male } else { female };
                        self.animal(at, kind, breed, AnimalState::Dead)?;
                    }
                }
            }
            "RZSMurderScene" => self.murder_scene()?,
            "RZSMusicFest" => {
                for _ in 0..self.range(20, 50)? {
                    let i = self.range(0, 4)?;
                    let at = self.free_in_zone()?;
                    let item = [
                        "Base.BeerCan",
                        "Base.BeerBottle",
                        "Base.BeerCanEmpty",
                        "Base.BeerEmpty",
                    ][i as usize];
                    self.item(at, item)?;
                }
            }
            "RZSMusicFestStage" => {
                for _ in 0..2 {
                    let guitar = if self.chance(4)? {
                        "Base.GuitarAcoustic"
                    } else {
                        "Base.GuitarElectric"
                    };
                    self.stage_item(guitar)?;
                    if self.chance(2)? {
                        self.stage_item("Base.GuitarPick")?;
                    }
                }
                self.stage_item("Base.GuitarElectricBass")?;
                if self.chance(6)? {
                    self.stage_item("Base.Keytar")?;
                }
                for item in [
                    "Base.Speaker",
                    "Base.Speaker",
                    "Base.Drumstick",
                    "Base.Bag_ProtectiveCaseBulky_Audio",
                ] {
                    self.stage_item(item)?;
                }
                for item in [
                    "Base.GuitarElectricNeck_Broken",
                    "Base.GuitarElectricBassNeck_Broken",
                ] {
                    if self.chance(2)? {
                        self.stage_item(item)?;
                    }
                }
                for female_chance in [0, 0, 0, 0, 100] {
                    let at = self.free_in_zone()?;
                    self.zombies(1, Some("Punk"), Some(female_chance), at)?;
                }
            }
            "RZSNastyMattress" => {
                self.clean_area()?;
                let along_x = self.next(2)? == 0;
                let dx = self.range(-1, 2)?;
                let dy = self.range(-1, 2)?;
                let (first, second) = if along_x {
                    let (x, y) = (x + dx - 3, y + dy);
                    ((x - 1, y, "carpentry_02_76"), (x, y, "carpentry_02_77"))
                } else {
                    let (x, y) = (x + dx, y + dy - 3);
                    ((x, y - 1, "carpentry_02_79"), (x, y, "carpentry_02_78"))
                };
                for (x, y, sprite) in [first, second] {
                    self.tile_at(x, y, sprite, true)?;
                }
                let n = self.range(3, 7)?;
                self.scatter_clutter(n, Clutter::NastyMattress)?;
            }
            "RZSOccultActivity" => self.occult_activity()?,
            "RZSOldFirepit" => {
                self.clean_area()?;
                let Some(mid) = self.mid() else { return Ok(()) };
                self.clean_around(mid)?;
                self.random_firepit(mid)?;
                let at = self.random_adjacent(mid)?;
                if at.is_some() && self.chance(2)? {
                    self.item(at, "Base.TinCanEmpty")?;
                }
                if !self.chance(2)? {
                    let at = self.random_adjacent(mid)?;
                    if at.is_some() {
                        let pot = self.pick(&["Base.PanForged", "Base.PotForged"])?;
                        self.item(at, pot)?;
                    }
                }
            }
            "RZSOldShelter" => {
                let mid = self.mid();
                self.clean_area()?;
                let fire = self.chance(2)?;
                if fire {
                    let Some(mid) = mid else { return Ok(()) };
                    self.clean_around(mid)?;
                    self.simple_fire(mid)?;
                }
                self.shelter(true)?;
                if !self.chance(4)? {
                    if self.chance(2)? {
                        self.item(mid, "Base.TinCanEmpty")?;
                    }
                    if fire && self.chance(2)? {
                        let pot = self.pick(&["Base.PanForged", "Base.PotForged"])?;
                        self.item(mid, pot)?;
                    }
                    if !self.chance(3)? {
                        let at = self.free(false, false)?;
                        self.clutter_on(at, Clutter::OldShelter)?;
                    }
                }
            }
            "RZSOrphanedFawn" => {
                if let Some(at) = self.unoccupied()? {
                    self.clean(Some(at))?;
                    self.animal(at, "doe", "whitetailed", AnimalState::Dead)?;
                    let mut second = self.beside(at)?;
                    if second.is_some_and(|q| !self.h.is_free_square(q, true)) {
                        second = self.unoccupied()?;
                    }
                    if let Some(at) = second {
                        self.animal(at, "fawn", "whitetailed", AnimalState::Stressed)?;
                    }
                }
                if let Some(at) = self.unoccupied()? {
                    self.zombies(1, Some("Hunter"), Some(0), Some(at))?;
                    let gun = self.pick(&[
                        "Base.VarmintRifle",
                        "Base.HuntingRifle",
                        "Base.Shotgun",
                        "Base.DoubleBarrelShotgun",
                    ])?;
                    self.item(Some(at), gun)?;
                }
            }
            "RZSRangerSmith" => {
                self.clean_area()?;
                let Some(mid) = self.mid() else { return Ok(()) };
                if self.corpse(Some(mid), 100, 0, Some("Ranger"))? {
                    blood_splat(self.h, mid, 100)?;
                }
                if let Some(at) = self.beside(mid)? {
                    let bag = self.h.make_item("Base.Bag_PicnicBasket")?;
                    let again = PutDown {
                        again: true,
                        then: None,
                    };
                    self.made_item(Some(at), bag, again)?;
                }
            }
            "RZSRockerParty" => self.rocker_party()?,
            "RZSSadCamp" => self.sad_camp()?,
            "RZSSexyTime" => {
                self.clean_area()?;
                let v = self.vehicle(self.mid(), None, Some("Base.VanAmbulance"), None)?;
                if let Some(v) = &v {
                    self.h.set_alarmed(v, false);
                }
                let two_male = self.next(7)? == 0;
                let two_female = self.next(7)? == 0;
                let (one, other) = match (two_male, two_female) {
                    (true, _) => (true, true),
                    (_, true) => (false, false),
                    _ => (true, false),
                };
                for male in [one, other] {
                    self.undressed(male, v.as_ref(), story)?;
                }
            }
            "RZSSirTwiggy" => {
                let at = self.extra_free()?;
                let twiggy = self.someone("Sir_Twiggy", 0, at, 0, ("Ted", "Wigginton"), false)?;
                if let Some(twiggy) = twiggy {
                    let name = ItemName::Text("IGUI_Document_Twiggys");
                    self.h.give_item(twiggy, "Base.OfficialDocument", name)?;
                }
            }
            "RZSSurvivalistCamp" => self.survivalist_camp()?,
            "RZSTragicPicnic" => self.tragic_picnic()?,
            "RZSTrapperCamp" => {
                let Some(mid) = self.cleaned_middle()? else {
                    return Ok(());
                };
                self.simple_fire(mid)?;
                self.tents(mid, false)?;
                for _ in 0..self.range(2, 5)? {
                    let at = self.extra_free()?;
                    let trap = self.pick(&TRAPPER_CAMP_TRAPS)?;
                    self.tile(at, trap, false)?;
                }
                let n = self.range(2, 5)?;
                let at = self.extra_free()?;
                self.zombies(n, Some("Hunter"), Some(0), at)?;
            }
            "RZSVanCamp" => {
                let mid = self.mid();
                self.clean_area()?;
                let Some(mid) = mid else { return Ok(()) };
                self.campfire(mid)?;
                self.tile_at(x, y - 2, "furniture_seating_indoor_01_60", false)?;
                self.tile_at(x - 1, y + 2, "carpentry_02_76", false)?;
                self.tile_at(x, y + 2, "carpentry_02_77", false)?;
                let briefcase = self.filled("Base.Briefcase", (2, 5), &VAN_CAMP_BRIEFCASE)?;
                let at = self.extra_free()?;
                self.made_item(at, briefcase, PutDown::default())?;
                let n = self.range(2, 5)?;
                self.scatter_clutter(n, Clutter::VanCamp)?;
                let at = self.extra_free()?;
                self.zombies(1, Some("OfficeWorker"), Some(0), at)?;
                let at = self.corner()?;
                if let Some(v) = self.vehicle(at, None, Some("Base.Van"), None)? {
                    self.h.unlock_first_door(&v);
                    self.h.add_key_to_world(&v)?;
                    self.h.set_alarmed(&v, false);
                }
            }
            "RZSWasteDump" => {
                self.clean_area()?;
                for _ in 0..self.range(6, 14)? {
                    let at = self.extra_free()?;
                    if at.is_some() {
                        let sprite = self.pick(&[
                            "crafted_01_32",
                            "industry_01_22",
                            "industry_01_23",
                            "location_military_generic_01_6",
                            "location_military_generic_01_7",
                            "location_military_generic_01_14",
                            "location_military_generic_01_15",
                            "construction_01_5",
                        ])?;
                        self.tile(at, sprite, true)?;
                    }
                }
            }
            "RZSWaterPump" => {
                self.clean_area()?;
                let Some(mid) = self.mid() else { return Ok(()) };
                self.dirt_bomb(mid)?;
                let n = 4 + self.next(4)?;
                self.tile(Some(mid), &format!("camping_01_6{n}"), false)?;
                for item in ["Base.MetalCup", "Base.Bucket", "Base.BucketWood"] {
                    if self.chance(2)? {
                        self.item(Some(mid), item)?;
                        break;
                    }
                }
            }
            _ => self.h.not_ported(class),
        }
        Ok(())
    }

    fn stage_item(&mut self, item: &str) -> Result<(), H::Error> {
        let at = self.free_in_zone()?;
        self.item(at, item)
    }
    fn camper(&mut self) -> Result<&'static str, H::Error> {
        Ok(if self.chance(2)? {
            "Backpacker"
        } else {
            "Camper"
        })
    }
    /// The cooler and the things around it of RZSForestCamp and RZSForestCampEaten
    fn camp_things(&mut self) -> Result<(), H::Error> {
        let cooler = self.filled("Base.Cooler", (2, 5), &FOREST_CAMP_COOLER)?;
        let at = self.extra_free()?;
        self.made_item(at, cooler, PutDown::default())?;
        self.scatter((3, 7), true, &FOREST_CAMP_FOREST)
    }
    /// createSkeletonCorpse(square), its skin number 2, and the blood
    fn skeleton(&mut self, at: At) -> Result<(), H::Error> {
        if self.h.zombies_disabled() {
            return Ok(());
        }
        let dir = self.h.rand(D::get_random)?;
        let (x, y) = dir.to_vector();
        self.h.add_corpse(StoryCorpse {
            at: [at.0 as f32, at.1 as f32, at.2 as f32],
            direction: Vector2::new(x, y).get_direction(),
            align_to_square: true,
            blood: 0,
            crawler_chance: 0,
            outfit: None,
            female: None,
            skeleton: true,
            human: false,
            wound: None,
        });
        blood_splat(self.h, at, 20)
    }
    /// The burial's and the eaten camp's zombie over the last corpse
    fn eaten(&mut self, at: At, eater: Option<usize>) -> Result<(), H::Error> {
        blood_splat(self.h, at, 10)?;
        if let Some(z) = eater {
            self.h.eats_last_corpse(z);
        }
        Ok(())
    }

    fn beach_party(&mut self) -> Result<(), H::Error> {
        let mid = self.mid();
        if self.chance(2)? {
            let Some(mid) = mid else { return Ok(()) };
            self.clean_around(mid)?;
            if self.next(2)? == 0 {
                self.tile(Some(mid), "camping_01_6", false)?;
            } else {
                self.cooking_pit(mid, false)?;
            }
        }
        for _ in 0..self.range(1, 4)? {
            let kind = self.next(4)?;
            // the chair's two halves
            let (first, dx, dy, second) = [
                (25, 0, 1, 24),
                (26, 1, 0, 27),
                (28, 0, -1, 29),
                (31, -1, 0, 30),
            ][kind as usize];
            if let Some(at) = self.extra_free()? {
                self.tile(
                    Some(at),
                    &format!("furniture_seating_outdoor_01_{first}"),
                    false,
                )?;
                let other = self.there((at.0 + dx, at.1 + dy, at.2));
                self.tile(
                    other,
                    &format!("furniture_seating_outdoor_01_{second}"),
                    false,
                )?;
            }
        }
        for _ in 0..self.range(1, 3)? {
            let at = self.extra_free()?;
            if at.is_some() {
                let n = self.range(16, 20)?;
                self.tile(at, &format!("furniture_seating_outdoor_01_{n}"), false)?;
            }
        }
        let cooler = self.filled("Base.Cooler", (4, 8), &FOREST_CAMP_COOLER)?;
        // a square is looked for, and then another one is taken
        if self.extra_free()?.is_some() {
            let at = self.extra_free()?;
            self.made_item(at, cooler, PutDown::default())?;
        }
        for _ in 0..self.range(3, 7)? {
            if self.extra_free()?.is_some() {
                let at = self.extra_free()?;
                self.clutter_on(at, Clutter::BeachParty)?;
            }
        }
        for (outfit, from, to) in [("Swimmer", 3, 8), ("Tourist", 1, 3)] {
            for _ in 0..self.range(from, to)? {
                if self.extra_free()?.is_some() {
                    let at = self.extra_free()?;
                    self.zombies(1, Some(outfit), None, at)?;
                }
            }
        }
        Ok(())
    }

    fn burying_camp(&mut self) -> Result<(), H::Error> {
        self.clean_area()?;
        let z = self.zone;
        let horizontal = self.chance(2)?;
        let graves = self.range(3, 7)?;
        // along: the place in the row; deep: the distance from the zone's side
        let at = |along: i32, deep: i32| {
            if horizontal {
                (z.x + 1 + along, z.y + deep)
            } else {
                (z.x + deep, z.y + 1 + along)
            }
        };
        let [head, open_a, open_b, closed_a, closed_b] = if horizontal {
            [22, 35, 34, 43, 42]
        } else {
            [23, 32, 33, 40, 41]
        };
        let mut open = (0, 0);
        let tile = |run: &mut Self, (x, y): (i32, i32), n: i32| {
            run.tile_at(x, y, &format!("location_community_cemetary_01_{n}"), false)
        };
        for i in 0..graves {
            tile(self, at(i, 2), head)?;
            if i == 2 {
                tile(self, at(i, 3), open_a)?;
                tile(self, at(i, 4), open_b)?;
                open = at(i, 5);
            } else {
                tile(self, at(i, 3), closed_a)?;
                tile(self, at(i, 4), closed_b)?;
                if self.chance(2)? {
                    let n = self.range(16, 19)?;
                    let (x, y) = at(i, 6);
                    self.tile_at(x, y, &format!("vegetation_ornamental_01_{n}"), false)?;
                }
            }
        }
        self.item(self.sq(open.0 + 1, open.1 + 1), "Base.Shovel")?;
        let at = self.extra_free()?;
        if let Some(eater) = self.zombies(1, None, None, at)?.first().copied() {
            let grave = self.sq(open.0, open.1);
            let blood = self.range(7, 12)?;
            if let (true, Some(grave)) = (self.corpse(grave, blood, 0, None)?, grave) {
                self.eaten(grave, Some(eater))?;
            }
        }
        for item in ["Base.WhiskeyEmpty", "Base.WineEmpty"] {
            let at = self.extra_free()?;
            self.item(at, item)?;
        }
        Ok(())
    }

    fn campsite(&mut self) -> Result<(), H::Error> {
        self.clean_area()?;
        let Some(mid) = self.mid() else { return Ok(()) };
        let (x, y, _) = mid;
        self.clean_around(mid)?;
        let fancy = self.random_firepit(mid)?;
        if self.chance(2)? {
            self.item(Some(mid), "Base.TinCanEmpty")?;
        }
        let log = !self.chance(3)?;
        let mut bench = false;
        // two halves of a bench or of a log, on each side
        let along_x = if log {
            ["crafted_02_58", "crafted_02_59"]
        } else {
            [
                "furniture_seating_outdoor_01_20",
                "furniture_seating_outdoor_01_21",
            ]
        };
        let along_y = if log {
            ["crafted_02_57", "crafted_02_56"]
        } else {
            [
                "furniture_seating_outdoor_01_23",
                "furniture_seating_outdoor_01_22",
            ]
        };
        for (a, b, sprites) in [
            ((x - 1, y - 2), (x, y - 2), along_x),
            ((x - 1, y + 2), (x, y + 2), along_x),
            ((x - 2, y), (x - 2, y + 1), along_y),
            ((x + 2, y), (x + 2, y + 1), along_y),
        ] {
            if self.chance(3)? {
                bench = true;
                self.tile_at(a.0, a.1, sprites[0], true)?;
                self.tile_at(b.0, b.1, sprites[1], true)?;
            }
        }
        let mut logs = 0;
        let across = ["camping_01_28", "camping_01_29"];
        let down = ["camping_01_35", "camping_01_34"];
        for (a, b, sprites) in [
            ((x - 1, y - 4), (x, y - 4), across),
            ((x - 4, y), (x - 4, y + 1), down),
            ((x - 1, y + 4), (x, y + 4), across),
            ((x + 4, y), (x + 4, y + 1), down),
        ] {
            if logs < 2 && self.chance(3)? {
                logs += 1;
                self.tile_at(a.0, a.1, sprites[0], true)?;
                self.tile_at(b.0, b.1, sprites[1], true)?;
            }
        }
        if (fancy || bench) && self.chance(3)? {
            let Some(at) = self.extra_free()? else {
                return Ok(());
            };
            if !Self::adjacent(at, Some(mid)) {
                let n = 4 + self.next(4)?;
                self.tile(Some(at), &format!("camping_01_6{n}"), true)?;
            }
        }
        if fancy && bench && self.chance(3)? {
            let Some(at) = self.extra_free()? else {
                return Ok(());
            };
            if !Self::adjacent(at, Some(mid)) {
                self.tile(Some(at), "trashcontainers_01_16", true)?;
            }
        }
        Ok(())
    }

    fn charcoal_burner(&mut self) -> Result<(), H::Error> {
        self.clean_area()?;
        let Some(mid) = self.mid() else { return Ok(()) };
        self.clean_around(mid)?;
        // addCharcoalBurner
        self.dirt_bomb(mid)?;
        let (script, sprite) = [
            ("Base.Charcoal_Burner_DarkGreenBarrel", "crafted_02_50"),
            ("Base.Charcoal_Burner_LightGreenBarrel", "crafted_02_48"),
            ("Base.Charcoal_Burner_OrangeBarrel", "crafted_02_49"),
            ("Base.Charcoal_Burner_MetalDrum", "crafted_02_51"),
        ][self.next(4)? as usize];
        self.h.put_entity(mid, script, sprite)?;
        let Some(logs) = self.extra_free()? else {
            return Ok(());
        };
        self.dirt_bomb(logs)?;
        if !Self::adjacent(logs, Some(mid)) {
            self.clean_around(logs)?;
        }
        let mut i = 0;
        while i < self.next(10)? {
            self.item(Some(logs), "Base.Log")?;
            i += 1;
        }
        let axe = self.random_adjacent(logs)?;
        if let Some(at) = axe {
            if self.chance(2)? {
                self.dirt_bomb(at)?;
                let tool =
                    self.pick(&["Base.GardenSaw", "Base.HandAxeForged", "Base.WoodAxeForged"])?;
                self.item(Some(at), tool)?;
            }
        }
        if let Some(at) = self.extra_free()? {
            self.dirt_bomb(at)?;
            if ![Some(mid), Some(logs), axe]
                .into_iter()
                .any(|q| Self::adjacent(at, q))
            {
                self.clean_around(at)?;
            }
            let mut i = 0;
            while i < self.next(51)? {
                self.item(Some(at), "Base.CharcoalCrafted")?;
                i += 1;
            }
        }
        Ok(())
    }

    fn forest_camp_eaten(&mut self) -> Result<(), H::Error> {
        let Some(mid) = self.cleaned_middle()? else {
            return Ok(());
        };
        let (x, y, _) = mid;
        self.campfire_or_pit(mid)?;
        let pot = self.pick(&FOREST_CAMP_FIRE)?;
        self.item(Some(mid), pot)?;
        self.tent_ns(x - 4, y - 2)?;
        let mut dx = self.range(1, 3)?;
        self.tent_ns(x - 3 + dx, y - 2)?;
        dx += self.range(1, 3)?;
        self.tent_ns(x - 2 + dx, y - 2)?;
        if self.chance(1)? {
            dx += self.range(1, 3)?;
            self.tent_ns(x - 1 + dx, y - 2)?;
        }
        if self.chance(2)? {
            dx += self.range(1, 3)?;
            self.tent_ns(x + dx, y - 2)?;
        }
        self.camp_things()?;
        let outfit = self.camper()?;
        let at = self.extra_free()?;
        let eater = self.zombies(1, Some(outfit), None, at)?.first().copied();
        for _ in 0..self.range(3, 7)? {
            let at = self.extra_free()?;
            let blood = self.range(5, 10)?;
            if let (true, Some(at)) = (self.corpse(at, blood, 0, Some(outfit))?, at) {
                blood_splat(self.h, at, 10)?;
            }
        }
        let at = self.sq(x, y + 3);
        let blood = self.range(5, 10)?;
        if let (true, Some(at)) = (self.corpse(at, blood, 0, Some(outfit))?, at) {
            self.eaten(at, eater)?;
        }
        Ok(())
    }

    fn murder_scene(&mut self) -> Result<(), H::Error> {
        self.clean_area()?;
        let blood = self.next(100)?;
        // createRandomDeadBody reads the square before it checks it: without one the story ends
        let Some(at) = self.mid() else { return Ok(()) };
        // createRandomDeadBody(square, null, true, blood, 10, null, 0)
        let [dx, dy] = self
            .h
            .rand(|r| [r.next_float(0.05, 0.95), r.next_float(0.05, 0.95)])?;
        let dir = self.h.rand(D::get_random)?;
        let place = [at.0 as f32 + dx, at.1 as f32 + dy, at.2 as f32];
        let female = self.next(100)? < 0;
        if self.lay(place, dir, (blood, 10), None, Some(female))? {
            blood_splat(self.h, at, 20)?;
        }
        if self.next(2)? == 0 {
            let at = self.corner()?;
            self.vehicle(at, Some("normalburnt"), None, None)?;
            if self.next(2)? == 0 {
                let at = self.extra_free()?;
                self.item(at, "Base.EmptyPetrolCan")?;
            }
        }
        if self.next(2)? == 0 {
            if let Some((x, y, z)) = self.extra_free()? {
                self.tile_at(x, y, "location_community_cemetary_01_32", false)?;
                self.tile_at(x + 1, y, "location_community_cemetary_01_33", false)?;
                self.item(self.there((x, y + 2, z)), "Base.Shovel")?;
            }
        }
        for _ in 0..self.range(2, 5)? {
            let at = self.extra_free()?;
            if let Some(at) = at {
                let n = self.range(15, 20)?;
                blood_splat(self.h, at, n)?;
                let item = match self.clutter(Clutter::MurderScene)? {
                    Some(item) => self.h.make_item(&item)?,
                    None => None,
                };
                if let Some(item) = &item {
                    self.h.edit(item, ItemEdit::Murder)?;
                }
                self.made_item(Some(at), item, PutDown::default())?;
            }
        }
        let n = self.range(3, 4)?;
        let at = self.extra_free()?;
        self.zombies(n, Some("MobCasual"), Some(0), at)?;
        Ok(())
    }

    fn occult_activity(&mut self) -> Result<(), H::Error> {
        self.clean_area()?;
        let Some(mid) = self.mid() else { return Ok(()) };
        let Some(stone) = self.there((mid.0, mid.1 - 1, mid.2)) else {
            return Ok(());
        };
        self.dirt_bomb(mid)?;
        if self.chance(2)? {
            self.dirt_bomb(stone)?;
            self.tile(Some(stone), "location_community_cemetary_01_30", false)?;
        }
        self.campfire(mid)?;
        let east = self.there(step(mid, D::E));
        if east.is_some() {
            self.item(east, "Base.Book_Occult")?;
            self.item(east, "Base.Paperback_Occult")?;
            if self.chance(2)? {
                let toy = if self.chance(2)? {
                    "Base.TarotCardDeck"
                } else {
                    "Base.OujaBoard"
                };
                self.item(east, toy)?;
            }
            if self.chance(3)? {
                self.item(east, "Base.BlackRobe")?;
            }
            if let Some(candle) = self.h.make_item("Base.Candle")? {
                if self.h.edit(&candle, ItemEdit::HalfUsed)? {
                    self.made_item(east, Some(candle), PutDown::default())?;
                }
            }
        }
        let west = self.there(step(mid, D::W));
        if west.is_some() {
            self.clean(west)?;
            let knife = self.pick(&[
                "Base.HuntingKnife",
                "Base.KitchenKnife",
                "Base.SwitchKnife",
                "Base.Machete",
                "Base.FightingKnife",
            ])?;
            if let Some(knife) = self.h.make_item(knife)? {
                if self.h.edit(&knife, ItemEdit::BloodyWeapon)? {
                    self.made_item(west, Some(knife), PutDown::default())?;
                }
            }
        }
        if let Some(at) = self.there(step(mid, D::S)) {
            self.clean(Some(at))?;
            self.animal(at, "rabdoe", "swamp", AnimalState::Dead)?;
            // addTrailOfBlood, one drop along the x axis
            let speed = self.h.rand(|r| r.next_float(-0.5, 2.0))?;
            let place = [at.0 as f32, at.1 as f32, at.2 as f32 + 0.2];
            self.h.add_giblet(place, [speed, 0.0]);
            let n = self.range(7, 12)?;
            blood_splat(self.h, at, n)?;
        }
        Ok(())
    }

    fn rocker_party(&mut self) -> Result<(), H::Error> {
        let mid = self.mid();
        self.clean_area()?;
        let party = self.next(4)?;
        let Some(mid) = mid else { return Ok(()) };
        let (x, y, z) = mid;
        self.clean_around(mid)?;
        self.campfire_or_pit(mid)?;
        let bottle = self.pick(&ROCKER_PARTY_FIRE)?;
        self.item(Some(mid), bottle)?;
        let Some(radio) = self.there((x + 2, y, z)) else {
            return Ok(());
        };
        self.h
            .put_object(radio, StoryObject::Radio, "appliances_radio_01_8", false)?;
        if !self.chance(4)? {
            let dx = self.range(-1, 2)?;
            let dy = self.range(-1, 2)?;
            self.sleeping_bag_or_tent_we(x + dx - 3, y + dy)?;
            if self.next(100)? < 70 {
                self.sleeping_bag_or_tent_ns(x + dx, y + dy - 3)?;
            }
            if self.next(100)? < 70 {
                self.sleeping_bag_or_tent_ns(x + dx + 3, y + dy - 2)?;
            }
        }
        let (outfit, backpack, truck) = match party {
            1 => ("Punk", "Base.Bag_Schoolbag_Patches", "Base.VanSeats"),
            2 => ("Redneck", "Base.Cooler", "Base.OffRoad"),
            3 => ("Backpacker", "Base.Bag_Schoolbag_Travel", "Base.VanSeats"),
            _ => ("Rocker", "Base.Bag_Schoolbag", "Base.PickUpTruck"),
        };
        let n = self.range(3, 8)?;
        let at = self.extra_free()?;
        self.zombies(n, Some(outfit), Some(50), at)?;
        if self.next(3)? != 0 {
            let at = self.corner()?;
            if let Some(v) = self.vehicle(at, None, Some(truck), None)? {
                self.h.add_key_to_world(&v)?;
                self.h.unlock_first_door(&v);
                self.h.set_alarmed(&v, false);
                if party != 3 && self.chance(2)? {
                    for _ in 0..self.range(1, 3)? {
                        let Some(at) = self.extra_free()? else {
                            return Ok(());
                        };
                        if at.0 != x || at.1 != y {
                            self.tile(Some(at), "construction_01_5", false)?;
                        }
                    }
                }
            }
        }
        for _ in 0..self.range(3, 7)? {
            let at = self.unoccupied()?;
            let item = self.pick(&ROCKER_PARTY_FOREST)?;
            self.item(at, item)?;
        }
        if self.next(2)? == 0 {
            let bag = self.filled(backpack, (2, 5), &ROCKER_PARTY_BAG)?;
            let at = self.unoccupied()?;
            self.made_item(at, bag, PutDown::default())?;
        }
        Ok(())
    }

    fn sad_camp(&mut self) -> Result<(), H::Error> {
        let Some(mid) = self.cleaned_middle()? else {
            return Ok(());
        };
        let (x, y, _) = mid;
        self.campfire(mid)?;
        let dx = self.range(-1, 2)?;
        let dy = self.range(-1, 2)?;
        let mut tents = 0;
        if self.next(100)? < 60 {
            self.sleeping_bag_or_tent_ns(x + dx - 1, y + dy - 3)?;
            tents += 1;
        }
        if self.next(100)? < 60 {
            self.sleeping_bag_or_tent_ns(x + dx + 2, y + dy - 2)?;
            tents += 1;
        }
        if self.next(100)? < 60 {
            self.sleeping_bag_or_tent_we(x + dx + 3, y + dy + 3)?;
            tents += 1;
        }
        if tents < 1 || self.next(100)? < 60 {
            self.sleeping_bag_or_tent_we(x + dx - 3, y + dy)?;
            tents += 1;
        }
        if self.chance(2)? {
            let at = self.corner()?;
            let script = self.pick(&[
                "Base.CarStationWagon",
                "Base.SUV",
                "Base.CarNormal",
                "Base.CarStationWagon2",
            ])?;
            if let Some(v) = self.vehicle(at, Some("medium"), Some(script), Some("Evacuee"))? {
                self.h.unlock_first_door(&v);
                if self.chance(2)? {
                    self.h.add_key_to_glove_box(&v)?;
                } else {
                    self.h.add_key_to_world(&v)?;
                }
                self.h.set_alarmed(&v, false);
                tents += 1;
            }
        }
        let n = self.range(1, 5)? + tents;
        self.scatter_clutter(n, Clutter::SadCampsite)?;
        let n = self.range(1 + tents / 2, 2 + tents)?;
        let outfit = self.pick(&SAD_CAMP_OUTFITS)?;
        for _ in 0..n {
            let at = self.extra_free()?;
            self.zombies(1, Some(outfit), None, at)?;
        }
        Ok(())
    }

    /// RZSSexyTime.addItemsOnGround: `addRandomItemOnGround` of three of its lists
    fn undressed(
        &mut self,
        male: bool,
        v: Option<&H::Vehicle>,
        story: &RandomizedStory,
    ) -> Result<(), H::Error> {
        let Some(v) = v else { return Ok(()) };
        // the original passes this as the chance of a female
        let chance = if male { 100 } else { 0 };
        let made = zombies_on_vehicle(
            self.h,
            1,
            Some("Naked"),
            Some(chance),
            v,
            &mut self.key_given,
        )?;
        let Some(zombie) = made.first().copied() else {
            return Ok(());
        };
        let at = self.h.zombie_square(zombie);
        let pants = if male {
            "pantsMaleItems"
        } else {
            "pantsFemaleItems"
        };
        for list in ["shoesItems", "topItems", pants] {
            let Some(JavaValue::List(l)) = story.extra(list) else {
                continue;
            };
            let types: Vec<&str> = l
                .iter()
                .filter_map(|v| match v {
                    JavaValue::Str(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect();
            if !types.is_empty() {
                let item = self.pick(&types)?;
                self.item(Some(at), item)?;
            }
        }
        Ok(())
    }

    fn survivalist_camp(&mut self) -> Result<(), H::Error> {
        let Some(mid) = self.cleaned_middle()? else {
            return Ok(());
        };
        self.simple_fire(mid)?;
        self.shelter(true)?;
        let n = self.range(2, 5)?;
        self.scatter_clutter(n, Clutter::SurvivalistCampsite)?;
        // `case 4` of the original's switch over Rand.Next(4) never comes
        let outfit = self.pick(&[
            "Survivalist",
            "Survivalist02",
            "Survivalist03",
            "Survivalist04",
        ])?;
        let at = self.extra_free()?;
        self.zombies(1, Some(outfit), None, at)?;
        for bag in [
            "Base.Bag_FoodCanned",
            "Base.Bag_SurvivorBag",
            "Base.Bag_WeaponBag",
            "Base.Bag_MedicalBag",
            "Base.Bag_Sheriff",
            "Base.Bag_ProtectiveCaseBulky_Survivalist",
            "Base.Bag_ProtectiveCaseBulkyAmmo",
        ] {
            if self.chance(4)? {
                let bag = self.h.make_item(bag)?;
                let at = self.extra_free()?;
                let again = PutDown {
                    again: true,
                    then: None,
                };
                self.made_item(at, bag, again)?;
            }
        }
        if self.chance(2)? {
            let at = self.corner()?;
            let script = self.pick(&[
                "Base.OffRoad",
                "Base.SUV",
                "Base.PickUpVan",
                "Base.PickUpTruck",
                "Base.PickUpVan_Camo",
                "Base.PickUpTruck_Camo",
            ])?;
            if let Some(v) = self.vehicle(at, None, Some(script), Some("Survivalist"))? {
                self.h.unlock_first_door(&v);
                match self.next(3)? {
                    0 => self.h.set_hotwired(&v),
                    1 => self.h.add_key_to_glove_box(&v)?,
                    _ => self.h.add_key_to_world(&v)?,
                }
                self.h.set_alarmed(&v, false);
            }
        }
        Ok(())
    }

    fn tragic_picnic(&mut self) -> Result<(), H::Error> {
        self.clean_area()?;
        let Some(mid) = self.mid() else { return Ok(()) };
        self.clean_around(mid)?;
        let bag = self.h.make_item("Base.Bag_PicnicBasket")?;
        let ring = PutDown {
            again: true,
            then: Some("Base.Ring_Left_RingFinger_GoldDiamond"),
        };
        self.made_item(Some(mid), bag, ring)?;
        let first = self.beside(mid)?;
        if first.is_some() {
            self.clean(first)?;
            if self.chance(2)? {
                self.item(first, "Base.GuitarAcoustic")?;
            } else {
                self.item(first, "Base.Paperback_Sexy")?;
                if self.chance(2)? {
                    self.item(first, "Base.Bra_Strapless_AnimalPrint")?;
                }
            }
        }
        // the original cleans the first square again each time; what lies on the ground stays
        let second = self.beside(mid)?;
        if second.is_some() {
            if first != second {
                self.clean(first)?;
            }
            let wine = if self.chance(2)? {
                "Base.Wine"
            } else {
                "Base.Wine2"
            };
            for item in [wine, "Base.Corkscrew", "Base.GlassWine", "Base.GlassWine"] {
                self.item(second, item)?;
            }
        }
        let third = self.beside(mid)?;
        if third.is_some() {
            if third != first && third != second {
                self.clean(first)?;
            }
            self.item(third, "Base.Chocolate_HeartBox")?;
        }
        if self.chance(2)? {
            return Ok(());
        }
        let fourth = self.beside(mid)?;
        if fourth.is_some() {
            if fourth != first && fourth != second {
                self.clean(first)?;
            }
            self.item(fourth, "Base.Pillow_Heart")?;
        }
        Ok(())
    }
}
