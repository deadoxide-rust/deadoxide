//! Two stories with a place of their own: RBKateAndBaldspot of zombie.randomizedWorld.randomizedBuilding (one house of the
//! map) and RDSResourceGarage of zombie.randomizedWorld.randomizedDeadSurvivor (a machine in a garage), with the sandbox's
//! RemoveStoryLoot, which every story asks.
//!
//! NOT PORTED: the sound of what explodes in the burnt kitchen (`fire.rs`).
use super::basic_building::Run;
use super::keys::on_item;
use super::zone_story_host::method;
use super::Cx;
use crate::java::Random;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::inventory::item_picker_java::LootModifiers;
use crate::zombie::inventory::item_picker_roll::LootRoller;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::sprite_details::{
    iso_flag_type::IsoFlagType as F, iso_object_type::IsoObjectType as T,
};
use crate::zombie::lua::exposed_doors::At;
use crate::zombie::lua::exposed_methods::{npe, sandbox_options_instance};
use crate::zombie::lua::exposed_player::{with_tables, CellSquares};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::fire::burn_walls;
use crate::zombie::randomized_world::vehicle_story_bodies::{zombie_on_square, StoryHost};
use crate::zombie::randomized_world::zone_story_bodies::{
    StoryLook, StoryObject, StoryPerson, ZoneStoryHost,
};

/// `SandboxOptions.instance.removeStoryLoot.getValue() && ItemPickerJava.getLootModifier(type) == 0`: a story does not
/// make the item.
pub(super) fn is_removed(cx: &mut Cx, item: &str) -> Result<bool, Fail> {
    if !cx.sandbox_bool("RemoveStoryLoot").unwrap_or(false) {
        return Ok(false);
    }
    let options = sandbox_options_instance(cx.s, cx.t).map_err(Fail::Lua)?;
    let options = options.0.borrow();
    let client = cx.s.state.client.borrow().clone();
    let client = client.ok_or_else(npe)?;
    let mut modifiers = LootModifiers::default();
    modifiers.init(&options);
    let modifier = LootRoller::<Random>::loot_modifier_of(&client, &modifiers, &options, item).ok();
    Ok(modifier == Some(0.0))
}

/// What a machine looks at to choose the side it stands on
#[derive(Clone, Copy, Default)]
struct Walls {
    north_west: bool,
    north: bool,
    west: bool,
    south: bool,
    east: bool,
}

/// The sprites of a machine: its sheet, the first of the four numbers, and the names for a wall on its north, west, south
/// and east
struct Machine {
    sheet: &'static str,
    first: i32,
    many: i32,
    sides: [&'static str; 4],
}
const FREEZER: Machine = Machine {
    sheet: "appliances_refrigeration_01_",
    first: 48,
    many: 4,
    sides: [
        "appliances_refrigeration_01_48",
        "appliances_refrigeration_01_49",
        "appliances_refrigeration_01_50",
        "appliances_refrigeration_01_51",
    ],
};
/// The names beside a wall are wrong in the original too: there are no such sprites
const FLOOD_LIGHTS: Machine = Machine {
    sheet: "lighting_outdoor_01_",
    first: 48,
    many: 4,
    sides: [
        "lighting_outdoor_01_01_48",
        "lighting_outdoor_01_01_49",
        "lighting_outdoor_01_01_51",
        "lighting_outdoor_01_01_50",
    ],
};
const GRINDSTONE: Machine = Machine {
    sheet: "crafted_01_",
    first: 120,
    many: 4,
    sides: [
        "crafted_01_120",
        "crafted_01_121",
        "crafted_01_122",
        "crafted_01_123",
    ],
};
const SPINNING_WHEEL: Machine = Machine {
    sheet: "crafted_04_",
    first: 36,
    many: 4,
    sides: [
        "crafted_04_37",
        "crafted_04_36",
        "crafted_04_38",
        "crafted_04_39",
    ],
};
const LOOM: Machine = Machine {
    sheet: "crafted_04_",
    first: 72,
    many: 4,
    sides: [
        "crafted_04_72",
        "crafted_04_73",
        "crafted_04_74",
        "crafted_04_75",
    ],
};
/// The press looks at the walls of its own square alone, and draws once
const HAND_PRESS: Machine = Machine {
    sheet: "crafted_01_",
    first: 72,
    many: 2,
    sides: ["crafted_01_72", "crafted_01_73", "", ""],
};

const KATE: StoryLook = StoryLook {
    hair: "Rachel",
    hair_color: [0.83, 0.67, 0.27],
    beard: None,
    tints: &[("Skirt_Knees", [0.54, 0.54, 0.54])],
    bloody_leg: true,
    crawler: true,
};
const BOB: StoryLook = StoryLook {
    hair: "Baldspot",
    hair_color: [0.337, 0.173, 0.082],
    beard: Some(""),
    tints: &[
        ("Trousers_DefaultTEXTURE_TINT", [0.54, 0.54, 0.54]),
        ("Shirt_FormalTINT", [0.63, 0.71, 0.82]),
    ],
    bloody_leg: false,
    crawler: false,
};
const RAIDER: StoryLook = StoryLook {
    hair: "Crewcut",
    hair_color: [0.37, 0.27, 0.23],
    beard: Some("Goatee"),
    tints: &[
        ("Trousers_DefaultTEXTURE_TINT", [0.54, 0.54, 0.54]),
        ("Vest_DefaultTEXTURE_TINT", [0.22, 0.25, 0.27]),
    ],
    bloody_leg: false,
    crawler: false,
};
/// The squares of the kitchen that burnt, in the order of the original, one of them twice
const BURNT_KITCHEN: [(i32, i32); 11] = [
    (10745, 9410),
    (10745, 9411),
    (10746, 9411),
    (10745, 9410),
    (10745, 9412),
    (10747, 9410),
    (10746, 9409),
    (10745, 9409),
    (10744, 9410),
    (10747, 9411),
    (10746, 9412),
];
const BOARDED: [(i32, i32); 5] = [
    (10747, 9417),
    (10745, 9417),
    (10744, 9413),
    (10744, 9412),
    (10752, 9413),
];

/// zombie.iso.IsoGridSquare.isDoorSquare
fn is_door_square(g: &CellSquares, [x, y, z]: [i32; 3]) -> bool {
    let has = |dx, dy, frame, door| {
        g.get_grid_square(x + dx, y + dy, z)
            .is_some_and(|q| q.has(frame) || q.has_type(door))
    };
    has(0, 0, F::DoorWallN, T::doorN)
        || has(0, 0, F::DoorWallW, T::doorW)
        || has(0, 1, F::DoorWallN, T::doorN)
        || has(1, 0, F::DoorWallW, T::doorW)
}

impl Run<'_, '_, '_> {
    /// RandomizedWorldBase.addZombiesOnSquare(1, outfit, femaleChance, square)
    fn person_at(
        &mut self,
        at: At,
        outfit: &str,
        female: i32,
        look: &'static StoryLook,
    ) -> Result<Option<usize>, Fail> {
        if self.h.zombies_disabled() || !self.h.has_square(at) {
            return Ok(None);
        }
        let zombie = zombie_on_square(self.h, at, Some(outfit), Some(female))?;
        if let Some(zombie) = zombie {
            let person = StoryPerson {
                skin: Some(1),
                look: Some(look),
                ..StoryPerson::default()
            };
            self.h.person(zombie, person);
        }
        Ok(zombie)
    }
    /// addItemToSpawnAtDeath of an item in a bad state
    fn worn_at_death(&mut self, zombie: usize, item: &str, condition: i32) -> Result<(), Fail> {
        let Some(item) = self.h.cx.create_item(item)? else {
            return Ok(());
        };
        on_item(&item, |i| i.condition = condition)?;
        self.h.give_zombie(zombie, &item)
    }

    /// zombie.randomizedWorld.randomizedBuilding.RBKateAndBaldspot.randomizeBuilding
    pub(super) fn kate_and_baldspot(&mut self) -> Result<(), Fail> {
        if self
            .person_at((10746, 9412, 1), "Kate", 100, &KATE)?
            .is_none()
        {
            return Ok(());
        }
        let Some(bob) = self.person_at((10747, 9412, 1), "Bob", 0, &BOB)? else {
            return Ok(());
        };
        for item in ["Base.KatePic", "Base.RippedSheets", "Base.Pills"] {
            self.at_death(bob, item)?;
        }
        self.worn_at_death(bob, "Base.Hammer", 1)?;
        for item in ["Base.Nails", "Base.Plank"] {
            self.at_death(bob, item)?;
        }
        let Some(raider) = self.person_at((10745, 9411, 0), "Raider", 0, &RAIDER)? else {
            return Ok(());
        };
        // `setAttachedItem("Rifle On Back", item)` of a broken one, which the corpse has too. NOT PORTED: a zombie of the
        // port shows nothing on its back
        self.worn_at_death(raider, "Base.Shotgun", 0)?;
        self.worn_at_death(raider, "Base.BaseballBat", 1)?;
        self.at_death(raider, "Base.ShotgunShells")?;
        self.on_ground((10747, 9412, 1), "Base.Pillow")?;
        for (x, y) in BURNT_KITCHEN {
            burn_walls(self.h.cx.s, self.h.cx.t, (x, y, 0), true)?;
        }
        let oven = (10746, 9410, 0);
        for o in self.look(oven)? {
            let Some(c) = self.container(oven, &o)? else {
                continue;
            };
            if let Some(soup) = self.h.cx.create_item("Base.PotOfSoup")? {
                for state in ["setCooked", "setBurnt"] {
                    self.call(&soup, state, &[Object::Boolean(true)])?;
                }
                method(self.h.cx, &c, "AddItem", &[Object::Userdata(soup)])?;
            }
            break;
        }
        for (x, y) in BOARDED {
            self.barricade((x, y, 0), 3)?;
        }
        Ok(())
    }
    /// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.addBarricade
    fn barricade(&mut self, at: At, planks: i32) -> Result<(), Fail> {
        self.each(at, |run, o| {
            if o.door && !o.many_squares_door {
                if let Some(own) = run.outer_side(at, o)? {
                    run.board_up(at, o, !own, planks, false)?;
                }
            }
            if o.window {
                let own = run.room(at)?.is_none();
                run.board_up(at, o, !own, planks, false)?;
            }
            Ok(true)
        })
    }

    /// zombie.randomizedWorld.RandomizedWorldBase.addSleepingBagWestEast
    pub(super) fn sleeping_bag_west_east(&mut self, (x, y, z): At) -> Result<(), Fail> {
        let mut i = self.next(10)? * 8;
        if self.chance(2)? {
            i += 4;
        }
        for (x, n) in [(x - 1, i), (x, i + 1)] {
            if self.has((x, y, z)) {
                let sprite = format!("camping_02_{n}");
                self.h
                    .put_object((x, y, z), StoryObject::Plain, &sprite, true)?;
            }
        }
        Ok(())
    }

    /// zombie.randomizedWorld.randomizedDeadSurvivor.RDSResourceGarage.randomizeDeadSurvivor:
    /// zombie.iso.areas.IsoRoom.spawnRandomWorkstation of the first such room
    pub(super) fn resource_garage(&mut self) -> Result<(), Fail> {
        let mut rooms = ["garagestorage", "shed", "garage", "farmstorage"].into_iter();
        let Some(room) = rooms.find_map(|n| self.room_def(n)) else {
            return Ok(());
        };
        let mut squares = Vec::new();
        for [x1, y1, x2, y2] in &room.rects {
            for x in *x1..*x2 {
                squares.extend((*y1..*y2).map(|y| (x, y, room.z)));
            }
        }
        squares.retain(|at| self.h.has_square(*at));
        for wall in [true, false] {
            let Some(at) = self.random_square(&squares, wall)? else {
                continue;
            };
            return self.workstation(at);
        }
        Ok(())
    }
    /// zombie.iso.areas.IsoRoom.getRandomWallSquare, or getRandomDoorFreeSquare: a hundred draws
    fn random_square(&mut self, squares: &[At], wall: bool) -> Result<Option<At>, Fail> {
        if squares.is_empty() {
            return Ok(None);
        }
        for _ in 0..100 {
            let at = squares[self.next(squares.len() as i32)? as usize];
            if self.h.is_free_square(at, true) && self.takes_machine(at, wall)? {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }
    /// zombie.iso.IsoGridSquare.isFreeWallSquare and no door, or isGoodSquare
    fn takes_machine(&mut self, (x, y, z): At, wall: bool) -> Result<bool, Fail> {
        with_tables(self.h.cx.s, |g, t| {
            let Some(q) = g.get_grid_square(x, y, z) else {
                return Ok(false);
            };
            let n = q.objects.len();
            let own = q.has(F::WallN) || q.has(F::WallW) || q.has(F::WallNW);
            let door = is_door_square(g, [x, y, z]);
            if wall {
                let beside = |dx, dy, f| {
                    g.get_grid_square(x + dx, y + dy, z)
                        .is_some_and(|q| q.has(f))
                };
                let free =
                    own && n < 3 || n < 2 && (beside(0, 1, F::WallN) || beside(1, 0, F::WallW));
                return Ok(free && !door);
            }
            let Some(floor) = q.get_floor(&t.sprites) else {
                return Ok(false);
            };
            let sprite = q.objects[floor].sprite.map(|r| t.sprites.sprite(r));
            let material = sprite.and_then(|s| s.properties.get(&t.alias, "FloorMaterial"));
            Ok(material != Some("Water") && !door && !q.has_stairs() && n <= 2 && (own || n <= 1))
        })
    }
    fn walls(&mut self, (x, y, z): At) -> Result<Walls, Fail> {
        with_tables(self.h.cx.s, |g, _| {
            let has = |dx, dy, f| {
                g.get_grid_square(x + dx, y + dy, z)
                    .is_some_and(|q| q.has(f))
            };
            Ok(Walls {
                north_west: has(0, 0, F::WallNW),
                north: has(0, 0, F::WallN),
                west: has(0, 0, F::WallW),
                south: has(0, 1, F::WallN),
                east: has(1, 0, F::WallW),
            })
        })
    }
    /// The sprite `addFreezer`, `addGrindstone`... choose: one is drawn whatever the walls
    fn machine_sprite(&mut self, at: At, m: &Machine) -> Result<String, Fail> {
        let drawn = m.first + self.next(m.many)?;
        let walls = self.walls(at)?;
        if m.many == 4 && walls.north_west {
            return Ok(format!("{}{}", m.sheet, m.first + self.next(2)?));
        }
        let sides = [walls.north, walls.west, walls.south, walls.east];
        let side = sides
            .iter()
            .zip(m.sides)
            .find(|(there, name)| **there && !name.is_empty());
        Ok(match side {
            Some((_, name)) => name.to_string(),
            None => format!("{}{drawn}", m.sheet),
        })
    }
    /// zombie.iso.IsoGridSquare.spawnRandomWorkstation and spawnRandomRuralWorkstation
    fn workstation(&mut self, at: At) -> Result<(), Fail> {
        if self.h.region(at).is_some_and(|r| r != "General") {
            return Ok(());
        }
        let (script, machine) = match self.next(7)? {
            0 => (None, &FREEZER),
            1 => (None, &FLOOD_LIGHTS),
            2 => {
                let sprite = "crafted_02_52";
                self.h
                    .put_object(at, StoryObject::Barbecue, sprite, false)?;
                return self.h.put_object(at, StoryObject::Plain, sprite, true);
            }
            3 => (Some("Base.Hand_Press"), &HAND_PRESS),
            4 => (Some("Base.Grindstone"), &GRINDSTONE),
            5 => (Some("Base.Spinning_Wheel"), &SPINNING_WHEEL),
            _ => (Some("Base.Loom"), &LOOM),
        };
        let Some(script) = script else {
            let sprite = self.machine_sprite(at, machine)?;
            return self.h.put_object(at, StoryObject::Plain, &sprite, true);
        };
        if self.h.entity_script(script)?.is_none() {
            return Ok(());
        }
        let sprite = self.machine_sprite(at, machine)?;
        self.h.put_workstation(at, script, &sprite)
    }
}
