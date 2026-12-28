//! Every vehicle and zone story runs in a session of the game, the first on a flat street: its cars, items and animals come
//! to the world and nothing of it fails. What each makes is in `vehicle_story_bodies` and `zone_story_bodies`, from the
//! original.
//! Needs the installation, its PZBullet64 library and a save of the real game in profile/Saves/Sandbox.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use zomboid_engine::zombie::iso::zones::zone::Zone;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::vehicles::host::{VehicleFrame, VehicleHost};
use zomboid_engine::zombie::lua::vehicles::{
    Ground, GroundSquare, HitObject, NearBuilding, SquareContainer,
};
use zomboid_engine::zombie::randomized_world::registry::{RandomizedWorldRegistry, StoryList};
use zomboid_engine::zombie::randomized_world::story::KindFields;
use zomboid_engine::zombie::randomized_world::vehicle_story::{
    ReadyStory, StoryBuilding, StoryChunk, StoryRoom,
};

/// A street of the scene's 13x13 chunks around `0`: past it there is no square, as in the game
struct Street((i32, i32));

impl Ground for Street {
    fn square(&self, x: i32, y: i32, z: i32) -> Option<GroundSquare> {
        let near = |v: i32, at: i32| (v.div_euclid(8) - at).abs() <= 6;
        (z == 0 && near(x, self.0 .0) && near(y, self.0 .1)).then(|| GroundSquare {
            has_floor: true,
            outside: true,
            free: true,
            ..Default::default()
        })
    }
    fn zone_type(&self, _: i32, _: i32, _: i32) -> Option<String> {
        None
    }
    fn zones(&self, _: i32, _: i32) -> Vec<(String, Option<String>)> {
        // the cars of RVSRegionalProfessionVehicle are those of a region
        vec![("Region".into(), Some("Louisville".into()))]
    }
    fn vehicle_zone_name(&self, _: i32, _: i32, _: i32) -> Option<String> {
        None
    }
    fn nearest_building(&self, _: f32, _: f32) -> Option<NearBuilding> {
        None
    }
    fn is_valid_chunk(&self, _: i32, _: i32) -> bool {
        true
    }
    fn hit_objects(&self, _: (i32, i32, i32), _: &mut Vec<HitObject>) {}
    fn containers(&self, _: (i32, i32, i32), _: &mut Vec<SquareContainer>) {}
    fn road_material(&self, _: i32, _: i32, _: i32) -> f32 {
        0.0
    }
    fn line_clear_collide(&self, _: [f32; 2], _: [f32; 2], _: i32, _: i32) -> Result<bool, String> {
        Ok(false)
    }
}

/// The first save of the real game, copied to `cache` as the latest one, without its cars.
fn copy_save(root: &Path, cache: &Path) -> Option<PathBuf> {
    let saves = root.join("project_zomboid_rust/profile/Saves/Sandbox");
    let mut saves: Vec<_> = std::fs::read_dir(saves)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("map_ver.bin").is_file() && p.join("players.db").is_file())
        .collect();
    saves.sort();
    let to = cache.join("Saves/Sandbox/R");
    std::fs::create_dir_all(&to).expect("save dir");
    let files = std::fs::read_dir(saves.first()?).expect("the save");
    for e in files.flatten().filter(|e| e.path().is_file()) {
        if e.file_name() != "vehicles.db" {
            std::fs::copy(e.path(), to.join(e.file_name())).expect("copy");
        }
    }
    std::fs::write(cache.join("latestSave.ini"), "R\nSandbox\n").expect("latestSave.ini");
    Some(to)
}

/// The story, and the fewest vehicles it leaves on an empty street
const STORIES: [(&str, usize); 23] = [
    ("RVSUtilityVehicle", 1),
    ("RVSConstructionSite", 1),
    ("RVSBurntCar", 1),
    ("RVSPoliceBlockadeShooting", 2),
    ("RVSPoliceBlockade", 2),
    ("RVSCarCrash", 2),
    ("RVSAmbulanceCrash", 2),
    ("RVSCarCrashCorpse", 1),
    ("RVSChangingTire", 1),
    ("RVSFlippedCrash", 1),
    ("RVSBanditRoad", 2),
    ("RVSTrailerCrash", 2),
    ("RVSCrashHorde", 1),
    ("RVSCarCrashDeer", 1),
    ("RVSDeadEnd", 1),
    // one of the vehicles of Louisville is unique: there is none the second time
    ("RVSRegionalProfessionVehicle", 0),
    ("RVSRoadKill", 0),
    ("RVSRoadKillSmall", 0),
    ("RVSAnimalOnRoad", 0),
    ("RVSHerdOnRoad", 0),
    ("RVSAnimalTrailerOnRoad", 1),
    ("RVSRichJerk", 1),
    ("RVSPlonkies", 1),
];

/// The stories that leave an animal, alive or dead
const ANIMALS: [&str; 6] = [
    "RVSCarCrashDeer",
    "RVSRoadKill",
    "RVSRoadKillSmall",
    "RVSAnimalOnRoad",
    "RVSHerdOnRoad",
    "RVSAnimalTrailerOnRoad",
];

/// The game's session on the street, with the chunks around its player
struct Scene {
    s: MenuSession,
    host: VehicleHost,
    /// The chunk of the player
    at: (i32, i32),
    now_ms: i64,
    cache: PathBuf,
}

impl Scene {
    fn boot(name: &str) -> Option<Scene> {
        let root = std::env::var_os("PZ_ROOT").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
            PathBuf::from,
        );
        let cache = std::env::temp_dir().join(format!("pz-{name}-{}", std::process::id()));
        let save = root
            .join("media/lua")
            .is_dir()
            .then(|| copy_save(&root, &cache));
        let Some(save) = save.flatten() else {
            eprintln!(
                "skipped: no game install or no save of the real game in profile/Saves/Sandbox"
            );
            return None;
        };
        let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
        {
            let mut game = s.lm.statics.state.game.borrow_mut();
            game.game_mode = "Sandbox".into();
            game.game_save_world = "R".into();
        }
        s.start_loading();
        for _ in 0..4 {
            s.frame(false).expect("queue, then loading");
        }
        let player = s.world_load.player0.clone().expect("players[0]");
        let at = {
            let p = player.player.borrow();
            let m = &p.character.moving;
            ((m.x as i32).div_euclid(8), (m.y as i32).div_euclid(8))
        };
        *s.lm.statics.state.vehicles.ground.borrow_mut() = Some(Rc::new(Street(at)));
        let mut scene = Scene {
            s,
            host: VehicleHost::new(&root, &save, false),
            at,
            now_ms: 1_000_000,
            cache,
        };
        scene.step(VehicleFrame {
            loaded: (0..13 * 13)
                .map(|i| (at.0 - 6 + i % 13, at.1 - 6 + i / 13))
                .collect(),
            ..Default::default()
        });
        Some(scene)
    }
    fn step(&mut self, first: VehicleFrame) {
        self.now_ms += 17;
        let (cx, cy) = self.at;
        let frame = VehicleFrame {
            window: [cx - 6, cy - 6, 13],
            bounds: [
                cx.div_euclid(32) - 1,
                cy.div_euclid(32) - 1,
                cx.div_euclid(32) + 1,
                cy.div_euclid(32) + 1,
            ],
            now_ms: self.now_ms,
            seat_clips: [0.5, 0.5],
            ..first
        };
        self.host.step(&mut self.s, frame);
        self.s.tick_animals();
    }
    fn story(&mut self, story: ReadyStory) {
        self.step(VehicleFrame {
            stories: vec![story],
            ..Default::default()
        });
    }
    /// The middle of the most open ground near the player
    fn open_spot(&self) -> (i32, i32) {
        let grid = self.s.lm.statics.state.world_grid.borrow().clone();
        let grid = grid.expect("the squares of the save");
        let mut grid = grid.borrow_mut();
        let (x0, y0) = (self.at.0 * 8 - 40, self.at.1 * 8 - 40);
        let mut free = |x: i32, y: i32| {
            let q = grid.square_mut((x0 + x, y0 + y, 0));
            i32::from(q.is_some_and(|q| q.is_free(false, false)))
        };
        let all: Vec<Vec<i32>> = (0..88)
            .map(|y| (0..88).map(|x| free(x, y)).collect())
            .collect();
        let count = |x: usize, y: usize| -> i32 {
            let rows = all[y - 13..y + 13].iter();
            rows.map(|r| r[x - 13..x + 13].iter().sum::<i32>()).sum()
        };
        let spots = (13..75).flat_map(|y| (13..75).map(move |x| (x, y)));
        let (x, y) = spots.max_by_key(|(x, y)| count(*x, *y)).expect("a spot");
        println!("the spot has {} free squares of 676", count(x, y));
        (x0 + x as i32, y0 + y as i32)
    }
    /// Takes what a story left off the squares
    fn clear_ground(&mut self, (x, y): (i32, i32)) {
        let lua = format!(
            "for x = {x} - 16, {x} + 16 do for y = {y} - 16, {y} + 16 do \
             local q = getSquare(x, y, 0) \
             if q then for i = q:getObjects():size() - 1, 1, -1 do \
             pcall(q.transmitRemoveItemFromSquare, q, q:getObjects():get(i)) end end end end"
        );
        // an object the port cannot take away ends it: the next story then has a little less room
        if let Err(e) = self.s.run_lua(&lua) {
            println!("left on the ground: {e:?}");
        }
        self.step(VehicleFrame::default());
    }
    fn remove_cars(&mut self) {
        self.s
            .run_lua(
                "local all = getCell():getVehicles() \
                 for i = all:size() - 1, 0, -1 do all:get(i):permanentlyRemove() end",
            )
            .expect("no car is left");
        self.step(VehicleFrame::default());
    }
}

/// The animals of the world
fn animals(statics: &Rc<zomboid_engine::zombie::lua::exposer::JavaStatics>) -> HashSet<u32> {
    zomboid_engine::zombie::lua::animals::on_all(statics, |l| l.iter().map(|(k, _)| k).collect())
        .unwrap_or_default()
}

#[test]
fn every_vehicle_story_comes_to_the_world() {
    let Some(mut scene) = Scene::boot("vehicle-stories") else {
        return;
    };
    let (cx, cy) = scene.at;
    let statics = Rc::clone(&scene.s.lm.statics);
    let world = &statics.state.vehicles;

    let mut registry = RandomizedWorldRegistry::new();
    for (name, _) in STORIES {
        registry
            .add(StoryList::Vehicle, name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let mut wrong = Vec::new();
    for ((name, cars), story) in STORIES
        .into_iter()
        .zip(&registry.randomized_vehicle_story_list)
    {
        let (mut fewest, mut most_animals) = (usize::MAX, 0);
        for turn in 0..6 {
            world.log.borrow_mut().clear();
            let before = animals(&statics);
            let along_x = turn % 2 == 0;
            let (w, h) = if along_x { (100, 12) } else { (12, 100) };
            // three chunks west of the player, who stands in nobody's way there
            let (wx, wy) = (cx - 3, cy);
            let zone = Zone::new("", "Nav", wx * 8 + 4 - w / 2, wy * 8 + 4 - h / 2, 0, w, h);
            let mut story = story.clone();
            if let KindFields::Vehicle(v) = &mut story.kind {
                v.horizontal_zone = along_x;
                v.zone_width = 12;
            }
            let ready = ReadyStory {
                story,
                zone,
                chunk: StoryChunk {
                    wx,
                    wy,
                    has_vehicles: false,
                    has_water_square: false,
                },
                area: [wx * 8, wy * 8, wx * 8 + 8, wy * 8 + 8],
                building: None,
            };
            scene.story(ready);
            // a dead one is a corpse after its update, and those of a trailer go in it
            let new = animals(&statics).difference(&before).count();
            most_animals = most_animals.max(new);
            scene.step(VehicleFrame::default());
            let count = world.vehicles.borrow().len();
            fewest = fewest.min(count);
            let people = world.story_people.take();
            let bags = world.bags.take().len();
            let trouble = statics.state.live_animals.trouble.take();
            println!(
                "{name} {turn}: {count} vehicles, {} zombies, {} corpses, {new} animals, {bags} bags",
                people.zombies.len(),
                people.corpses.len()
            );
            let log = world.log.take();
            wrong.extend(
                log.into_iter()
                    .chain(trouble)
                    .map(|l| format!("{name}: {l}")),
            );
            scene.remove_cars();
        }
        if ANIMALS.contains(&name) && most_animals == 0 {
            wrong.push(format!("{name}: no animal"));
        }
        if fewest < cars {
            wrong.push(format!("{name}: {fewest} vehicles"));
        }
    }
    wrong.sort();
    wrong.dedup();
    let _ = std::fs::remove_dir_all(&scene.cache);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The classes of randomizedZoneStory, and what the original always leaves: zombies, objects, items on the ground or
/// bags, animals (each at least so many). Three lists name items the game no longer has: those give nothing
const ZONE_STORIES: [(&str, [usize; 4]); 41] = [
    ("RZJackieJaye", [1, 0, 0, 0]),
    ("RZSAttachedAnimal", [0, 1, 0, 1]),
    ("RZSBBQParty", [3, 2, 3, 0]),
    ("RZSBaseball", [20, 0, 0, 0]),
    ("RZSBeachParty", [4, 2, 3, 0]),
    ("RZSBurntWreck", [0, 0, 0, 0]),
    ("RZSBuryingCamp", [1, 9, 1, 0]),
    ("RZSCampsite", [0, 1, 0, 0]),
    ("RZSCharcoalBurner", [0, 1, 0, 0]),
    ("RZSDean", [1, 3, 4, 0]),
    ("RZSDuke", [1, 0, 0, 0]),
    ("RZSEscapedAnimal", [0, 0, 0, 1]),
    ("RZSEscapedHerd", [0, 0, 0, 2]),
    ("RZSFishingTrip", [2, 1, 4, 0]),
    ("RZSForestCamp", [1, 4, 5, 0]),
    ("RZSForestCampEaten", [1, 6, 5, 0]),
    ("RZSFrankHemingway", [16, 0, 0, 0]),
    ("RZSHermitCamp", [1, 3, 1, 0]),
    ("RZSHillbillyHoedown", [3, 2, 3, 0]),
    ("RZSHogWild", [0, 0, 0, 1]),
    ("RZSHunterCamp", [2, 3, 2, 0]),
    ("RZSKirstyKormick", [16, 0, 0, 0]),
    ("RZSMurderScene", [3, 0, 2, 0]),
    ("RZSMusicFest", [0, 0, 20, 0]),
    ("RZSMusicFestStage", [5, 0, 7, 0]),
    ("RZSNastyMattress", [0, 2, 3, 0]),
    ("RZSOccultActivity", [0, 1, 4, 1]),
    ("RZSOldFirepit", [0, 1, 0, 0]),
    ("RZSOldShelter", [0, 2, 0, 0]),
    ("RZSOrphanedFawn", [1, 0, 1, 1]),
    ("RZSRangerSmith", [0, 0, 1, 0]),
    ("RZSRockerParty", [3, 2, 1, 0]),
    ("RZSSadCamp", [1, 3, 1, 0]),
    ("RZSSexyTime", [2, 0, 6, 0]),
    ("RZSSirTwiggy", [1, 0, 0, 0]),
    ("RZSSurvivalistCamp", [1, 3, 2, 0]),
    ("RZSTragicPicnic", [0, 0, 3, 0]),
    ("RZSTrapperCamp", [2, 5, 0, 0]),
    ("RZSVanCamp", [1, 4, 3, 0]),
    ("RZSWasteDump", [0, 6, 0, 0]),
    ("RZSWaterPump", [0, 1, 0, 0]),
];

#[test]
fn every_zone_story_comes_to_the_world() {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
    let Some(mut scene) = Scene::boot("zone-stories") else {
        return;
    };
    let statics = Rc::clone(&scene.s.lm.statics);
    let world = &statics.state.vehicles;
    let mut registry = RandomizedWorldRegistry::new();
    for (name, _) in ZONE_STORIES {
        registry
            .add(StoryList::Zone, name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let (x, y) = scene.open_spot();
    let mut wrong = Vec::new();
    for ((name, least), story) in ZONE_STORIES.into_iter().zip(&registry.randomized_zone_list) {
        let size = story.zone().map(|z| (z.min_zone_width, z.min_zone_height));
        let (w, h) = size.expect("a zone story");
        for turn in 0..3 {
            world.log.borrow_mut().clear();
            statics.state.world_requests.borrow_mut().clear();
            let before = animals(&statics);
            let mut zone = Zone::new(
                "",
                "ZoneStory",
                x - w.max(20) / 2,
                y - h.max(20) / 2,
                0,
                w.max(20),
                h.max(20),
            );
            (zone.picked_x_for_zone_story, zone.picked_y_for_zone_story) = (x, y);
            scene.story(ReadyStory {
                story: story.clone(),
                zone,
                chunk: StoryChunk {
                    wx: x.div_euclid(8),
                    wy: y.div_euclid(8),
                    has_vehicles: false,
                    has_water_square: false,
                },
                area: [x, y, x + 1, y + 1],
                building: None,
            });
            let new = animals(&statics).difference(&before).count();
            let people = world.story_people.take();
            let bags = world.bags.take().len();
            let cars = world.vehicles.borrow().len();
            let (mut objects, mut items) = (0, bags);
            for r in statics.state.world_requests.borrow().iter() {
                match r {
                    R::AddObject { .. } => objects += 1,
                    R::AddFloorItem { .. } => items += 1,
                    _ => {}
                }
            }
            let count = [people.zombies.len(), objects, items, new];
            println!("{name} {turn}: [zombies, objects, items, animals] {count:?}, {cars} vehicles, {} corpses", people.corpses.len());
            if count.iter().zip(&least).any(|(n, least)| n < least) {
                wrong.push(format!("{name}: {count:?}, not {least:?}"));
            }
            let trouble = statics.state.live_animals.trouble.take();
            let log = world.log.take().into_iter().chain(trouble);
            wrong.extend(log.map(|l| format!("{name}: {l}")));
            scene.remove_cars();
            scene.clear_ground((x, y));
        }
    }
    wrong.sort();
    wrong.dedup();
    let _ = std::fs::remove_dir_all(&scene.cache);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The houses near the player of the save, as the chunks that make them tell of them
fn buildings_near(s: &MenuSession, (cx, cy): (i32, i32)) -> Vec<StoryBuilding> {
    let zones = s.lm.statics.state.map_zones.borrow();
    let meta = s.world_load.meta_grid.as_ref().or(zones.grid.as_ref());
    let meta = meta.expect("the meta grid");
    let inside = |from: i32, to: i32, c: i32| from >= (c - 6) * 8 && to <= (c + 6) * 8;
    let all = meta.buildings.iter().map(|b| (*b, meta.building(*b)));
    let near =
        all.filter(|(_, b)| !b.rooms.is_empty() && inside(b.x, b.x2, cx) && inside(b.y, b.y2, cy));
    near.map(|(def, b)| StoryBuilding {
        def,
        completed_by: (i32::MIN, 0),
        spawn: false,
        looted: 50,
        rats: 50,
        bounds: [b.x, b.y, b.x2, b.y2],
        rooms: b
            .rooms
            .iter()
            .map(|r| {
                let r = meta.room(*r);
                let rects = r.rects.iter();
                StoryRoom {
                    name: r.name.clone(),
                    z: r.level,
                    bounds: [r.x, r.y, r.x2, r.y2],
                    rects: rects.map(|q| [q.x, q.y, q.x + q.w, q.y + q.h]).collect(),
                }
            })
            .collect(),
    })
    .collect()
}

const TIMES: usize = 20;
/// One item of each of the table stories: breakfast, dinner, soup, sewing, electronics, food preparation, butcher,
/// sandwich
const TABLE_ITEMS: [&str; 9] = [
    "Base.Cereal",
    "Base.Fork",
    "Base.SoupBowl",
    "Base.SewingKit",
    "Base.KnittingNeedles",
    "Base.ElectronicsScrap",
    "Base.BakingTray",
    "Base.Smallbirdmeat",
    "Base.BreadKnife",
];

#[test]
fn the_houses_get_the_basic_story() {
    use zomboid_engine::zombie::iso::chunk_save::ClassSave;
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
    let Some(mut scene) = Scene::boot("house-stories") else {
        return;
    };
    let statics = Rc::clone(&scene.s.lm.statics);
    let world = &statics.state.vehicles;
    let mut registry = RandomizedWorldRegistry::new();
    registry
        .add(StoryList::Building, "RBBasic")
        .expect("RBBasic");
    let story = registry.randomized_building_list[0].clone();
    let houses = buildings_near(&scene.s, scene.at);
    assert!(!houses.is_empty(), "no house near the player");
    let mut wrong = HashSet::new();
    let (mut opened, mut on_furniture, mut on_floor, mut food) = (0, 0, 0, 0);
    // what only a table story leaves
    let mut on_tables = std::collections::BTreeMap::new();
    for house in &houses {
        for _ in 0..TIMES {
            world.log.borrow_mut().clear();
            scene.s.take_world_requests();
            let [x, y, x2, y2] = house.bounds;
            scene.story(ReadyStory {
                story: story.clone(),
                zone: Zone::new("", "", x, y, 0, x2 - x, y2 - y),
                chunk: StoryChunk {
                    wx: x.div_euclid(8),
                    wy: y.div_euclid(8),
                    has_vehicles: false,
                    has_water_square: false,
                },
                area: house.bounds,
                building: Some(house.clone()),
            });
            for r in &scene.s.take_world_requests() {
                match r {
                    R::Door { .. } => opened += 1,
                    R::Container { .. } => food += 1,
                    R::AddFloorItem { at, save } => {
                        let ClassSave::WorldInventory(w) = &save.class else {
                            panic!("not an item");
                        };
                        if w.zoff > 0.0 {
                            on_furniture += 1;
                        } else {
                            on_floor += 1;
                        }
                        let item = w.item.as_ref().expect("an item").full_type.clone();
                        if TABLE_ITEMS.contains(&item.as_str()) {
                            *on_tables.entry(item).or_insert(0) += 1;
                        }
                        let (bx, by) = (x - 1..=x2, y - 1..=y2);
                        assert!(bx.contains(&at.0) && by.contains(&at.1), "{at:?}");
                        assert!((0.0..1.0).contains(&w.xoff) && (0.0..1.0).contains(&w.yoff));
                    }
                    _ => {}
                }
            }
            wrong.extend(world.log.take());
        }
    }
    println!(
        "{} houses, {TIMES} times each: {opened} doors, {on_furniture} items on furniture, {on_floor} on the floor, {food} changes in ovens",
        houses.len()
    );
    println!("on the tables: {on_tables:?}");
    let _ = std::fs::remove_dir_all(&scene.cache);
    let mut wrong: Vec<_> = wrong.into_iter().collect();
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(opened > 0, "no door was opened");
    assert!(on_tables.len() > 2, "no table story: {on_tables:?}");
    assert!(food > 0, "no food in an oven");
    assert!(on_furniture > 0, "nothing lies on the furniture");
}

/// The dead survivor stories and what the original leaves in a house that has their rooms: zombies, corpses, items on
/// the ground or bags, animals (each at least so many)
const DEAD_SURVIVORS: [Case; 29] = [
    ("RDSBandPractice", "garagestorage", [2, 0, 0, 0]),
    ("RDSBanditRaid", "livingroom", [2, 2, 1, 0]),
    ("RDSBathroomZed", "bathroom", [1, 0, 2, 0]),
    ("RDSBedroomZed", "bedroom", [2, 0, 3, 0]),
    ("RDSBleach", "livingroom", [0, 1, 1, 0]),
    ("RDSCorpsePsycho", "kitchen", [1, 1, 1, 0]),
    ("RDSDeadDrunk", "livingroom", [0, 1, 2, 0]),
    ("RDSDevouredByRats", "livingroom", [0, 1, 1, 1]),
    ("RDSFootballNight", "livingroom", [3, 0, 5, 0]),
    ("RDSGrouchos", "livingroom", [4, 0, 0, 0]),
    ("RDSGunmanInBathroom", "bathroom", [0, 0, 0, 0]),
    ("RDSGunslinger", "bedroom", [0, 0, 0, 0]),
    ("RDSHenDo", "livingroom", [6, 0, 5, 0]),
    ("RDSHockeyPsycho", "livingroom", [1, 1, 0, 0]),
    ("RDSHouseParty", "livingroom", [5, 0, 4, 0]),
    ("RDSPokerNight", "kitchen", [1, 0, 8, 0]),
    ("RDSPoliceAtHouse", "livingroom", [3, 0, 0, 0]),
    ("RDSPrisonEscape", "livingroom", [2, 0, 0, 0]),
    ("RDSPrisonEscapeWithPolice", "livingroom", [4, 0, 0, 0]),
    ("RDSRPGNight", "livingroom", [4, 0, 20, 0]),
    ("RDSRatInfested", "livingroom", [0, 0, 1, 0]),
    ("RDSRatKing", "livingroom", [0, 0, 1, 0]),
    ("RDSSkeletonPsycho", "bedroom", [1, 1, 1, 0]),
    ("RDSSpecificProfession", "livingroom", [0, 1, 0, 0]),
    ("RDSStagDo", "livingroom", [6, 0, 5, 0]),
    ("RDSStudentNight", "livingroom", [2, 0, 0, 0]),
    ("RDSSuicidePact", "livingroom", [0, 1, 0, 0]),
    ("RDSTinFoilHat", "livingroom", [2, 0, 0, 0]),
    ("RDSZombiesEating", "livingroom", [1, 1, 0, 0]),
];

type Case = (&'static str, &'static str, [usize; 4]);

/// The stories of a kind of place, in a house whose living room and kitchen have the name of a room of that place
const PLACES: [Case; 32] = [
    // these want a table with nothing on it: before the others leave their things
    ("RBDorm", "livingroom", [0, 0, 1, 0]),
    ("RBOffice", "office", [0, 0, 1, 0]),
    ("RBBarn", "barn", [0, 0, 1, 0]),
    ("RBBar", "bar", [0, 0, 1, 0]),
    ("RBCafe", "cafe", [0, 0, 1, 0]),
    ("RBClinic", "clinic", [0, 0, 1, 0]),
    ("RBHairSalon", "aesthetic", [0, 0, 1, 0]),
    ("RBHeatBreakAfternoon", "bank", [5, 0, 1, 0]),
    ("RBJoanHartford", "joanstudio", [1, 0, 0, 0]),
    ("RBJudge", "judgematthassset", [1, 0, 1, 0]),
    ("RBMayorWestPoint", "mayorwestpointoffice", [1, 0, 0, 0]),
    ("RBNolans", "nolansoffice", [1, 0, 1, 0]),
    ("RBPileOCrepe", "pileocrepe", [0, 0, 1, 0]),
    ("RBPizzaWhirled", "pizzawhirled", [0, 0, 1, 0]),
    ("RBReverend", "church", [1, 0, 1, 0]),
    ("RBSchool", "classroom", [0, 0, 1, 0]),
    ("RBShopLooted", "grocery", [5, 3, 0, 0]),
    ("RBSpiffo", "spiffo_dining", [0, 0, 1, 0]),
    ("RBStripclub", "stripclub", [15, 0, 0, 0]),
    ("RBTwiggy", "barcountertwiggy", [1, 0, 1, 0]),
    ("RBWoodcraft", "woodcraftset", [1, 0, 1, 0]),
    // it takes the doors and the loot away
    ("RBLooted", "livingroom", [0, 0, 1, 0]),
    ("RBOther", "livingroom", [0, 0, 0, 0]),
    ("RBSafehouse", "livingroom", [2, 1, 0, 0]),
    ("RBSWATStation", "policeswat", [0, 0, 1, 0]),
    ("RBTrashed", "livingroom", [0, 0, 3, 0]),
    ("RBJackieJaye", "jackiejayestudio", [1, 0, 3, 0]),
    ("RBPoliceSiege", "livingroom", [1, 0, 1, 0]),
    ("RBGunstoreSiege", "livingroom", [1, 0, 1, 0]),
    ("RBBurntFireman", "livingroom", [1, 0, 0, 0]),
    ("RBBurntCorpse", "livingroom", [3, 0, 0, 0]),
    ("RBBurnt", "livingroom", [0, 0, 0, 0]),
];

/// Runs each story four times in each house near the player that has its room, and says what is wrong
fn run_cases(scene: &mut Scene, cases: &[Case], rename: bool) -> Vec<String> {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
    use zomboid_engine::zombie::randomized_world::constructors::construct;
    let statics = Rc::clone(&scene.s.lm.statics);
    let world = &statics.state.vehicles;
    let houses = buildings_near(&scene.s, scene.at);
    let grid = statics.state.world_grid.borrow().clone().expect("the map");
    let old: Vec<String> = grid.borrow().rooms.iter().map(|r| r.name.clone()).collect();
    let mut wrong = HashSet::new();
    for (name, room, least) in cases {
        let story = construct(name).unwrap_or_else(|| panic!("no {name}"));
        let called = |n: &str| {
            let other = rename && ["livingroom", "kitchen"].contains(&n);
            if other { room } else { n }.to_string()
        };
        for (r, old) in grid.borrow_mut().rooms.iter_mut().zip(&old) {
            r.name = called(old);
        }
        // the best of all the houses: one can have no room for two or three
        let mut most = [0; 4];
        let (mut armed, mut ran) = (0, 0);
        for house in &houses {
            let mut house = house.clone();
            for r in &mut house.rooms {
                r.name = called(&r.name);
            }
            if !house.rooms.iter().any(|r| r.name == *room) {
                continue;
            }
            for _ in 0..4 {
                ran += 1;
                world.log.borrow_mut().clear();
                scene.s.take_world_requests();
                let before = animals(&statics);
                let [x, y, x2, y2] = house.bounds;
                scene.story(ReadyStory {
                    story: story.clone(),
                    zone: Zone::new("", "", x, y, 0, x2 - x, y2 - y),
                    chunk: StoryChunk {
                        wx: x.div_euclid(8),
                        wy: y.div_euclid(8),
                        has_vehicles: false,
                        has_water_square: false,
                    },
                    area: house.bounds,
                    building: Some(house.clone()),
                });
                let people = world.story_people.take();
                let requests = scene.s.take_world_requests();
                let items = requests
                    .iter()
                    .filter(|r| matches!(r, R::AddFloorItem { .. }))
                    .count();
                let zombies = people.zombies.iter().filter(|z| !z.1.is_empty()).count();
                armed += people.corpses.iter().filter(|c| !c.1.is_empty()).count() + zombies;
                let count = [
                    people.zombies.len(),
                    people.corpses.len(),
                    items + world.bags.take().len(),
                    animals(&statics).difference(&before).count(),
                ];
                for (m, c) in most.iter_mut().zip(count) {
                    *m = (*m).max(c);
                }
                let log = world
                    .log
                    .take()
                    .into_iter()
                    .chain(statics.state.live_animals.trouble.take());
                wrong.extend(log.map(|l| format!("{name}: {l}")));
                scene.remove_cars();
            }
        }
        println!("{name}: {ran} times, at most [zombies, corpses, items, animals] {most:?}, {armed} people with things");
        if ran > 0 && most.iter().zip(least).any(|(n, least)| n < least) {
            wrong.insert(format!("{name}: {most:?}, not {least:?}"));
        }
        let with_things = [
            "RDSDeadDrunk",
            "RDSSuicidePact",
            "RDSBleach",
            "RBReverend",
            "RBJudge",
            "RBTwiggy",
            "RBWoodcraft",
            "RBJoanHartford",
        ];
        if ran > 0 && armed == 0 && with_things.contains(name) {
            wrong.insert(format!("{name}: the people have nothing"));
        }
    }
    let _ = std::fs::remove_dir_all(&scene.cache);
    let mut wrong: Vec<_> = wrong.into_iter().collect();
    wrong.sort();
    wrong
}

#[test]
fn the_dead_survivors_come_to_the_houses() {
    let Some(mut scene) = Scene::boot("dead-survivors") else {
        return;
    };
    let locked = ("RDSZombieLockedBathroom", "bathroom", [0, 0, 0, 0]);
    // the raid takes the doors and the loot away: it comes last
    let (raid, mut cases): (Vec<_>, Vec<_>) = DEAD_SURVIVORS
        .into_iter()
        .chain([locked])
        .partition(|s| s.0 == "RDSBanditRaid");
    cases.extend(raid);
    let wrong = run_cases(&mut scene, &cases, false);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_places_get_their_stories() {
    let Some(mut scene) = Scene::boot("places") else {
        return;
    };
    let wrong = run_cases(&mut scene, &PLACES, true);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
