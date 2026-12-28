//! `pz-dump storyselect <root> <scenario file>`: what tests/original_probe/StorySelectProbe.java prints for the
//! original story selection of zombie.randomizedWorld, from `zomboid_engine::zombie::randomized_world`
//! (`building_story`, `vehicle_story`): the building and dead survivor stories' isValid on the real BuildingDefs (the
//! meta grid as IsoMetaGrid.Create builds it), RandomizedBuildingBase.ChunkLoaded, RBBasic's dead survivor pick,
//! IsoChunk.canAddRandomCarCrash and RandomizedVehicleStoryBase.doRandomStory over tests/story_select_scenarios.txt.
//! The world is the probe's: no square anywhere, the scenario's chunks, stashes, spawn buildings and players; the
//! story bodies are recorded, not run. RoomDef.isShop reads ItemPickerJava.rooms, parsed from the game's distribution
//! Lua as the `loot` case does.
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::stash::stash_system::{StashBuilding, StashSystem};
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::building_def::BuildingDef;
use zomboid_engine::zombie::iso::iso_meta_grid::{
    AlarmSettings, BuildingRef, IsoBuilding, IsoMetaGrid, IsoRoom,
};
use zomboid_engine::zombie::iso::world_init::randomized_story_classes;
use zomboid_engine::zombie::iso::zones::zone::Zone;
use zomboid_engine::zombie::iso::zones::zone_geometry_type::ZoneGeometryType;
use zomboid_engine::zombie::randomized_world::building_story::{
    add_random_dead_survivor_story, chunk_loaded, is_valid, BuildingStoryCtx, BuildingStoryWorld,
    RdsMap,
};
use zomboid_engine::zombie::randomized_world::vehicle_story::{
    self, can_add_random_car_crash, do_random_story, RvsMap, StoryChunk, StorySquare,
    VehicleStoryWorld,
};
use zomboid_engine::zombie::randomized_world::{
    JavaValue, RandomizedStory, RandomizedWorldRegistry,
};
use zomboid_engine::zombie::sandbox_options::SandboxOptions;

/// GameTime.getWorldAgeDaysSinceBegin over GameTime's nights and time of day and the TimeSinceApo option.
fn world_age_days(nights: i32, tod: f32, apo: i32) -> f64 {
    let gt = GameTime {
        nights_survived: nights,
        time_of_day: tod,
        ..GameTime::default()
    };
    gt.get_world_age_hours() / 24.0 + f64::from((apo - 1) * 30)
}

/// The probe's world.
#[derive(Default)]
struct ProbeWorld {
    days: f64,
    players: usize,
    stash: StashSystem,
    spawn: HashSet<BuildingRef>,
    /// (wx, wy) -> (isNewChunk, hasWaterSquare)
    chunks: HashMap<(i32, i32), (bool, bool)>,
    shops: HashSet<String>,
    vehicle_story_chance: i32,
    trace: Vec<String>,
}

impl BuildingStoryWorld for ProbeWorld {
    fn is_client(&self) -> bool {
        false
    }
    fn is_server(&self) -> bool {
        true
    }
    fn player_buildings(&self) -> Vec<Option<BuildingRef>> {
        vec![None; self.players]
    }
    fn is_stash_building(&self, def: &BuildingDef) -> bool {
        self.stash.is_stash_building(def)
    }
    fn is_spawn_building(&self, def: BuildingRef) -> bool {
        self.spawn.contains(&def)
    }
    fn square_exists(&self, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }
    fn square_zombies_type(&self, _x: i32, _y: i32, _z: i32) -> Option<String> {
        None
    }
    fn square_is_rural(&self, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }
    fn zombies_enabled(&self) -> bool {
        true
    }
    fn is_tutorial(&self) -> bool {
        false
    }
    fn chunk_is_new(&self, wx: i32, wy: i32) -> Option<bool> {
        self.chunks.get(&(wx, wy)).map(|c| c.0)
    }
    fn room_is_shop(&self, name: &str) -> bool {
        self.shops.contains(name)
    }
    fn world_age_days_since_begin(&self) -> f64 {
        self.days
    }
    fn debug_log(&mut self, _line: &str) {}
    fn randomize_building(
        &mut self,
        _meta: &mut IsoMetaGrid,
        story: &RandomizedStory,
        _def: BuildingRef,
    ) -> Result<(), String> {
        self.trace
            .push(format!("randomizeBuilding {}", story.class_name()));
        Ok(())
    }
    fn randomize_dead_survivor(
        &mut self,
        _meta: &mut IsoMetaGrid,
        story: &RandomizedStory,
        _def: BuildingRef,
    ) -> Result<(), String> {
        self.trace
            .push(format!("randomizeDeadSurvivor {}", story.class_name()));
        Ok(())
    }
}

impl VehicleStoryWorld for ProbeWorld {
    fn square(&self, _x: i32, _y: i32, _z: i32, _zone: &Zone) -> Option<StorySquare> {
        None
    }
    fn chunk_has_water_square(&self, wx: i32, wy: i32) -> Option<bool> {
        self.chunks.get(&(wx, wy)).map(|c| c.1)
    }
    fn chunk_loaded(&self, wx: i32, wy: i32) -> bool {
        self.chunks.contains_key(&(wx, wy))
    }
    fn vehicle_story_chance(&self) -> i32 {
        self.vehicle_story_chance
    }
    fn world_age_days_since_begin(&self) -> f64 {
        self.days
    }
}

fn parse<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("bad number {s}"))
}

fn q(s: &str) -> String {
    format!("\"{s}\"")
}

fn hex(f: f32) -> String {
    format!("f:{:x}", f.to_bits())
}

fn sorted_map(list: &[&RandomizedStory], map: &[(usize, i32)]) -> String {
    let mut parts: Vec<String> = map
        .iter()
        .map(|(i, w)| format!("{}={w}", list[*i].class_name()))
        .collect();
    parts.sort();
    parts.join(",")
}

fn trace(w: &mut ProbeWorld) -> String {
    let t = format!("[{}]", w.trace.join(", "));
    w.trace.clear();
    t
}

fn building_line(meta: &IsoMetaGrid, b: BuildingRef) -> String {
    let d = meta.building(b);
    let rooms: Vec<String> = d
        .rooms
        .iter()
        .map(|r| format!("{}:{}", meta.room(*r).name, meta.room(*r).area))
        .collect();
    let chunks: Vec<String> = d.overlapped_chunks.iter().map(i16::to_string).collect();
    format!(
        "building {} {} {} {} rooms={} chunks={}",
        d.x,
        d.y,
        d.x2,
        d.y2,
        rooms.join(","),
        chunks.join(",")
    )
}

fn def_at(meta: &IsoMetaGrid, x: i32, y: i32) -> Result<BuildingRef, String> {
    meta.buildings
        .iter()
        .copied()
        .find(|b| meta.building(*b).x == x && meta.building(*b).y == y)
        .ok_or_else(|| format!("no building at {x},{y}"))
}

/// RoomDef.isShop's table: the room distributions of ItemPickerJava (the game's distribution Lua, shared + server, the
/// merge events, Parse) that are shops.
fn shop_rooms(root: &Path) -> Result<HashSet<String>, String> {
    use std::rc::Rc;
    use zomboid_engine::zombie::game_window::ClientStartup;
    use zomboid_engine::zombie::inventory::item_picker_java::ItemPickerJava;
    use zomboid_engine::zombie::lua::lua_manager::LuaManager;
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    let mut lm =
        LuaManager::init_after(root, Some(Rc::new(startup))).map_err(|e| format!("init: {e:?}"))?;
    let cache = std::env::temp_dir().join("pz-dump-storyselect");
    *lm.statics.cache_dir.borrow_mut() = Some(cache.to_string_lossy().into_owned());
    zomboid_engine::zombie::lua::exposed_game::init_shared(&lm.statics)
        .map_err(|e| format!("initShared: {e}"))?;
    for dir in ["shared", "server"] {
        lm.load_dir_base(dir)
            .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))?;
    }
    for e in [
        "OnPreDistributionMerge",
        "OnDistributionMerge",
        "OnPostDistributionMerge",
    ] {
        lm.events
            .trigger_event(e, &lm.env, &mut lm.thread, &[])
            .map_err(|e| format!("event: {e:?}"))?;
    }
    let startup = lm
        .statics
        .state
        .client
        .borrow()
        .clone()
        .ok_or("no client startup")?;
    let mut picker = ItemPickerJava::default();
    picker
        .parse(&lm.env, &startup)
        .map_err(|e| format!("ItemPickerJava.Parse: {e:?}"))?;
    Ok(picker
        .rooms
        .iter()
        .filter(|(_, r)| r.is_shop)
        .map(|(k, _)| k.clone())
        .collect())
}

fn storyselect(root: &Path, scenarios: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(scenarios).map_err(|e| format!("{scenarios}: {e}"))?;
    let media = root.join("media");
    let mut meta = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    meta.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in meta.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    meta.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);

    let mut reg = RandomizedWorldRegistry::new();
    for (list, classes) in randomized_story_classes() {
        for c in classes {
            reg.add(list, c)?;
        }
    }
    let n_rds = reg.rb_basic.survivor_stories().len();
    let mut world = ProbeWorld {
        shops: shop_rooms(root)?,
        ..ProbeWorld::default()
    };
    let mut sandbox = SandboxOptions::new();
    let mut rand = RandAbstract::new(Random::new(0));
    let mut rvs = RvsMap::default();
    let mut rds = RdsMap::default();
    let mut o = String::new();
    let _ = writeln!(
        o,
        // (no building count: the server's world adds basement buildings the meta grid alone does not have)
        "# storyselect server=true zombiesEnabled=true stories={}",
        reg.randomized_building_list.len() + 1 + n_rds
    );
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let p: Vec<&str> = line.split(' ').collect();
        let _ = writeln!(o, "> {line}");
        match p[0] {
            "sandbox" => {
                let i = sandbox
                    .get_option_by_name(p[1])
                    .ok_or_else(|| format!("no sandbox option {}", p[1]))?;
                sandbox.parse(i, p[2]);
                let _ = writeln!(o, "{}={}", p[1], sandbox.value_as_string(i));
            }
            "time" => world.days = world_age_days(parse(p[1])?, parse(p[2])?, parse(p[3])?),
            "seed" => rand = RandAbstract::new(Random::new(parse(p[1])?)),
            "players" => world.players = parse(p[1])?,
            "stash" => world.stash.possible_stashes.push(StashBuilding {
                stash_name: "oracle".into(),
                building_x: parse(p[1])?,
                building_y: parse(p[2])?,
            }),
            "spawnb" => {
                let b = def_at(&meta, parse(p[1])?, parse(p[2])?)?;
                world.spawn.insert(b);
            }
            "rbvalid" => {
                let mut defs = Vec::new();
                for xy in &p[1..] {
                    let (x, y) = xy
                        .split_once(',')
                        .ok_or_else(|| format!("bad building {xy}"))?;
                    defs.push(def_at(&meta, parse(x)?, parse(y)?)?);
                }
                for b in defs {
                    let _ = writeln!(o, "{}", building_line(&meta, b));
                    for force in [false, true] {
                        let mut bits = String::new();
                        let mut debug = Vec::new();
                        let mut ctx = BuildingStoryCtx {
                            meta: &mut meta,
                            world: &mut world,
                            sandbox: &sandbox,
                            rand: &mut rand,
                        };
                        let mut i = 0usize;
                        let mut check = |s: &mut RandomizedStory, i: &mut usize| {
                            bits.push(if is_valid(&mut ctx, s, b, force) {
                                '1'
                            } else {
                                '0'
                            });
                            if !s.base.debug_line.is_empty() {
                                debug.push(format!("  debug {} {}", *i, q(&s.base.debug_line)));
                            }
                            *i += 1;
                        };
                        for s in reg.randomized_building_list.iter_mut() {
                            check(s, &mut i);
                        }
                        check(&mut reg.rb_basic, &mut i);
                        for e in reg.rb_basic.extra.iter_mut() {
                            if e.1 != "deadSurvivorsStory" {
                                continue;
                            }
                            if let JavaValue::List(l) = &mut e.2 {
                                for v in l.iter_mut() {
                                    if let JavaValue::Story(s) = v {
                                        check(s, &mut i);
                                    }
                                }
                            }
                        }
                        let _ = writeln!(
                            o,
                            "valid force={force} {bits} draws={} trace={}",
                            rand.id(),
                            trace(&mut world)
                        );
                        for d in debug {
                            let _ = writeln!(o, "{d}");
                        }
                    }
                }
            }
            "chunkloaded" => {
                let b = def_at(&meta, parse(p[1])?, parse(p[2])?)?;
                let _ = writeln!(o, "{}", building_line(&meta, b));
                world.chunks.clear();
                let oc = meta.building(b).overlapped_chunks.clone();
                let n = oc.len() / 2;
                for i in 0..n {
                    if p[3] == "partial" && i == n - 1 {
                        break;
                    }
                    world.chunks.insert(
                        (i32::from(oc[i * 2]), i32::from(oc[i * 2 + 1])),
                        (p[3] != "old", false),
                    );
                }
                // an IsoBuilding of the def with one IsoRoom per room
                let ib = meta.iso_buildings.len();
                let rooms = meta.building(b).rooms.clone();
                let mut iso_rooms = Vec::new();
                for r in rooms {
                    meta.iso_rooms.push(IsoRoom {
                        def: r,
                        building: ib,
                    });
                    iso_rooms.push(meta.iso_rooms.len() - 1);
                }
                meta.iso_buildings.push(IsoBuilding {
                    id: 0,
                    score_update: 0,
                    def: b,
                    rooms: iso_rooms,
                });
                meta.building_defs[b.0 as usize].seen = false;
                let mut ctx = BuildingStoryCtx {
                    meta: &mut meta,
                    world: &mut world,
                    sandbox: &sandbox,
                    rand: &mut rand,
                };
                chunk_loaded(&mut reg, &mut ctx, ib)?;
                let list: Vec<&RandomizedStory> = reg.randomized_building_list.iter().collect();
                let _ = writeln!(
                    o,
                    "trace={} seen={} draws={} rbTotal={} rbMap={}",
                    trace(&mut world),
                    meta.building(b).seen,
                    rand.id(),
                    reg.rb_total_chance,
                    sorted_map(&list, &reg.rb_map)
                );
                world.chunks.clear();
            }
            "rds" => {
                let b = def_at(&meta, parse(p[1])?, parse(p[2])?)?;
                let _ = writeln!(o, "{}", building_line(&meta, b));
                let mut ctx = BuildingStoryCtx {
                    meta: &mut meta,
                    world: &mut world,
                    sandbox: &sandbox,
                    rand: &mut rand,
                };
                add_random_dead_survivor_story(&mut reg, &mut ctx, &mut rds, b)?;
                let stories: Vec<RandomizedStory> = reg
                    .rb_basic
                    .survivor_stories()
                    .into_iter()
                    .cloned()
                    .collect();
                let list: Vec<&RandomizedStory> = stories.iter().collect();
                let _ = writeln!(
                    o,
                    "total={} map={} trace={} unique=[{}] draws={}",
                    rds.total_chance_rds,
                    sorted_map(&list, &rds.map),
                    trace(&mut world),
                    reg.unique_rds_spawned.join(", "),
                    rand.id()
                );
            }
            "vehicle" => vehicle(&mut o, &mut reg, &mut rvs, &mut world, &p)?,
            _ => return Err(format!("unknown scenario {line}")),
        }
    }
    Ok(o)
}

fn vehicle(
    o: &mut String,
    reg: &mut RandomizedWorldRegistry,
    rvs: &mut RvsMap,
    world: &mut ProbeWorld,
    p: &[&str],
) -> Result<(), String> {
    let mut rand = RandAbstract::new(Random::new(parse(p[1])?));
    world.vehicle_story_chance = parse(p[2])?;
    world.days = world_age_days(parse(p[3])?, 9.0, 1);
    let mut zone = Zone::new(
        "oracle",
        p[4],
        parse(p[5])?,
        parse(p[6])?,
        parse(p[7])?,
        parse(p[8])?,
        parse(p[9])?,
    );
    if p[10] == "polyline" {
        zone.geometry_type = ZoneGeometryType::Polyline;
        zone.points = p[12]
            .split(',')
            .map(parse::<i32>)
            .collect::<Result<_, _>>()?;
        zone.polyline_width = parse(p[11])?;
    }
    zone.hour_last_seen = parse(p[15])?;
    zone.have_construction = p[16] == "true";
    let (wx, wy): (i32, i32) = (parse(p[13])?, parse(p[14])?);
    let water = p[17] == "water";
    world.chunks.clear();
    world.chunks.insert((wx, wy), (true, water));
    let chunk = StoryChunk {
        wx,
        wy,
        has_vehicles: false,
        has_water_square: water,
    };
    let _ = writeln!(
        o,
        "canAdd={}",
        can_add_random_car_crash(&zone, wx, wy, false)
    );
    let (res, data) = do_random_story(reg, rvs, world, &mut rand, &zone, chunk, false);
    let spawn = match data {
        None => "null".to_string(),
        Some(d) => format!(
            "{} {} {} {} {} {} {} {}",
            reg.randomized_vehicle_story_list[d.story].class_name(),
            hex(d.spawn_x),
            hex(d.spawn_y),
            hex(d.direction),
            d.x1,
            d.y1,
            d.x2,
            d.y2
        ),
    };
    let list: Vec<&RandomizedStory> = reg.randomized_vehicle_story_list.iter().collect();
    let _ = writeln!(
        o,
        "result={res} spawn={spawn} total={} map={} draws={} trace={}",
        rvs.total_chance,
        sorted_map(&list, &rvs.map),
        rand.id(),
        trace(world)
    );
    let mut bits = String::new();
    let mut debug = Vec::new();
    for (i, s) in reg.randomized_vehicle_story_list.iter_mut().enumerate() {
        bits.push(if vehicle_story::is_valid(s, world, &zone, chunk, false) {
            '1'
        } else {
            '0'
        });
        let v = s.vehicle().cloned().unwrap_or_default();
        debug.push(format!(
            "  debug {i} {} horizontal={} zoneWidth={}",
            q(&s.base.debug_line),
            v.horizontal_zone,
            v.zone_width
        ));
    }
    let _ = writeln!(o, "valid {bits} draws={}", rand.id());
    for d in debug {
        let _ = writeln!(o, "{d}");
    }
    world.chunks.clear();
    Ok(())
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("storyselect") if a.len() == 4 => storyselect(Path::new(&a[2]), &a[3]),
        _ => return None,
    })
}
