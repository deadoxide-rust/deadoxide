//! Original local-player contact decisions. Geometry and actor identities are
//! supplied by the scene, never inferred from arbitrary movement failure.
use crate::zombie::iso::iso_directions::IsoDirections;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WallContact {
    pub north: bool,
    pub south: bool,
    pub east: bool,
    pub west: bool,
    pub wall_type: u8,
    /// Actual collided IsoDoor orientation (not an arbitrary blocked edge).
    pub door_north: Option<bool>,
    /// Original checkVaultOver result.
    pub vault_over: bool,
}

impl WallContact {
    pub fn any(self) -> bool {
        self.north || self.south || self.east || self.west
    }

    /// IsoMovingObject.checkHitWall: local sprint and empty CollideType
    /// are checked separately by the controller.
    pub fn valid(self, dir: IsoDirections) -> bool {
        use IsoDirections::*;
        !self.vault_over
            && (self.door_north.is_some_and(|n| {
                if n {
                    self.north || self.south
                } else {
                    self.east || self.west
                }
            }) || (self.wall_type & 1 != 0 && self.north && dir == N)
                || (self.wall_type & 2 != 0 && self.south && dir == S)
                || (self.wall_type & 4 != 0 && self.west && dir == W)
                || (self.wall_type & 8 != 0 && self.east && dir == E))
    }

    /// CollideWithWallState.enter: sequential N,S,E,W assignments.
    pub fn enter_direction(self) -> Option<IsoDirections> {
        use IsoDirections::*;
        if self.west {
            Some(W)
        } else if self.east {
            Some(E)
        } else if self.south {
            Some(S)
        } else if self.north {
            Some(N)
        } else {
            None
        }
    }
}

/// Actual solid overlapping character, in original separation iteration order.
/// Caller checks residency, reach, vertical distance, solidity, and widths.
#[derive(Clone, Copy, Debug)]
pub struct CharacterContact {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub from_behind: bool,
    pub npc_player: bool,
    pub reanimated_grapple_only: bool,
    /// Original (now-lastBump)/100 < 15, resolved from explicit simulation time.
    pub recent_bump: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BumpSide {
    Left,
    Right,
    /// `setBumpType("stagger")`: a zombie lunging over a fence or through a window hit the player
    Stagger,
}
impl BumpSide {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Stagger => "stagger",
        }
    }
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right | Self::Stagger => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharacterBump {
    pub target_id: u64,
    pub player_side: BumpSide,
    pub target_side: BumpSide,
    pub target_hit_from_behind: bool,
    pub report_was_bumped: bool,
    pub fall: bool,
}

/// IsoMovingObject.getBumpedType.
pub fn bump_side(dir: IsoDirections, dx: f32, dy: f32) -> BumpSide {
    use IsoDirections::*;
    let left = match dir {
        S | SE | SW => dx < 0.0,
        N | NE | NW => dx > 0.0,
        E => dy > 0.0,
        W => dy < 0.0,
    };
    if left {
        BumpSide::Left
    } else {
        BumpSide::Right
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BumpChance {
    pub count: i32,
    pub fitness: i32,
    pub strength: i32,
    pub drunk: i32,
    pub clumsy: bool,
    pub graceful: bool,
    pub very_underweight: bool,
    pub underweight: bool,
    pub obese: bool,
    pub overweight: bool,
    pub torso_pain: f32,
}

/// IsoMovingObject.separate: repeated bump fall bound, including the
/// original integer truncation and the independent weight-trait tests.
pub fn bump_fall_bound(f: BumpChance) -> i32 {
    let mut chance = 10 - f.count * 3 + f.fitness + f.strength - f.drunk * 2;
    if f.clumsy {
        chance -= 5;
    }
    if f.graceful {
        chance += 5;
    }
    if f.very_underweight {
        chance -= 8;
    }
    if f.underweight {
        chance -= 4;
    }
    if f.obese {
        chance -= 8;
    }
    if f.overweight {
        chance -= 4;
    }
    if f.torso_pain > 20.0 {
        chance = (chance as f32 - (f.torso_pain - 20.0) / 20.0) as i32;
    }
    chance.clamp(1, 80)
}

// The controlled character has no equipped hands, worn clothing or helmet.
// Visual dirt/blood still use HumanVisual's original quantized byte fields.
// OutfitRNG's clothing intensity draws do not affect a bare body's +.05
// increment, and do not consume the shared gameplay Rand stream.
use super::{body_damage::body_part_type, player_runtime::LocalPlayer};
use crate::{java::JavaRandom, zombie::core::random::rand_abstract::RandAbstract};

/// IsoGameCharacter.damageWhileInTrees (local, non-Tutorial, naked).
/// Called by the original DamageWhileInTrees animation event, not per tick.
/// The server-only injury timer is deliberately not applied in single player.
pub fn damage_while_in_trees<R: JavaRandom>(
    player: &mut LocalPlayer,
    rand: &mut RandAbstract<R>,
    severity: i32,
) -> Result<Option<usize>, String> {
    if player.tutorial {
        return Ok(None);
    }
    if player.body_damage.body_parts.len() != body_part_type::MAX {
        return Err("invalid tree injury body".into());
    }
    let index = rand.next(body_part_type::MAX as i32) as usize;
    let chance = if player.is_running() { 30 } else { 50 }
        + if player.has_trait("Outdoorsman") {
            50
        } else {
            0
        };
    if !rand.next_bool(chance) {
        return Ok(None);
    }
    player.base.human_visual.holes[index] = -1;
    let mut chance = 6;
    if player.has_trait("ThickSkinned") {
        chance += 7;
    }
    if player.has_trait("ThinSkinned") {
        chance -= 3;
    }
    if !rand.next_bool(chance) {
        return Ok(None);
    }
    let fast = player.has_trait("FastHealer");
    let slow = player.has_trait("SlowHealer");
    player.body_damage.body_parts[index].set_foot_scratch(rand, fast, slow, severity);
    // DummyCharacterSoundEmitter.playVocals consumes no gameplay Rand.
    Ok(Some(index))
}

fn bare_visual_increment(value: &mut i8) {
    *value = (((((*value as u8) as f32) / 255.0 + 0.05).clamp(0.0, 1.0)) * 255.0) as i32 as i8;
}
fn fall_part<R: JavaRandom>(rand: &mut RandAbstract<R>) -> usize {
    let part = rand.next_range(0, 6) as usize;
    if rand.next_bool(2) {
        rand.next_range(11, 17) as usize
    } else {
        part
    }
}

/// IsoGameCharacter.fallenOnKnees(false), naked and empty hands, normal
/// debug options. No immediate damage is invented; repeated scratches
/// generate a deep wound without glass as in the original.
pub fn fallen_on_knees<R: JavaRandom>(
    player: &mut LocalPlayer,
    rand: &mut RandAbstract<R>,
    severity: i32,
) -> Result<(), String> {
    if player.body_damage.body_parts.len() != body_part_type::MAX {
        return Err("invalid fall injury body".into());
    }
    let part = fall_part(rand);
    for _ in 0..4 {
        let p = fall_part(rand);
        let n = rand.next_range(2, 6);
        for _ in 0..n {
            bare_visual_increment(&mut player.base.human_visual.dirt[p]);
        }
    }
    if !rand.next_bool(4 + player.perk_level("Nimble")) {
        return Ok(());
    }
    // dropHandItems draws only when equipped items are actually dropped.
    let _ = rand.next_bool(4);
    player.base.human_visual.holes[part] = -1;
    let _ = rand.next(100); // naked clothing defense is zero
    for _ in 0..5 {
        bare_visual_increment(&mut player.base.human_visual.blood[part]);
    }
    let fast = player.has_trait("FastHealer");
    let slow = player.has_trait("SlowHealer");
    let p = &mut player.body_damage.body_parts[part];
    if p.scratched {
        let mut time = rand.next_float(15.0, 20.0);
        if fast {
            time = rand.next_float(11.0, 15.0);
        } else if slow {
            time = rand.next_float(20.0, 32.0);
        }
        p.deep_wound_time = time
            * match severity {
                1 => 0.5,
                3 => 1.5,
                _ => 1.0,
            };
        p.set_deep_wounded(true);
        p.generate_bleeding_with_rand(rand, severity);
    } else {
        p.set_foot_scratch(rand, fast, slow, severity);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wall_requires_actual_wall_or_door_and_no_vault() {
        let c = WallContact {
            north: true,
            wall_type: 1,
            ..Default::default()
        };
        assert!(c.valid(IsoDirections::N));
        assert!(!c.valid(IsoDirections::NE));
        assert!(!WallContact {
            vault_over: true,
            ..c
        }
        .valid(IsoDirections::N));
        assert!(!WallContact { wall_type: 0, ..c }.valid(IsoDirections::N));
        assert!(WallContact {
            wall_type: 0,
            door_north: Some(true),
            ..c
        }
        .valid(IsoDirections::NE));
        assert_eq!(
            WallContact { west: true, ..c }.enter_direction(),
            Some(IsoDirections::W)
        );
    }
    #[test]
    fn bump_direction_and_fall_bound() {
        assert_eq!(bump_side(IsoDirections::N, 1.0, 0.0), BumpSide::Left);
        assert_eq!(bump_side(IsoDirections::S, 1.0, 0.0), BumpSide::Right);
        assert_eq!(bump_side(IsoDirections::W, 0.0, -1.0), BumpSide::Left);
        let f = BumpChance {
            count: 1,
            fitness: 5,
            strength: 5,
            drunk: 0,
            clumsy: false,
            graceful: false,
            very_underweight: false,
            underweight: false,
            obese: false,
            overweight: false,
            torso_pain: 31.0,
        };
        assert_eq!(bump_fall_bound(f), 16);
        assert_eq!(bump_fall_bound(BumpChance { count: 10, ..f }), 1);
    }
}
