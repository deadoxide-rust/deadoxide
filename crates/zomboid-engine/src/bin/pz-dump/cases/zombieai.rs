//! pz-dump zombieai, zombieattack, zombieattackx, zombieclimb, zombiecrawl, zombiecrawlmove, zombiehit, zombiekill, zombieobstacles, zombiestep, zombiethump, ragdoll: moved out of pz-dump.rs unchanged (see `route` for the arms).

use crate::common::{
    anim_options_line, zombie_anim_assets, zombie_chunks_blocks, zombie_sandbox, zombie_survivors,
    zomboid_globals, ZombieGrid,
};
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::org::joml::vector3f::Vector3f;
use zomboid_engine::zombie::characters::iso_zombie::IsoZombie;
use zomboid_engine::zombie::characters::iso_zombie_ragdoll::RagdollContact;
use zomboid_engine::zombie::characters::player_firearm_hit::blood_part;
use zomboid_engine::zombie::core::physics::transform::Transform;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_object::ObjectKind;
use zomboid_engine::zombie::iso::vector2::Vector2;
use zomboid_engine::zombie::lua::vehicles::pedestrians::{hit_of, CarBody, Contacts, Pedestrian};
use zomboid_engine::zombie::lua::vehicles::vehicle::WheelInfo;
use zomboid_engine::zombie::scripting::objects::vehicle_script::VehicleScript;
use zomboid_engine::zombie::vehicles::vehicle_script_of;

/// The player of a `see=1` scenario as `ZombieAiProbe.java` makes it: a newly made `IsoPlayer` outdoors on the ground
/// floor, in the single-player game's clock and the scenario's fixed weather.
fn zombie_player(
    globals: &zomboid_engine::zombie::zomboid_globals::ZomboidGlobals,
    mut sandbox: zomboid_engine::zombie::sandbox_options::SandboxOptions,
    hurt: Option<f32>,
) -> Result<zomboid_engine::zombie::characters::iso_player_combat::PlayerCombat, String> {
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::characters::body_damage::body_sim::{
        BodyWorld, PlayerBody, SquareFacts,
    };
    use zomboid_engine::zombie::characters::iso_player_combat::PlayerCombat;
    use zomboid_engine::zombie::game_time::GameTime;
    use zomboid_engine::zombie::iso::weather::climate_manager::{
        ClimateManager, FLOAT_HUMIDITY, FLOAT_PRECIPITATION_INTENSITY, FLOAT_TEMPERATURE,
    };
    for (name, v) in [
        ("Nutrition", 1.0),
        ("MuscleStrainFactor", 0.7),
        ("WoundInfectionFactor", 1.0),
    ] {
        if !sandbox.set_by_name(name, &Object::Number(v)) {
            return Err(format!("sandbox option {name}"));
        }
    }
    let gt = GameTime {
        multiplier: 1.0,
        minutes_per_day: 90.0,
        time_of_day: 9.0,
        nights_survived: 0,
        ..GameTime::default()
    };
    let mut climate = ClimateManager::default();
    climate.climate_floats[FLOAT_TEMPERATURE].final_value = 22.0;
    climate.climate_floats[FLOAT_PRECIPITATION_INTENSITY].final_value = 0.0;
    climate.climate_floats[FLOAT_HUMIDITY].final_value = 0.5;
    climate.wind_power = 0.0;
    climate.day_light_lagged = 1.0;
    climate.night_lagged = 0.0;
    let mut world = BodyWorld::new(gt, sandbox, globals.clone(), climate, 0);
    world.hydro_power_on = true;
    world.server = false;
    let mut body = PlayerBody::new(world);
    body.ch.current_square = Some(SquareFacts {
        in_room: false,
        have_roof: false,
        z: 0,
    });
    body.ch.bed_type = "averageBed".to_string();
    if let Some(h) = hurt {
        for part in &mut body.body.body_parts {
            part.health = h;
        }
    }
    Ok(PlayerCombat::new(body))
}

/// The `PLAYER` line of `ZombieAiProbe.java`: the stand-in as constructed.
fn zombie_player_line(
    sb: &mut String,
    c: &mut zomboid_engine::zombie::characters::iso_player_combat::PlayerCombat,
) -> Result<(), String> {
    use zomboid_engine::java::float_to_string as fl;
    let airtemp = c
        .body
        .ch
        .air_temperature_for_character(&c.body.world, false);
    let gt = &c.body.world.game_time;
    let _ = write!(
        sb,
        "PLAYER fitness={} strength={} weaponLevel=0 doShove=false aimAtFloor=false fallOnFront=false sit={} god={} items=0 fwd={},{} look={} traits=[] mult={} delta={} gwsslu={} airtemp={} soundDisabled=false",
        c.body.ch.perk_fitness,
        c.body.ch.perk_strength,
        c.body.ch.sitting,
        c.body.ch.god_mode,
        fl(c.forward.x),
        fl(c.forward.y.abs()),
        fl(c.look_angle),
        fl(gt.get_multiplier()),
        fl(gt.get_time_delta()),
        fl(gt.get_game_world_seconds_since_last_update()),
        fl(airtemp)
    );
    for name in [
        "InjurySeverity",
        "ZombieLore.Transmission",
        "ZombieLore.Mortality",
        "RearVulnerability",
        "ZombieLore.ZombiesDragDown",
        "ZombieLore.ZombiesCrawlersDragDown",
        "ClothingDegradation",
        "Nutrition",
        "MuscleStrainFactor",
        "WoundInfectionFactor",
    ] {
        let i = c
            .body
            .world
            .sandbox
            .get_option_by_name(name)
            .ok_or_else(|| format!("sandbox option {name}"))?;
        let _ = write!(sb, " {name}={}", c.body.world.sandbox.value_as_string(i));
    }
    sb.push('\n');
    Ok(())
}

/// The `PL` line of `ZombieAiProbe.java`: what the zombie eats, then the player's blood, stats, body parts, body and
/// character fields.
fn player_state_line(
    z: &zomboid_engine::zombie::characters::iso_zombie::IsoZombie,
    c: &mut zomboid_engine::zombie::characters::iso_player_combat::PlayerCombat,
    bodies: &[zomboid_engine::zombie::characters::iso_zombie_eat::EatableBody],
) -> Result<String, String> {
    use zomboid_engine::zombie::characters::body_damage::body_fields::{
        body_field, char_field, part_field, BODY_FIELDS, CHAR_FIELDS, PART_FIELDS,
    };
    use zomboid_engine::zombie::characters::iso_zombie_eat::EatTarget;
    use zomboid_engine::zombie::characters::stats::ALL_STATS;
    let hx = |v: f32| format!("{:x}", v.to_bits());
    let e = z.sp.eat.get();
    let name = |t: Option<EatTarget>| match t {
        None => "-",
        Some(EatTarget::Player) => "player",
        Some(EatTarget::Body(_)) => "corpse",
    };
    // the list of the corpse when the scenario has one, else the player's
    let eating = match bodies.first() {
        Some(b) => b.others + i32::from(e.listed == Some(EatTarget::Body(0))),
        None => i32::from(e.listed == Some(EatTarget::Player)),
    };
    let mut line = format!(
        "eat={} speed={} bodyToEat={} eating={eating} voice={} dead={} dragDown={} react={} blood=",
        name(e.target),
        hx(e.speed),
        name(e.body_to_eat.map(EatTarget::Body)),
        z.sp.voice_choice,
        u8::from(c.is_dead()),
        u8::from(c.death_drag_down),
        c.hit_reaction
    );
    for b in c.blood {
        let _ = write!(line, " {b}");
    }
    let _ = write!(line, " slow={},{}", hx(c.slow_factor), hx(c.slow_timer));
    line.push_str(" zblood");
    for b in z.character.human_visual.blood {
        let _ = write!(line, " {}", b as u8);
    }
    line.push_str(" stats");
    for st in ALL_STATS {
        let _ = write!(line, " {}", hx(c.body.stats.get(st)));
    }
    line.push_str(" parts");
    let severity = c.body.world.sandbox_int("InjurySeverity");
    for part in &mut c.body.body.body_parts {
        let _ = write!(line, " | {}", hx(part.get_pain(severity)));
        for name in PART_FIELDS {
            let _ = write!(line, " {}", part_field(part, name)?.show());
        }
    }
    line.push_str(" bodyst");
    for name in BODY_FIELDS {
        let _ = write!(line, " {}", body_field(&mut c.body.body, name)?.show());
    }
    line.push_str(" |");
    for name in CHAR_FIELDS {
        let _ = write!(line, " {}", char_field(&mut c.body.ch, name)?.show());
    }
    Ok(line)
}

/// `ZombieAiProbe.squareMatrices`: the matrices the chunk loading left on every square of the four chunks.
fn zombie_square_matrices(sb: &mut String, chunks: &[IsoChunk]) {
    let _ = writeln!(sb, "SCENARIO zsq");
    for ch in chunks {
        let _ = writeln!(
            sb,
            "CHUNK {} {} levels={}..{}",
            ch.wx,
            ch.wy,
            ch.get_min_level(),
            ch.get_max_level()
        );
        for z in ch.get_min_level()..=ch.get_max_level() {
            for y in 0..8 {
                for x in 0..8 {
                    if let Some(sq) = ch.get_grid_square(x, y, z) {
                        let _ = writeln!(
                            sb,
                            "SQ {},{},{} c={:x} p={:x} v={:x}",
                            sq.x, sq.y, sq.z, sq.collide_matrix, sq.path_matrix, sq.vision_matrix
                        );
                    }
                }
            }
        }
    }
    let _ = writeln!(sb, "END zsq");
}

/// The `zombieai` case: `ZombieAiProbe`'s scenarios `zai:<seed>:<ticks>:<dx>:<dy>:<force|none>`, run by the port.
/// The clothing items of the `ZedDmg_*` damage textures of `DamageModelDefinitions`.
fn damage_assets_of(
    root: &Path,
    scenarios: &[String],
) -> Result<
    std::collections::HashMap<
        String,
        zomboid_engine::zombie::characters::iso_zombie_hit::DamageAsset,
    >,
    String,
> {
    use zomboid_engine::zombie::characters::iso_zombie_hit::DamageAsset;
    use zomboid_engine::zombie::core::skinnedmodel::population::outfit_manager::OutfitManager;
    use zomboid_engine::zombie::file_guid_table::FileGuidTable;
    let mut out = std::collections::HashMap::new();
    if scenarios.is_empty() {
        return Ok(out);
    }
    let t = FileGuidTable::load_game(root)?;
    let mut om = OutfitManager::init(root)?.ok_or("no media/clothing/clothing.xml")?;
    for name in [
        "ZedDmg_BELLY_Slash",
        "ZedDmg_BELLY_Skin",
        "ZedDmg_CHEST_Slash",
        "ZedDmg_HEAD_Slash",
        "ZedDmg_HEAD_Skin",
    ] {
        let want = format!("media/clothing/clothingItems/{name}.xml");
        let guid = t
            .files
            .iter()
            .find(|p| p.path.as_deref() == Some(want.as_str()))
            .and_then(|p| p.guid.clone())
            .ok_or_else(|| format!("no guid for {want}"))?;
        let ci = om
            .get_clothing_item(&guid, &t, root)
            .ok_or_else(|| format!("no clothing item {name}"))?;
        out.insert(
            name.to_string(),
            DamageAsset {
                name: ci.mame.clone().unwrap_or_default(),
                base_textures: ci.base_textures.len(),
                texture_choices: ci.texture_choices.len(),
                allow_random_hue: ci.allow_random_hue,
                allow_random_tint: ci.allow_random_tint,
                decal_group: ci
                    .decal_group
                    .as_deref()
                    .is_some_and(|d| !d.trim().is_empty()),
            },
        );
    }
    Ok(out)
}

pub fn zombieai(root: &Path, scenarios: &[String]) -> Result<String, String> {
    let mut sb = String::new();
    // the files are read once; every scenario gets its own copies of the mutable parts
    let survivors = zombie_survivors(root)?;
    let assets = zombie_anim_assets(root, true)?;
    // the default block, and the blocks the scenarios name
    let mut blocks = vec![(1034, 1458)];
    for spec in scenarios {
        if let Some(b) = zombie_block(spec)? {
            blocks.push(b);
        }
    }
    let (chunks, alias, sprites) = zombie_chunks_blocks(root, &blocks)?;
    let alias = std::rc::Rc::new(alias);
    let sprites = std::rc::Rc::new(sprites);
    // every tile name BentFences.lua names: the fences that may bend
    let bent_fence_tiles = std::rc::Rc::new(bent_fence_names(root)?);
    // the scripts, only when a scenario hits the zombie with a weapon of them, thumps, or stands on its own chunks (the
    // climbs play sounds)
    let scripts = if scenarios.iter().any(|s| {
        s.contains(":hit")
            || s.contains(":shot=")
            || s.contains(":boom=")
            || s.contains(":car=")
            || s.contains(":rhit=")
            || s.contains(":drop=")
            || s.contains(":fake=")
            || s.contains(":thump=")
            || s.contains(":thumpobj=")
            || s.contains(":chunks=")
            || s.contains(":see=")
            || s.contains(":cognition=")
            || s.contains(":metal=")
            || s.contains(":glass=")
            || s.contains(":fencethumpers=")
    }) {
        Some(zomboid_engine::zombie::scripting::script_manager::ScriptManager::load(root)?)
    } else {
        None
    };
    // Load BrokenFences + BentFences tables from Lua when scripts/fences are needed.
    let (broken_fences, bent_fences) = if scripts.is_some() {
        let (bk, bf) = load_broken_and_bent_fences(root)?;
        (Some(std::rc::Rc::new(bk)), Some(std::rc::Rc::new(bf)))
    } else {
        (None, None)
    };
    // `ZomboidGlobals`, only when a scenario has a player whose body a bite damages
    let damage_assets = std::rc::Rc::new(damage_assets_of(root, scenarios)?);
    let globals = if scripts.is_some() || scenarios.iter().any(|s| s.contains(":see=")) {
        Some(zomboid_globals(root)?)
    } else {
        None
    };
    let mut ragdolls = None;
    for spec in scenarios {
        let (bx, by) = zombie_block(spec)?.unwrap_or((1034, 1458));
        let block: Vec<IsoChunk> = chunks
            .iter()
            .filter(|c| (bx..=bx + 1).contains(&c.wx) && (by..=by + 1).contains(&c.wy))
            .cloned()
            .collect();
        if spec == "zsq" {
            zombie_square_matrices(&mut sb, &block);
        } else {
            let physics = if spec.contains(":ragdoll=") {
                if ragdolls.is_none() {
                    ragdolls = Some(start_ragdolls(root, &assets, &block, &sprites, &alias)?);
                }
                ragdolls.as_ref()
            } else {
                None
            };
            zombie_ai_scenario(
                &mut sb,
                spec,
                &survivors,
                &assets,
                &block,
                &alias,
                &sprites,
                scripts.as_ref(),
                &bent_fence_tiles,
                broken_fences.as_ref(),
                bent_fences.as_ref(),
                globals.as_ref(),
                &damage_assets,
                physics,
            )?;
        }
    }
    Ok(sb)
}

/// Load `BrokenFences` and `BentFences` from the game's original Lua definitions.
fn load_broken_and_bent_fences(
    root: &Path,
) -> Result<
    (
        zomboid_engine::zombie::iso::broken_fences::BrokenFences,
        zomboid_engine::zombie::iso::bent_fences::BentFences,
    ),
    String,
> {
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::lua::exposed_methods::singleton;
    use zomboid_engine::zombie::lua::exposed_world::{BentFencesObject, BrokenFencesObject};
    use zomboid_engine::zombie::lua::exposer::class_named;
    use zomboid_engine::zombie::lua::lua_manager::{run_lua, LuaManager};
    let mut lm = LuaManager::init(root).map_err(|e| format!("LuaManager::init: {e:?}"))?;
    for rel in [
        "media/lua/server/Items/BrokenFences.lua",
        "media/lua/server/Items/BentFences.lua",
    ] {
        let abs = root.join(rel).to_string_lossy().into_owned();
        run_lua(&lm.loader, &lm.platform, &lm.env, &mut lm.thread, &abs)
            .map_err(|e| format!("run_lua {rel}: {e:?}"))?;
    }
    let broken = {
        let obj = singleton(&lm.statics, class_named("zombie.iso.BrokenFences"));
        let Object::Userdata(u) = obj else {
            return Err("missing BrokenFences singleton".into());
        };
        let bfo = u
            .as_any()
            .downcast_ref::<BrokenFencesObject>()
            .ok_or("BrokenFences downcast failed")?;
        let cloned = bfo.0.borrow().clone();
        cloned
    };
    let bent = {
        let obj = singleton(&lm.statics, class_named("zombie.iso.BentFences"));
        let Object::Userdata(u) = obj else {
            return Err("missing BentFences singleton".into());
        };
        let bfo = u
            .as_any()
            .downcast_ref::<BentFencesObject>()
            .ok_or("BentFences downcast failed")?;
        let cloned = bfo.0.borrow().clone();
        cloned
    };
    Ok((broken, bent))
}

/// The quoted names of `media/lua/server/Items/BentFences.lua`.
pub(super) fn bent_fence_names(root: &Path) -> Result<std::collections::HashSet<String>, String> {
    let path = root.join("media/lua/server/Items/BentFences.lua");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect())
}

/// A scenario's `chunks=<wx>,<wy>` field.
fn zombie_block(spec: &str) -> Result<Option<(i32, i32)>, String> {
    let Some(field) = spec.split(':').find_map(|f| f.strip_prefix("chunks=")) else {
        return Ok(None);
    };
    field
        .split_once(',')
        .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
        .map(Some)
        .ok_or_else(|| format!("{spec}: chunks={field}"))
}

/// The car of a `car=` scenario.
struct Car {
    tick: usize,
    from: [f32; 2],
    velocity: Vector3f,
    driven: bool,
    script: std::rc::Rc<VehicleScript>,
    contacts: Contacts,
}

impl Car {
    fn body(&self, n: usize) -> CarBody {
        let t = 0.03f32 * (n - self.tick) as f32;
        let at = [
            self.from[0] + self.velocity.x * t,
            self.from[1] + self.velocity.z * t,
            0.0,
        ];
        let offset = [32.0f32 * 256.0, 45.0f32 * 256.0];
        let transform = Transform {
            origin: Vector3f::new(at[0] - offset[0], 0.5, at[1] - offset[1]),
            ..Default::default()
        };
        let v = self.velocity;
        CarBody {
            script: self.script.clone(),
            at,
            transform,
            offset,
            wheels: [WheelInfo {
                suspension_length: 0.2,
                ..Default::default()
            }; 4],
            abs_speed_km_hour: (v.x.abs() + v.z.abs()) * 3.6,
        }
    }

    /// What `lua/vehicles/pedestrians.rs` gives a zombie of the scene, for the one of the scenario
    fn meet(
        &mut self,
        body: &CarBody,
        z: &mut IsoZombie,
        world: &mut zomboid_engine::zombie::characters::iso_zombie::ZombieWorld,
        player: &zomboid_engine::zombie::characters::iso_zombie_sp::PlayerStandIn,
        max_alpha: f32,
    ) {
        let m = &z.character.moving;
        let (at, next) = ([m.x, m.y, m.z], z.next_after_step(world, player, max_alpha));
        let mut touch = None;
        if z.is_prone() {
            if self.driven && !z.is_dead() {
                for (_, p) in body.wheels_on(at, z.anim_angle_radians()) {
                    if body.abs_speed_km_hour > 10.0 {
                        // the clip of VehicleRunOverBodySounds.possiblyPlay
                        let _ = world.rand.next(1);
                    }
                    touch = Some(Vector2::new(p.x, p.y));
                }
            }
        } else {
            touch = body.test_collision_with_character(at, next, 0.3);
        }
        z.sp.vehicle_hit = touch.map(|t| {
            let first = !self.contacts.is_persistent(0);
            hit_of(body.at, self.velocity, at, t, first, self.driven)
        });
        if let Some(hit) = z.sp.vehicle_hit.filter(|h| h.speed.is_some()) {
            if !z.is_prone() && hit.first_impact {
                // the clip of playSoundVehicleHitCharacter
                let _ = world.rand.next(1);
            }
            self.contacts.on_hit(Pedestrian {
                id: 0,
                at,
                next,
                angle: z.anim_angle_radians(),
                prone: z.is_prone(),
                alive: !z.is_dead(),
                ragdoll: z.is_ragdoll(),
                outfit: None,
            });
        }
        z.sp.ragdoll_contact = z.is_ragdoll().then(|| RagdollContact {
            collided: body
                .test_collision_with_character(at, next, 0.20000002)
                .is_some_and(|at| at.x != -1.0),
            at: body.at,
        });
    }
}

/// ZombieAiProbe.scenario: the zombie of a seed on the square (8280, 11670, 0) and a player stand-in (8280.5 + dx,
/// 11670.5 + dy) in the single-player world, ticked as the world ticks its objects (`tick_sp`). `force` sets the
/// zombie's target to the player (and `timeSinceSeenFlesh` to 0) before every tick.
#[allow(clippy::too_many_arguments)]
fn zombie_ai_scenario(
    sb: &mut String,
    spec: &str,
    survivors: &zomboid_engine::zombie::characters::survivor_factory::SurvivorFactory,
    assets: &zomboid_engine::zombie::characters::iso_zombie::ZombieAnimAssets,
    chunks: &[IsoChunk],
    alias: &std::rc::Rc<
        zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    >,
    sprites: &std::rc::Rc<
        zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    >,
    scripts: Option<&zomboid_engine::zombie::scripting::script_manager::ScriptManager>,
    bent_fence_tiles: &std::rc::Rc<std::collections::HashSet<String>>,
    broken_fences: Option<&std::rc::Rc<zomboid_engine::zombie::iso::broken_fences::BrokenFences>>,
    bent_fences: Option<&std::rc::Rc<zomboid_engine::zombie::iso::bent_fences::BentFences>>,
    globals: Option<&zomboid_engine::zombie::zomboid_globals::ZomboidGlobals>,
    damage_assets: &std::rc::Rc<
        std::collections::HashMap<
            String,
            zomboid_engine::zombie::characters::iso_zombie_hit::DamageAsset,
        >,
    >,
    physics: Option<&Physics>,
) -> Result<(), String> {
    use zomboid_engine::java::{float_to_string as fl, Random};
    use zomboid_engine::zombie::characters::iso_zombie::{Lore, ZombieWorld};
    use zomboid_engine::zombie::characters::iso_zombie_eat::EatableBody;
    use zomboid_engine::zombie::characters::iso_zombie_hit::item_model_index_count;
    use zomboid_engine::zombie::characters::iso_zombie_hit::{HitModifiers, HitWeapon};
    use zomboid_engine::zombie::characters::iso_zombie_shot::Shot;
    use zomboid_engine::zombie::characters::iso_zombie_sp::{
        PlayerStandIn, SinglePlayerWorld, SpRead,
    };
    use zomboid_engine::zombie::characters::iso_zombie_thump::{
        add_barricade, add_metal_barricade, SquaresMut, ThumpTarget, DOOR_DROPS, FENCE_DROPS,
    };
    use zomboid_engine::zombie::core::physics::ragdoll_controller::CombatDamage;
    use zomboid_engine::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
    use zomboid_engine::zombie::scripting::item::Value as ItemValue;

    const VARS: [&str; 33] = [
        "bLunge",
        "bMoving",
        "bPathfind",
        "bHasTarget",
        "bCanSeeTarget",
        "bAttack",
        "isFacingTarget",
        "alerted",
        "bThump",
        "bKnockedDown",
        "bOnFloor",
        "bStaggerBack",
        "hashitreaction",
        "AttackType",
        "AttackOutcome",
        "AttackDidDamage",
        "ZombieBiteDone",
        "angle",
        "animAngle",
        "twist",
        "targetTwist",
        "shoulderTwist",
        "excessTwist",
        "angleStepDelta",
        "angleTwistDelta",
        "isTurning",
        "isTurning90",
        "isTurningAround",
        "previousState",
        "bStopLunging",
        "lungeTimer",
        "distanceToTarget",
        "stateEventDelayTimer",
    ];
    const RAG: [&str; 7] = [
        "canRagdoll",
        "isUpright",
        "isOnBack",
        "anyGrappleAnim",
        "grappleAnim",
        "numTwistBones",
        "useRagdollVehicleCollision",
    ];
    let p: Vec<&str> = spec.split(':').collect();
    if p.len() < 6 || p[0] != "zai" {
        return Err(format!("bad scenario {spec}"));
    }
    // fields after the mode: `at=<x>,<y>` the zombie's start position; `thump=<N>,<x>,<y>` at tick N the zombie's thump
    // target is set to the door or window of the square (x, y, 0), as a collision with it would set it
    let mut at = (8280.5f32, 11670.5f32);
    let mut thump = None;
    let mut thump_obj = None;
    // `strength=<n>`: ZombieLore.Strength; `crowd=<n>,<x>,<y>`: n zombies standing at (x, y) in the cell's zombie list
    let mut strength = None;
    let mut speed = None;
    let mut cognition = None;
    let mut fence_thumpers = None;
    let mut fence_dmg_mult = None;
    let mut crowd = Vec::new();
    let mut square_zombies: Vec<(i32, i32, i32)> = Vec::new();
    let mut attackers = Vec::new();
    // `walk=<tick>,<x>,<y>`: before that tick the zombie goes to a sound on square (x, y) in a straight walk: the path
    // finder's turn the line to it would ask for is forced off, the same way on both sides
    let mut walk = None;
    // `bump=<tick>,<type>`: before that tick the zombie's bump type is set
    let mut bumps = std::collections::HashMap::<i32, String>::new();
    // `open=1`: the thump= window is open before the first tick
    let mut open = false;
    // `lock=<0|1>`: force locked state on the thump= door or window before tick 1
    let mut lock_override = None;
    // `objdmg=<d>`: force `damage` on the `thumpobj=` fence before tick 1
    let mut obj_dmg = None;
    // `glass=1`: place broken glass on the opposite square of the `thump=` window before tick 1
    let mut glass = false;
    // `see=1`: the player could see the squares, the zombie has seen its target for a second before every tick, the
    // weather is fixed and the player is printed; `hurt=<h>`: its body parts' health; `corpse=<x>,<y>[,<n>]`: another
    // player's corpse with n zombies already eating it, the zombie's wait before it searches for corpses over
    let mut see = false;
    let mut hurt = None;
    let mut corpse = None;
    // `move=<tick>,<x>,<y>[,...]`: before that tick the player stand-in stands at (x, y)
    let mut moves: Vec<(i32, f32, f32)> = Vec::new();
    // `barricade=<planks>,<opposite>[,<health>]`: planks on the thumped object's square (0) or the opposite one (1)
    let mut barricade = None;
    // `metal=<1|2>,<opposite>[,<health>]`: sheet metal (1) or metal bars (2) on the thumped object
    let mut metal_barricade = None;
    // `shot=<tick>,<body part>,<gun>[,<health>]`: before that tick the reaction and the impulse of a bullet
    let mut shot = None;
    // `boom=<tick>,<body part>,<device>,<dx>,<dy>[,<power>]`: before that tick the explosion of a device lying on the
    // square (dx, dy) from the zombie's reaches it
    let mut boom = None;
    // `car=<tick>,<dx>,<dy>,<vx>,<vy>[,d]`: from that tick a car drives with that velocity, first at (dx, dy) from the
    // zombie's start; `d`: the player stand-in drives it with the engine on
    let mut car = None;
    // `rhit=<tick>,<body part>,<gun>,<crit chance>,<damage>[;...]`: before that tick a bullet of the player stand-in; body
    // part 11: the zombie is not under the reticle
    let mut bullets: Vec<(usize, u8, String, i32, f32)> = Vec::new();
    // `drop=<tick>,<z>`: before that tick the zombie is at that height; `fake=<tick>`: it pretends to be dead
    let mut dropped = None;
    let mut fake = None;
    for field in &p[6..] {
        let (key, value) = field
            .split_once('=')
            .ok_or_else(|| format!("{spec}: {field}"))?;
        let v: Vec<&str> = value.split(',').collect();
        let float = |i: usize| {
            v.get(i)
                .and_then(|t| zomboid_engine::java::parse_float(t))
                .ok_or_else(|| format!("{spec}: {field}"))
        };
        let int = |i: usize| {
            v.get(i)
                .and_then(|t| t.parse::<i32>().ok())
                .ok_or_else(|| format!("{spec}: {field}"))
        };
        match key {
            "at" => at = (float(0)?, float(1)?),
            "thump" => thump = Some((int(0)?, int(1)?, int(2)?)),
            "thumpobj" => thump_obj = Some((int(0)?, int(1)?, int(2)?)),
            "walk" => walk = Some((int(0)?, int(1)?, int(2)?)),
            "bump" => {
                let v: Vec<&str> = value.split(',').collect();
                for c in v.chunks(2) {
                    let [n, kind] = c else {
                        return Err(format!("{spec}: bump= needs <tick>,<type> pairs"));
                    };
                    bumps.insert(
                        n.parse::<i32>().map_err(|e| format!("{spec}: {e}"))?,
                        kind.to_string(),
                    );
                }
            }
            "open" => open = true,
            "lock" => lock_override = Some(int(0)? != 0),
            "objdmg" => obj_dmg = Some(int(0)? as i16),
            "glass" => glass = true,
            "see" => see = true,
            "hurt" => hurt = Some(float(0)?),
            "corpse" => {
                let eaters = if v.len() > 2 { int(2)? } else { 0 };
                corpse = Some((float(0)?, float(1)?, eaters));
            }
            "move" => {
                for k in (0..v.len()).step_by(3) {
                    moves.push((int(k)?, float(k + 1)?, float(k + 2)?));
                }
            }
            "barricade" => {
                let health = if v.len() > 2 { Some(int(2)?) } else { None };
                barricade = Some((int(0)?, int(1)?, health));
            }
            // read by `zombieai`: the zombie is drawn and the physics library holds the block
            "ragdoll" => {}
            "shot" => {
                let health = if v.len() > 3 { Some(float(3)?) } else { None };
                shot = Some((int(0)? as usize, int(1)? as usize, v[2].to_string(), health));
            }
            "car" => {
                let script = scripts
                    .and_then(|m| vehicle_script_of(&m.vehicles, "Base.CarNormal"))
                    .ok_or("zombieai: no Base.CarNormal")?;
                car = Some(Car {
                    tick: int(0)? as usize,
                    from: [at.0 + float(1)?, at.1 + float(2)?],
                    velocity: Vector3f::new(float(3)?, 0.0, float(4)?),
                    driven: v.len() > 5,
                    script: std::rc::Rc::new(script.clone()),
                    contacts: Contacts::default(),
                });
            }
            "boom" => {
                let power = if v.len() > 5 { Some(int(5)?) } else { None };
                boom = Some((
                    int(0)? as usize,
                    int(1)? as usize,
                    v[2].to_string(),
                    int(3)?,
                    int(4)?,
                    power,
                ));
            }
            "rhit" => {
                for b in value.split(';') {
                    let b: Vec<&str> = b.split(',').collect();
                    let e = || format!("{spec}: {field}");
                    let [tick, part, gun, crit, damage] = b[..] else {
                        return Err(e());
                    };
                    bullets.push((
                        tick.parse().map_err(|_| e())?,
                        part.parse().map_err(|_| e())?,
                        gun.to_string(),
                        crit.parse().map_err(|_| e())?,
                        zomboid_engine::java::parse_float(damage).ok_or_else(e)?,
                    ));
                }
            }
            "drop" => dropped = Some((int(0)? as usize, float(1)?)),
            "fake" => fake = Some(int(0)? as usize),
            "metal" => {
                let health = if v.len() > 2 { Some(int(2)?) } else { None };
                metal_barricade = Some((int(0)?, int(1)?, health));
            }
            "strength" => strength = Some(int(0)?),
            "speed" => speed = Some(int(0)?),
            "cognition" => cognition = Some(int(0)?),
            "fencethumpers" => fence_thumpers = Some(int(0)?),
            "fencedmg" => fence_dmg_mult = Some(float(0)?),
            // read by `zombie_block`: the scenario's own chunks
            "chunks" => {}
            "crowd" => crowd.extend(std::iter::repeat_n(
                (float(1)?, float(2)?),
                int(0)? as usize,
            )),
            "sqzombies" => {
                let (cnt, sx, sy) = (int(0)? as usize, int(1)?, int(2)?);
                square_zombies.extend(std::iter::repeat_n((sx, sy, 0), cnt));
                crowd.extend(std::iter::repeat_n((sx as f32 + 0.5, sy as f32 + 0.5), cnt));
            }
            "attackers" => attackers = vec![(float(1)?, float(2)?); int(0)? as usize],
            _ => return Err(format!("{spec}: unknown field {field}")),
        }
    }
    let seed: i64 = p[1].parse().map_err(|e| format!("{spec}: {e}"))?;
    let ticks: usize = p[2].parse().map_err(|e| format!("{spec}: {e}"))?;
    let dx: f32 = p[3].parse().map_err(|e| format!("{spec}: {e}"))?;
    let dy: f32 = p[4].parse().map_err(|e| format!("{spec}: {e}"))?;
    // `force`, or `hit<N>[,<M>...][@<weapon>[@<damageSplit>[@<flags>]]]`: like force, and at those ticks the player
    // stand-in hits the zombie (default weapon Base.BaseballBat, split 1.0; flag `c` = critical hit)
    let hit_spec: Vec<&str> = p[5].split('@').collect();
    let hit_ticks: Vec<usize> = if hit_spec[0].starts_with("hit") {
        hit_spec[0][3..]
            .split(',')
            .map(|t| t.parse().map_err(|e| format!("{spec}: {e}")))
            .collect::<Result<_, _>>()?
    } else {
        Vec::new()
    };
    // flag `e` of the hit: the zombie is not forced to target the player
    let force = p[5] == "force"
        || (!hit_ticks.is_empty() && !hit_spec.get(3).is_some_and(|f| f.contains('e')));
    let hit_weapon_name = hit_spec.get(1).copied().unwrap_or("Base.BaseballBat");
    let hit_split: f32 = match hit_spec.get(2) {
        Some(t) => zomboid_engine::java::parse_float(t).ok_or_else(|| format!("{spec}: split"))?,
        None => 1.0,
    };
    let hit_critical = hit_spec.get(3).is_some_and(|f| f.contains('c'));
    let hit_weapon = if hit_ticks.is_empty() {
        None
    } else {
        let item = scripts
            .ok_or("zombieai: the item scripts are not loaded")?
            .items
            .iter()
            .find(|i| i.full_name() == hit_weapon_name)
            .ok_or_else(|| format!("{spec}: no item {hit_weapon_name}"))?;
        Some(HitWeapon::from_item(item)?)
    };
    let override_parts: Vec<String> = [
        strength.map(|s| format!("Strength={s}")),
        speed.map(|v| format!("Speed={v}")),
        cognition.map(|c| format!("Cognition={c}")),
        fence_thumpers.map(|f| format!("FenceThumpersRequired={f}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let overrides = if override_parts.is_empty() {
        None
    } else {
        Some(override_parts.join(","))
    };
    let sandbox = zombie_sandbox(overrides.as_deref())?;
    let lore = Lore::from_sandbox(&sandbox)?;
    let dropped_items = scripts.map(|m| {
        let list = m
            .items
            .iter()
            .filter(|i| {
                DOOR_DROPS.contains(&i.full_name().as_str())
                    || FENCE_DROPS.contains(&i.full_name().as_str())
            })
            .map(|i| (i.full_name(), item_model_index_count(i)))
            .collect();
        std::rc::Rc::new(list)
    });
    let bodies: Vec<EatableBody> = corpse
        .iter()
        .map(|&(x, y, others)| EatableBody {
            x,
            y,
            z: 0.0,
            zombie: false,
            others,
            gone: false,
        })
        .collect();
    let mut combat = match (see, globals) {
        (_, Some(globals)) => Some(Box::new(zombie_player(
            globals,
            zombie_sandbox(overrides.as_deref())?,
            hurt,
        )?)),
        (true, None) => return Err(format!("{spec}: see= needs the globals")),
        (false, None) => None,
    };
    // the scenario's own squares: a thumped door or window changes them
    let mut chunks = chunks.to_vec();
    let grid = ZombieGrid::new(&chunks);
    let bool_option = |name: &str| match sandbox.get(name) {
        Some(zomboid_engine::zombie::sandbox_options::Value::Boolean(b)) => Ok(*b),
        _ => Err(format!("zombieai: the sandbox has no boolean {name}")),
    };
    let mut spw = SinglePlayerWorld {
        player: PlayerStandIn {
            x: 8280.5f32 + dx,
            y: 11670.5f32 + dy,
            z: 0.0,
            width: 0.24,
            health: 1.0,
            critical_hit: false,
            dead: Default::default(),
        },
        bodies: bodies.clone().into(),
        could_see: see,
        sound_disabled: false,
        damage_assets: damage_assets.clone(),
        clothing_degradation: sandbox
            .get_int("ClothingDegradation")
            .ok_or("zombieai: the sandbox has no ClothingDegradation")?,
        loaded_chunks: chunks.iter().map(|c| (c.wx, c.wy)).collect(),
        alias: alias.clone(),
        sprites: sprites.clone(),
        zombie_object_id: 1,
        game_sounds: scripts.map(|m| std::rc::Rc::new(m.game_sounds.clone())),
        blood_level: sandbox
            .get_int("BloodLevel")
            .ok_or("zombieai: the sandbox has no BloodLevel")?,
        corpses: Default::default(),
        thump: Default::default(),
        thump_no_chasing: bool_option("ZombieLore.ThumpNoChasing")?,
        trigger_house_alarm: bool_option("ZombieLore.TriggerHouseAlarm")?,
        crowd: crowd.into(),
        attackers,
        vehicles: Default::default(),
        zombies_fence_lunge: bool_option("ZombieLore.ZombiesFenceLunge")?,
        fence_thumpers_required: sandbox
            .get_int("ZombieLore.FenceThumpersRequired")
            .ok_or("zombieai: the sandbox has no ZombieLore.FenceThumpersRequired")?,
        fence_damage_multiplier: fence_dmg_mult.unwrap_or_else(|| {
            match sandbox.get("ZombieLore.FenceDamageMultiplier") {
                Some(zomboid_engine::zombie::sandbox_options::Value::Double(d)) => *d as f32,
                _ => 1.0,
            }
        }),
        broken_fences: broken_fences.cloned(),
        bent_fences: bent_fences.cloned(),
        bent_fence_tiles: Some(bent_fence_tiles.clone()),
        square_zombies: square_zombies.into(),
        dropped_items,
        ragdolls: physics.map(|p| p.ragdolls.clone()),
    };
    let mut outfit_rng = OutfitRng::default();
    outfit_rng.set_seed(seed);
    let mut world = ZombieWorld {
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
        sp: Some(spw.clone()),
    };
    let _ = writeln!(sb, "SCENARIO {spec}");
    anim_options_line(sb);
    if see {
        if let Some(c) = combat.as_deref_mut() {
            zombie_player_line(sb, c)?;
        }
    }
    world.player_combat = combat.take();
    let mut z = IsoZombie::new(&mut world)?;
    let rd = SpRead::new(&grid, &spw);
    let _ = writeln!(
        sb,
        "ZOMBIE draws={} vars={} id={} zombieId={}",
        world.rand.id(),
        z.sp_variable_count(),
        spw.zombie_object_id,
        z.zombie_id
    );
    for l in z.sp_variable_dump(&rd) {
        let _ = writeln!(sb, "{l}");
    }
    rd.check()?;
    z.place(at.0, at.1, 0.0);
    // `z.setCurrent(cell.getGridSquare((int) x, (int) y, 0))`
    z.sp.current = Some((at.0 as i32, at.1 as i32, 0));
    let mut thump_target = None;
    let mut thump_is_obj = false;
    if let Some((_, x, y)) = thump {
        let sq = grid
            .get_grid_square(x, y, 0)
            .ok_or_else(|| format!("{spec}: no square {x},{y}"))?;
        let (index, object) = sq
            .objects
            .iter()
            .enumerate()
            .rfind(|(_, o)| {
                o.special && matches!(o.kind, ObjectKind::IsoDoor(_) | ObjectKind::IsoWindow(_))
            })
            .ok_or_else(|| format!("{spec}: no door or window on {x},{y}"))?;
        thump_target = Some(ThumpTarget { x, y, z: 0, index });
        let _ = writeln!(
            sb,
            "OBJECT {} {x},{y} strength={} cognition={}",
            object.kind.class_name(),
            z.strength,
            z.cognition
        );
    } else if let Some((_, x, y)) = thump_obj {
        let sq = grid
            .get_grid_square(x, y, 0)
            .ok_or_else(|| format!("{spec}: no square {x},{y}"))?;
        let g = zomboid_engine::zombie::characters::iso_zombie_sp::Sq(&grid);
        let (index, object) = sq
            .objects
            .iter()
            .enumerate()
            .find(|(_, o)| {
                matches!(o.kind, ObjectKind::IsoObject)
                    && (spw
                        .broken_fences
                        .as_ref()
                        .is_some_and(|bf| bf.is_breakable_object(o, &spw.sprites))
                        || spw
                            .bent_fences
                            .as_ref()
                            .is_some_and(|bf| bf.is_unbent_object(&spw.sprites, &g, sq, o)))
            })
            .ok_or_else(|| format!("{spec}: no breakable/bendable fence on {x},{y}"))?;
        thump_target = Some(ThumpTarget { x, y, z: 0, index });
        thump_is_obj = true;
        let _ = writeln!(
            sb,
            "OBJECT {} {x},{y} strength={} cognition={}",
            object.kind.class_name(),
            z.strength,
            z.cognition
        );
    }
    let mut last_object = String::new();
    drop(rd);
    drop(grid);
    if open {
        let t = thump_target.ok_or_else(|| format!("{spec}: open= needs thump="))?;
        let mut squares = ZombieChunks(&mut chunks);
        let object = squares
            .get_grid_square_mut(t.x, t.y, t.z)
            .and_then(|s| s.objects.get_mut(t.index));
        match object.map(|o| &mut o.kind) {
            Some(ObjectKind::IsoWindow(w)) => w.open = true,
            _ => return Err(format!("{spec}: open= needs a window")),
        }
    }
    if let Some(lk) = lock_override {
        let t = thump_target.ok_or_else(|| format!("{spec}: lock= needs thump="))?;
        let mut squares = ZombieChunks(&mut chunks);
        let object = squares
            .get_grid_square_mut(t.x, t.y, t.z)
            .and_then(|s| s.objects.get_mut(t.index));
        match object.map(|o| &mut o.kind) {
            Some(ObjectKind::IsoDoor(d)) => {
                d.locked = lk;
                if !lk {
                    d.locked_by_key = false;
                }
            }
            Some(ObjectKind::IsoWindow(w)) => {
                w.locked = lk;
                if !lk {
                    w.perma_locked = false;
                }
            }
            _ => return Err(format!("{spec}: lock= needs a door or window")),
        }
    }
    if let Some(d) = obj_dmg {
        let t = thump_target.ok_or_else(|| format!("{spec}: objdmg= needs thumpobj="))?;
        let mut squares = ZombieChunks(&mut chunks);
        if let Some(o) = squares
            .get_grid_square_mut(t.x, t.y, t.z)
            .and_then(|s| s.objects.get_mut(t.index))
        {
            o.damage = d;
        }
    }
    if glass {
        let t = thump_target.ok_or_else(|| format!("{spec}: glass= needs thump="))?;
        let mut squares = ZombieChunks(&mut chunks);
        let north = match squares
            .get_grid_square(t.x, t.y, t.z)
            .and_then(|s| s.objects.get(t.index))
            .map(|o| &o.kind)
        {
            Some(ObjectKind::IsoWindow(w)) => w.north,
            _ => return Err(format!("{spec}: glass= needs a window")),
        };
        let (gx, gy) = if north {
            if at.1 >= t.y as f32 {
                (t.x, t.y - 1)
            } else {
                (t.x, t.y)
            }
        } else if at.0 >= t.x as f32 {
            (t.x - 1, t.y)
        } else {
            (t.x, t.y)
        };
        let spr = spw
            .sprites
            .named_map
            .get("brokenglass_1_0")
            .copied()
            .ok_or("glass=: missing brokenglass_1_0")?;
        if let Some(sq) = squares.get_grid_square_mut(gx, gy, t.z) {
            // IsoBrokenGlass(cell) constructor draws Rand.Next(4) to pick brokenglass_1_<n>.
            let _ = world.rand.next(4);
            let mut o = zomboid_engine::zombie::iso::iso_object::IsoObject::new(
                ObjectKind::IsoBrokenGlass,
                Some(spr),
            );
            o.special = true;
            sq.objects.push(o);
            sq.recalc_properties(&spw.sprites);
        }
    }
    let mut prev = world.rand.id();
    let mut corpses_printed = 0;
    let mut barricade_target = None;
    let show_metal_barricade = metal_barricade.is_some();
    if let Some(b) = spw.bodies.first() {
        z.check_for_corpse_timer = 0.0;
        let _ = writeln!(
            sb,
            "BODY x={} y={} z={} zombie={} eating={} square=true",
            fl(b.x),
            fl(b.y),
            fl(b.z),
            b.zombie,
            b.others
        );
    }
    let mut last_player = String::new();
    if let (Some((planks, opposite, health)), Some(t)) = (barricade, thump_target) {
        barricade_target = Some(add_barricade(
            &mut ZombieChunks(&mut chunks),
            &spw.sprites,
            &spw.alias,
            t,
            opposite == 1,
            planks as usize,
            health,
        )?);
    }
    if let (Some((kind, opposite, health)), Some(t)) = (metal_barricade, thump_target) {
        barricade_target = Some(add_metal_barricade(
            &mut ZombieChunks(&mut chunks),
            &spw.sprites,
            &spw.alias,
            t,
            opposite == 1,
            kind == 2,
            health,
        )?);
    }
    for n in 1..=ticks {
        if force && !(see && spw.player.dead.get()) {
            z.sp.target = true;
            z.time_since_seen_flesh = 0.0;
        }
        if see {
            z.sp.target_seen_time = 1.0;
        }
        if let (true, Some(weapon)) = (hit_ticks.contains(&n), hit_weapon.as_ref()) {
            weapon.create_item_draws(&mut world);
            if let Some(sp) = world.sp.as_mut() {
                sp.player.critical_hit = hit_critical;
            }
            if hit_spec.get(3).is_some_and(|f| f.contains('k'))
                && hit_ticks.iter().min() == Some(&n)
            {
                z.sp.become_crawler = true;
            }
            let damage = z.hit_sp(&mut world, &ZombieGrid::new(&chunks), weapon, hit_split)?;
            let _ = writeln!(
                sb,
                "HIT damage={} hp={} dead={} knockedDown={} staggerBack={} hitReaction={}",
                fl(damage),
                fl(z.character.health),
                z.is_dead(),
                z.sp.knocked_down,
                z.sp.stagger_back,
                z.sp.hit_reaction
            );
        }
        if thump.is_some_and(|t| t.0 as usize == n) || thump_obj.is_some_and(|t| t.0 as usize == n)
        {
            z.sp.thump.target.set(thump_target);
        }
        if let Some(kind) = bumps.get(&(n as i32)) {
            z.set_bump_type(kind);
        }
        if let Some(&(_, x, y)) = moves.iter().find(|m| m.0 as usize == n) {
            let players = [Some(&mut spw), world.sp.as_mut()];
            for sp in players.into_iter().flatten() {
                sp.player.x = x;
                sp.player.y = y;
            }
        }
        if let Some((_, x, y)) = walk.filter(|w| w.0 as usize == n) {
            let grid = ZombieGrid::new(&chunks);
            z.path_to_sound(x, y, 0, &SpRead::new(&grid, &spw))?;
            z.sp_set_bool("bPathfind", false)?;
            z.sp_set_bool("bMoving", true)?;
        }
        if let Some(p) = physics {
            p.step()?;
        }
        if let Some((_, part, gun, health)) = shot.as_ref().filter(|s| s.0 == n) {
            let item = scripts
                .ok_or("zombieai: the item scripts are not loaded")?
                .items
                .iter()
                .find(|i| i.full_name() == *gun)
                .ok_or_else(|| format!("{spec}: no item {gun}"))?;
            z.sp.use_physic_hit_reaction = true;
            z.sp.hit_reaction = "ShotChest".into();
            if let Some(h) = health {
                z.character.health = *h;
            }
            z.add_ballistics_target(&world, &SpRead::new(&ZombieGrid::new(&chunks), &spw));
            z.sp.combat_damage = Some(CombatDamage {
                body_part: *part,
                source: HitWeapon::from_live_pistol(item)?.ammo_type,
                from: [spw.player.x, spw.player.y, spw.player.z],
            });
        }
        if let Some((_, part, device, bx, by, power)) = boom.as_ref().filter(|b| b.0 == n) {
            let item = scripts
                .ok_or("zombieai: the item scripts are not loaded")?
                .items
                .iter()
                .find(|i| i.full_name() == *device)
                .ok_or_else(|| format!("{spec}: no item {device}"))?;
            let power = match (power, item.get("explosionPower")) {
                (Some(p), _) => *p,
                (None, Some(ItemValue::I32(p))) => *p,
                _ => return Err(format!("{device}: no explosionPower")),
            };
            let extra = match item.get("extraDamage") {
                Some(ItemValue::F32(v)) => *v,
                _ => return Err(format!("{device}: no extraDamage")),
            };
            let (qx, qy, qz) = z.sp.current.ok_or("boom: the zombie has no square")?;
            let modifiers = HitModifiers {
                attack_target: Some([(qx + bx) as f32, (qy + by) as f32, qz as f32]),
                ..Default::default()
            };
            let weapon = HitWeapon::from_explosive(item)?;
            let grid = ZombieGrid::new(&chunks);
            z.explode_sp(&mut world, &grid, &weapon, (power, extra), *part, modifiers)?;
            let _ = writeln!(
                sb,
                "BOOM T {n} health={} reaction={} knockedDown={} staggerBack={} draws={}",
                zomboid_engine::java::float_to_string(z.character.health),
                z.sp.hit_reaction,
                z.sp.knocked_down,
                z.sp.stagger_back,
                world.rand.id()
            );
        }
        for (_, part, gun, critical_chance, split) in bullets.iter().filter(|b| b.0 == n) {
            let item = scripts
                .ok_or("zombieai: the item scripts are not loaded")?
                .items
                .iter()
                .find(|i| i.full_name() == *gun)
                .ok_or_else(|| format!("{spec}: no item {gun}"))?;
            let weapon = HitWeapon::from_live_pistol(item)?;
            // the probe makes the weapon here: Item.InstanceItem gives OutfitRNG its getSeed back as the seed
            let state = world.outfit_rng.get_seed();
            world.outfit_rng.set_seed(state);
            let grid = ZombieGrid::new(&chunks);
            let forward = (-1.0, 0.0);
            let shot = Shot {
                part: *part,
                critical_chance: *critical_chance,
                forward,
            };
            z.add_ballistics_target(&world, &SpRead::new(&grid, &spw));
            let (hit, critical) = z.shot_location(&mut world, &grid, &weapon, shot)?;
            if hit == 2 {
                // the probe's applyRangeHitLocationDamage, whose damage it does not use: RagdollBodyPart.getBodyPartType
                blood_part(hit, &mut world.rand)?;
            }
            if let Some(sp) = world.sp.as_mut() {
                sp.player.critical_hit = critical;
            }
            let modifiers = HitModifiers {
                ranged_part: Some(*part),
                ranged_critical_chance: *critical_chance,
                ..Default::default()
            };
            let damage = z.hit_live_sp(&mut world, &grid, &weapon, *split, modifiers)?;
            let _ = write!(
                sb,
                "RHIT T {n} part={hit} crit={} damage={} health={} reaction={} behind={} physic={} knockedDown={} staggerBack={} crawler={} draws={} blood",
                z.sp.shot_critical,
                fl(damage),
                fl(z.character.health),
                z.sp.hit_reaction,
                z.sp.hit_from_behind,
                z.sp.use_physic_hit_reaction,
                z.sp.knocked_down,
                z.sp.stagger_back,
                z.sp.become_crawler,
                world.rand.id()
            );
            for b in z.character.human_visual.blood {
                let _ = write!(sb, " {}", b as u8);
            }
            sb.push('\n');
        }
        if let Some((_, height)) = dropped.filter(|d| d.0 == n) {
            z.drop_from(height, &ZombieGrid::new(&chunks));
        }
        if fake == Some(n) {
            let grid = ZombieGrid::new(&chunks);
            z.set_fake_dead(&mut world.rand, &SpRead::new(&grid, &spw), true);
        }
        if let Some(car) = car.as_mut().filter(|c| n >= c.tick) {
            let body = car.body(n);
            for sp in [Some(&mut spw), world.sp.as_mut()].into_iter().flatten() {
                sp.vehicles = [body.colliding()].into();
            }
            // the bones of a zombie that is drawn, and where the probe's player looks
            if physics.is_some() {
                z.sp.live_player_forward = Some([-1.0, 0.0]);
            }
            let max_alpha = if physics.is_some() { 1.0 } else { 0.0 };
            car.meet(&body, &mut z, &mut world, &spw.player, max_alpha);
        }
        if physics.is_some() {
            z.tick_live_visual_sp(&mut world, &ZombieGrid::new(&chunks), 1.0)?;
        } else {
            z.tick_sp_update(&mut world, &ZombieGrid::new(&chunks))?;
            apply_square_edits(&spw, &mut chunks)?;
            z.tick_sp_postupdate(&mut world, &ZombieGrid::new(&chunks))?;
        }
        apply_square_edits(&spw, &mut chunks)?;
        let grid = ZombieGrid::new(&chunks);
        let rd = SpRead::new(&grid, &spw);
        let draws = world.rand.id();
        let anim = z.anim.as_ref().ok_or("the zombie has no animator")?;
        let mut vars = String::new();
        for name in VARS {
            let slot = anim
                .action_context
                .get_variable(name)
                .or_else(|| z.sp_get_variable(name, &rd));
            vars.push_str(name);
            vars.push('=');
            match slot {
                None => vars.push('-'),
                Some(s) => vars.push_str(&s.get_value_string().unwrap_or_else(|| "null".into())),
            }
            vars.push(' ');
        }
        let made = z.sp.anim_player.is_some();
        for name in RAG {
            let text = if !made {
                "?".to_string()
            } else {
                match anim
                    .action_context
                    .get_variable(name)
                    .or_else(|| z.sp_get_variable(name, &rd))
                {
                    None => "-".to_string(),
                    // numTwistBones is an Int slot
                    Some(s) if name == "numTwistBones" => format!("{}", s.get_value_float() as i32),
                    Some(s) => s.get_value_string().unwrap_or_else(|| "null".into()),
                }
            };
            vars.push_str(&format!("{name}={text} "));
        }
        rd.check()?;
        let _ = writeln!(
            sb,
            "T {n} draws={} ctx={} child=[{}] ai={} x={} y={} dir={} fwd={},{} look={} hp={} target={} php={} goal={} {}",
            draws - prev,
            anim.action_context.get_current_state_name(),
            anim.action_context.get_child_state_names().join(","),
            z.current_state.map_or("null", |s| s.name()),
            fl(z.character.moving.x),
            fl(z.character.moving.y),
            z.character.forward_iso_direction().name(),
            fl(z.character.forward_direction.x),
            fl(z.character.forward_direction.y),
            fl(z.look_angle_radians()),
            fl(z.character.health),
            if z.sp.target { "player" } else { "-" },
            fl(world
                .player_combat
                .as_ref()
                .map_or(spw.player.health, |c| c.body.ch.health)),
            z.path.goal.name(),
            vars.trim_end()
        );
        prev = draws;
        if physics.is_some() {
            let _ = writeln!(sb, "RAG T {n} {}", ragdoll_state(&z, &rd));
        }
        if dropped.is_some() || fake.is_some() {
            let disable = world.lore.disable_fake_dead;
            let fake_dead = z.is_fake_dead(disable, &rd);
            let l = &z.sp.landing;
            let _ = writeln!(
                sb,
                "FALL T {n} z={} falling={} time={} speed={} square={} fake={fake_dead} type={} crawling={} crawler={} panic={}",
                fl(z.character.moving.z),
                z.is_falling(&rd),
                fl(l.fall_time),
                fl(l.last_fall_speed),
                z.sp.current.map_or("-".into(), |c| c.2.to_string()),
                l.crawler_type,
                z.crawling,
                z.sp.become_crawler,
                if l.scared_player { "21.0" } else { "0.0" }
            );
        }
        if let Some(car) = car.as_mut().filter(|c| n >= c.tick) {
            car.contacts.post_update(0.016666668);
            let _ = writeln!(
                sb,
                "CAR T {n} persistent={} collision={} under={} hitDir={},{} hitForce={} behind={} unbalanced={} crawler={} kills={}",
                car.contacts.is_persistent(0),
                z.sp.vehicle_collision,
                z.sp_get_variable("bUnderVehicle", &rd)
                    .and_then(|s| s.get_value_string())
                    .unwrap_or_default(),
                fl(z.sp.hit_dir.x),
                fl(z.sp.hit_dir.y),
                fl(z.sp.hit_force),
                z.sp.hit_from_behind,
                fl(z.sp.unbalanced_level),
                z.sp.become_crawler,
                i32::from(z.sp.counted_kill)
            );
        }
        // the player and what the zombie eats, printed when they change
        if see {
            if let Some(c) = world.player_combat.as_deref_mut() {
                let line = player_state_line(&z, c, &spw.bodies)?;
                if line != last_player {
                    let _ = writeln!(sb, "PL T {n} {line}");
                    last_player = line;
                }
            }
        }
        // the thumped object and the zombie's thump fields, printed when they change
        if let Some(t) = thump_target {
            let line = object_state_line(&z, &rd, t, barricade_target, show_metal_barricade)?;
            if line != last_object {
                let _ = writeln!(sb, "OBJ T {n} {line}");
                last_object = line;
            }
        }
        // after the tick's line: `CORPSE T <tick> ...`, each corpse `IsoDeadBody(died)` made, once (as `ZombieAiProbe.java`)
        if let Some(sp) = world.sp.as_ref() {
            while corpses_printed < sp.corpses.len() {
                let _ = writeln!(sb, "{}", corpse_line(n, &sp.corpses[corpses_printed]));
                corpses_printed += 1;
            }
            // the game ticks no zombie that left its corpse
            if physics.is_some() && corpses_printed > 0 {
                break;
            }
        }
    }
    // a thump scenario ends with the squares around the object
    if let Some((_, tx, ty)) = thump.or(thump_obj) {
        let grid = ZombieGrid::new(&chunks);
        for y in ty - 2..=ty + 2 {
            for x in tx - 2..=tx + 2 {
                let Some(s) = grid.get_grid_square(x, y, 0) else {
                    continue;
                };
                let objects: String = s
                    .objects
                    .iter()
                    .map(|o| format!(" {}", o.kind.class_name()))
                    .collect();
                let _ = writeln!(
                    sb,
                    "SQ {x},{y} c={:x} p={:x} v={:x}{objects}",
                    s.collide_matrix, s.path_matrix, s.vision_matrix
                );
                if thump_is_obj {
                    let sprs: String = s
                        .objects
                        .iter()
                        .map(|o| {
                            format!(
                                " {}",
                                o.sprite
                                    .and_then(|r| spw.sprites.sprite(r).name.as_deref())
                                    .unwrap_or("-")
                            )
                        })
                        .collect();
                    let _ = writeln!(sb, "SQS {x},{y}{sprs}");
                }
            }
        }
    }
    z.release_ragdoll_controller();
    z.sp.ballistics_target = None;
    if glass && !see {
        let mut zb = String::from("ZBLOOD");
        for i in 0..18usize {
            let _ = write!(
                zb,
                " {}",
                (z.character.human_visual.get_blood(i) * 255.0).round() as i32
            );
        }
        let _ = writeln!(sb, "{zb}");
        let _ = writeln!(sb, "OUTFIT {}", world.outfit_rng.next(1_000_000));
    }
    // where the outfit generator stands (the blood draws on the player and on the zombie)
    if see || !bullets.is_empty() {
        let _ = writeln!(sb, "OUTFIT {}", world.outfit_rng.next(1_000_000));
    }
    let _ = writeln!(sb, "END {spec} draws={}", world.rand.id());
    Ok(())
}

/// The physics library of the `ragdoll=1` scenarios.
struct Physics {
    bridge: std::rc::Rc<std::cell::RefCell<zomboid_engine::native::bullet_bridge::BulletBridge>>,
    ragdolls: std::rc::Rc<zomboid_engine::zombie::core::physics::ragdoll_builder::RagdollPhysics>,
}

impl Physics {
    /// WorldSimulation.updatePhysic with three steps
    fn step(&self) -> Result<(), String> {
        for _ in 0..3 {
            self.bridge.borrow_mut().step().map_err(|e| e.to_string())?;
        }
        let frame = &self.ragdolls.bullet_frame_no;
        frame.set(frame.get() + 1);
        Ok(())
    }
}

/// ZombieAiProbe.startRagdolls
fn start_ragdolls(
    root: &Path,
    assets: &zomboid_engine::zombie::characters::iso_zombie::ZombieAnimAssets,
    chunks: &[IsoChunk],
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
) -> Result<Physics, String> {
    use zomboid_engine::native::bullet_bridge::BulletBridge;
    use zomboid_engine::zombie::core::physics::ragdoll_builder::RagdollPhysics;
    use zomboid_engine::zombie::iso::chunk_physics::update_physics_for_level;
    let fs = zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem::init(root)?;
    let start = || -> std::io::Result<Physics> {
        let (scripts, reactions) = RagdollPhysics::read_scripts(&fs)?;
        let mut b = BulletBridge::start(root)?;
        scripts.to_bullet(&mut b, false)?;
        b.init_world([32, 45, 33, 46], [32 * 256, 45 * 256])?;
        b.activate_chunk_map(0, 1034 - 6, 1458 - 6, 13)?;
        for c in chunks {
            let (min, max) = (c.get_min_level(), c.get_max_level());
            b.set_chunk_min_max_level(c.wx, c.wy, min, max)?;
            for level in min..=max {
                let (command, _) =
                    update_physics_for_level(c, level, sprites, alias, &Default::default(), None);
                b.level_changed(c.wx, c.wy, level, &command)?;
            }
        }
        let bridge = std::rc::Rc::new(std::cell::RefCell::new(b));
        let ragdolls =
            RagdollPhysics::initialize(bridge.clone(), &scripts, reactions, &assets.clips)?;
        Ok(Physics {
            bridge,
            ragdolls: std::rc::Rc::new(ragdolls),
        })
    };
    start().map_err(|e| format!("the physics library: {e}"))
}

/// ZombieAiProbe.ragdollState
fn ragdoll_state(
    z: &zomboid_engine::zombie::characters::iso_zombie::IsoZombie,
    rd: &zomboid_engine::zombie::characters::iso_zombie_sp::SpRead,
) -> String {
    use zomboid_engine::java::float_to_string as fl;
    let mut s = format!(
        "ragdoll={} fall={} active={} floor={} front={}",
        z.is_ragdoll(),
        z.sp.ragdoll_fall,
        z.is_ragdoll_simulation_active(rd),
        z.on_floor,
        z.sp.fall_on_front
    );
    if let Some(c) = &z.sp.ragdoll {
        let p = c.pelvis_position();
        let _ = write!(
            s,
            " upright={} back={} pelvis={},{},{}",
            c.is_upright(),
            c.is_on_back(),
            fl(p[0]),
            fl(p[1]),
            fl(p[2])
        );
    }
    let mut hash = 0i32;
    let bones = z.live_visual_pose().map_or(&[][..], |p| &p.local_prs);
    for (i, b) in bones.iter().enumerate() {
        let (p, q, k) = (b.position, b.rotation, b.scale);
        let all = [p.x, p.y, p.z, q.x, q.y, q.z, q.w, k.x, k.y, k.z];
        for f in all {
            hash = hash.wrapping_mul(31).wrapping_add(f.to_bits() as i32);
        }
        if i < 4 {
            let _ = write!(
                s,
                " b{i}={}",
                all[..7]
                    .iter()
                    .map(|f| fl(*f))
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
    }
    let _ = write!(s, " bones={hash:x}");
    s
}

/// The squares of a scenario's own chunks, writable for the changes a thump makes.
struct ZombieChunks<'a>(&'a mut [IsoChunk]);
impl GetSquare for ZombieChunks<'_> {
    fn chunk_min_level(&self, x: i32, y: i32) -> i32 {
        self.0
            .iter()
            .find(|c| (c.wx, c.wy) == (x.div_euclid(8), y.div_euclid(8)))
            .map_or(0, |c| c.get_min_level())
    }
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0
            .iter()
            .find(|c| (c.wx, c.wy) == (x.div_euclid(8), y.div_euclid(8)))
            .and_then(|c| c.get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z))
    }
}
impl zomboid_engine::zombie::characters::iso_zombie_thump::SquaresMut for ZombieChunks<'_> {
    fn get_grid_square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        self.0
            .iter_mut()
            .find(|c| (c.wx, c.wy) == (x.div_euclid(8), y.div_euclid(8)))
            .and_then(|c| c.get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z))
    }
}

/// The squares take the changes the tick's thumps made.
fn apply_square_edits(
    world: &zomboid_engine::zombie::characters::iso_zombie_sp::SinglePlayerWorld,
    chunks: &mut [IsoChunk],
) -> Result<(), String> {
    let edits = std::mem::take(&mut world.thump.borrow_mut().edits);
    for edit in edits {
        edit.apply(&mut ZombieChunks(chunks), &world.sprites, &world.alias)?;
    }
    Ok(())
}

/// The `OBJ` line of `tests/original_probe/ZombieAiProbe.java`: the thumped door, window or fence and the zombie's thump fields.
fn object_state_line(
    z: &zomboid_engine::zombie::characters::iso_zombie::IsoZombie,
    rd: &zomboid_engine::zombie::characters::iso_zombie_sp::SpRead,
    t: zomboid_engine::zombie::characters::iso_zombie_thump::ThumpTarget,
    barricade: Option<zomboid_engine::zombie::characters::iso_zombie_thump::ThumpTarget>,
    show_metal_barricade: bool,
) -> Result<String, String> {
    use zomboid_engine::java::float_to_string as fl;
    use zomboid_engine::zombie::characters::iso_zombie_thump::{
        barricade_state_full, fence_object_state, thumped_state,
    };
    let square = rd
        .squares
        .get_grid_square(t.x, t.y, t.z)
        .ok_or("OBJ: no square")?;
    let thump = rd.world.thump.borrow();
    let (object, index) = match thump.removed_object(t) {
        Some(o) => (o.clone(), -1),
        None => match square.objects.get(t.index) {
            Some(o) => (o.clone(), t.index as i32),
            None => (
                zomboid_engine::zombie::iso::iso_object::IsoObject::new(
                    ObjectKind::IsoObject,
                    None,
                ),
                -1,
            ),
        },
    };
    drop(thump);
    let mut line = match &object.kind {
        ObjectKind::IsoDoor(d) => {
            let state = thumped_state(rd, t)?;
            format!(
                "health={} destroyed={} open={}",
                state.health,
                state.destroyed,
                d.open || state.open
            )
        }
        ObjectKind::IsoWindow(w) => {
            let state = thumped_state(rd, t)?;
            let name = object
                .sprite
                .and_then(|s| rd.world.sprites.sprite(s).name.clone());
            format!(
                "health={} destroyed={} open={} sprite={} canClimb={}",
                state.health,
                state.destroyed,
                w.open || state.open,
                name.as_deref().unwrap_or("-"),
                z.can_climb_through_window(rd, t)?
            )
        }
        ObjectKind::IsoObject => {
            let dmg = if index == -1 {
                0
            } else {
                fence_object_state(rd, t)?.0
            };
            let name = object
                .sprite
                .and_then(|s| rd.world.sprites.sprite(s).name.clone());
            format!("damage={} sprite={}", dmg, name.as_deref().unwrap_or("-"))
        }
        _ => return Err("OBJ: unsupported object".into()),
    };
    let target = match z.sp.thump.target.get() {
        None => "-",
        Some(o) => rd
            .squares
            .get_grid_square(o.x, o.y, o.z)
            .and_then(|s| s.objects.get(o.index))
            .map_or("-", |o| o.kind.class_name()),
    };
    line.push_str(&format!(
        " index={index} surrounding={} thumpTarget={target} thumpTimer={} timeThumping={} thumpFlag={} thumpCondition={}",
        z.surrounding_thumpers(rd),
        z.sp.thump.timer,
        z.sp.thump.time_thumping,
        z.sp.thump.flag,
        fl(z.sp.thump.condition)
    ));
    if let Some(b) = barricade {
        let bs = barricade_state_full(rd, b)?;
        let h = bs.plank_health;
        let thump = rd.world.thump.borrow();
        let (object, index) = match thump.removed_object(b) {
            Some(o) => (o, -1),
            None => (
                rd.squares
                    .get_grid_square(b.x, b.y, b.z)
                    .and_then(|s| s.objects.get(b.index))
                    .ok_or("OBJ: no barricade")?,
                b.index as i32,
            ),
        };
        let name = object
            .sprite
            .and_then(|s| rd.world.sprites.sprite(s).name.clone());
        line.push_str(&format!(
            " barricade={},{},{},{} bsprite={} bsquare={},{} bindex={index}",
            h[0],
            h[1],
            h[2],
            h[3],
            name.as_deref().unwrap_or("-"),
            b.x,
            b.y
        ));
        if show_metal_barricade {
            line.push_str(&format!(
                " bmetal={},{}",
                bs.metal_health, bs.metal_bar_health
            ));
        }
    }
    Ok(line)
}

/// The `CORPSE` line of `tests/original_probe/ZombieAiProbe.java` for a corpse `IsoDeadBody(died)` made.
fn corpse_line(
    tick: usize,
    c: &zomboid_engine::zombie::characters::iso_zombie_kill::Corpse,
) -> String {
    use zomboid_engine::java::float_to_string as fl;
    let b = &c.body;
    let sq = c
        .square
        .map_or("null".to_string(), |(x, y, z)| format!("{x},{y},{z}"));
    format!(
        "CORPSE T {tick} x={} y={} z={} sq={sq} angle={} fwd={},{} fallOnFront={} killedByFall={} crawling={} ragdollFall={} female={} wasZombie={} fakeDead={} skeleton={} rotStage={} items={} worn={} attached={} collidable=false solid=false",
        fl(b.moving.x),
        fl(b.moving.y),
        fl(b.moving.z),
        fl(b.angle),
        fl(c.forward.x),
        fl(c.forward.y),
        b.fall_on_front,
        b.killed_by_fall,
        b.crawling,
        b.ragdoll_fall,
        b.female,
        b.was_zombie,
        b.fake_dead,
        b.was_skeleton,
        b.zombie_rot_stage_at_death,
        b.container.as_ref().map_or(0, |c| c.items.len()),
        b.worn_items.len(),
        b.attached_items.len(),
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("zombieai")
        | Some("zombiehit")
        | Some("zombiekill")
        | Some("zombiestep")
        | Some("zombiecrawl")
        | Some("zombiecrawlmove")
        | Some("zombiethump")
        | Some("zombieclimb")
        | Some("zombieclimbhit")
        | Some("zombieobstacles")
        | Some("zombieattack")
        | Some("zombieattackx")
        | Some("ragdoll")
        | Some("carhit")
        | Some("bullet")
        | Some("zombiefall")
            if a.len() >= 4 =>
        {
            zombieai(Path::new(&a[2]), &a[3..])
        }
        _ => return None,
    })
}
