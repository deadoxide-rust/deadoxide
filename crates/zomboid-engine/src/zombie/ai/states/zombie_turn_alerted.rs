//! zombie.ai.states.ZombieTurnAlerted and IsoZombie.setTurnAlertedValues.
//! Ordinary resident single-player response to an already admitted sound;
//! selection, reaction delay and random offsets are owned by HearingState.
use crate::zombie::{
    characters::{
        iso_zombie::{IsoZombie, ZombieWorld, iso_zombie_sound::HearingOutcome},
        iso_zombie_sp::SpRead,
    },
    core::{math::pz_math, skinnedmodel::animation::animation_player::vector2_get_direction},
    iso::{iso_directions::IsoDirections, iso_grid_square::GetSquare, vector2::Vector2},
};

/// IsoZombie.setTurnAlertedValues: the two asymmetric integer-degree tables.
/// Preserve even the original gaps at 350 in the positive branch and 10 in
/// the negative branch; the graph's unconditional Default node handles "0".
fn turn_alerted_value(degree_sound: f64, degree_zombie: f64) -> &'static str {
    if degree_sound > degree_zombie {
        match (degree_sound - degree_zombie) as i32 {
            0..=35 | 351.. => "45R",
            36..=80 => "90R",
            81..=125 => "135R",
            126..=170 => "180R",
            171..=214 => "180L",
            215..=259 => "135L",
            260..=304 => "90L",
            305..=349 => "45L",
            _ => "0",
        }
    } else {
        match (degree_zombie - degree_sound) as i32 {
            0..=9 | 325.. => "45R",
            11..=55 => "45L",
            56..=100 => "90L",
            101..=145 => "135L",
            146..=190 => "180L",
            191..=234 => "180R",
            235..=279 => "135R",
            280..=324 => "90R",
            _ => "0",
        }
    }
}

/// Vector2.getDirectionNeg, followed by the original different f32 narrowing
/// order for sound and zombie. Math.toDegrees takes a double.
fn degrees(x: f32, y: f32, is_sound: bool) -> f64 {
    let rad = crate::java_fdlibm::atan2(f64::from(x), f64::from(y)) as f32;
    let r = if rad < 0.0 {
        rad.abs()
    } else if is_sound {
        (std::f64::consts::PI * 2.0 - f64::from(rad)) as f32
    } else {
        (std::f64::consts::PI * 2.0) as f32 - rad
    };
    let d = f64::from(r) * 180.0 / std::f64::consts::PI;
    if d as i32 == 360 { 0.0 } else { d }
}

impl IsoZombie {
    /// IsoZombie.setTurnAlertedValues: select original XML clip and store
    /// the angle from the zombie to the center of the heard tile.
    pub fn set_turn_alerted_values(&mut self, sound_x: i32, sound_y: i32) -> Result<(), String> {
        let m = &self.character.moving;
        let dx = sound_x as f32 + 0.5 - m.x;
        let dy = sound_y as f32 + 0.5 - m.y;
        // Java constructs the opposite sound vector by subtraction (not
        // negation; this preserves the sign of exact-zero operands).
        let sd = degrees(
            m.x - (sound_x as f32 + 0.5),
            m.y - (sound_y as f32 + 0.5),
            true,
        );
        let (x, y) = IsoDirections::from_index(m.dir).rot180().to_vector();
        let mut opposite = Vector2::new(x, y);
        opposite.normalize();
        let zd = degrees(opposite.x, opposite.y, false);
        self.sp.turn_alerted_target_angle = vector2_get_direction(dx, dy);
        self.sp_set_string("turnalertedvalue", turn_alerted_value(sd, zd))?;
        self.sp.alerted = true;
        Ok(())
    }

    /// IsoGameCharacter.pathToSound: ordinary resident same-level live path.
    pub fn request_live_sound_path(
        &mut self,
        world: &ZombieWorld,
        squares: &dyn GetSquare,
        sound: [i32; 3],
    ) -> Result<(), String> {
        let sp = world
            .sp
            .as_ref()
            .ok_or("live sound requires single-player world")?;
        let rd = SpRead::new(squares, sp);
        self.path_to_sound_live(sound, &rd)?;
        rd.check()
    }

    fn path_to_sound_live(&mut self, [x, y, z]: [i32; 3], rd: &SpRead) -> Result<(), String> {
        let m = &self.character.moving;
        if !self.path.live_enabled
            || pz_math::fastfloor(m.z) != z
            || !rd.world.has_chunk_for_square(x, y)
        {
            return Err("live sound path requires resident same-level goal".into());
        }
        self.path.path_to_sound((m.x, m.y, m.z), x, y, z);
        self.path_to_aux(x as f32 + 0.5, y as f32 + 0.5, z as f32, rd)
    }

    /// IsoZombie.RespondToSound: apply admitted ordinary non-repeating sound
    /// outcome. HearingState already consumed Rand/Math.random and determined
    /// direction test, delay, offset and last heard values. No target is set.
    pub fn apply_live_hearing_result(
        &mut self,
        world: &ZombieWorld,
        squares: &dyn GetSquare,
        outcome: &HearingOutcome,
    ) -> Result<(), String> {
        if let Some(sound) = outcome.path_to_sound {
            // Validate the admitted scope before changing alert parameters.
            let sp = world
                .sp
                .as_ref()
                .ok_or("live sound requires single-player world")?;
            if !self.path.live_enabled
                || self.is_dead()
                || self.crawling
                || self.on_floor
                || pz_math::fastfloor(self.character.moving.z) != sound[2]
                || !sp.has_chunk_for_square(sound[0], sound[1])
            {
                return Err("live hearing result outside ordinary resident standing zombie".into());
            }
        }
        if let Some([x, y]) = outcome.turn_alerted {
            self.set_turn_alerted_values(x, y)?;
        }
        if let Some(sound) = outcome.path_to_sound {
            self.request_live_sound_path(world, squares, sound)?;
        }
        if let Some(heard) = outcome.last_heard {
            self.sp.last_heard_sound = Some(heard);
        }
        if let Some(delay) = outcome.allow_repath_delay {
            self.allow_repath_delay = delay;
        }
        if outcome.reset_response_timer {
            self.time_since_respond_to_sound = 0.0;
        }
        Ok(())
    }

    /// ZombieTurnAlerted.enter: AnimationPlayer.setTargetAngle only. The
    /// animator owns deferred rotation and the clip's finishing event.
    pub(crate) fn turn_alerted_enter(&mut self) -> Result<(), String> {
        let p = self
            .sp
            .anim_player
            .as_mut()
            .ok_or("ZombieTurnAlerted.enter without AnimationPlayer")?;
        p.target_angle = self.sp.turn_alerted_target_angle;
        Ok(())
    }

    /// ZombieTurnAlerted.exit: request the path to the current integer path
    /// target again, not to the un-offset sound coordinate used for turning.
    pub(crate) fn turn_alerted_exit(&mut self, rd: &SpRead) -> Result<(), String> {
        let sound =
            [self.path.target_x, self.path.target_y, self.path.target_z].map(pz_math::fastfloor);
        if self.path.live_enabled {
            self.path_to_sound_live(sound, rd)?;
        } else {
            self.path_to_sound(sound[0], sound[1], sound[2], rd)?;
        }
        self.sp.alerted = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::pathfind::path_find_behavior2::{Goal, PathFindBehavior2};
    #[test]
    fn exact_asymmetric_alert_bands_and_gaps() {
        // Original Java differences truncate before comparison. Test every
        // boundary, including values deliberately left as "0".
        for (diff, expected) in [
            (1., "45R"),
            (35.9, "45R"),
            (36., "90R"),
            (80.9, "90R"),
            (81., "135R"),
            (125., "135R"),
            (126., "180R"),
            (170., "180R"),
            (171., "180L"),
            (214., "180L"),
            (215., "135L"),
            (259., "135L"),
            (260., "90L"),
            (304., "90L"),
            (305., "45L"),
            (349., "45L"),
            (350., "0"),
            (351., "45R"),
        ] {
            assert_eq!(turn_alerted_value(diff, 0.), expected, "positive {diff}");
        }
        for (diff, expected) in [
            (0., "45R"),
            (9.9, "45R"),
            (10., "0"),
            (11., "45L"),
            (55., "45L"),
            (56., "90L"),
            (100., "90L"),
            (101., "135L"),
            (145., "135L"),
            (146., "180L"),
            (190., "180L"),
            (191., "180R"),
            (234., "180R"),
            (235., "135R"),
            (279., "135R"),
            (280., "90R"),
            (324., "90R"),
            (325., "45R"),
        ] {
            assert_eq!(turn_alerted_value(0., diff), expected, "negative {diff}");
        }
        assert_eq!(degrees(0., 1., true), 0.0);
        assert_eq!(degrees(0., 1., false), 0.0);
        // Same forward east: an east sound and the rotated east-facing
        // zombie compare the same westward opposite vector.
        assert_eq!(
            turn_alerted_value(degrees(-1., 0., true), degrees(-1., 0., false)),
            "45R"
        );
        assert!((vector2_get_direction(0., 1.) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }
    #[test]
    fn sound_goal_uses_tile_center_and_never_character_goal() {
        let mut path = PathFindBehavior2::default();
        path.path_to_character((2.5, 3.5, 0.), [4., 5., 0.]);
        path.path_to_sound((2.5, 3.5, 0.), -2, 7, 0);
        assert_eq!(path.goal, Goal::Sound);
        assert_eq!(
            (path.target_x, path.target_y, path.target_z),
            (-1.5, 7.5, 0.)
        );
        assert!(!path.is_target_location(-1.5, 7.5, 0.));
    }
    /// Native actiongroup/AnimSet, against an unobstructed synthetic resident
    /// square fixture. Test the original finishing event rather than manually
    /// forcing a state or guessing the clip's time.
    #[test]
    #[ignore = "requires original Project Zomboid 42.21 assets (PZ_ROOT)"]
    fn real_zombie_alert_turn_and_sound_walk() -> Result<(), String> {
        use crate::{
            java::Random,
            zombie::{
                characters::{
                    action::action_group::ActionGroups,
                    iso_zombie::{Lore, ZombieAnimAssets, ZombieState},
                    iso_zombie_sp::{PlayerStandIn, SinglePlayerWorld},
                    survivor_factory::SurvivorFactory,
                },
                core::{
                    random::rand_abstract::RandAbstract,
                    skinnedmodel::{
                        advancedanimation::{
                            advanced_animator::load_defaults, animation_set::AnimationSets,
                        },
                        animation::animation_clips::AnimationClips,
                        population::outfit_rng::OutfitRng,
                    },
                    tile_property_alias_map::TilePropertyAliasMap,
                },
                game_sounds::GameSounds,
                iso::{
                    iso_grid_square::IsoGridSquare, sprite::iso_sprite_manager::IsoSpriteManager,
                    sprite_details::iso_flag_type::IsoFlagType,
                },
                zomboid_file_system::ZomboidFileSystem,
            },
        };
        use std::{collections::HashMap, path::PathBuf, rc::Rc};
        struct Grid(HashMap<(i32, i32, i32), IsoGridSquare>);
        impl GetSquare for Grid {
            fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
                self.0.get(&(x, y, z))
            }
        }
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let fs = ZomboidFileSystem::init(&root)?;
        let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human")?;
        let (motion_scale, rotation_scale) = load_defaults(&fs)?;
        let mut groups = ActionGroups::default();
        let mut sets = AnimationSets::default();
        let assets = ZombieAnimAssets {
            action_group: groups.get_action_group_rc(&fs, "zombie"),
            anim_set: sets.get_animation_set_rc(&fs, "zombie", false)?,
            crawler_action_group: groups.get_action_group_rc(&fs, "zombie-crawler"),
            crawler_anim_set: sets.get_animation_set_rc(&fs, "zombie-crawler", false)?,
            clips: Rc::new(clips),
            motion_scale,
            rotation_scale,
        };
        let mut grid = Grid(HashMap::new());
        for y in 11656..11688 {
            for x in 8272..8296 {
                let mut square = IsoGridSquare::new(x, y, 0);
                square.properties.set(IsoFlagType::solidfloor);
                square.collide_matrix = 0;
                grid.0.insert((x, y, 0), square);
            }
        }
        let mut outfit_rng = OutfitRng::default();
        outfit_rng.set_seed(12345);
        let mut world = ZombieWorld {
            player_combat: None,
            rand: RandAbstract::new(Random::new(12345)),
            outfit_rng,
            lore: Lore {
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
            },
            survivors: SurvivorFactory {
                female_forenames: vec!["Test".into()],
                male_forenames: vec!["Test".into()],
                surnames: vec!["Fixture".into()],
            },
            survivor_id_count: 0,
            multiplier: 1.6,
            raining: false,
            anim_assets: Some(assets),
            sp: Some(SinglePlayerWorld {
                player: PlayerStandIn {
                    x: 8290.5,
                    y: 11685.5,
                    z: 0.,
                    width: 0.24,
                    health: 1.,
                    critical_hit: false,
                    dead: Default::default(),
                },
                bodies:Default::default(),
                could_see: false,
                sound_disabled: false,
                damage_assets: Default::default(),
                clothing_degradation: 3,
                loaded_chunks: (1034..1037)
                    .flat_map(|x| (1457..1461).map(move |y| (x, y)))
                    .collect(),
                alias: Rc::new(TilePropertyAliasMap::default()),
                sprites: Rc::new(IsoSpriteManager::new()),
                zombie_object_id: 1,
                game_sounds: Some(Rc::new(GameSounds::default())),
                blood_level: 3,
                corpses:Default::default(),
                thump: Default::default(),
                thump_no_chasing: false,
                trigger_house_alarm: false,
                zombies_fence_lunge: true,
                fence_thumpers_required: 3,
                fence_damage_multiplier: 1.0,
                broken_fences: None,
                bent_fences: None,
                bent_fence_tiles: None,
                crowd:Default::default(),
                square_zombies: Default::default(),
                attackers:Vec::new(),
                dropped_items: None,
            }),
        };
        let mut actor = IsoZombie::new(&mut world)?;
        actor.enable_live_pathfinding();
        actor.place(8280.5, 11670.5, 0.);
        actor.sp.current = Some((8280, 11670, 0));
        actor
            .character
            .set_forward_iso_direction(IsoDirections::E)?;
        actor.tick_live_visual_sp(&mut world, &grid, 1.0)?;
        assert_eq!(actor.current_state, Some(ZombieState::Idle));
        // The sound direction is north, but the offset destination differs.
        // The turn must select the original 90L clip; exit must re-path to
        // the actual offset destination (not the source of the turn).
        let outcome = HearingOutcome {
            path_to_sound: Some([8280, 11665, 0]),
            turn_alerted: Some([8280, 11666]),
            last_heard: Some([8280, 11664, 0]),
            reset_response_timer: true,
            allow_repath_delay: Some(120.),
            ..Default::default()
        };
        actor.apply_live_hearing_result(&world, &grid, &outcome)?;
        assert!(actor.sp.alerted && !actor.sp.target);
        assert_eq!(actor.path.goal, Goal::Sound);
        assert_eq!(actor.sp.last_heard_sound, outcome.last_heard);
        assert_eq!(actor.time_since_respond_to_sound, 0.);
        assert_eq!(actor.allow_repath_delay, 120.);
        let rd = SpRead::new(&grid, world.sp.as_ref().unwrap());
        assert_eq!(
            actor
                .sp_get_variable("turnalertedvalue", &rd)
                .unwrap()
                .get_value_string()
                .as_deref(),
            Some("90L")
        );
        assert!((actor.sp.turn_alerted_target_angle + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        let mut saw_turn = false;
        let mut saw_clip = false;
        let mut saw_walk = false;
        for _ in 0..180 {
            actor.tick_live_visual_sp(&mut world, &grid, 1.0)?;
            assert!(!actor.sp.target, "a sound cannot create a sight target");
            if actor.current_state == Some(ZombieState::TurnAlerted) {
                saw_turn = true;
                let a = &actor.anim.as_ref().unwrap().animator;
                saw_clip |= a
                    .root_layer()
                    .get_live_anim_nodes()
                    .iter()
                    .any(|n| n.is_active() && a.node_anim_name(n) == "Zombie_TurnL90_Alerted");
            }
            if actor.current_state == Some(ZombieState::WalkToward) {
                assert!(!actor.sp.alerted);
                assert_eq!(actor.path.goal, Goal::Sound);
                assert_eq!(
                    (actor.path.target_x, actor.path.target_y),
                    (8280.5, 11665.5)
                );
                saw_walk = true;
                break;
            }
        }
        assert!(
            saw_turn && saw_clip && saw_walk,
            "missing actual turn/clip/exit: {saw_turn}/{saw_clip}/{saw_walk}, {:?}",
            actor.current_state
        );
        Ok(())
    }
}
