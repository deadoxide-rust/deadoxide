//! Oracle case `zombiesense` (tools/oracle.d/1990-zombiesense.sh), paired with `tests/original_probe/ZombieSenseProbe.java`.
use std::fmt::Write as _;
use std::path::Path;

use super::zombieai::bent_fence_names;
use crate::common::{zombie_anim_assets, zombie_chunks_blocks, zombie_survivors, ZombieGrid};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;

/// Oracle case `zombiesense` matching `tests/original_probe/ZombieSenseProbe.java`.
pub fn zombiesense(root: &Path) -> Result<String, String> {
    use std::rc::Rc;
    use zomboid_engine::java::{float_to_string as fl, Random};
    use zomboid_engine::zombie::ai::zombie_group_manager::{ZombieGroupConfig, ZombieGroupManager};
    use zomboid_engine::zombie::characters::iso_zombie::{IsoZombie, Lore, ZombieWorld};
    use zomboid_engine::zombie::characters::iso_zombie_sense::{
        get_weather_hearing_multiplier, SenseWorldContext,
    };
    use zomboid_engine::zombie::characters::iso_zombie_sp::{
        PlayerStandIn, SinglePlayerWorld, SpRead,
    };
    use zomboid_engine::zombie::core::math::pz_math;
    use zomboid_engine::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
    use zomboid_engine::zombie::erosion::season::erosion_season::erosion_main_season;
    use zomboid_engine::zombie::game_time::GameTime;
    use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
    use zomboid_engine::zombie::iso::vector2::Vector2;
    use zomboid_engine::zombie::world_sound_manager::{
        SoundSource, WorldSoundEffect, WorldSoundManager,
    };

    let survivors = zombie_survivors(root)?;
    let assets = zombie_anim_assets(root, true)?;
    let (chunks, alias, sprites) = zombie_chunks_blocks(root, &[(1034, 1458)])?;
    let alias = Rc::new(alias);
    let sprites = Rc::new(sprites);
    let bent_fence_tiles = Rc::new(bent_fence_names(root)?);
    let scripts = zomboid_engine::zombie::scripting::script_manager::ScriptManager::load(root)?;
    let game_sounds = Rc::new(scripts.game_sounds.clone());
    let grid = ZombieGrid::new(&chunks);

    let make_spw = |px: f32, py: f32| SinglePlayerWorld {
        player: PlayerStandIn {
            x: px,
            y: py,
            z: 0.0,
            width: 0.24,
            health: 1.0,
            critical_hit: false,
            dead: Default::default(),
        },
        bodies: Rc::from([]),
        could_see: false,
        sound_disabled: false,
        damage_assets: Rc::new(std::collections::HashMap::new()),
        clothing_degradation: 3,
        loaded_chunks: chunks.iter().map(|c| (c.wx, c.wy)).collect(),
        alias: alias.clone(),
        sprites: sprites.clone(),
        zombie_object_id: 1,
        game_sounds: Some(game_sounds.clone()),
        blood_level: 3,
        corpses: Default::default(),
        thump: Default::default(),
        thump_no_chasing: false,
        trigger_house_alarm: false,
        zombies_fence_lunge: true,
        fence_damage_multiplier: 1.0,
        broken_fences: None,
        bent_fences: None,
        square_zombies: Default::default(),
        fence_thumpers_required: 3,
        bent_fence_tiles: Some(bent_fence_tiles.clone()),
        crowd: Default::default(),
        attackers: Vec::new(),
        vehicles: Default::default(),
        dropped_items: None,
        ragdolls: None,
    };

    let make_world = |seed: i64, lore: Lore, spw: SinglePlayerWorld| {
        let mut outfit_rng = OutfitRng::default();
        outfit_rng.set_seed(seed);
        ZombieWorld {
            player_combat: None,
            floor_blood: Vec::new(),
            giblets: Vec::new(),
            rand: RandAbstract::new(Random::new(seed)),
            outfit_rng,
            lore,
            survivors: survivors.clone(),
            survivor_id_count: 0,
            multiplier: 0.8,
            raining: false,
            anim_assets: Some(assets.clone()),
            sp: Some(spw),
        }
    };

    let default_lore = || Lore {
        speed: 2,
        sprinter_percentage: 33,
        strength: 2,
        cognition: 3,
        door_opening_percentage: 33,
        crawl_under_vehicle: 5,
        memory: 2,
        sight: 2,
        hearing: 2,
        active_only: 1,
        zombies_fall_damage: 1.0,
        disable_fake_dead: 1,
    };

    let zombie_snap = |z: &IsoZombie, rd: &SpRead| -> Result<String, String> {
        let ai = z.current_state.map_or("null", |s| s.name());
        let ctx = z.anim.as_ref().map_or_else(
            || "null".to_string(),
            |a| a.action_context.get_current_state_name(),
        );
        let tv = z
            .sp_get_variable("turnalertedvalue", rd)
            .and_then(|v| v.get_value_string())
            .unwrap_or_else(|| "-".to_string());
        let lhs = match z.sp.last_heard_sound {
            Some([x, y, z]) => format!("{x},{y},{z}"),
            None => "-".to_string(),
        };
        let walk_type = z.walk_type.as_deref().unwrap_or("null");
        Ok(format!(
            "ai={ai} ctx={ctx} x={} y={} dir={} look={} alerted={} tv={tv} target={} goal={} pt={},{} lhs={lhs} sa={} sat={} srd={} tsrs={} repath={} inactive={} speed={}:{walk_type}:{}",
            fl(z.character.moving.x),
            fl(z.character.moving.y),
            IsoDirections::from_index(z.character.moving.dir).name(),
            fl(z.look_angle_radians()),
            z.sp.alerted,
            if z.sp.target { "player" } else { "-" },
            z.path.goal.name(),
            fl(z.path.target_x),
            fl(z.path.target_y),
            fl(z.sp.sense.sound_attract),
            fl(z.sp.sense.sound_attract_timeout),
            fl(z.sp.sense.sound_react_delay),
            fl(z.time_since_respond_to_sound),
            fl(z.allow_repath_delay),
            z.inactive,
            z.speed_type,
            fl(z.speed_mod),
        ))
    };

    let mut sb = String::new();

    // Section 1: sound
    let _ = writeln!(sb, "SECTION sound");
    {
        let spw = make_spw(8280.5, 11670.5);
        let mut world = make_world(1001, default_lore(), spw.clone());
        let mut z = IsoZombie::new(&mut world)?;
        z.place(8280.5, 11670.5, 0.0);
        z.sp.current = Some((8280, 11670, 0));
        let sq_out = grid.get_grid_square(8280, 11670, 0).ok_or("no sq_out")?;
        let sq_in = grid.get_grid_square(8285, 11668, 0).ok_or("no sq_in")?;
        let _ = writeln!(
            sb,
            "ROOMS out={} in={}",
            sq_out.room.is_some(),
            sq_in.room.is_some()
        );
        let mut wsm = WorldSoundManager::default();
        let has_chunk = |wx: i32, wy: i32| spw.loaded_chunks.contains(&(wx, wy));
        let s1 = wsm.add_sound_simple(
            SoundSource::Player,
            8282,
            11670,
            0,
            20,
            40,
            true,
            0.0,
            1.0,
            false,
            2,
            has_chunk,
            &mut |_| {},
        );
        let s2 = wsm.add_sound_simple(
            SoundSource::Object(1),
            8285,
            11668,
            0,
            25,
            60,
            false,
            2.0,
            1.0,
            false,
            2,
            has_chunk,
            &mut |_| {},
        );
        let s3 = wsm.add_sound_simple(
            SoundSource::Object(2),
            8283,
            11670,
            0,
            15,
            30,
            false,
            0.0,
            1.0,
            true,
            2,
            has_chunk,
            &mut |_| {},
        );
        for hearing in [1, 2, 3] {
            z.hearing = hearing;
            for (rain, fog) in [(0.0f32, 0.0f32), (0.6, 0.2), (1.0, 0.5)] {
                let weather = get_weather_hearing_multiplier(rain, fog);
                let hm = WorldSoundManager::get_hearing_multiplier_zombie(z.hearing, 1.0, weather);
                let a1 = wsm.get_sound_attract(s1, 8280.5, 11670.5, 0.0, hm, &grid);
                let a2 = wsm.get_sound_attract(s2, 8280.5, 11670.5, 0.0, hm, &grid);
                let a3 = wsm.get_sound_attract(s3, 8280.5, 11670.5, 0.0, hm, &grid);
                let big = wsm.get_biggest_sound_zomb(
                    8280,
                    11670,
                    0,
                    true,
                    z.sp.current,
                    hm,
                    &grid,
                    false,
                );
                let big_idx = if big.sound_id == s1 {
                    1
                } else if big.sound_id == s2 {
                    2
                } else if big.sound_id == s3 {
                    3
                } else {
                    0
                };
                let stress = wsm.get_stress_from_sounds(8280, 11670, 0);
                let _ = writeln!(
                    sb,
                    "ATTRACT h={hearing} r={} f={} a1={} a2={} a3={} big={big_idx}:{} stress={}",
                    fl(rain),
                    fl(fog),
                    fl(a1),
                    fl(a2),
                    fl(a3),
                    fl(big.attract),
                    fl(stress),
                );
            }
        }
        let s1_id = s1.ok_or("s1")?;
        for u in 1..=17 {
            wsm.update(false);
            let life1 = wsm.get(s1_id).map_or(-1, |s| s.life);
            let chunk_len = wsm
                .chunk_sounds
                .get(&(8280i32.div_euclid(8), 11670i32.div_euclid(8)))
                .map_or(0, Vec::len);
            let _ = writeln!(
                sb,
                "DECAY u={u} list={} life1={life1} chunk={chunk_len}",
                wsm.sound_list.len()
            );
        }
    }

    // 1b: RespondToSound + ZombieTurnAlerted + WalkTowardState
    let sound_cases = [
        (
            2001i64,
            140usize,
            (8280.5f32, 11670.5f32),
            (8282i32, 11670i32),
            25i32,
            50i32,
            false,
            2i32,
            0.0f32,
            0.0f32,
        ),
        (
            2002,
            140,
            (8280.5, 11670.5),
            (8278, 11670),
            25,
            50,
            false,
            2,
            0.0,
            0.0,
        ),
        (
            2003,
            140,
            (8280.5, 11670.5),
            (8280, 11668),
            25,
            50,
            false,
            2,
            0.0,
            0.0,
        ),
        (
            2004,
            140,
            (8280.5, 11670.5),
            (8280, 11673),
            25,
            50,
            false,
            1,
            0.5,
            0.2,
        ),
        (
            2005,
            140,
            (8280.5, 11670.5),
            (8283, 11670),
            25,
            50,
            true,
            2,
            0.0,
            0.0,
        ),
        (
            2006,
            140,
            (8280.5, 11670.5),
            (8275, 11670),
            30,
            80,
            true,
            2,
            0.0,
            0.0,
        ),
        // a wall in between: the heard position is off by Math.random
        (
            2007,
            140,
            (8280.5, 11670.5),
            (8285, 11668),
            25,
            50,
            false,
            2,
            0.0,
            0.0,
        ),
        (
            2008,
            140,
            (8280.5, 11670.5),
            (8285, 11668),
            40,
            50,
            false,
            2,
            0.8,
            0.0,
        ),
        (
            2009,
            140,
            (8280.5, 11670.5),
            (8285, 11668),
            40,
            50,
            false,
            1,
            0.8,
            0.0,
        ),
        (
            2010,
            140,
            (8280.5, 11670.5),
            (8285, 11668),
            60,
            50,
            false,
            3,
            0.8,
            0.0,
        ),
    ];
    for &(seed, ticks, (zx, zy), (sx, sy), rad, vol, rep, hearing, rain, fog) in &sound_cases {
        let mut lore = default_lore();
        lore.hearing = hearing;
        let spw = make_spw(8290.5, 11675.5);
        let mut world = make_world(seed, lore, spw.clone());
        let mut z = IsoZombie::new(&mut world)?;
        z.place(zx, zy, 0.0);
        z.sp.current = Some((pz_math::fastfloor(zx), pz_math::fastfloor(zy), 0));
        let mut wsm = WorldSoundManager::default();
        let sense = SenseWorldContext {
            climate_rain: rain,
            climate_fog: fog,
            ..Default::default()
        };
        let label = format!(
            "{seed}:{ticks}:{},{}:{sx},{sy}:{rad}:{vol}:{}:{hearing}:{}:{}",
            fl(zx),
            fl(zy),
            i32::from(rep),
            fl(rain),
            fl(fog)
        );
        let _ = writeln!(sb, "SOUNDCASE {label} initDraws={}", world.rand.id());
        // java.lang.Math.random, seeded by the probe
        let mut math = Random::new(seed);
        let mut prev = world.rand.id();
        for t in 1..=ticks {
            if t == 10 || (rep && t % 15 == 10) {
                let has_chunk = |wx: i32, wy: i32| spw.loaded_chunks.contains(&(wx, wy));
                if rep {
                    wsm.add_sound_simple(
                        SoundSource::Object(1),
                        sx,
                        sy,
                        0,
                        rad,
                        vol,
                        false,
                        0.0,
                        1.0,
                        true,
                        hearing,
                        has_chunk,
                        &mut |_| {},
                    );
                } else {
                    wsm.add_sound_simple(
                        SoundSource::Player,
                        sx,
                        sy,
                        0,
                        rad,
                        vol,
                        false,
                        0.0,
                        1.0,
                        false,
                        hearing,
                        has_chunk,
                        &mut |_| {},
                    );
                }
            }
            wsm.update(false);
            let mut hearing_cb =
                |zom: &mut IsoZombie, w: &mut ZombieWorld, rd: &SpRead| -> Result<(), String> {
                    zom.respond_to_sound(&wsm, &sense, w, rd, &mut || math.next_double())
                };
            z.tick_sp_update_with_hearing(&mut world, &grid, Some(&mut hearing_cb))?;
            z.tick_sp_postupdate(&mut world, &grid)?;
            let d = world.rand.id();
            let rd = SpRead::new(&grid, &spw);
            let _ = writeln!(sb, "T {t} d={} {}", d - prev, zombie_snap(&z, &rd)?);
            prev = d;
        }
    }

    // 1c: what addSound starts elsewhere (OnWorldSound, the noise that closes fish points)
    let _ = writeln!(sb, "SECTION soundeffects");
    {
        let mut wsm = WorldSoundManager::default();
        for (source, name) in [
            (SoundSource::Player, "player"),
            (SoundSource::Zombie(0), "zombie"),
            (SoundSource::None, "null"),
        ] {
            for radius in [0, 5, 13, 60] {
                let mut effects = Vec::new();
                let id = wsm.add_sound_simple(
                    source,
                    8280,
                    11670,
                    0,
                    radius,
                    40,
                    false,
                    0.0,
                    1.0,
                    false,
                    2,
                    |_, _| false,
                    &mut |e| effects.push(e),
                );
                let _ = writeln!(sb, "ADD {name} r={radius} made={}", id.is_some());
                for e in effects {
                    match e {
                        WorldSoundEffect::OnWorldSound {
                            x,
                            y,
                            z,
                            radius,
                            volume,
                            ..
                        } => {
                            let _ = writeln!(sb, "EVENT {x} {y} {z} {radius} {volume} {name}");
                        }
                        WorldSoundEffect::FishNoise { x, y, radius } => {
                            let _ = writeln!(sb, "FISH {x} {y} {radius}");
                        }
                        // n_worldSound is native: not observed by the probe
                        WorldSoundEffect::Population { .. } => {}
                    }
                }
            }
        }
    }

    // Section 2: spotted (spottedNew & spottedOld)
    let _ = writeln!(sb, "SECTION spotted");
    let spot_cases = [
        (
            3001i64, 8280.5f32, 11670.5f32, 8284.5f32, 11670.5f32, 2i32, 0.8f32, 0.0f32, 0.0f32,
            false, 0i32, false, false, false, 0.0f32, 0i32, false,
        ),
        (
            3002, 8280.5, 11670.5, 8282.5, 11670.5, 1, 1.0, 0.0, 0.0, false, 0, true, false, true,
            1.0, 2, false,
        ),
        (
            3003, 8280.5, 11670.5, 8285.5, 11670.5, 3, 0.3, 0.7, 0.4, true, 5, false, false, true,
            0.5, 1, false,
        ),
        (
            3004, 8280.5, 11670.5, 8276.5, 11670.5, 2, 0.5, 0.0, 0.0, true, 10, false, false, true,
            0.05, 1, false,
        ),
        (
            3005, 8280.5, 11670.5, 8285.5, 11668.5, 2, 0.5, 0.0, 0.0, true, 3, false, true, true,
            0.02, 0, false,
        ),
        (
            3006, 8280.5, 11670.5, 8283.5, 11670.5, 2, 0.2, 0.0, 0.0, false, 0, false, false,
            false, 0.0, 0, true,
        ),
        (
            3007, 8280.5, 11670.5, 8284.5, 11669.5, 2, 0.7, 0.0, 0.0, true, 4, false, false, true,
            0.05, 0, false,
        ),
    ];
    for logic_new in [true, false] {
        for (
            ci,
            &(
                seed,
                zx,
                zy,
                px,
                py,
                sight,
                light,
                rain,
                fog,
                sneak,
                sneak_lvl,
                run,
                aim,
                just_moved,
                mov_len,
                trait_id,
                forced,
            ),
        ) in spot_cases.iter().enumerate()
        {
            let mut lore = default_lore();
            lore.sight = sight;
            let spw = make_spw(px, py);
            let mut world = make_world(seed, lore, spw.clone());
            let mut z = IsoZombie::new(&mut world)?;
            z.place(zx, zy, 0.0);
            z.sp.current = Some((pz_math::fastfloor(zx), pz_math::fastfloor(zy), 0));
            z.tick_sp_update(&mut world, &grid)?;
            z.tick_sp_postupdate(&mut world, &grid)?;
            let mut sense = SenseWorldContext {
                climate_rain: rain,
                climate_fog: fog,
                climate_daylight: 0.8,
                climate_ambient: 0.6,
                climate_view_dist: 20.0,
                view_dist_max: 42.0,
                render_ambient: 0.7,
                // Server GameTime default fpsMultiplier = 1.0 -> 0.016666668F
                realworld_seconds_since_last_update: 0.016_666_668,
                spotted_logic: logic_new,
                player_light_rgb: (light, light, light),
                zombie_light_rgb: (light, light, light),
                square_can_see: true,
                square_could_see: true,
                player_movement_last_frame: Vector2::new(mov_len, 0.0),
                player_running: run,
                player_sneaking: sneak,
                player_aiming: aim,
                player_just_moved: just_moved,
                player_sneak_level: sneak_lvl,
                player_inconspicuous: trait_id == 1,
                player_conspicuous: trait_id == 2,
                ..Default::default()
            };
            let _ = writeln!(
                sb,
                "SPOTCASE logic={} ci={ci} initDraws={}",
                if logic_new { "new" } else { "old" },
                world.rand.id()
            );
            let mut prev = world.rand.id();
            let rd = SpRead::new(&grid, &spw);
            for call in 1..=12 {
                sense.player_seen_this_frame = false;
                sense.player_could_be_seen_this_frame = false;
                sense.player_targeted_by_zombie = false;
                let sxp0 = sense.player_sneak_xp;
                let lxp0 = sense.player_lightfoot_xp;
                z.spotted_sp(forced, &mut sense, &mut world, &rd)?;
                let d = world.rand.id();
                let sxp = i32::from(sense.player_sneak_xp > sxp0);
                let lxp = i32::from(sense.player_lightfoot_xp > lxp0);
                let _ = writeln!(
                    sb,
                    "S {call} d={} vr={} seen={} could={} targ={} sxp={sxp} lxp={lxp} ztarg={} canSee={} bonus={} tseen={} ltx={},{},{} repath={} ssd={} goal={}",
                    d - prev,
                    fl(z.sp.sense.vision_radius_result),
                    sense.player_seen_this_frame,
                    sense.player_could_be_seen_this_frame,
                    sense.player_targeted_by_zombie,
                    z.sp.target,
                    z.sp.can_see_target,
                    fl(z.bonus_spot_time),
                    fl(z.sp.target_seen_time),
                    z.sp.last_target_seen_x,
                    z.sp.sense.last_target_seen_y,
                    z.sp.sense.last_target_seen_z,
                    fl(z.allow_repath_delay),
                    z.sp.sense.spot_sound_delay,
                    z.path.goal.name(),
                );
                prev = d;
            }
        }
    }

    // Section 3: groups
    let _ = writeln!(sb, "SECTION groups");
    {
        let cfg = ZombieGroupConfig {
            rally_group_size: 4,
            rally_group_size_variance: 25,
            rally_travel_distance: 20,
            rally_group_separation: 10,
            rally_group_radius: 3,
        };
        let spw = make_spw(8295.5, 11678.5);
        let mut world = make_world(4001, default_lore(), spw.clone());
        let pos = [
            (8276.5f32, 11670.5f32),
            (8281.5, 11670.5),
            (8277.5, 11674.5),
            (8282.5, 11674.5),
            (8275.5, 11675.5),
        ];
        let mut zs = Vec::new();
        for (zx, zy) in pos {
            let mut z = IsoZombie::new(&mut world)?;
            z.place(zx, zy, 0.0);
            z.sp.current = Some((pz_math::fastfloor(zx), pz_math::fastfloor(zy), 0));
            for _ in 0..6 {
                z.tick_sp_update(&mut world, &grid)?;
                z.tick_sp_postupdate(&mut world, &grid)?;
            }
            z.time_since_seen_flesh = 3000.0;
            z.time_since_respond_to_sound = 3000.0;
            zs.push(z);
        }
        let _ = writeln!(sb, "GROUPINIT draws={}", world.rand.id());
        let mut prev = world.rand.id();
        let mut zgm = ZombieGroupManager::default();
        let mut world_age = 10.0f32;
        let rd = SpRead::new(&grid, &spw);
        let is_valid_chunk = |cx: i32, cy: i32| cx >= 0 && cy >= 0;
        for step in 1..=65 {
            if step == 35 {
                world_age = 10.5;
            }
            if step == 20 {
                zs[0].sp.target = true;
                zs[4].sp.target = true;
            }
            if step == 22 {
                zs[0].sp.target = false;
                zs[4].sp.target = false;
            }
            zgm.preupdate(
                world.thirty_fps_multiplier(),
                &cfg,
                zs.as_mut_slice(),
                &grid,
                |_| false,
            );
            for i in 0..zs.len() {
                zgm.update(
                    i,
                    zs.as_mut_slice(),
                    &cfg,
                    world_age,
                    5.0,
                    &mut world.rand,
                    &rd,
                    false,
                    is_valid_chunk,
                )?;
            }
            let d = world.rand.id();
            let _ = write!(
                sb,
                "G {step} d={} tc={} ng={}",
                d - prev,
                fl(zgm.tick_count),
                zgm.groups.len()
            );
            for (gi, g) in zgm.groups.iter().enumerate() {
                let _ = write!(
                    sb,
                    " [g{gi} sz={} fac={} spr={}]",
                    g.size(),
                    fl(g.ideal_size_factor),
                    fl(g.last_spread_out_time)
                );
            }
            for (i, z) in zs.iter().enumerate() {
                let gi = z.sp.sense.group_id.map_or(-1i32, |id| id as i32);
                let _ = write!(
                    sb,
                    " z{i}=g{gi}:{}:{},{}",
                    z.path.goal.name(),
                    fl(z.path.target_x),
                    fl(z.path.target_y)
                );
            }
            sb.push('\n');
            prev = d;
        }
    }

    // Section 4: activephase
    let _ = writeln!(sb, "SECTION activephase");
    {
        let mut season = erosion_main_season(3, 1);
        season.set_day(8, 6, 1993);
        let dawn = season.get_dawn();
        let dusk = season.get_dusk();
        let _ = writeln!(
            sb,
            "SEASON year=1993 month=6 day=8 dawn={} dusk={}",
            fl(dawn),
            fl(dusk)
        );
        let mut gt = GameTime::default();
        for active_only in [1, 2, 3] {
            for cycle in [1, 2, 3] {
                for tod in [2.0f32, dawn - 0.1, dawn, 12.0, dusk, dusk + 0.1, 23.0] {
                    gt.time_of_day = tod;
                    let is_day = gt.is_day(cycle, dawn, dusk);
                    let is_night = gt.is_night(cycle, dawn, dusk);
                    let act = gt.is_zombie_activity_phase(active_only, cycle, dawn, dusk);
                    let inact = gt.is_zombie_inactivity_phase(active_only, cycle, dawn, dusk);
                    let _ = writeln!(
                        sb,
                        "PHASE ao={active_only} cy={cycle} tod={} day={is_day} night={is_night} act={act} inact={inact}",
                        fl(tod)
                    );
                }
            }
        }
        // Live makeInactive across day -> night -> day with ActiveOnly=2, Speed=4, SprinterPercentage=50
        let mut lore = default_lore();
        lore.active_only = 2;
        lore.speed = 4;
        lore.sprinter_percentage = 50;
        let spw = make_spw(8290.5, 11675.5);
        let mut world = make_world(5001, lore, spw.clone());
        gt.time_of_day = 12.0;
        let init_inactive = gt.is_zombie_inactivity_phase(2, 1, dawn, dusk);
        // IsoZombie.<init> sets inactive before DoZombieStats
        let mut z = {
            let mut z = IsoZombie::new_with_inactivity(&mut world, init_inactive)?;
            z.place(8280.5, 11670.5, 0.0);
            z.sp.current = Some((8280, 11670, 0));
            z
        };
        let rd = SpRead::new(&grid, &spw);
        let _ = writeln!(
            sb,
            "INACT init d={} {}",
            world.rand.id(),
            zombie_snap(&z, &rd)?
        );
        let mut prev = world.rand.id();
        for (i, tod) in [12.0f32, 22.0, 22.5, 10.0, 10.5, 23.0].iter().enumerate() {
            gt.time_of_day = *tod;
            let want_inactive = gt.is_zombie_inactivity_phase(2, 1, dawn, dusk);
            z.make_inactive(want_inactive, &mut world)?;
            z.tick_sp_update(&mut world, &grid)?;
            z.tick_sp_postupdate(&mut world, &grid)?;
            let d = world.rand.id();
            let rd = SpRead::new(&grid, &spw);
            let _ = writeln!(
                sb,
                "INACT step={i} tod={} d={} {}",
                fl(*tod),
                d - prev,
                zombie_snap(&z, &rd)?
            );
            prev = d;
        }
    }

    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("zombiesense") if a.len() == 3 => zombiesense(Path::new(&a[2])),
        _ => return None,
    })
}
