//! The sounds a local IsoPlayer keeps by itself, each update: its FMOD parameters (`initFMODParameters`), the heart
//! beat, the voice event, the weapon coming to bear, the bag it carries, the corpse it drags; with
//! zombie.audio.LoopedRangedWeaponSounds and the zombie.audio.parameters classes behind them.
use super::audio_system::{AudioSystem, CharacterSoundEmitter, EmitterId};
use super::footstep::MovementType;
use crate::fmod::fmod::fmod_sound_emitter::ParameterId;
use crate::zombie::characters::player_sound_cues::SoundCue;
use crate::zombie::core::properties::iso_property_type::{FENCE_TYPE_HIGH, FENCE_TYPE_LOW};
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_object::IsoObject;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::scripting::item::{Item, Value};
use crate::zombie::scripting::objects::moodle_type::MoodleType;

/// What the sounds of an update read of the player (IsoPlayer's getters).
#[derive(Clone, Debug)]
pub struct PlayerSoundState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub is_player_moving: bool,
    pub on_fire: bool,
    pub voice_type: i32,
    pub voice_pitch: f32,
    pub deaf: bool,
    pub dead: bool,
    /// in FitnessState with the variable ExerciseStarted
    pub exercising: bool,
    /// getRoomDef().getArea() of the square's room, or the square size of its player-made room
    pub room_size: Option<f32>,
    pub footstep_material: i32,
    pub footstep_material2: i32,
    /// getCurrentSquare().getHiddenStash() != null
    pub on_stash_tile: bool,
    /// the square has a tree or a bush
    pub in_foliage: bool,
    /// getHealth()
    pub health: f32,
    pub shoe_type: i32,
    /// stats.get(CharacterStat.PANIC)
    pub panic: f32,
    pub asleep: bool,
    pub true_multiplier: f32,
    pub thirty_fps_multiplier: f32,
    /// descriptor.getVoicePrefix()
    pub voice_prefix: String,
    /// getMoodles().getMoodleLevel of each MoodleType (by index), None without moodles
    pub moodles: Option<Vec<i32>>,
    /// isWeaponReady() && isAiming()
    pub weapon_to_bear: bool,
    /// getBringToBearSound / getAimReleaseSound of the HandWeapon in the primary hand
    pub bring_to_bear_sound: Option<String>,
    pub aim_release_sound: Option<String>,
    pub baggage: Baggage,
    /// the corpse drags along / turns (`updateDraggingCorpseSounds`: bPlayDrag, bPlayTurn)
    pub corpse_drag: bool,
    pub corpse_turn: bool,
    /// the weapon that may go on with its attack loop: an aimed firearm, loaded and not jammed
    pub loop_weapon: bool,
    /// isAiming && isAnyAimKeyDown && isAttackButtonDown && !isDoShove
    pub attack_held: bool,
}

impl Default for PlayerSoundState {
    fn default() -> Self {
        PlayerSoundState {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            is_player_moving: false,
            on_fire: false,
            voice_type: 0,
            voice_pitch: 0.0,
            deaf: false,
            dead: false,
            exercising: false,
            room_size: None,
            footstep_material: 0,
            footstep_material2: 0,
            on_stash_tile: false,
            in_foliage: false,
            health: 1.0,
            shoe_type: 0,
            panic: 0.0,
            asleep: false,
            true_multiplier: 1.0,
            thirty_fps_multiplier: 1.0,
            voice_prefix: String::new(),
            moodles: None,
            weapon_to_bear: false,
            bring_to_bear_sound: None,
            aim_release_sound: None,
            baggage: Baggage::None,
            corpse_drag: false,
            corpse_turn: false,
            loop_weapon: false,
            attack_held: false,
        }
    }
}

/// What IsoPlayer.updateEquippedBaggageContainer finds on the back, in the second hand or in the first one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Baggage {
    /// no container: ContainerType.None
    None,
    /// a container and its sound parameter "EquippedBaggageContainer" (null keeps the last type)
    Container(Option<String>),
}

/// zombie.audio.parameters.ParameterEquippedBaggageContainer.ContainerType.valueOf
fn container_type(name: &str) -> Option<i32> {
    [
        "None",
        "HikingBag",
        "DuffleBag",
        "PlasticBag",
        "SchoolBag",
        "ToteBag",
        "GarbageBag",
    ]
    .iter()
    .position(|n| *n == name)
    .map(|i| i as i32)
}

/// zombie.audio.parameters.ParameterMeleeHitSurface.Material, by label
const MELEE_SURFACES: [&str; 17] = [
    "Default",
    "Body",
    "Fabric",
    "Glass",
    "Head",
    "Metal",
    "Plastic",
    "Stone",
    "Wood",
    "GarageDoor",
    "MetalDoor",
    "MetalGate",
    "PrisonMetalDoor",
    "SlidingGlassDoor",
    "WoodDoor",
    "WoodGate",
    "Tree",
];

/// zombie.audio.parameters.ParameterMeleeHitSurface.getMaterialFromString: the label
pub fn melee_hit_surface(material: &str) -> i32 {
    let is = |n: &str| n.eq_ignore_ascii_case(material);
    let name = if is("FarmGate") {
        "MetalDoor"
    } else if is("MetalPoleGateDouble") || is("MetalPoleGateSmall") {
        "MetalGate"
    } else if is("WoodGateSmall") || is("WoodShackDoor") {
        "WoodDoor"
    } else if is("WoodLogGate") {
        "WoodGate"
    } else {
        material
    };
    MELEE_SURFACES
        .iter()
        .position(|n| n.eq_ignore_ascii_case(name.trim()))
        .unwrap_or(0) as i32
}

/// The parameters IsoPlayer.initFMODParameters adds, in its order.
const PLAYER_PARAMETERS: [&str; 22] = [
    "CharacterMoving",
    "CharacterMovementSpeed",
    "CharacterOnFire",
    "CharacterVoiceType",
    "CharacterVoicePitch",
    "Deaf",
    "DragMaterial",
    "Elevation",
    "EquippedBaggageContainer",
    "Exercising",
    "FirearmDistance",
    "FirearmInside",
    "FirearmRoomSize",
    "FootstepMaterial",
    "FootstepMaterial2",
    "IsStashTile",
    "LocalPlayer",
    "MeleeHitSurface",
    "OverlapFoliageType",
    "PlayerHealth",
    "ShoeType",
    "VehicleHitLocation",
];

/// zombie.audio.parameters.ParameterMoodles: the voice event's parameters and the moodle of each
const MOODLES: [(&str, MoodleType); 20] = [
    ("MoodleBleeding", MoodleType::Bleeding),
    ("MoodleBored", MoodleType::Bored),
    ("MoodleDrunk", MoodleType::Drunk),
    ("MoodleEndurance", MoodleType::Endurance),
    ("MoodleFoodEaten", MoodleType::FoodEaten),
    ("MoodleHasACold", MoodleType::HasACold),
    ("MoodleHeavyLoad", MoodleType::HeavyLoad),
    ("MoodleHungry", MoodleType::Hungry),
    ("MoodleHyperthermia", MoodleType::Hyperthermia),
    ("MoodleHypothermia", MoodleType::Hypothermia),
    ("MoodleInjured", MoodleType::Injured),
    ("MoodlePain", MoodleType::Pain),
    ("MoodlePanic", MoodleType::Panic),
    ("MoodleSick", MoodleType::Sick),
    ("MoodleStress", MoodleType::Stress),
    ("MoodleThirst", MoodleType::Thirst),
    ("MoodleTired", MoodleType::Tired),
    ("MoodleUnhappy", MoodleType::Unhappy),
    ("MoodleWet", MoodleType::Wet),
    ("MoodleWindchill", MoodleType::Windchill),
];

/// The sound fields of a local IsoPlayer.
pub struct PlayerSounds {
    pub emitter: CharacterSoundEmitter,
    parameters: Vec<ParameterId>,
    pub movement: MovementType,
    /// parameterMeleeHitSurface.material's label
    pub melee_hit_surface: i32,
    container_type: i32,
    heart_event: i64,
    heart_delay: f32,
    vocal_event: i64,
    moodle_values: [f32; 20],
    aiming_weapon_animation: bool,
    /// `self.sound` of the timed action under way
    action_sound: i64,
    pub attack_loop: LoopedRangedWeaponSound,
}

impl PlayerSounds {
    pub fn new(a: &mut AudioSystem) -> PlayerSounds {
        let list = a.core.new_parameter_list();
        let parameters = PLAYER_PARAMETERS
            .iter()
            .map(|name| {
                let p = a.core.new_local_parameter(name);
                a.core.list_add(list, p);
                p
            })
            .collect();
        PlayerSounds {
            emitter: a.new_character_emitter(list),
            parameters,
            movement: MovementType::Walk,
            melee_hit_surface: 0,
            container_type: 0,
            heart_event: 0,
            // IsoPlayer.heartDelay
            heart_delay: 30.0,
            vocal_event: 0,
            moodle_values: [f32::NAN; 20],
            aiming_weapon_animation: false,
            action_sound: 0,
            attack_loop: LoopedRangedWeaponSound::new(),
        }
    }

    /// The parameters' calculateCurrentValue, in PLAYER_PARAMETERS' order (single player: the listener is the player,
    /// so FirearmDistance is 0 and FirearmInside 1 in a room). PLACEHOLDER: DragMaterial stays Concrete, its value
    /// without a dragged corpse; VehicleHitLocation stays Front, its value before a vehicle hits the player.
    fn values(&self, s: &PlayerSoundState) -> [f32; 22] {
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        [
            flag(s.is_player_moving),
            self.movement.label() as f32,
            flag(s.on_fire),
            s.voice_type as f32,
            s.voice_pitch,
            flag(s.deaf),
            2.0,
            s.z,
            self.container_type as f32,
            flag(s.exercising),
            // getClosestListenerDistanceSquared leaves a deaf listener out: Float.MAX_VALUE, then min(sqrt, 1000)
            if s.deaf { 1000.0 } else { 0.0 },
            flag(s.room_size.is_some()),
            s.room_size.unwrap_or(0.0),
            s.footstep_material as f32,
            s.footstep_material2 as f32,
            flag(s.on_stash_tile),
            1.0,
            self.melee_hit_surface as f32,
            flag(s.in_foliage),
            (s.health / 100.0).clamp(0.0, 1.0),
            s.shoe_type as f32,
            0.0,
        ]
    }

    /// IsoPlayer.updateInternal2, the calls about sound: updateEmitter, updateSoundListener, updateAttackLoopSound,
    /// updateBringToBearSound, updateHeartSound, updateDraggingCorpseSounds, updateVocalProperties and
    /// updateEquippedBaggageContainer.
    pub fn update(&mut self, a: &mut AudioSystem, s: &PlayerSoundState) {
        for (&p, v) in self.parameters.iter().zip(self.values(s)) {
            a.core.parameters[p].next = v;
        }
        self.emitter.update_emitter(a, (s.x, s.y, s.z), true);
        a.listener_tick(0);
        if s.dead {
            self.update_while_dead(a);
            return;
        }
        self.update_attack_loop_sound(a, s);
        self.update_bring_to_bear_sound(a, s);
        self.update_heart_sound(a, s);
        self.update_dragging_corpse_sounds(a, s);
        self.update_vocal_properties(a, s);
        self.update_equipped_baggage_container(s);
    }

    /// IsoPlayer.updateWhileDead's sounds
    fn update_while_dead(&mut self, a: &mut AudioSystem) {
        if self.heart_event != 0 {
            let inst = std::mem::take(&mut self.heart_event);
            self.emitter.each(a, |e, core| e.stop_sound(core, inst));
        }
        if self.attack_loop.is_playing(a) {
            self.attack_loop.stop_attack_loop_sound(a, false);
        }
    }

    /// IsoPlayer.updateHeartSound
    fn update_heart_sound(&mut self, a: &mut AudioSystem, s: &PlayerSoundState) {
        let volume = |me: &Self, a: &mut AudioSystem, v: f32| {
            let inst = me.heart_event;
            me.emitter.each(a, |e, _| e.set_volume(inst, v));
        };
        // GameSound.getUserVolume: 1 without the advanced sound options
        let play = a.core.get_sound("HeartBeat").is_some() && s.panic > 0.0;
        if !s.asleep && play && s.true_multiplier == 1.0 {
            self.heart_delay -= s.thirty_fps_multiplier;
            if self.heart_event == 0 || !self.emitter.is_playing(a, self.heart_event) {
                self.heart_event = self.emitter.play_sound(a, "HeartBeat");
                volume(self, a, 0.0);
            }
            if self.heart_delay <= 0.0 {
                let max = ((1.0 - s.panic / 100.0 * 0.7) * 25.0) as i32 as f32 * 2.0;
                self.heart_delay = max;
                if self.heart_event != 0 {
                    volume(self, a, s.panic / 100.0);
                }
            }
        } else if self.heart_event != 0 {
            volume(self, a, 0.0);
        }
    }

    /// IsoPlayer.updateVocalProperties, with ParameterMoodles.update
    fn update_vocal_properties(&mut self, a: &mut AudioSystem, s: &PlayerSoundState) {
        if self.vocal_event != 0 && !self.emitter.is_playing(a, self.vocal_event) {
            self.vocal_event = 0;
            self.moodle_values = [f32::NAN; 20];
        }
        if self.vocal_event == 0 && !s.dead {
            self.vocal_event = self.emitter.play_sound(a, &s.voice_prefix);
            self.moodle_values = [f32::NAN; 20];
        }
        let inst = self.vocal_event;
        let (false, Some(levels)) = (inst == 0, &s.moodles) else {
            return;
        };
        for ((name, moodle), current) in MOODLES.iter().zip(&mut self.moodle_values) {
            let level = levels.get(*moodle as usize).copied().unwrap_or(0);
            let value = (level as f32 / 4.0).clamp(0.0, 1.0);
            if value != *current {
                *current = value;
                let p = a.core.tables.parameter(name);
                self.emitter
                    .each(a, |e, core| e.set_parameter_value(core, inst, p, value));
            }
        }
    }

    /// IsoPlayer.updateBringToBearSound
    fn update_bring_to_bear_sound(&mut self, a: &mut AudioSystem, s: &PlayerSoundState) {
        if s.weapon_to_bear == self.aiming_weapon_animation {
            return;
        }
        self.aiming_weapon_animation = s.weapon_to_bear;
        let sound = if s.weapon_to_bear {
            &s.bring_to_bear_sound
        } else {
            &s.aim_release_sound
        };
        if let Some(sound) = sound {
            self.emitter.play_sound(a, sound);
        }
    }

    /// IsoPlayer.updateDraggingCorpseSounds
    fn update_dragging_corpse_sounds(&mut self, a: &mut AudioSystem, s: &PlayerSoundState) {
        for (on, name) in [
            (s.corpse_drag, "CorpseDrag"),
            (s.corpse_turn, "CorpseDragTurn"),
        ] {
            let playing = self.emitter.is_playing_name(a, name);
            if on && !playing {
                self.emitter.play_sound(a, name);
            } else if !on && playing {
                self.emitter
                    .each(a, |e, core| e.stop_or_trigger_sound_by_name(core, name));
            }
        }
    }

    /// IsoPlayer.updateEquippedBaggageContainer
    fn update_equipped_baggage_container(&mut self, s: &PlayerSoundState) {
        match &s.baggage {
            Baggage::None => self.container_type = 0,
            Baggage::Container(name) => {
                if let Some(t) = name.as_deref().and_then(container_type) {
                    self.container_type = t;
                }
            }
        }
    }

    /// IsoPlayer.updateAttackLoopSound
    fn update_attack_loop_sound(&mut self, a: &mut AudioSystem, s: &PlayerSoundState) {
        if !self.attack_loop.is_playing(a) {
            return;
        }
        if s.loop_weapon {
            if !s.attack_held {
                self.attack_loop.stop_attack_loop_sound(a, false);
            }
            self.attack_loop.set_state(s);
        } else {
            self.attack_loop.stop_attack_loop_sound(a, false);
        }
    }

    /// IsoPlayer.startAttackLoopSound of a loaded firearm that is not jammed
    pub fn start_attack_loop_sound(
        &mut self,
        a: &mut AudioSystem,
        sound: &str,
        s: &PlayerSoundState,
    ) {
        self.stop_attack_loop(a);
        self.attack_loop.set_state(s);
        self.attack_loop.start_attack_loop_sound(a, sound);
    }

    /// The same asked by a script; the room comes with the next `set_state`
    pub fn start_attack_loop_at(&mut self, a: &mut AudioSystem, sound: &str, at: (f32, f32, f32)) {
        self.attack_loop.at = at;
        self.attack_loop.start_attack_loop_sound(a, sound);
    }

    /// IsoPlayer.stopAttackLoopSound(true)
    pub fn stop_attack_loop(&mut self, a: &mut AudioSystem) {
        if self.attack_loop.is_playing(a) {
            self.attack_loop.stop_attack_loop_sound(a, true);
        }
    }

    /// IsoPlayer.playerVoiceSound: nothing while the same sound plays
    pub fn player_voice_sound(&self, a: &mut AudioSystem, prefix: &str, suffix: &str) -> i64 {
        let name = format!("{prefix}{suffix}");
        if self.emitter.is_playing_name(a, &name) {
            0
        } else {
            self.emitter.play_vocals(a, &name)
        }
    }

    /// IsoPlayer.stopPlayerVoiceSound
    pub fn stop_player_voice_sound(&self, a: &mut AudioSystem, prefix: &str, suffix: &str) {
        let name = format!("{prefix}{suffix}");
        self.emitter
            .each(a, |e, core| e.stop_sound_by_name(core, &name));
    }

    /// IsoPlayer.DoFootstepSound(String), its sound
    pub fn do_footstep_sound(&mut self, a: &mut AudioSystem, kind: &str) {
        self.movement = super::footstep::player_footstep_movement(kind).0;
        self.emitter
            .play_footsteps(a, super::footstep::HUMAN_FOOTSTEPS_COMBINED);
    }
}

/// zombie.audio.LoopedRangedWeaponSounds.Sound of the local player
pub struct LoopedRangedWeaponSound {
    at: (f32, f32, f32),
    /// FirearmInside, FirearmRoomSize, LocalPlayer, Occlusion: value and valueSet
    values: [(f32, f32); 4],
    sound_name: Option<String>,
    instance: i64,
    previous: i64,
    emitter: Option<EmitterId>,
}

impl LoopedRangedWeaponSound {
    fn new() -> LoopedRangedWeaponSound {
        LoopedRangedWeaponSound {
            at: (0.0, 0.0, 0.0),
            values: [(0.0, f32::NAN); 4],
            sound_name: None,
            instance: 0,
            previous: 0,
            emitter: None,
        }
    }

    /// Sound.setPosition and setParameters
    fn set_state(&mut self, s: &PlayerSoundState) {
        self.at = (s.x, s.y, s.z);
        self.values[0].0 = if s.room_size.is_some() { 1.0 } else { 0.0 };
        self.values[1].0 = s.room_size.unwrap_or(0.0);
    }

    /// Sound.isPlaying()
    pub fn is_playing(&self, a: &AudioSystem) -> bool {
        self.emitter
            .is_some_and(|id| a.emitter_ref(id).is_playing(self.instance))
    }

    /// Sound.isPlaying(String)
    pub fn is_playing_name(&self, a: &AudioSystem, name: &str) -> bool {
        self.sound_name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
            && self.is_playing(a)
    }

    fn get_emitter(&mut self, a: &mut AudioSystem) -> EmitterId {
        *self.emitter.get_or_insert_with(|| {
            let id = a.get_free_emitter();
            a.take_ownership_of_emitter(id);
            id
        })
    }

    /// Sound.startAttackLoopSound
    fn start_attack_loop_sound(&mut self, a: &mut AudioSystem, name: &str) {
        self.stop_attack_loop_sound(a, true);
        self.reset_parameters();
        self.sound_name = Some(name.to_string());
        let id = self.get_emitter(a);
        let (e, core) = a.emitter(id);
        self.instance = e.play_sound(core, name);
    }

    /// Sound.stopAttackLoopSound
    fn stop_attack_loop_sound(&mut self, a: &mut AudioSystem, cancel_previous: bool) {
        self.sound_name = None;
        if cancel_previous && self.previous != 0 {
            let id = self.get_emitter(a);
            let (e, core) = a.emitter(id);
            e.set_parameter_value_by_name(core, self.previous, "FirearmCancelShot", 1.0);
            self.previous = 0;
        }
        if self.instance != 0 {
            let id = self.get_emitter(a);
            let (e, core) = a.emitter(id);
            e.stop_sound_delay_release(core, self.instance);
            self.previous = std::mem::take(&mut self.instance);
        }
    }

    fn reset_parameters(&mut self) {
        for v in &mut self.values {
            v.1 = f32::NAN;
        }
    }

    /// Sound.update (LoopedRangedWeaponSounds.update). `could_see`: the square at the position is there and the
    /// closest listener could see it.
    pub fn update(&mut self, a: &mut AudioSystem, could_see: bool) {
        let Some(id) = self.emitter else { return };
        let (e, core) = a.emitter(id);
        e.set_pos(self.at.0, self.at.1, self.at.2);
        if self.instance != 0 {
            self.values[2].0 = 1.0;
            self.values[3].0 = if could_see { 0.0 } else { 1.0 };
            let names = [
                "FirearmInside",
                "FirearmRoomSize",
                "LocalPlayer",
                "Occlusion",
            ];
            for (v, name) in self.values.iter_mut().zip(names) {
                if v.0 != v.1 {
                    v.1 = v.0;
                    e.set_parameter_value_by_name(core, self.instance, name, v.0);
                }
            }
        }
        e.tick(core);
        if e.is_empty() {
            e.set_play_remote_events(false);
            self.reset_parameters();
            a.return_ownership_of_emitter(id);
            self.emitter = None;
        }
    }
}

/// zombie.audio.parameters.ParameterTripObstacleType.ObstacleType
const TRIP_TREE: f32 = 5.0;
const TRIP_ZOMBIE: f32 = 6.0;
const TRIP_COLLIDE_WITH_WALL: f32 = 7.0;
const TRIP_WINDOW: f32 = 9.0;

/// The object a climb plays its sound from: the "FenceTypeLow" and "FenceTypeHigh" of its sprite and its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FenceObject {
    pub low: Option<String>,
    pub high: Option<String>,
    pub name: Option<String>,
}

impl FenceObject {
    /// zombie.iso.IsoGridSquare.getHoppableTo (ClimbOverFenceState.getFence) or, `wall`,
    /// ClimbOverWallState.getClimbableWallN/W, on the square that owns the edge.
    /// PLACEHOLDER: getHoppableOrWindowFrame's window frames are not looked for (none has a fence type: WOOD).
    pub fn find(
        square: &IsoGridSquare,
        north: bool,
        wall: bool,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Option<FenceObject> {
        use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
        use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType;
        square.objects.iter().find_map(|o| {
            let sprite = sm.sprite(o.sprite?);
            let p = &sprite.properties;
            let (hop, collide) = if north {
                (F::HoppableN, F::collideN)
            } else {
                (F::HoppableW, F::collideW)
            };
            let found = if wall {
                !p.has(F::CantClimb)
                    && sprite.tile_type == IsoObjectType::wall
                    && p.has(collide)
                    && !p.has(hop)
            } else {
                p.has(hop)
            };
            found.then(|| FenceObject::of(o, sm, alias))
        })
    }

    pub fn of(o: &IsoObject, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) -> FenceObject {
        let get = |key| {
            let sprite = sm.sprite(o.sprite?);
            sprite.properties.get(alias, key).map(str::to_string)
        };
        FenceObject {
            low: get(FENCE_TYPE_LOW),
            high: get(FENCE_TYPE_HIGH),
            name: o.name.clone(),
        }
    }

    fn is_gravel(&self) -> bool {
        let name = self.name.as_deref().unwrap_or("").to_ascii_lowercase();
        self.low.as_deref() == Some("Sandbag") && name.contains("gravel")
    }

    /// zombie.ai.states.ClimbOverFenceState.getFenceType: ParameterFenceTypeLow.FenceType's value
    pub fn fence_type_low(&self) -> f32 {
        const LOW: [&str; 7] = [
            "Wood",
            "Metal",
            "Sandbag",
            "Gravelbag",
            "Barbwire",
            "RoadBlock",
            "MetalGate",
        ];
        match (&self.low, self.high.as_deref()) {
            (Some(_), _) if self.is_gravel() => 3.0,
            (Some(low), _) => LOW.iter().position(|n| n == low).unwrap_or(0) as f32,
            (None, Some("Metal")) => 1.0,
            (None, Some("MetalGate")) => 6.0,
            _ => 0.0,
        }
    }

    /// zombie.ai.states.ClimbOverFenceState.getTripType: ParameterTripObstacleType.ObstacleType's value
    pub fn trip_type(&self) -> f32 {
        match self.fence_type_low() as i32 {
            5 => 0.0,
            6 => 8.0,
            t => t as f32,
        }
    }

    /// zombie.ai.states.ClimbOverWallState.getFenceType
    pub fn fence_type_high(&self) -> f32 {
        match self.high.as_deref() {
            Some("Metal") => 1.0,
            Some("MetalGate") => 2.0,
            _ => 0.0,
        }
    }
}

/// A sound the item's script names (`Item.swingSound` and the like; None for null)
pub fn item_sound<'a>(item: &'a Item, field: &str) -> Option<&'a str> {
    match item.get(field) {
        Some(Value::Str(Some(s))) => Some(s),
        _ => None,
    }
}

/// zombie.scripting.objects.Item.getSoundByID: `SoundMap = <id> <sound>`, one pair a line, the last of an id wins
pub fn sound_by_id<'a>(item: &'a Item, id: &str) -> Option<&'a str> {
    item.unported
        .iter()
        .rev()
        .filter(|(k, _)| k == "soundmap")
        .find_map(|(_, v)| {
            let mut words = v.split_whitespace();
            (words.next() == Some(id)).then(|| words.next()).flatten()
        })
}

impl PlayerSounds {
    /// zombie.CombatManager.playHitSound: a melee weapon's (or the bare hands') part, on the wielder's emitter. The
    /// ranged part is the zombie's (`ZombieSounds::bullet_hit`). `clean`: neither the shove nor a critical close kill.
    pub fn melee_hit_sound(
        &mut self,
        a: &mut AudioSystem,
        weapon: &Item,
        aim_at_floor: bool,
        clean: bool,
    ) -> i64 {
        let non_empty = |f: &str| item_sound(weapon, f).filter(|s| !s.is_empty());
        let sound = if aim_at_floor {
            non_empty("hitFloorSound").or_else(|| non_empty("zombieHitSound"))
        } else if clean {
            item_sound(weapon, "zombieHitSound")
        } else {
            None
        };
        let Some(sound) = sound else { return 0 };
        if let Some(swing) = item_sound(weapon, "swingSound") {
            self.emitter
                .each(a, |e, core| e.stop_sound_by_name(core, swing));
        }
        self.melee_hit_surface = melee_hit_surface("Body");
        self.emitter.play_sound(a, sound)
    }

    /// Plays what an animation event asked for. `weapon`: the script of the HandWeapon in the primary hand;
    /// `full_auto`: its fire mode is "Auto"; `fence`: the object of a fence sound (null plays nothing).
    pub fn play_cue(
        &mut self,
        a: &mut AudioSystem,
        cue: &SoundCue,
        s: &PlayerSoundState,
        weapon: Option<&Item>,
        full_auto: bool,
        fence: Option<&FenceObject>,
    ) -> i64 {
        let prefix = &s.voice_prefix;
        match cue {
            SoundCue::Play(file) => self.emitter.play_sound(a, file),
            SoundCue::Voice { suffix, restart } => {
                if *restart {
                    self.stop_player_voice_sound(a, prefix, suffix);
                }
                self.player_voice_sound(a, prefix, suffix)
            }
            SoundCue::StopVoice(suffix) => {
                self.stop_player_voice_sound(a, prefix, suffix);
                0
            }
            SoundCue::Action(file) => {
                let last = std::mem::take(&mut self.action_sound);
                if last != 0 {
                    self.emitter.each(a, |e, core| e.stop_sound(core, last));
                }
                if let Some(file) = file {
                    self.action_sound = self.emitter.play_sound(a, file);
                }
                self.action_sound
            }
            // the host has the free emitters
            SoundCue::Square { .. } | SoundCue::Music(_) => 0,
            SoundCue::Swing(id) => {
                let Some(w) = weapon else { return 0 };
                let by_id = (!id.trim().is_empty())
                    .then(|| sound_by_id(w, id))
                    .flatten();
                let Some(sound) = by_id.or_else(|| item_sound(w, "swingSound")) else {
                    return 0;
                };
                self.emitter.play_sound(a, sound)
            }
            SoundCue::SmashSwing => match weapon {
                Some(w) if w.get("ranged") == Some(&Value::Bool(true)) => {
                    self.emitter.play_sound(a, "AttackShove")
                }
                Some(w) => item_sound(w, "swingSound").map_or(0, |s| self.emitter.play_sound(a, s)),
                None => 0,
            },
            SoundCue::Click => weapon
                .and_then(|w| item_sound(w, "clickSound"))
                .map_or(0, |s| self.emitter.play_sound(a, s)),
            // ISReloadWeaponAction.attackHook
            SoundCue::Shoot => {
                let swing = weapon.and_then(|w| item_sound(w, "swingSound"));
                let attack_loop = format!("{}FullAuto", swing.unwrap_or("???"));
                if full_auto && a.core.sounds.sound_by_name.contains_key(&attack_loop) {
                    if !self.attack_loop.is_playing_name(a, &attack_loop) {
                        self.start_attack_loop_sound(a, &attack_loop, s);
                    }
                    0
                } else {
                    swing.map_or(0, |s| self.emitter.play_sound(a, s))
                }
            }
            SoundCue::FenceLow { file, .. } => fence.map_or(0, |f| {
                self.play_with(a, file, true, ("FenceTypeLow", f.fence_type_low()))
            }),
            SoundCue::Trip { file, .. } => fence.map_or(0, |f| {
                self.play_with(a, file, true, ("TripObstacleType", f.trip_type()))
            }),
            SoundCue::FenceHigh { file, .. } => fence.map_or(0, |f| {
                self.play_with(a, file, false, ("FenceTypeHigh", f.fence_type_high()))
            }),
            SoundCue::Window(file) => {
                self.play_with(a, file, false, ("TripObstacleType", TRIP_WINDOW))
            }
            SoundCue::Collide(file) => {
                let inst =
                    self.play_with(a, file, false, ("TripObstacleType", TRIP_COLLIDE_WITH_WALL));
                self.set_movement_speed(a, inst, MovementType::Sprint);
                inst
            }
            SoundCue::BumpFall { tree } => {
                let t = if *tree { TRIP_TREE } else { TRIP_ZOMBIE };
                self.play_with(a, "TripOverObstacle", true, ("TripObstacleType", t))
            }
        }
    }

    /// playSoundImpl, setParameterValue of the player's CharacterMovementSpeed (`speed`) and setParameterValueByName
    fn play_with(
        &self,
        a: &mut AudioSystem,
        file: &str,
        speed: bool,
        (name, value): (&str, f32),
    ) -> i64 {
        let inst = self.emitter.play_sound(a, file);
        if speed {
            self.set_movement_speed(a, inst, self.movement);
        }
        self.emitter.each(a, |e, core| {
            e.set_parameter_value_by_name(core, inst, name, value)
        });
        inst
    }

    fn set_movement_speed(&self, a: &mut AudioSystem, inst: i64, movement: MovementType) {
        let p = a.core.tables.parameter("CharacterMovementSpeed");
        self.emitter.each(a, |e, core| {
            e.set_parameter_value(core, inst, p, movement.label() as f32)
        });
    }
}
