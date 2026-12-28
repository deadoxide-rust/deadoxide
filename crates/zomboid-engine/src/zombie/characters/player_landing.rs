//! Local, naked, empty-handed player ground impact. The caller owns the
//! vertical movement, resident square, animation and full BodyDamage.Update.
use super::body_damage::body_part::BodyPart;
use super::body_damage::body_part_type;
use super::player_collision::fallen_on_knees;
use super::player_runtime::LocalPlayer;
use super::stats::CharacterStat;
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;

pub const ISO_WORLD_TO_PHYSICS_Z_SCALE: f32 = 2.44949;
pub const PHYSICS_TO_ISO_WORLD_Z_SCALE: f32 = 0.40824825;
pub const FALL_ACCELERATION: f32 = 9.8;
pub const ISO_FALL_ACCELERATION: f32 = 5.0010414;

/// zombie.characters.FallingConstants.getIsoImpactSpeedFromHeight.
pub fn iso_impact_speed_from_height(height: f32) -> f32 {
    let impact_time = (height * 2.0 / ISO_FALL_ACCELERATION).sqrt();
    ISO_FALL_ACCELERATION * impact_time
}

/// zombie.characters.FallSeverity, ordinal order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum FallSeverity {
    #[default]
    None,
    Light,
    Hard,
    Severe,
    Lethal,
}

/// zombie.characters.FallDamage: the retained impact and animation variables.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FallDamage {
    pub impact_iso_speed: f32,
    pub damaging: bool,
    pub severity: FallSeverity,
}

impl FallDamage {
    /// zombie.characters.FallDamage.setLandingImpact / FallingConstants.getFallSeverity.
    pub fn from_speed(speed: f32) -> Self {
        let severity = if speed >= iso_impact_speed_from_height(3.5) {
            FallSeverity::Lethal
        } else if speed >= iso_impact_speed_from_height(2.5) {
            FallSeverity::Severe
        } else if speed >= iso_impact_speed_from_height(1.5) {
            FallSeverity::Hard
        } else if speed >= iso_impact_speed_from_height(0.35) {
            FallSeverity::Light
        } else {
            FallSeverity::None
        };
        Self {
            impact_iso_speed: speed,
            damaging: speed >= iso_impact_speed_from_height(0.5),
            severity,
        }
    }

    /// zombie.characters.FallDamage.reset.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn is_fall(self) -> bool {
        self.severity != FallSeverity::None
    }
    pub fn is_more_than_light(self) -> bool {
        self.severity > FallSeverity::Light
    }
    pub fn is_more_than_hard(self) -> bool {
        self.severity > FallSeverity::Hard
    }
}

/// World and inventory queries at the actual landing. The player must be
/// naked, empty-handed, awake, local, not climbing/ragdoll and not god mode.
#[derive(Clone, Copy, Debug)]
pub struct LandingInputs {
    /// Floor sprite name startsWith("blends_natural").
    pub natural_floor: bool,
    /// ItemContainer.getCapacityWeight(), getMaxWeight(), respectively.
    /// The latter is sampled again from the local player after BodyDamage.Update.
    pub capacity_weight: f32,
    pub max_weight: f32,
    pub bone_fracture: bool,
    pub injury_severity: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandingInjuryKind {
    Fracture,
    DeepWound,
    Stiffness,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandingInjury {
    pub part: usize,
    pub kind: LandingInjuryKind,
}

/// Externally observable consequences of the landing. The event and sound
/// fields describe the original calls; this engine stage has no Lua/audio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LandingImpact {
    pub health_reduction: f32,
    pub killed_by_fall: bool,
    pub fatal: bool,
    pub on_player_get_damage: bool,
    pub pain_voice: bool,
    pub injuries: Vec<LandingInjury>,
    /// Actual Rand.Next(20) results for fatal splats on a resident floor.
    /// The scene owner must place these sprites; no extra draw is needed.
    pub blood_splats: Vec<i32>,
}

/// zombie.characters.FallingWhileInjured.getDamageMultiplier.
pub fn injured_damage_multiplier(part: &BodyPart) -> f32 {
    let (deep, fracture) = match part.index {
        8 => (1.01, 1.05),
        11..=14 => (1.2, 2.5),
        15..=16 => (1.05, 1.75),
        2..=5 => (1.15, 1.5),
        0..=1 => (1.05, 1.25),
        6 | 7 | 9 | 10 => (1.2, 2.2),
        _ => return 1.0,
    };
    if part.fracture_time > 0.0 {
        fracture
    } else if part.deep_wounded {
        deep
    } else if part.bitten
        || part.scratched
        || part.bleeding
        || part.bite_time > 0.0
        || part.scratch_time > 0.0
        || part.cut_time > 0.0
        || part.have_bullet
        || part.burn_time > 0.0
    {
        1.01
    } else {
        1.0
    }
}

/// zombie.characters.IsoPlayer.handleLandingImpact /
/// IsoGameCharacter.handleLandingImpact, ordinary single-player branch.
/// The callback is invoked at the original BodyDamage.Update call site, using
/// the same gameplay RNG. A full update needs the live game's time and
/// environment; a caller substituting a health-only refresh cannot claim
/// exact post-update RNG or health parity.
pub fn apply_landing_impact<R: JavaRandom>(
    player: &mut LocalPlayer,
    fall: FallDamage,
    inputs: LandingInputs,
    rand: &mut RandAbstract<R>,
    update_body: impl FnOnce(&mut LocalPlayer, &mut RandAbstract<R>) -> Result<(), String>,
) -> Result<LandingImpact, String> {
    let mut result = LandingImpact::default();
    if !fall.damaging {
        return Ok(result);
    }
    if player.body_damage.body_parts.len() != body_part_type::MAX
        || !inputs.capacity_weight.is_finite()
        || inputs.capacity_weight < 0.0
        || !inputs.max_weight.is_finite()
        || inputs.max_weight <= 0.0
        || !(1..=3).contains(&inputs.injury_severity)
        || !fall.impact_iso_speed.is_finite()
        || player.asleep
        || inputs.max_weight != player.max_weight as f32
    {
        return Err("unsupported landing body or inventory context".into());
    }

    let hard = fall.is_more_than_light();
    let severe = fall.is_more_than_hard();
    let lethal = fall.severity == FallSeverity::Lethal;
    if hard {
        player.stats.reset(CharacterStat::Boredom);
    }
    let was_alive = !player.is_dead();
    let nimble = player.perk_level("Nimble");
    let fitness = player.perk_level("Fitness");
    let mut unscratch = rand.next_bool(80 - nimble);
    let alpha = fall.impact_iso_speed / iso_impact_speed_from_height(1.5);
    // PZMath.lerpFunc_EaseOutQuad is x*x in the original, even for x > 1.
    let raw = alpha * alpha;
    let mut reduction = raw * 115.0;
    reduction *= rand.next_float(0.5, 1.0);
    let weight_ratio = inputs.capacity_weight / inputs.max_weight;
    reduction *= weight_ratio.min(1.8);
    if inputs.natural_floor {
        reduction *= 0.8;
        if !unscratch {
            unscratch = rand.next_bool(65 - nimble);
        }
    }
    let extreme_weight = player.has_trait("Obese") || player.has_trait("Emaciated");
    let abnormal_weight = player.has_trait("Overweight") || player.has_trait("Very Underweight");
    if extreme_weight {
        reduction *= 1.4;
    } else if abnormal_weight {
        reduction *= 1.2;
    }
    reduction *= (1.0 - fitness as f32 * 0.05).max(0.1);
    reduction *= (1.0 - nimble as f32 * 0.05).max(0.1);
    result.fatal = lethal && !unscratch;
    if result.fatal {
        reduction = 1000.0;
    } else if lethal {
        reduction *= 0.05;
    } else if unscratch {
        reduction = 0.0;
    }

    // The existing naked-player knees helper performs the original wound,
    // dirt and blood draws. hardFall changes only helmetFall(hitHead), which
    // has no effect for an empty worn-item collection.
    if hard {
        fallen_on_knees(player, rand, inputs.injury_severity)?;
    }
    // helmetFall(false) and dropHandItems consume no draws for this slice.
    for part in &player.body_damage.body_parts {
        reduction *= injured_damage_multiplier(part);
    }
    result.health_reduction = reduction;
    if reduction <= 0.0 {
        return Ok(result);
    }

    // BodyDamage.ReduceGeneralHealth: divide by body part count first, then
    // each part's damage modifier. The update happens before injury rolls.
    let per_part = reduction / body_part_type::MAX as f32;
    for (i, part) in player.body_damage.body_parts.iter_mut().enumerate() {
        part.reduce_health(per_part / body_part_type::get_damage_modifyer(i as i32));
    }
    update_body(player, rand)?;
    result.killed_by_fall = was_alive && player.is_dead();
    result.on_player_get_damage = true;
    result.pain_voice = reduction > 5.0 && !player.is_dead();

    if (rand.next(100) as f32) < reduction {
        let mut chance = (raw * 55.0) as i32;
        // BodyDamage.UpdateStrength can change the carry limit before this
        // second original getMaxWeight query.
        let max_weight = player.max_weight as f32;
        if max_weight - inputs.capacity_weight < 2.0 {
            chance = (chance as f32 + inputs.capacity_weight / max_weight * 20.0) as i32;
        }
        if player.has_trait("Obese") || player.has_trait("Emaciated") {
            chance = chance.wrapping_add(20);
        } else if player.has_trait("Overweight") || player.has_trait("Very Underweight") {
            chance = chance.wrapping_add(10);
        }
        let fitness = player.perk_level("Fitness");
        let nimble = player.perk_level("Nimble");
        if fitness > 4 {
            chance = (f64::from(chance) - f64::from(fitness - 4) * 1.5) as i32;
        }
        chance = (f64::from(chance) - f64::from(nimble) * 1.5) as i32;
        let start = if !severe && (!hard || !rand.next_bool(2)) {
            11
        } else {
            0
        };
        let part = rand.next_range(start, 17) as usize;
        result
            .injuries
            .push(apply_injury(player, part, chance, inputs, rand));
        if severe {
            let part = rand.next_range(0, 17) as usize;
            result
                .injuries
                .push(apply_injury(player, part, chance, inputs, rand));
        }
    }
    if result.fatal {
        // IsoGameCharacter.splatBloodFloorBig: four draws with a resident
        // chunk. Actual floor/chunk membership is a caller precondition.
        for _ in 0..4 {
            result.blood_splats.push(rand.next(20));
        }
    }
    Ok(result)
}

/// zombie.characters.IsoGameCharacter.handleLandingImpact: each injury roll.
fn apply_injury<R: JavaRandom>(
    player: &mut LocalPlayer,
    index: usize,
    chance: i32,
    inputs: LandingInputs,
    rand: &mut RandAbstract<R>,
) -> LandingInjury {
    let fast = player.has_trait("FastHealer");
    let slow = player.has_trait("SlowHealer");
    let part = &mut player.body_damage.body_parts[index];
    let kind = if rand.next(100) < chance && inputs.bone_fracture {
        let time = rand.next_range(50, 80) as f32;
        // The original generateFracture plays FirstAidFracture only for a new fracture.
        if part.fracture_time <= 0.0 {
            let _ = rand.next(i32::MAX);
        }
        part.generate_fracture_new(time, fast, slow, inputs.injury_severity);
        LandingInjuryKind::Fracture
    } else if rand.next(100) < chance.wrapping_add(10) {
        part.generate_deep_wound(rand, fast, slow, inputs.injury_severity);
        LandingInjuryKind::DeepWound
    } else {
        part.set_stiffness(100.0);
        LandingInjuryKind::Stiffness
    };
    LandingInjury { part: index, kind }
}
