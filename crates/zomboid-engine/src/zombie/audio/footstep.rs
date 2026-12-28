//! zombie.audio.parameters.ParameterFootstepMaterial, ParameterFootstepMaterial2 and the footstep half of
//! zombie.characters.CharacterSoundEmitter (`playFootsteps`): which FMOD parameter values a footstep of a character on
//! a square gets, and how the emitter keeps its two footstep instances.
//!
//! The singletons the originals read are explicit inputs here: `FMODManager.instance.getNumListeners()`,
//! `IsoPlayer.players` (only z and the Deaf trait matter), `IsoCell.gridSquareIsSnow` and
//! `IsoGridSquare.getPuddlesInGround` (both need the climate and the renderer: the caller passes what they answer).

use crate::zombie::core::properties::iso_property_type::FOOTSTEP_MATERIAL;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType;

/// zombie.characters.IsoGameCharacter.DoFootstepSound: the GameSound every footstep plays.
pub const HUMAN_FOOTSTEPS_COMBINED: &str = "HumanFootstepsCombined";

/// zombie.audio.parameters.ParameterFootstepMaterial.FootstepMaterial (the `label` is the FMOD parameter value)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootstepMaterial {
    Upstairs,
    BrokenGlass,
    Concrete,
    Grass,
    Gravel,
    Puddle,
    Snow,
    Wood,
    Carpet,
    Dirt,
    Sand,
    Ceramic,
    Metal,
}

impl FootstepMaterial {
    /// zombie.audio.parameters.ParameterFootstepMaterial.FootstepMaterial.label
    pub fn label(self) -> i32 {
        self as i32
    }

    /// Enum.name()
    pub fn name(self) -> &'static str {
        match self {
            FootstepMaterial::Upstairs => "Upstairs",
            FootstepMaterial::BrokenGlass => "BrokenGlass",
            FootstepMaterial::Concrete => "Concrete",
            FootstepMaterial::Grass => "Grass",
            FootstepMaterial::Gravel => "Gravel",
            FootstepMaterial::Puddle => "Puddle",
            FootstepMaterial::Snow => "Snow",
            FootstepMaterial::Wood => "Wood",
            FootstepMaterial::Carpet => "Carpet",
            FootstepMaterial::Dirt => "Dirt",
            FootstepMaterial::Sand => "Sand",
            FootstepMaterial::Ceramic => "Ceramic",
            FootstepMaterial::Metal => "Metal",
        }
    }

    /// The implicit `FootstepMaterial.valueOf`: the exact constant name, `None` is the IllegalArgumentException.
    pub fn value_of(name: &str) -> Option<FootstepMaterial> {
        Some(match name {
            "Upstairs" => FootstepMaterial::Upstairs,
            "BrokenGlass" => FootstepMaterial::BrokenGlass,
            "Concrete" => FootstepMaterial::Concrete,
            "Grass" => FootstepMaterial::Grass,
            "Gravel" => FootstepMaterial::Gravel,
            "Puddle" => FootstepMaterial::Puddle,
            "Snow" => FootstepMaterial::Snow,
            "Wood" => FootstepMaterial::Wood,
            "Carpet" => FootstepMaterial::Carpet,
            "Dirt" => FootstepMaterial::Dirt,
            "Sand" => FootstepMaterial::Sand,
            "Ceramic" => FootstepMaterial::Ceramic,
            "Metal" => FootstepMaterial::Metal,
            _ => return None,
        })
    }
}

/// zombie.audio.parameters.ParameterFootstepMaterial2.FootstepMaterial2
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootstepMaterial2 {
    None,
    BrokenGlass,
    PuddleShallow,
    PuddleDeep,
    Garbage,
    Leaves,
}

impl FootstepMaterial2 {
    /// zombie.audio.parameters.ParameterFootstepMaterial2.FootstepMaterial2.label
    pub fn label(self) -> i32 {
        self as i32
    }

    /// Enum.name()
    pub fn name(self) -> &'static str {
        match self {
            FootstepMaterial2::None => "None",
            FootstepMaterial2::BrokenGlass => "BrokenGlass",
            FootstepMaterial2::PuddleShallow => "PuddleShallow",
            FootstepMaterial2::PuddleDeep => "PuddleDeep",
            FootstepMaterial2::Garbage => "Garbage",
            FootstepMaterial2::Leaves => "Leaves",
        }
    }
}

/// One entry of `IsoPlayer.players` as `getMaterial` reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListeningPlayer {
    /// `player == this.character`
    pub is_character: bool,
    pub z: f32,
    /// `player.hasTrait(CharacterTrait.DEAF)`
    pub deaf: bool,
}

/// zombie.core.math.PZMath.fastfloor(float)
fn fastfloor(x: f32) -> i32 {
    let xi = x as i32;
    if x < xi as f32 {
        xi - 1
    } else {
        xi
    }
}

/// zombie.iso.IsoObject.isStairsObject (isStairsNorth || isStairsWest over `getType`, MAX without a sprite)
fn is_stairs_object(object: &IsoObject, sm: &IsoSpriteManager) -> bool {
    let Some(sprite) = object.sprite else {
        return false;
    };
    matches!(
        sm.sprite(sprite).tile_type,
        IsoObjectType::stairsTN
            | IsoObjectType::stairsMN
            | IsoObjectType::stairsBN
            | IsoObjectType::stairsTW
            | IsoObjectType::stairsMW
            | IsoObjectType::stairsBW
    )
}

/// zombie.audio.parameters.ParameterFootstepMaterial.getMaterial. `players` is `IsoPlayer.players[0..numPlayers]`
/// (`None` = null). The second value is the `DebugType.Sound` error the original logs for an unknown
/// `FootstepMaterial` property value (it then falls back as if the square had none).
pub fn footstep_material(
    num_listeners: i32,
    players: &[Option<ListeningPlayer>],
    character_z: f32,
    square: Option<&IsoGridSquare>,
    is_snow: bool,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> (FootstepMaterial, Option<String>) {
    if num_listeners == 1 {
        for player in players.iter().flatten() {
            if !player.is_character && !player.deaf {
                if fastfloor(player.z) < fastfloor(character_z) {
                    return (FootstepMaterial::Upstairs, None);
                }
                break;
            }
        }
    }

    let mut staircase = false;
    let mut material_object: Option<&IsoObject> = None;
    if let Some(square) = square {
        if is_snow {
            return (FootstepMaterial::Snow, None);
        }
        for object in &square.objects {
            if object.kind == ObjectKind::IsoWorldInventoryObject {
                continue;
            }
            // IsoObject.getProperties: the sprite's, null without a sprite
            let Some(sprite) = object.sprite else {
                continue;
            };
            if is_stairs_object(object, sm) {
                staircase = true;
            }
            if sm
                .sprite(sprite)
                .properties
                .has_str(alias, FOOTSTEP_MATERIAL)
            {
                material_object = Some(object);
            }
        }
    }

    let mut error = None;
    let material = material_object
        .and_then(|o| o.sprite)
        .and_then(|s| sm.sprite(s).properties.get(alias, FOOTSTEP_MATERIAL));
    if let Some(material) = material {
        match FootstepMaterial::value_of(material) {
            Some(m) => return (m, None),
            None => error = Some(format!("Unknown FootstepMaterial: {material}")),
        }
    }
    let m = if staircase {
        FootstepMaterial::Wood
    } else {
        FootstepMaterial::Concrete
    };
    (m, error)
}

/// zombie.audio.parameters.ParameterFootstepMaterial2.getMaterial. `puddles_in_ground` is what
/// `square.getPuddlesInGround()` answers (-1 in a room).
pub fn footstep_material2(
    square: Option<&IsoGridSquare>,
    puddles_in_ground: f32,
    sm: &IsoSpriteManager,
) -> FootstepMaterial2 {
    let Some(square) = square else {
        return FootstepMaterial2::None;
    };
    // IsoGridSquare.getBrokenGlass: the first IsoBrokenGlass of specialObjects
    if square
        .objects
        .iter()
        .any(|o| o.special && o.kind == ObjectKind::IsoBrokenGlass)
    {
        return FootstepMaterial2::BrokenGlass;
    }
    for object in &square.objects {
        let Some(sprite) = object.sprite else {
            continue;
        };
        let tileset = sm.sprite(sprite).tileset_name.as_deref();
        if matches!(tileset, Some("d_trash_1") | Some("trash_01")) {
            return FootstepMaterial2::Garbage;
        }
        if tileset == Some("d_floorleaves_1") {
            return FootstepMaterial2::Leaves;
        }
    }
    if puddles_in_ground > 0.5 {
        FootstepMaterial2::PuddleDeep
    } else if puddles_in_ground > 0.1 {
        FootstepMaterial2::PuddleShallow
    } else {
        FootstepMaterial2::None
    }
}

/// zombie.audio.parameters.ParameterCharacterMovementSpeed.MovementType (label = FMOD value)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovementType {
    SneakWalk,
    SneakRun,
    Strafe,
    Walk,
    Run,
    Sprint,
}

impl MovementType {
    /// zombie.audio.parameters.ParameterCharacterMovementSpeed.MovementType.label
    pub fn label(self) -> i32 {
        self as i32
    }
}

/// zombie.characters.IsoPlayer.DoFootstepSound(String): the movement type it sets on
/// `parameterCharacterMovementSpeed` and the speed it passes on to `DoFootstepSound(float)` (an unknown type keeps
/// Walk and 0.5).
pub fn player_footstep_movement(kind: &str) -> (MovementType, f32) {
    match kind {
        "sneak_walk" => (MovementType::SneakWalk, 0.25),
        "sneak_run" => (MovementType::SneakRun, 0.25),
        "strafe" => (MovementType::Strafe, 0.5),
        "walk" => (MovementType::Walk, 0.5),
        "run" => (MovementType::Run, 0.75),
        "sprint" => (MovementType::Sprint, 1.0),
        _ => (MovementType::Walk, 0.5),
    }
}

/// zombie.audio.parameters.ParameterShoeType.ShoeType (label = FMOD value)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShoeType {
    Barefoot,
    Boots,
    FlipFlops,
    Shoes,
    Slippers,
    Sneakers,
}

impl ShoeType {
    /// zombie.audio.parameters.ParameterShoeType.ShoeType.label
    pub fn label(self) -> i32 {
        self as i32
    }
}

/// zombie.audio.parameters.ParameterShoeType.getShoeType: `shoes` is the script item name (`Item.getName`) of the
/// first item visual worn on the Shoes body location, `None` without one.
pub fn shoe_type(shoes: Option<&str>) -> ShoeType {
    let Some(t) = shoes else {
        return ShoeType::Barefoot;
    };
    if t.contains("Boots") || t.contains("Wellies") {
        ShoeType::Boots
    } else if t.contains("FlipFlop") {
        ShoeType::FlipFlops
    } else if t.contains("Slippers") {
        ShoeType::Slippers
    } else if t.contains("Trainer") {
        ShoeType::Sneakers
    } else {
        ShoeType::Shoes
    }
}

/// What zombie.characters.CharacterSoundEmitter.playFootsteps asks of its `footsteps` FMODSoundEmitter.
pub trait FootstepEmitter {
    /// FMODSoundEmitter.isPlaying(long)
    fn is_playing(&mut self, inst: u64) -> bool;
    /// FMODSoundEmitter.restart(long)
    fn restart(&mut self, inst: u64) -> bool;
    /// FMODSoundEmitter.stopSoundLocal(long)
    fn stop_sound_local(&mut self, inst: u64);
    /// FMODSoundEmitter.playSoundImpl(file, false, null)
    fn play_sound_impl(&mut self, file: &str) -> u64;
}

/// zombie.characters.CharacterSoundEmitter.footstep1/footstep2
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FootstepSlots {
    pub footstep1: u64,
    pub footstep2: u64,
}

impl FootstepSlots {
    /// zombie.characters.CharacterSoundEmitter.playFootsteps (the `volume` argument is not used by the original:
    /// the event plays at its clip's volume). Not called on a server.
    pub fn play_footsteps(&mut self, footsteps: &mut impl FootstepEmitter, file: &str) {
        let mut playing1 = footsteps.is_playing(self.footstep1);
        let playing2 = footsteps.is_playing(self.footstep2);
        if playing1 && playing2 {
            std::mem::swap(&mut self.footstep1, &mut self.footstep2);
            if footsteps.restart(self.footstep2) {
                return;
            }
            footsteps.stop_sound_local(self.footstep2);
            self.footstep2 = 0;
        } else if playing2 {
            self.footstep1 = self.footstep2;
            self.footstep2 = 0;
            playing1 = true;
        }
        let inst = footsteps.play_sound_impl(file);
        if !playing1 {
            self.footstep1 = inst;
        } else {
            self.footstep2 = inst;
        }
    }
}

/// zombie.audio.parameters.ParameterVehicleRoadMaterial.getMaterial of a square, its label: 0 concrete, 1 grass,
/// 2 gravel, 3 puddle, 4 snow, 5 wood, 6 carpet, 7 dirt, 8 sand, 9 railroad. `snow`: IsoCell.gridSquareIsSnow.
pub fn road_material(
    square: &IsoGridSquare,
    snow: bool,
    puddles_in_ground: f32,
    sm: &IsoSpriteManager,
) -> i32 {
    if snow {
        return 4;
    }
    let mut floor = None;
    for object in &square.objects {
        let Some(sprite) = object.sprite.map(|s| sm.sprite(s)) else {
            continue;
        };
        if floor.is_none() && sprite.properties.has(IsoFlagType::solidfloor) {
            floor = Some(sprite);
        }
        if sprite
            .name
            .as_ref()
            .is_some_and(|n| n.starts_with("industry_railroad_"))
        {
            return 9;
        }
    }
    let Some(name) = floor.and_then(|f| f.name.as_deref()) else {
        return 0;
    };
    let ends =
        |tiles: &str, of: [i32; 4]| of.iter().any(|n| name.ends_with(&format!("{tiles}{n}")));
    if ends("blends_natural_01_", [5, 6, 7, 0]) {
        8
    } else if ends("blends_natural_01_", [64, 69, 70, 71]) {
        7
    } else if name.starts_with("blends_natural_01") {
        1
    } else if ends("blends_street_01_", [48, 53, 54, 55]) {
        2
    } else if let Some(index) = name.strip_prefix("floors_interior_tilesandwood_01_") {
        let index = crate::java::parse_int(index).unwrap_or(0);
        if index > 40 && index < 48 {
            5
        } else {
            0
        }
    } else if name.starts_with("carpentry_02_") {
        5
    } else if name.contains("interior_carpet_") {
        6
    } else if f64::from(puddles_in_ground) > 0.1 {
        3
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Log {
        playing: Vec<u64>,
        restart_ok: bool,
        next: u64,
        calls: Vec<String>,
    }
    impl FootstepEmitter for Log {
        fn is_playing(&mut self, inst: u64) -> bool {
            inst != 0 && self.playing.contains(&inst)
        }
        fn restart(&mut self, inst: u64) -> bool {
            self.calls.push(format!("restart {inst}"));
            self.restart_ok
        }
        fn stop_sound_local(&mut self, inst: u64) {
            self.calls.push(format!("stop {inst}"));
            self.playing.retain(|&i| i != inst);
        }
        fn play_sound_impl(&mut self, file: &str) -> u64 {
            self.next += 1;
            self.calls.push(format!("play {file} {}", self.next));
            self.playing.push(self.next);
            self.next
        }
    }

    // Expected sequences worked out by hand from CharacterSoundEmitter.playFootsteps (decompiled, lines 123-147).
    #[test]
    fn play_footsteps_keeps_two_instances_like_the_java() {
        let mut e = Log {
            playing: vec![],
            restart_ok: false,
            next: 0,
            calls: vec![],
        };
        let mut s = FootstepSlots::default();
        s.play_footsteps(&mut e, "F");
        assert_eq!((s.footstep1, s.footstep2), (1, 0));
        s.play_footsteps(&mut e, "F");
        assert_eq!((s.footstep1, s.footstep2), (1, 2));
        // both playing: swap, restart(1) fails, stop 1, play 3 into slot 2
        s.play_footsteps(&mut e, "F");
        assert_eq!((s.footstep1, s.footstep2), (2, 3));
        assert_eq!(e.calls[2..], ["restart 1", "stop 1", "play F 3"]);
        // only slot 2 playing: it moves to slot 1
        e.playing = vec![3];
        s.play_footsteps(&mut e, "F");
        assert_eq!((s.footstep1, s.footstep2), (3, 4));
        e.restart_ok = true;
        s.play_footsteps(&mut e, "F");
        assert_eq!((s.footstep1, s.footstep2), (4, 3));
    }
}
