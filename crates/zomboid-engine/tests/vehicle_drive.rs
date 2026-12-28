//! A car on a flat street: it comes to the world, the game's Lua sees it, the player gets in, starts it, turns on the
//! headlights and drives off. Next to it a police car flashes.
//! Needs the installation, its PZBullet64 library and a save of the real game in profile/Saves/Sandbox.
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::lighting_lights::MovingLights;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::vehicles::car_controller::DrivingKeys;
use zomboid_engine::zombie::lua::vehicles::host::{ChunkShape, VehicleFrame, VehicleHost};
use zomboid_engine::zombie::lua::vehicles::{
    Cx, Ground, GroundSquare, HitObject, NearBuilding, SquareContainer,
};
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::vehicles::spawned_vehicle::SpawnedVehicle;

/// A street without end
struct Street;

impl Ground for Street {
    fn square(&self, _: i32, _: i32, z: i32) -> Option<GroundSquare> {
        (z == 0).then(|| GroundSquare {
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
        Vec::new()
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

/// IsoChunk.updatePhysicsForLevel of a chunk that is all floor (PhysicsShapes.Floor, sent as its ordinal + 1)
fn floor((wx, wy): (i32, i32)) -> ChunkShape {
    let mut command = vec![8u8];
    for v in [wx, wy, 0, 0, 0] {
        command.extend((v as i16).to_le_bytes());
    }
    for (y, x) in (0..64u8).map(|i| (i / 8, i % 8)) {
        command.extend([x, y, 1, 7]);
    }
    command.extend([0xff, 0xff]);
    ChunkShape {
        chunk: (wx, wy),
        levels: (0, 0),
        level: 0,
        command,
    }
}

/// The first save of the real game, copied to `cache` as the latest one.
fn copy_save(root: &Path, cache: &Path) -> Option<PathBuf> {
    let mut saves: Vec<_> =
        std::fs::read_dir(root.join("project_zomboid_rust/profile/Saves/Sandbox"))
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.join("map_ver.bin").is_file() && p.join("players.db").is_file())
            .collect();
    saves.sort();
    let to = cache.join("Saves/Sandbox/R");
    std::fs::create_dir_all(&to).expect("save dir");
    let files = std::fs::read_dir(saves.first()?).expect("the save");
    for e in files.flatten().filter(|e| e.path().is_file()) {
        // the cars of the save stay out: the test brings its own
        if e.file_name() != "vehicles.db" {
            std::fs::copy(e.path(), to.join(e.file_name())).expect("copy");
        }
    }
    std::fs::write(cache.join("latestSave.ini"), "R\nSandbox\n").expect("latestSave.ini");
    Some(to)
}

#[test]
fn a_car_is_entered_started_and_driven() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    );
    let cache = std::env::temp_dir().join(format!("pz-vehicle-drive-{}", std::process::id()));
    let save = root
        .join("media/lua")
        .is_dir()
        .then(|| copy_save(&root, &cache));
    let Some(save) = save.flatten() else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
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
    let (x, y) = {
        let p = player.player.borrow();
        (p.character.moving.x, p.character.moving.y)
    };
    let statics = Rc::clone(&s.lm.statics);
    let world = &statics.state.vehicles;
    *world.ground.borrow_mut() = Some(Rc::new(Street));

    // the car stands three squares east of the player, on the middle of its chunk map
    let (cx, cy) = ((x as i32).div_euclid(8), (y as i32).div_euclid(8));
    let window = [cx - 6, cy - 6, 13];
    let bounds = [
        cx.div_euclid(32) - 1,
        cy.div_euclid(32) - 1,
        cx.div_euclid(32) + 1,
        cy.div_euclid(32) + 1,
    ];
    let scripts = ScriptManager::load(&root).expect("scripts");
    let mut rand = RandAbstract::new(Random::new(1));
    let mut spawn = |name: &str, at: [f32; 3]| {
        let mut all = scripts.vehicles.iter();
        let script = all.find(|v| v.get_full_name() == name).expect(name);
        let mut car = SpawnedVehicle::new(&mut rand);
        car.set_script(script, &mut rand);
        car.set_skin_index(0, 1);
        car.set_angle(0.0);
        car.set_position(at, [bounds[0] * 256, bounds[1] * 256].map(|v| v as f32));
        (((at[0] / 8.0) as i32, (at[1] / 8.0) as i32), vec![car])
    };
    let car = spawn("Base.CarNormal", [x + 3.0, y, 0.0]);
    // behind the car, which drives towards +y: ahead of it, it is rammed within the 3 s of the throttle below
    let police = spawn("Base.CarLightsMuldraughPolice", [x + 3.0, y - 16.0, 0.0]);

    let chunks: Vec<_> = (0..13 * 13)
        .map(|i| (window[0] + i % 13, window[1] + i / 13))
        .collect();
    let mut host = VehicleHost::new(&root, &save, false);
    let mut now_ms = 1_000_000;
    let mut step = |host: &mut VehicleHost, s: &mut MenuSession, first: VehicleFrame, keys| {
        now_ms += 17;
        host.step(
            s,
            VehicleFrame {
                window: if first.window[2] == 0 {
                    window
                } else {
                    first.window
                },
                bounds,
                keys,
                now_ms,
                seat_clips: [0.5, 0.5],
                ..first
            },
        );
    };
    let first = VehicleFrame {
        loaded: chunks.clone(),
        shapes: chunks.into_iter().map(floor).collect(),
        spawned: vec![car, police],
        ..Default::default()
    };
    let none = DrivingKeys::default();
    step(&mut host, &mut s, first, none);
    for _ in 0..600 {
        if host.has_physics() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        step(&mut host, &mut s, VehicleFrame::default(), none);
    }
    assert!(host.has_physics(), "{:?}", world.log.borrow());
    let parked = world.vehicles.borrow()[0].clone();
    for _ in 0..60 {
        step(&mut host, &mut s, VehicleFrame::default(), none);
        // BaseVehicle.setPhysicsActive: a new vehicle has 3 seconds to settle
        assert!(parked.physics_enable.get() && !parked.is_static.get());
    }

    // VehicleUtils.createPartInventoryItem: every part whose script names item types holds one
    s.run_lua(
        "local vs = getCell():getVehicles() local bare = {} \
         for j = 0, vs:size() - 1 do local v = vs:get(j) \
           for i = 0, v:getPartCount() - 1 do local part = v:getPartByIndex(i) local t = part:getItemType() \
             if t and not t:isEmpty() and not part:getInventoryItem() then \
               bare[#bare + 1] = v:getScriptName() .. ':' .. part:getId() end end end \
         assert(#bare == 0, table.concat(bare, ' '))",
    )
    .expect("parts with their items");

    // the Lua's own view of it, then the seat and the engine
    s.run_lua(
        "local v = getCell():getVehicles():get(0) local p = getSpecificPlayer(0) \
         assert(v:getScriptName() == 'Base.CarNormal' and v:getPartById('Engine'), 'parts') \
         v:repair() v:cheatHotwire(true, false) \
         assert(v:enter(0, p) and v:getDriver() == p and p:getVehicle() == v, 'seat') \
         v:tryStartEngine()",
    )
    .expect("in the car");
    for _ in 0..300 {
        step(&mut host, &mut s, VehicleFrame::default(), none);
    }
    s.run_lua("assert(getCell():getVehicles():get(0):isEngineRunning())")
        .expect("the engine runs");

    // the headlights: with nothing on the vehicles throw no light
    assert_eq!(host.lights(&mut s), MovingLights::default());
    s.run_lua(
        "local v = getCell():getVehicles():get(0) v:setHeadlightsOn(true) \
         for _, id in ipairs{'HeadlightLeft', 'HeadlightRight', 'HeadlightRearLeft'} do \
           Vehicles.Update.Headlight(v, v:getPartById(id), 0) end \
         local p = getCell():getVehicles():get(1) p:repair() p:setLightbarLightsMode(1)",
    )
    .expect("the lights on");
    let v = world.vehicles.borrow()[0].clone();
    let torches = host.lights(&mut s).torches;
    assert_eq!(torches.len(), 3, "{torches:?}");
    let (at, ahead) = (v.xyz(), v.get_forward_vector());
    for t in &torches {
        // the numbers of Vehicles.Create.Headlight for a part in full condition
        let rear = t.g == 0.2;
        let want = if rear { (3.0, 0.2) } else { (36.0, 0.75) };
        assert_eq!((t.dist, t.strength), want, "{t:?}");
        assert_eq!((t.cone, t.dot, t.focusing), (true, 0.75, 20), "{t:?}");
        // each shines away from the car, from its own end
        let forward = (t.x - at.0) * ahead.x + (t.y - at.1) * ahead.z;
        assert_eq!(forward < 0.0, rear, "{t:?}");
        assert!(t.angle_x * (t.x - at.0) + t.angle_y * (t.y - at.1) > 1.0);
    }

    // the lightbar: a second of its first mode is one side, then the other, never both
    let police = world.vehicles.borrow()[1].clone();
    let mut colours = Vec::new();
    for _ in 0..59 {
        step(&mut host, &mut s, VehicleFrame::default(), none);
        let lamps = host.lights(&mut s).lamps;
        assert!(lamps.len() < 2, "{lamps:?}");
        for l in lamps {
            let at = police.square_at();
            assert!((l.x - at.0).abs() <= 1 && (l.y - at.1).abs() <= 1 && l.z == at.2);
            assert_eq!((l.radius, l.active), (8, true));
            if !colours.contains(&l.rgb) {
                colours.push(l.rgb);
            }
        }
    }
    colours.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(colours, [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]);
    s.run_lua("getCell():getVehicles():get(1):setLightbarLightsMode(0)")
        .expect("the lightbar off");
    step(&mut host, &mut s, VehicleFrame::default(), none);
    assert!(host.lights(&mut s).lamps.is_empty());

    let (x0, y0, _) = v.xyz();
    let ahead = DrivingKeys {
        forward: true,
        ..none
    };
    for _ in 0..180 {
        step(&mut host, &mut s, VehicleFrame::default(), ahead);
    }
    let (x1, y1, z1) = v.xyz();
    let speed = v.get_current_speed_km_hour();
    // CarController.control_ForwardNew integrated over 180 steps of 1/60 s: power 4000, gear 1 (x1.5),
    // x(0.3 + rpm/30000) with rpm 750 rising 10 a step, x(1 - speed/200), on the car's mass of 1111 by two driven wheels
    // (the library's choice, seen in it): 37.4 km/h. The original's window, W held
    // on a free street of Rosewood (tests/vehicle_drive_script.lua, mass 1119: things in it): 36.5 at 2.92 s and 39.8 at 3.18 s.
    assert!(
        (35.0..39.0).contains(&speed),
        "{speed} km/h after 3 s; {:?}",
        world.log.borrow()
    );
    assert!((x1 - x0).hypot(y1 - y0) > 3.0, "{x0},{y0} -> {x1},{y1}");
    assert!(z1.abs() < 0.5, "it stays on the street: {z1}");
    // up to 4.67 s, through the gear change: the original does 46.0 km/h at 3.70 s and 55.7 at 4.99 (53.3 between them
    // at 4.67 s). Later the car reaches the end of this test's chunks and CarController brakes (isInvalidChunkAhead).
    for _ in 0..100 {
        step(&mut host, &mut s, VehicleFrame::default(), ahead);
    }
    let speed = v.get_current_speed_km_hour();
    assert!((51.0..55.5).contains(&speed), "{speed} km/h after 4.67 s");
    let brake = DrivingKeys {
        brake: true,
        ..none
    };
    for _ in 0..300 {
        step(&mut host, &mut s, VehicleFrame::default(), brake);
    }
    let speed = v.get_current_speed_km_hour();
    assert!(speed.abs() < 2.0, "{speed} km/h after 5 s of brake");
    // the dashboard radio: on, volume, channel; DeviceData.update turns it off once the battery is flat
    s.run_lua(
        "local v = getCell():getVehicles():get(0) v:shutOff() \
         local d = v:getPartById('Radio'):getDeviceData() d:setIsTurnedOn(true) d:setDeviceVolume(0.5) \
         local c = d:getMinChannelRange() + 200 d:setChannel(c) \
         assert(d:getIsTurnedOn() and d:getDeviceVolume() == 0.5 and d:getChannel() == c, 'radio on')",
    )
    .expect("the radio plays");
    for _ in 0..120 {
        step(&mut host, &mut s, VehicleFrame::default(), none);
    }
    s.run_lua(
        "local v = getCell():getVehicles():get(0) \
         assert(not v:isEngineRunning() and v:getPartById('Radio'):getDeviceData():getIsTurnedOn(), 'still on') \
         VehicleUtils.chargeBattery(v, -1)",
    )
    .expect("on the battery");
    step(&mut host, &mut s, VehicleFrame::default(), none);
    s.run_lua(
        "local d = getCell():getVehicles():get(0):getPartById('Radio'):getDeviceData() \
         assert(not d:getIsTurnedOn(), 'flat') d:setIsTurnedOn(true) assert(not d:getIsTurnedOn(), 'no power')",
    )
    .expect("a flat battery");

    // the player's chunk map leaves an awake car behind before the scene has let go of its chunk: the library has no
    // ground there any more, and the car must not fall
    police.set_physics_active(
        &Cx {
            s: &statics,
            t: &mut s.lm.thread,
        },
        true,
    );
    let height = police.jni_transform.get().origin.y;
    for _ in 0..60 {
        let away = VehicleFrame {
            window: [window[0], window[1] + 9, 13],
            ..Default::default()
        };
        step(&mut host, &mut s, away, none);
    }
    let fell = height - police.jni_transform.get().origin.y;
    assert!(fell.abs() < 0.1, "it fell {fell}");
    // BaseVehicle.addKeyToGloveBox again and again: with and without a key ring, never a NullPointerException
    assert!(
        !world.log.borrow().iter().any(|l| l.contains("trySpawnKey")),
        "{:?}",
        world.log.borrow()
    );
    for _ in 0..60 {
        police.key_spawned.set(0);
        s.run_lua("getCell():getVehicles():get(1):addKeyToGloveBox()")
            .expect("a key in the glove box");
    }
    s.run_lua(
        "local c = getCell():getVehicles():get(1):getPartById('GloveBox'):getItemContainer() \
         local n = c:getItems():size() assert(n >= 60, n)",
    )
    .expect("the keys are there");
    // zombie.iso.IsoGridSquare.checkForIntersectingCrops: a farming object under the car has SFarmingSystem.destroyPlant
    // asked for by its next update, and not once its state is "destroyed" (GlobalObject.destroyThisObject)
    s.run_lua(
        "local sq = getCell():getVehicles():get(0):getSquare() crops = {} \
         SFarmingSystem.destroyPlant = function(square) crops[#crops + 1] = square == sq end \
         SFarmingSystem.instance.system:newObject(sq:getX(), sq:getY(), sq:getZ()):getModData().state = 'seeded'",
    )
    .expect("a plant under the car");
    step(&mut host, &mut s, VehicleFrame::default(), none);
    s.run_lua(
        "assert(#crops == 1 and crops[1], #crops) \
         local sq = getCell():getVehicles():get(0):getSquare() \
         SFarmingSystem.instance.system:getObjectAt(sq):getModData().state = 'destroyed'",
    )
    .expect("the car asked for its destruction");
    step(&mut host, &mut s, VehicleFrame::default(), none);
    s.run_lua("assert(#crops == 1, #crops)")
        .expect("a destroyed plant is left alone");
    // zombie.iso.BentFences.bendFence on a chain-link fence six squares long: the sprites of each stage are those of
    // media/lua/server/Items/BentFences.lua ("bent north, no corner"), and the third bend lays the span down
    s.run_lua(
        "local p = getSpecificPlayer(0) local x, y, z = math.floor(p:getX()) - 9, math.floor(p:getY()) - 4, 0 \
         local function square(i) return getCell():getGridSquare(x + i, y, z) end \
         local row = {} \
         for i = 0, 5 do row[i] = square(i):addTileObject(i % 2 == 0 and 'fencing_01_56' or 'fencing_01_57') end \
         local fences = BentFences.getInstance() assert(not fences:isBentObject(row[2])) \
         for _, first in ipairs{0, 64, 96} do \
           fences:bendFence(row[2], IsoDirections.N) \
           for i = 0, 5 do local name = row[i]:getSprite():getName() \
             assert(name == 'fencing_damaged_02_' .. (first + i), i .. ': ' .. name) end \
           assert(fences:isBentObject(row[2])) \
         end",
    )
    .expect("the fence bends");
    // zombie.vehicles.VirtualVehicleManager: the police car's chunk goes with the siren on. VirtualVehicle.updateWorldSounds
    // keeps drawing zombies (radius 100, volume 60), and the car that comes back still has the siren.
    s.run_lua("getCell():getVehicles():get(1):setLightbarSirenMode(1)")
        .expect("the siren");
    let at = police.square_at();
    let chunk = (at.0.div_euclid(8), at.1.div_euclid(8));
    let count = world.vehicles.borrow().len();
    let gone = VehicleFrame {
        unloaded: vec![chunk],
        ..Default::default()
    };
    step(&mut host, &mut s, gone, none);
    assert_eq!(world.vehicles.borrow().len(), count - 1);
    world.world_sounds.borrow_mut().clear();
    for _ in 0..120 {
        step(&mut host, &mut s, VehicleFrame::default(), none);
    }
    assert!(
        world
            .world_sounds
            .borrow()
            .iter()
            .any(|w| { (w.at[0], w.at[1], w.at[2]) == at && (w.radius, w.volume) == (100, 60) }),
        "no siren from the virtual vehicle"
    );
    let back = VehicleFrame {
        loaded: vec![chunk],
        ..Default::default()
    };
    step(&mut host, &mut s, back, none);
    step(&mut host, &mut s, VehicleFrame::default(), none);
    s.run_lua(&format!(
        "local found = 0 local all = getCell():getVehicles() \
         for i = 0, all:size() - 1 do local v = all:get(i) \
           if math.floor(v:getX()) == {} and math.floor(v:getY()) == {} then \
             found = found + 1 assert(v:getLightbarSirenMode() == 1) end end \
         assert(found == 1, found)",
        at.0, at.1
    ))
    .expect("the police car is back with its siren");
    let _ = std::fs::remove_dir_all(&cache);
}
