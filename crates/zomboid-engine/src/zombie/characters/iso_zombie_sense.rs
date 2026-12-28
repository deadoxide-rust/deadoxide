//! `zombie.characters.IsoZombie` sensory, hearing, spotting and day/night activity phase methods:
//! `RespondToSound`, `shouldStopThumpingToRespondToSound`, `spotted`, `spottedNew`, `spottedOld`,
//! `updateVisionRadius`, `getVisionRadiusAdjusted`, `getObstacleMod`, `closeSneakBonusCoeff`,
//! `makeInactive`, plus `IsoUtils.isSimilarDirection`, `IsoGameCharacter.getSneakSpotMod`,
//! `IsoGameCharacter.getWeatherHearingMultiplier`, and `IsoGameCharacter.getDotWithForwardDirection`.
use crate::org::joml::vector2f::Vector2f;
use crate::zombie::characters::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use crate::zombie::characters::iso_zombie_sp::{SpRead, Sq};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::{line_clear, IsoGridSquare, TestResults};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::line_clear_collide_main::is_not_clear_old;
use crate::zombie::pathfind::path_find_behavior2::Goal;
use crate::zombie::world_sound_manager::{distance_manhatten_2d, SoundSource, WorldSoundManager};

/// Per-zombie sensory, hearing and rally-group fields on `SpState`.
#[derive(Clone, Debug, PartialEq)]
pub struct SenseState {
    pub sound_attract: f32,
    pub sound_attract_timeout: f32,
    pub sound_react_delay: f32,
    pub sound_source_target: SoundSource,
    pub delayed_sound: (i32, i32, i32),
    pub sound_source_repeating: bool,
    pub sound_source_is_player: bool,
    pub sound_source_is_player_base: bool,
    pub last_target_seen_y: i32,
    pub last_target_seen_z: i32,
    pub spotted_last: bool,
    pub vision_radius_result: f32,
    pub spot_sound_delay: i32,
    pub group_id: Option<usize>,
}

impl Default for SenseState {
    fn default() -> Self {
        SenseState {
            sound_attract: 0.0,
            sound_attract_timeout: 0.0,
            sound_react_delay: 0.0,
            sound_source_target: SoundSource::None,
            delayed_sound: (-1, -1, -1),
            sound_source_repeating: false,
            sound_source_is_player: false,
            sound_source_is_player_base: false,
            last_target_seen_y: -1,
            last_target_seen_z: -1,
            spotted_last: false,
            vision_radius_result: 20.0,
            spot_sound_delay: 0,
            group_id: None,
        }
    }
}

/// World-level climate, lighting, player sneak/stance and time context read by `RespondToSound`,
/// `spottedNew`, `spottedOld`, and `updateActiveState`.
#[derive(Clone, Debug)]
pub struct SenseWorldContext {
    pub climate_rain: f32,
    pub climate_fog: f32,
    pub climate_daylight: f32,
    pub climate_ambient: f32,
    pub climate_view_dist: f32,
    pub view_dist_max: f32,
    pub render_ambient: f32,
    pub realworld_seconds_since_last_update: f32,
    pub spotted_logic: bool,
    pub player_light_rgb: (f32, f32, f32),
    pub zombie_light_rgb: (f32, f32, f32),
    pub square_can_see: bool,
    pub square_could_see: bool,
    pub player_movement_last_frame: Vector2,
    pub player_running: bool,
    pub player_sneaking: bool,
    pub player_aiming: bool,
    pub player_just_moved: bool,
    pub player_sneak_level: i32,
    pub player_inconspicuous: bool,
    pub player_conspicuous: bool,
    pub player_torch_strength: f32,
    pub player_seen_this_frame: bool,
    pub player_could_be_seen_this_frame: bool,
    pub player_targeted_by_zombie: bool,
    pub player_last_targeted: f32,
    pub player_sneak_xp: f32,
    pub player_lightfoot_xp: f32,
}

impl Default for SenseWorldContext {
    fn default() -> Self {
        SenseWorldContext {
            climate_rain: 0.0,
            climate_fog: 0.0,
            climate_daylight: 1.0,
            climate_ambient: 1.0,
            climate_view_dist: 20.0,
            view_dist_max: 42.0,
            render_ambient: 1.0,
            realworld_seconds_since_last_update: 0.016_666_668,
            spotted_logic: true,
            player_light_rgb: (1.0, 1.0, 1.0),
            zombie_light_rgb: (1.0, 1.0, 1.0),
            square_can_see: true,
            square_could_see: true,
            player_movement_last_frame: Vector2::default(),
            player_running: false,
            player_sneaking: false,
            player_aiming: false,
            player_just_moved: false,
            player_sneak_level: 0,
            player_inconspicuous: false,
            player_conspicuous: false,
            player_torch_strength: 0.0,
            player_seen_this_frame: false,
            player_could_be_seen_this_frame: false,
            player_targeted_by_zombie: false,
            player_last_targeted: 0.0,
            player_sneak_xp: 0.0,
            player_lightfoot_xp: 0.0,
        }
    }
}

/// zombie.characters.IsoZombie.temporaryMapCloseSneakBonusDir & temporaryMapCloseSneakBonusValue
fn close_sneak_bonus_entry(sprite_name: &str) -> Option<(&'static str, f32)> {
    match sprite_name {
        "trashcontainers_01_08"
        | "trashcontainers_01_09"
        | "trashcontainers_01_10"
        | "trashcontainers_01_11"
        | "trashcontainers_01_12"
        | "trashcontainers_01_13"
        | "trashcontainers_01_14"
        | "trashcontainers_01_15"
        | "f_bushes_1_96"
        | "f_bushes_1_97"
        | "f_bushes_1_98"
        | "f_bushes_1_99"
        | "f_bushes_1_100"
        | "f_bushes_1_101"
        | "f_bushes_1_102"
        | "f_bushes_1_103"
        | "f_bushes_1_104"
        | "f_bushes_1_105"
        | "f_bushes_1_106"
        | "f_bushes_1_107"
        | "f_bushes_1_108"
        | "f_bushes_1_109"
        | "f_bushes_1_110"
        | "f_bushes_1_111"
        | "f_bushes_2_0"
        | "f_bushes_2_1"
        | "f_bushes_2_2"
        | "f_bushes_2_3"
        | "f_bushes_2_4"
        | "f_bushes_2_5"
        | "f_bushes_2_6"
        | "f_bushes_2_7"
        | "f_bushes_2_10"
        | "f_bushes_2_11"
        | "f_bushes_2_12"
        | "f_bushes_2_13"
        | "f_bushes_2_14"
        | "f_bushes_2_15"
        | "f_bushes_2_16"
        | "f_bushes_2_17"
        | "vegetation_ornamental_01_0"
        | "vegetation_ornamental_01_1"
        | "vegetation_ornamental_01_2"
        | "vegetation_ornamental_01_3"
        | "vegetation_ornamental_01_4"
        | "vegetation_ornamental_01_5"
        | "vegetation_ornamental_01_6"
        | "vegetation_ornamental_01_7"
        | "vegetation_ornamental_01_10"
        | "vegetation_ornamental_01_11"
        | "vegetation_ornamental_01_12"
        | "vegetation_ornamental_01_13"
        | "fencing_01_96"
        | "fencing_01_98"
        | "fencing_01_100"
        | "fencing_01_102" => Some(("NWSE", 100.0)),
        "fencing_01_32"
        | "fencing_01_33"
        | "carpentry_02_41"
        | "carpentry_02_45"
        | "carpentry_02_49"
        | "fixtures_doors_fences_01_98"
        | "fixtures_doors_fences_01_99"
        | "fixtures_doors_fences_01_106"
        | "fixtures_doors_fences_01_107"
        | "fixtures_doors_fences_01_50"
        | "fixtures_doors_fences_01_51"
        | "fixtures_doors_fences_01_58"
        | "fixtures_doors_fences_01_59"
        | "fixtures_doors_fences_01_9"
        | "fixtures_doors_fences_01_13"
        | "fixtures_doors_fences_01_5" => Some(("N", 100.0)),
        "fencing_01_34"
        | "fencing_01_35"
        | "carpentry_02_40"
        | "carpentry_02_44"
        | "carpentry_02_48"
        | "fixtures_doors_fences_01_104"
        | "fixtures_doors_fences_01_105"
        | "fixtures_doors_fences_01_96"
        | "fixtures_doors_fences_01_97"
        | "fixtures_doors_fences_01_48"
        | "fixtures_doors_fences_01_49"
        | "fixtures_doors_fences_01_56"
        | "fixtures_doors_fences_01_57"
        | "fixtures_doors_fences_01_8"
        | "fixtures_doors_fences_01_12"
        | "fixtures_doors_fences_01_4" => Some(("W", 100.0)),
        "fencing_01_36" | "carpentry_02_42" | "carpentry_02_46" | "carpentry_02_50" => {
            Some(("NW", 100.0))
        }
        "fencing_01_4" => Some(("W", 60.0)),
        "fencing_01_5" => Some(("N", 60.0)),
        "fencing_01_6" => Some(("NW", 60.0)),
        _ => None,
    }
}

/// zombie.iso.IsoUtils.isSimilarDirection(IsoGameCharacter, float, float, float, float, float)
pub fn is_similar_direction(
    chr_x: f32,
    chr_y: f32,
    xa: f32,
    ya: f32,
    xb: f32,
    yb: f32,
    similar: f32,
) -> bool {
    let mut va = Vector2f::new(xa - chr_x, ya - chr_y);
    va.normalize();
    let mut vnb = Vector2f::new(chr_x - xb, chr_y - yb);
    vnb.normalize();
    va.add(vnb);
    va.length() < similar
}

/// zombie.characters.IsoGameCharacter.getSneakSpotMod
pub fn get_sneak_spot_mod(sneak_level: i32) -> f32 {
    let result = match sneak_level {
        1 => 0.9,
        2 => 0.8,
        3 => 0.75,
        4 => 0.7,
        5 => 0.65,
        6 => 0.6,
        7 => 0.55,
        8 => 0.5,
        9 => 0.45,
        10 => 0.4,
        _ => 0.95,
    };
    result * 1.2f32
}

/// zombie.characters.IsoGameCharacter.getWeatherHearingMultiplier
pub fn get_weather_hearing_multiplier(rain_intensity: f32, fog_intensity: f32) -> f32 {
    let mut result_mod = 1.0f32;
    result_mod -= rain_intensity * 0.33f32;
    result_mod - fog_intensity * 0.1f32
}

/// zombie.iso.IsoUtils.DistanceToSquared(float, float, float, float)
fn dist_sq_2d(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = f64::from(x2 - x1);
    let dy = f64::from(y2 - y1);
    (dx * dx + dy * dy) as f32
}

impl IsoZombie {
    /// zombie.characters.IsoZombie.makeInactive(boolean)
    pub fn make_inactive(
        &mut self,
        b_inactive: bool,
        world: &mut ZombieWorld,
    ) -> Result<(), String> {
        if b_inactive != self.inactive {
            if b_inactive {
                let n = world.rand.next(3) + 1;
                self.walk_type = Some(format!("slow{n}"));
                self.running = false;
                self.inactive = true;
                self.speed_type = 3;
                self.do_zombie_speed(world);
            } else {
                self.speed_type = -1;
                self.inactive = false;
                self.do_zombie_stats(world)?;
            }
        }
        Ok(())
    }

    /// zombie.characters.IsoGameCharacter.getLookVector
    pub fn get_look_vector(&self) -> Vector2 {
        let angle = self.sp.anim_player.as_ref().map_or_else(
            || self.character.forward_direction.get_direction(),
            |p| p.angle,
        );
        let c = crate::java_fdlibm::cos(f64::from(angle)) as f32;
        let s = crate::java_fdlibm::sin(f64::from(angle)) as f32;
        Vector2::new(c, s)
    }

    /// zombie.characters.IsoGameCharacter.getDotWithForwardDirection(float, float)
    pub fn get_dot_with_forward_direction(&self, target_x: f32, target_y: f32) -> f32 {
        let mut v1 = Vector2::new(
            target_x - self.character.moving.x,
            target_y - self.character.moving.y,
        );
        v1.normalize();
        let mut v2 = self.get_look_vector();
        v2.normalize();
        v1.x * v2.x + v1.y * v2.y
    }

    /// zombie.characters.IsoZombie.shouldStopThumpingToRespondToSound(WorldSound)
    fn should_stop_thumping_to_respond_to_sound(
        &self,
        sound_id: Option<usize>,
        sounds: &WorldSoundManager,
        rd: &SpRead,
    ) -> bool {
        let Some(id) = sound_id else {
            return false;
        };
        let Some(sound) = sounds.get(id) else {
            return false;
        };
        if sound.source_is_zombie {
            return false;
        }
        if sound.radius < 10 {
            return false;
        }
        if self.current_state != Some(ZombieState::Thump) {
            return false;
        }
        if self.sp.target {
            if self.is_target_location_known()
                && self.get_dot_with_forward_direction(rd.world.player.x, rd.world.player.y) > 0.0
            {
                return false;
            }
            if !self.is_target_location_known()
                && self.get_dot_with_forward_direction(
                    self.sp.last_target_seen_x as f32,
                    self.sp.sense.last_target_seen_y as f32,
                ) > 0.0
            {
                return false;
            }
        }
        self.get_dot_with_forward_direction(sound.x as f32, sound.y as f32) < 0.0
    }

    /// zombie.characters.IsoZombie.RespondToSound() (single-player). `math_random` is `java.lang.Math.random()`: a stream
    /// apart from `Rand`, drawn only when the way to the sound is blocked.
    /// NOT PORTED: `ghost`, `isUseless`, `isNearSirenVehicle`, the worn items' hearing modifier (1.0 here).
    pub fn respond_to_sound(
        &mut self,
        sounds: &WorldSoundManager,
        sense: &SenseWorldContext,
        world: &mut ZombieWorld,
        rd: &SpRead,
        math_random: &mut dyn FnMut() -> f64,
    ) -> Result<(), String> {
        let (mx, my, mz) = (
            self.character.moving.x,
            self.character.moving.y,
            self.character.moving.z,
        );
        let (xi, yi, zi) = (
            pz_math::fastfloor(mx),
            pz_math::fastfloor(my),
            pz_math::fastfloor(mz),
        );
        let target_x = pz_math::fastfloor(self.path.target_x);
        let target_y = pz_math::fastfloor(self.path.target_y);
        let target_z = pz_math::fastfloor(self.path.target_z);

        // Stop approaching a repeating sound once within 4 tiles with clear LOS.
        if matches!(
            self.current_state,
            Some(ZombieState::PathFind | ZombieState::WalkToward)
        ) && self.path.goal == Goal::Sound
            && zi == target_z
            && self.sp.sense.sound_source_repeating
        {
            let dist = dist_sq_2d(mx, my, target_x as f32, target_y as f32);
            if dist < 16.0
                && line_clear(
                    &rd.world.sprites,
                    &rd.world.alias,
                    &Sq(rd.squares),
                    xi,
                    yi,
                    zi,
                    target_x,
                    target_y,
                    zi,
                    false,
                    10000,
                    false,
                ) != TestResults::Blocked
            {
                self.sp_set_bool("bPathfind", false)?;
                self.sp_set_bool("bMoving", false)?;
                self.path.live_path.clear();
                self.path.live_path_attached = false;
            }
        }

        if self.sp.sense.sound_react_delay > 0.0 {
            self.sp.sense.sound_react_delay -= world.thirty_fps_multiplier();
            if self.sp.sense.sound_react_delay < 0.0 {
                self.sp.sense.sound_react_delay = 0.0;
            }
            if self.sp.sense.sound_react_delay > 0.0 {
                return Ok(());
            }
        }

        let weather_mult = get_weather_hearing_multiplier(sense.climate_rain, sense.climate_fog);
        let hearing_mult =
            WorldSoundManager::get_hearing_multiplier_zombie(self.hearing, 1.0, weather_mult);

        let mut tmp_sound_attract = 0.0f32;
        let mut tmp_sound_source_target = SoundSource::None;
        let mut sound_id =
            sounds.get_sound_zomb(self.sp.sense.sound_source_target, self.sp.current, false);
        let attract = sounds.get_sound_attract(sound_id, mx, my, mz, hearing_mult, rd.squares);
        if attract <= 0.0 {
            sound_id = None;
        }
        if let Some(id) = sound_id {
            tmp_sound_attract = attract;
            if let Some(s) = sounds.get(id) {
                tmp_sound_source_target = s.source;
            }
            self.sp.sense.sound_attract = attract;
            self.sp.sense.sound_attract_timeout = 60.0;
        } else if self.sp.sense.sound_attract_timeout > 0.0 {
            self.sp.sense.sound_attract_timeout -= world.thirty_fps_multiplier();
            if self.sp.sense.sound_attract_timeout < 0.0 {
                self.sp.sense.sound_attract_timeout = 0.0;
            }
        }

        let sound_b = sounds.get_biggest_sound_zomb(
            xi,
            yi,
            zi,
            true,
            self.sp.current,
            hearing_mult,
            rd.squares,
            false,
        );
        if let Some(bid) = sound_b.sound_id {
            if self.sp.sense.sound_attract_timeout == 0.0
                || self.sp.sense.sound_attract * 2.0 < sound_b.attract
            {
                sound_id = Some(bid);
                tmp_sound_attract = sound_b.attract;
                if let Some(s) = sounds.get(bid) {
                    tmp_sound_source_target = s.source;
                }
            }
        }

        if let Some(id) = sound_id {
            if let Some(s) = sounds.get(id) {
                if s.repeating && s.z == zi {
                    let dist = dist_sq_2d(mx, my, s.x as f32, s.y as f32);
                    if dist < 25.0
                        && line_clear(
                            &rd.world.sprites,
                            &rd.world.alias,
                            &Sq(rd.squares),
                            xi,
                            yi,
                            zi,
                            s.x,
                            s.y,
                            zi,
                            false,
                            10000,
                            false,
                        ) != TestResults::Blocked
                    {
                        sound_id = None;
                    }
                }
            }
        }

        if self.should_stop_thumping_to_respond_to_sound(sound_id, sounds, rd) {
            self.sp.thump.target.set(None);
        }

        if let Some(id) = sound_id {
            if let Some(s) = sounds.get(id) {
                self.sp.sense.sound_attract = tmp_sound_attract;
                self.sp.sense.sound_source_target = tmp_sound_source_target;
                self.sp.sense.sound_react_delay = world.rand.next_range(0, 16) as f32;
                self.sp.sense.delayed_sound = (s.x, s.y, s.z);
                self.sp.sense.sound_source_repeating = s.repeating;
                self.sp.sense.sound_source_is_player = s.source_is_player;
                self.sp.sense.sound_source_is_player_base = s.source_is_player_base;
            }
        }

        if self.sp.sense.delayed_sound.0 != -1 && self.sp.sense.sound_react_delay == 0.0 {
            let (mut sound_x, mut sound_y, sound_z) = self.sp.sense.delayed_sound;
            self.sp.sense.delayed_sound.0 = -1;
            let dist = distance_manhatten_2d(mx, my, sound_x as f32, sound_y as f32) / 2.5f32;
            let d = dist as i32;
            sound_x += world.rand.next_range(-d, d);
            sound_y += world.rand.next_range(-d, d);

            if matches!(
                self.current_state,
                Some(ZombieState::PathFind | ZombieState::WalkToward)
            ) && matches!(self.path.goal, Goal::Location | Goal::Sound)
            {
                if !is_similar_direction(
                    mx,
                    my,
                    sound_x as f32,
                    sound_y as f32,
                    self.path.target_x,
                    self.path.target_y,
                    0.5,
                ) {
                    self.set_turn_alerted_values(sound_x, sound_y)?;
                    self.path_to_sound(sound_x, sound_y, sound_z, rd)?;
                    self.sp.last_heard_sound = Some([
                        pz_math::fastfloor(self.path.target_x),
                        pz_math::fastfloor(self.path.target_y),
                        pz_math::fastfloor(self.path.target_z),
                    ]);
                    self.allow_repath_delay = 120.0;
                    self.time_since_respond_to_sound = 0.0;
                }
                return Ok(());
            }

            if self.time_since_respond_to_sound < 60.0 {
                return Ok(());
            }

            if !is_similar_direction(
                mx,
                my,
                sound_x as f32,
                sound_y as f32,
                mx + self.character.forward_direction.x,
                my + self.character.forward_direction.y,
                0.5,
            ) {
                self.set_turn_alerted_values(sound_x, sound_y)?;
            }

            if line_clear(
                &rd.world.sprites,
                &rd.world.alias,
                &Sq(rd.squares),
                xi,
                yi,
                zi,
                sound_x,
                sound_y,
                sound_z,
                false,
                10000,
                false,
            ) != TestResults::Blocked
            {
                self.path_to_sound(sound_x, sound_y, sound_z, rd)?;
                self.sp.last_heard_sound = Some([
                    pz_math::fastfloor(self.path.target_x),
                    pz_math::fastfloor(self.path.target_y),
                    pz_math::fastfloor(self.path.target_z),
                ]);
            } else {
                let mut offset_hearing = 2;
                if sense.climate_rain > 0.5 {
                    offset_hearing = 5;
                }
                if world.lore.hearing == 1 {
                    offset_hearing -= 2;
                }
                if world.lore.hearing == 3 {
                    offset_hearing += 2;
                }
                offset_hearing = offset_hearing.clamp(2, 10);
                let mut heard =
                    || -offset_hearing + (math_random() * f64::from(offset_hearing * 2 + 1)) as i32;
                let heard_x = heard();
                let heard_y = heard();
                self.path_to_sound(sound_x + heard_x, sound_y + heard_y, sound_z, rd)?;
                // the original adds the offset a second time here
                self.sp.last_heard_sound = Some([
                    pz_math::fastfloor(self.path.target_x) + heard_x,
                    pz_math::fastfloor(self.path.target_y) + heard_y,
                    pz_math::fastfloor(self.path.target_z),
                ]);
            }

            self.allow_repath_delay = 120.0;
            self.time_since_respond_to_sound = 0.0;
        }
        Ok(())
    }

    /// zombie.characters.IsoZombie.closeSneakBonusCoeff
    fn close_sneak_bonus_coeff(
        sq: Option<&IsoGridSquare>,
        dir: IsoDirections,
        rd: &SpRead,
    ) -> Option<f32> {
        let sq = sq?;
        for obj in &sq.objects {
            let Some(spr_ref) = obj.sprite else {
                continue;
            };
            let Some(name) = rd.world.sprites.sprite(spr_ref).name.as_deref() else {
                continue;
            };
            if let Some((dirs, val)) = close_sneak_bonus_entry(name) {
                let matched = match dir {
                    IsoDirections::N => dirs.contains('N'),
                    IsoDirections::S => dirs.contains('S'),
                    IsoDirections::W => dirs.contains('W'),
                    IsoDirections::E => dirs.contains('E'),
                    _ => false,
                };
                if matched {
                    return Some(val / 100.0f32);
                }
            }
        }
        None
    }

    /// zombie.characters.IsoZombie.getObstacleMod
    fn get_obstacle_mod(sq_coord: (i32, i32, i32), dir: IsoDirections, rd: &SpRead) -> f32 {
        let sq = rd
            .squares
            .get_grid_square(sq_coord.0, sq_coord.1, sq_coord.2);
        if let Some(coeff) = Self::close_sneak_bonus_coeff(sq, dir, rd) {
            return 1.0f32 - coeff;
        }
        let next_sq =
            rd.squares
                .get_grid_square(sq_coord.0 + dir.dx(), sq_coord.1 + dir.dy(), sq_coord.2);
        let next_dir = match dir {
            IsoDirections::S => IsoDirections::N,
            IsoDirections::E => IsoDirections::W,
            other => other,
        };
        if let Some(coeff) = Self::close_sneak_bonus_coeff(next_sq, next_dir, rd) {
            1.0f32 - coeff
        } else {
            1.0f32
        }
    }

    /// zombie.characters.IsoZombie.getVisionRadiusAdjusted
    fn get_vision_radius_adjusted(
        &self,
        darkness_penalty: f32,
        rain_penalty: f32,
        fog_penalty: f32,
        world: &ZombieWorld,
    ) -> f32 {
        let mut vr = 20.0f32 - darkness_penalty.max(rain_penalty + fog_penalty);
        if self.sight == 1 || world.lore.sight == 1 {
            vr *= 1.75f32;
        }
        if self.sight == 3 || world.lore.sight == 3 {
            vr *= 0.35f32;
        }
        // `vr /= this.getWornItemsVisionModifier()` (1.0 when naked)
        if self.sp.eat.get().target.is_some() {
            vr *= 0.5f32;
        }
        vr
    }

    /// zombie.characters.IsoZombie.updateVisionRadius
    pub fn update_vision_radius(
        &mut self,
        sense: &SenseWorldContext,
        world: &ZombieWorld,
        rd: &SpRead,
    ) {
        let rain_penalty = sense.climate_rain * 2.5f32;
        let fog_penalty = sense.climate_fog * 7.0f32;
        let darkness_penalty = if self.sp.target {
            let px = pz_math::fastfloor(rd.world.player.x);
            let py = pz_math::fastfloor(rd.world.player.y);
            let pz = pz_math::fastfloor(rd.world.player.z);
            if rd.squares.get_grid_square(px, py, pz).is_some() {
                let (r, g, b) = sense.player_light_rgb;
                let light_level = r.max(g).max(b);
                (1.0f32 - light_level) * 5.0f32
            } else {
                (1.0f32 - sense.climate_daylight.min(sense.climate_ambient)) * 5.0f32
            }
        } else {
            (1.0f32 - sense.climate_daylight.min(sense.climate_ambient)) * 5.0f32
        };
        let vr =
            self.get_vision_radius_adjusted(darkness_penalty, rain_penalty, fog_penalty, world);
        self.sp.sense.vision_radius_result = pz_math::clamp(vr, 10.0, 20.0);
    }

    /// zombie.characters.IsoZombie.spotted(IsoMovingObject, boolean)
    pub fn spotted_sp(
        &mut self,
        b_forced: bool,
        sense: &mut SenseWorldContext,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        if sense.spotted_logic {
            self.spotted_new(b_forced, sense, world, rd)
        } else {
            self.spotted_old(b_forced, sense, world, rd)
        }
    }

    /// zombie.characters.IsoZombie.spottedNew(IsoMovingObject, boolean)
    pub fn spotted_new(
        &mut self,
        b_forced: bool,
        sense: &mut SenseWorldContext,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let Some((zx, zy, zz)) = self.sp.current else {
            return Ok(());
        };
        let Some(z_sq) = rd.squares.get_grid_square(zx, zy, zz) else {
            return Ok(());
        };
        let px = pz_math::fastfloor(rd.world.player.x);
        let py = pz_math::fastfloor(rd.world.player.y);
        let pz = pz_math::fastfloor(rd.world.player.z);
        if rd.squares.get_grid_square(px, py, pz).is_none() {
            return Ok(());
        }
        if z_sq.has(IsoFlagType::smoke) {
            self.sp.target = false;
            self.sp.sense.spotted_last = false;
            return Ok(());
        }
        if rd.world.player.dead.get() {
            return Ok(());
        }
        let mut chance = 100.0f32;
        let (pr, pg, pb) = sense.player_light_rgb;
        let light_data = ((pr + pg + pb) / 3.0f32).clamp(0.0, 1.0);
        chance *= light_data;
        if pz != zz {
            let dif = (pz - zz).abs() * 5 + 1;
            chance /= dif as f32;
        }
        let (mx, my) = (self.character.moving.x, self.character.moving.y);
        let mut this_to_other = Vector2::new(rd.world.player.x - mx, rd.world.player.y - my);
        let mut view_dist = sense.climate_view_dist;
        if this_to_other.get_length() > view_dist {
            return Ok(());
        }
        if this_to_other.get_length() < view_dist {
            view_dist = this_to_other.get_length();
        }
        view_dist *= 1.1f32;
        if view_dist > sense.view_dist_max {
            view_dist = sense.view_dist_max;
        }
        this_to_other.normalize();
        let this_forward = self.get_look_vector();
        let cos_angle = this_forward.x * this_to_other.x + this_forward.y * this_to_other.y;
        self.update_vision_radius(sense, world, rd);
        // IsoMovingObject.DistTo(IsoMovingObject) uses DistanceManhatten!
        if distance_manhatten_2d(mx, my, rd.world.player.x, rd.world.player.y)
            > self.sp.sense.vision_radius_result
        {
            chance = 0.0;
        }
        if view_dist > 0.5f32 {
            if cos_angle < -0.4f32 {
                chance = 0.0;
            } else if cos_angle < -0.2f32 {
                chance /= 8.0f32;
            } else if cos_angle < -0.0f32 {
                chance /= 4.0f32;
            } else if cos_angle < 0.2f32 {
                chance /= 2.0f32;
            } else if cos_angle <= 0.4f32 {
                chance *= 2.0f32;
            } else if cos_angle <= 0.6f32 {
                chance *= 8.0f32;
            } else if cos_angle <= 0.8f32 {
                chance *= 16.0f32;
            } else {
                chance *= 32.0f32;
            }
        }
        if chance > 0.0 && self.sp.target && sense.square_can_see {
            sense.player_targeted_by_zombie = true;
            sense.player_last_targeted = 0.0;
        }
        let movement_data = sense.player_movement_last_frame.get_length();
        let movement_mod = if movement_data == 0.5f32 {
            1.0f32
        } else if movement_data == 1.0f32 {
            1.5f32
        } else if movement_data == 1.5f32 {
            2.0f32
        } else {
            0.8f32
        };
        chance *= movement_mod;
        if view_dist < 5.0f32
            && ((!sense.player_running && !sense.player_sneaking && !sense.player_aiming)
                || sense.player_running)
        {
            chance *= 3.0f32;
        }
        let sneaking_mod = if sense.player_sneaking {
            get_sneak_spot_mod(sense.player_sneak_level)
        } else {
            1.0f32
        };
        chance *= sneaking_mod;
        if b_forced {
            chance = 1_000_000.0f32;
        }
        if self.bonus_spot_time > 0.0 {
            chance *= 5.0f32;
        }
        if self.sight == 1 {
            chance *= 2.5f32;
        }
        if self.sight == 3 {
            chance *= 0.45f32;
        }
        if self.inactive {
            chance *= 0.25f32;
        }
        let mut trait_mod = 1.0f32;
        if sense.player_inconspicuous {
            trait_mod = 0.8f32;
        }
        if sense.player_conspicuous {
            trait_mod = 1.2f32;
        }
        chance *= trait_mod;
        let mut shelter_mod = 1.0f32;
        if (zx, zy, zz) != (px, py, pz) && sense.player_sneaking {
            let x_diff = (zx - px).abs();
            let y_diff = (zy - py).abs();
            let dir = if x_diff > y_diff {
                if zx - px > 0 {
                    IsoDirections::E
                } else {
                    IsoDirections::W
                }
            } else if zy - py > 0 {
                IsoDirections::S
            } else {
                IsoDirections::N
            };
            shelter_mod = Self::get_obstacle_mod((px, py, pz), dir, rd);
        }
        chance *= shelter_mod;
        // No vehicles in SP arena -> carObstacleMod = 1.0; wornItemsVisionModifier = 1.0
        if self.sp.eat.get().target.is_some() && chance > 0.0 {
            chance *= 0.5f32;
        }
        self.spotted_finish(chance, view_dist, b_forced, true, sense, world, rd)
    }

    /// zombie.characters.IsoZombie.spottedOld(IsoMovingObject, boolean)
    pub fn spotted_old(
        &mut self,
        b_forced: bool,
        sense: &mut SenseWorldContext,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let Some((zx, zy, zz)) = self.sp.current else {
            return Ok(());
        };
        let Some(z_sq) = rd.squares.get_grid_square(zx, zy, zz) else {
            return Ok(());
        };
        let px = pz_math::fastfloor(rd.world.player.x);
        let py = pz_math::fastfloor(rd.world.player.y);
        let pz = pz_math::fastfloor(rd.world.player.z);
        let Some(p_sq) = rd.squares.get_grid_square(px, py, pz) else {
            return Ok(());
        };
        if z_sq.has(IsoFlagType::smoke) {
            self.sp.target = false;
            self.sp.sense.spotted_last = false;
            return Ok(());
        }
        if rd.world.player.dead.get() {
            return Ok(());
        }
        let mut chance = 200.0f32;
        let (pr, pg, pb) = sense.player_light_rgb;
        let mut delta = (pr + pg + pb) / 3.0f32;
        let mut delta2 = sense.render_ambient;
        let (zr, zg, zb) = sense.zombie_light_rgb;
        let mut mdelta = (zr + zg + zb) / 3.0f32;
        mdelta = mdelta * mdelta * mdelta;
        delta = delta.clamp(0.0, 1.0);
        mdelta = mdelta.clamp(0.0, 1.0);
        let difdelta = 1.0f32 - (delta - mdelta);
        if delta < 0.2f32 {
            delta = 0.2f32;
        }
        if delta2 < 0.2f32 {
            delta2 = 0.2f32;
        }
        if p_sq.room != z_sq.room {
            chance = 50.0f32;
            if (p_sq.room.is_some() && z_sq.room.is_none())
                || (p_sq.room.is_none() && z_sq.room.is_some())
            {
                chance = 20.0f32;
                if !sense.player_aiming && !sense.player_sneaking {
                    if sense.player_movement_last_frame.get_length() <= 0.04f32 && delta < 0.4f32 {
                        chance = 10.0f32;
                    }
                } else if delta < 0.4f32 {
                    chance = 0.0f32;
                } else {
                    chance = 10.0f32;
                }
            }
        }
        let (mx, my) = (self.character.moving.x, self.character.moving.y);
        let mut this_to_other = Vector2::new(rd.world.player.x - mx, rd.world.player.y - my);
        if pz != zz {
            let dif = (pz - zz).abs() * 5 + 1;
            chance /= dif as f32;
        }
        let mut view_dist = sense.climate_view_dist;
        if this_to_other.get_length() > view_dist {
            return Ok(());
        }
        if this_to_other.get_length() < view_dist {
            view_dist = this_to_other.get_length();
        }
        view_dist *= 1.1f32;
        if view_dist > sense.view_dist_max {
            view_dist = sense.view_dist_max;
        }
        this_to_other.normalize();
        let this_forward = self.get_look_vector();
        let cos_angle = this_forward.x * this_to_other.x + this_forward.y * this_to_other.y;
        self.update_vision_radius(sense, world, rd);
        if distance_manhatten_2d(mx, my, rd.world.player.x, rd.world.player.y)
            > self.sp.sense.vision_radius_result
        {
            chance -= 10000.0f32;
        }
        if view_dist > 0.5f32 {
            if cos_angle < -0.4f32 {
                chance = 0.0;
            } else if cos_angle < -0.2f32 {
                chance /= 8.0f32;
            } else if cos_angle < -0.0f32 {
                chance /= 4.0f32;
            } else if cos_angle < 0.2f32 {
                chance /= 2.0f32;
            } else if cos_angle <= 0.4f32 {
                chance *= 2.0f32;
            } else if cos_angle <= 0.6f32 {
                chance *= 8.0f32;
            } else if cos_angle <= 0.8f32 {
                chance *= 16.0f32;
            } else {
                chance *= 32.0f32;
            }
        }
        if chance > 0.0 && self.sp.target && sense.square_can_see {
            sense.player_targeted_by_zombie = true;
            sense.player_last_targeted = 0.0;
        }
        chance *= difdelta;
        let dif_z = pz - zz;
        if dif_z >= 1 {
            chance /= dif_z as f32 * 3.0f32;
        }
        let dist_alpha = pz_math::clamp(view_dist / sense.climate_view_dist, 0.0, 1.0);
        chance *= 1.0f32 - dist_alpha;
        chance *= 1.0f32 - dist_alpha;
        chance *= 1.0f32 - dist_alpha;
        let close_delta = pz_math::clamp(view_dist / 10.0f32, 0.0, 1.0);
        chance *= 1.0f32 + (1.0f32 - close_delta) * 10.0f32;
        let movement = sense.player_movement_last_frame.get_length();
        if sense.player_torch_strength > 0.0 {
            chance *= 3.0f32;
        }
        if movement < 0.01f32 {
            chance *= 0.5f32;
        } else if sense.player_sneaking {
            chance *= 0.4f32;
        } else if sense.player_aiming {
            chance *= 0.75f32;
        } else if movement < 0.06f32 {
            chance *= 0.8f32;
        } else {
            chance *= 2.4f32;
        }
        if self.sp.eat.get().target.is_some() {
            chance *= 0.6f32;
        }
        if view_dist < 5.0f32
            && ((!sense.player_running && !sense.player_sneaking && !sense.player_aiming)
                || sense.player_running)
        {
            chance *= 3.0f32;
        }
        if self.sp.sense.spotted_last && self.time_since_seen_flesh < 120.0f32 {
            chance = 1000.0f32;
        }
        chance *= get_sneak_spot_mod(sense.player_sneak_level);
        chance *= delta2;
        chance *= 0.3f32;
        if b_forced {
            chance = 1_000_000.0f32;
        }
        if self.bonus_spot_time > 0.0 {
            chance = 1_000_000.0f32;
        }
        chance *= 1.2f32;
        if self.sight == 1 {
            chance *= 2.5f32;
        }
        if self.sight == 3 {
            chance *= 0.45f32;
        }
        if self.inactive {
            chance *= 0.25f32;
        }
        chance *= 0.25f32;
        if sense.player_inconspicuous {
            chance *= 0.5f32;
        }
        if sense.player_conspicuous {
            chance *= 2.0f32;
        }
        chance *= 1.6f32;
        if (zx, zy, zz) != (px, py, pz) && sense.player_sneaking {
            let mut solid_test: Option<&IsoGridSquare> = None;
            let x_diff = (zx - px).abs();
            let y_diff = (zy - py).abs();
            let square_test = if x_diff > y_diff {
                if zx - px > 0 {
                    rd.squares.get_grid_square(px + 1, py, pz)
                } else {
                    solid_test = rd.squares.get_grid_square(px - 1, py, pz);
                    Some(p_sq)
                }
            } else if zy - py > 0 {
                rd.squares.get_grid_square(px, py + 1, pz)
            } else {
                solid_test = rd.squares.get_grid_square(px, py - 1, pz);
                Some(p_sq)
            };
            if let Some(sq_test) = square_test {
                let mut sneak_tile_bonus =
                    p_sq.near_wall_sneak_bonus(&rd.world.alias, &Sq(rd.squares))?;
                if sneak_tile_bonus == 1.0f32 {
                    if let Some(solid_sq) = solid_test {
                        sneak_tile_bonus =
                            solid_sq.get_grid_sneak_modifier(&rd.world.alias, true)?;
                    }
                }
                if sneak_tile_bonus > 1.0f32 {
                    // IsoMovingObject.DistTo(int, int) uses DistanceManhatten!
                    let dist_to_tile = distance_manhatten_2d(
                        sq_test.x as f32,
                        sq_test.y as f32,
                        rd.world.player.x,
                        rd.world.player.y,
                    );
                    if dist_to_tile > 1.0f32 {
                        sneak_tile_bonus /= dist_to_tile;
                    }
                    chance /= sneak_tile_bonus;
                }
            }
        }
        if self.sp.eat.get().target.is_some() && chance > 0.0 {
            chance *= 0.5f32;
        }
        self.spotted_finish(chance, view_dist, b_forced, false, sense, world, rd)
    }

    /// Common tail of `IsoZombie.spottedNew` and `IsoZombie.spottedOld`: probability clamp, `Rand.Next(10000)` roll,
    /// Sneak/Lightfoot XP rolls on miss, or target/repath update on hit.
    #[allow(clippy::too_many_arguments)]
    fn spotted_finish(
        &mut self,
        mut chance: f32,
        view_dist: f32,
        b_forced: bool,
        is_new: bool,
        sense: &mut SenseWorldContext,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        chance = pz_math::fastfloor(chance) as f32;
        chance = chance.min(400.0f32);
        chance /= 400.0f32;
        chance = chance.clamp(0.0, 1.0);
        let mp = world.multiplier;
        chance = (1.0 - crate::java_fdlibm::pow(f64::from(1.0f32 - chance), f64::from(mp))) as f32;
        chance *= 100.0f32;
        let success = (world.rand.next(10000) as f32 / 100.0f32) < chance;
        if !success {
            if chance > 20.0f32 && view_dist < 15.0f32 {
                sense.player_could_be_seen_this_frame = true;
            }
            let can_add_xp = !sense.player_could_be_seen_this_frame
                && !sense.player_seen_this_frame
                && sense.player_sneaking
                && sense.player_just_moved;
            let bound = (1100.0f32 * (1.0f32 / mp)) as i32;
            if can_add_xp && world.rand.next(bound) == 0 {
                sense.player_sneak_xp += 1.0;
            }
            if can_add_xp && world.rand.next(bound) == 0 {
                sense.player_lightfoot_xp += 1.0;
            }
            return Ok(());
        }
        sense.player_seen_this_frame = true;
        if !b_forced {
            self.bonus_spot_time = if is_new { 720.0 } else { 120.0 };
        }
        self.sp.last_target_seen_x = pz_math::fastfloor(rd.world.player.x);
        self.sp.sense.last_target_seen_y = pz_math::fastfloor(rd.world.player.y);
        self.sp.sense.last_target_seen_z = pz_math::fastfloor(rd.world.player.z);
        if self.current_state == Some(ZombieState::StaggerBack) {
            return Ok(());
        }
        if !self.sp.target {
            self.sp.target_seen_time = 0.0;
        }
        self.sp.target = true;
        let (mx, my, mz) = (
            self.character.moving.x,
            self.character.moving.y,
            self.character.moving.z,
        );
        self.sp.vector_to_target.x = rd.world.player.x - mx;
        self.sp.vector_to_target.y = rd.world.player.y - my;
        let vec_len = self.sp.vector_to_target.get_length();
        if !b_forced {
            self.time_since_seen_flesh = 0.0;
            self.sp.target_seen_time += sense.realworld_seconds_since_last_update;
            if is_new {
                self.sp.can_see_target = self.sp.current.is_some() && sense.square_could_see;
            }
        }
        if !self.sp.sense.spotted_last
            || self.current_state != Some(ZombieState::Lunge)
            || self.sp.lunge_timer <= 0.0
        {
            if pz_math::fastfloor(mz) == pz_math::fastfloor(rd.world.player.z)
                && vec_len <= 3.5f32
                && self.character.moving.state_event_delay_timer <= 0.0
                && !is_not_clear_old(
                    rd.squares,
                    &rd.world.alias,
                    mx,
                    my,
                    rd.world.player.x,
                    rd.world.player.y,
                    pz_math::fastfloor(mz),
                    3,
                )?
            {
                self.sp.target = true;
                if self.current_state == Some(ZombieState::Lunge) {
                    return Ok(());
                }
            }
            self.sp.sense.spotted_last = true;
            let in_smoke = self.sp.current.is_some_and(|(x, y, z)| {
                rd.squares
                    .get_grid_square(x, y, z)
                    .is_some_and(|s| s.has(IsoFlagType::smoke))
            });
            if !in_smoke {
                self.sp.target = true;
                if self.allow_repath_delay > 0.0 {
                    return Ok(());
                }
                self.path_to_character_sp(rd)?;
                if world.rand.next(5) == 0 {
                    self.sp.sense.spot_sound_delay = 200;
                }
                self.allow_repath_delay = 480.0;
            }
        }
        Ok(())
    }

    /// zombie.characters.IsoZombie.pathToCharacter (single-player)
    pub fn path_to_character_sp(&mut self, rd: &SpRead) -> Result<(), String> {
        if self.allow_repath_delay > 0.0
            && matches!(
                self.current_state,
                Some(ZombieState::PathFind | ZombieState::WalkToward)
            )
        {
            return Ok(());
        }
        let m = &self.character.moving;
        let chr = (m.x, m.y, m.z);
        let p = &rd.world.player;
        self.path.path_to_character(chr, [p.x, p.y, p.z]);
        self.path_to_aux(p.x, p.y, p.z, rd)
    }
}
