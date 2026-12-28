//! `zombie.combat`: combat configuration keys, categories, hit reactions, shot
//! directions, 3D ray-box intersection (`Rect3D`), and melee/range target comparators.
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// zombie.combat.CombatConfigCategory
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CombatConfigCategory {
    General,
    Firearm,
    Melee,
    Ballistics,
}

/// zombie.combat.CombatConfigKey
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CombatConfigKey {
    BaseWeaponDamageMultiplier,
    WeaponLevelDamageMultiplierIncrement,
    PlayerReceivedDamageMultiplier,
    NonPlayerReceivedDamageMultiplier,
    HeadHitDamageSplitModifier,
    LegHitDamageSplitModifier,
    AdditionalCriticalHitChanceFromBehind,
    AdditionalCriticalHitChanceDefault,
    RecoilDelay,
    PointBlankDistance,
    LowLightThreshold,
    LowLightToHitMaximumPenalty,
    PointBlankToHitMaximumBonus,
    PointBlankDropOffToHitPenalty,
    PostShotAimingDelayRecoilModifier,
    PostShotAimingDelayAimingModifier,
    OptimalRangeToHitMaximumBonus,
    OptimalRangeDropOffToHitPenalty,
    OptimalRangeDropOffToHitPenaltyIncrement,
    MinimumToHitChance,
    MaximumStartToHitChance,
    MaximumToHitChance,
    MovingToHitPenalty,
    RunningToHitPenalty,
    SprintingToHitPenalty,
    MarksmanTraitToHitBonus,
    ArmPainToHitModifier,
    PanicToHitBasePenalty,
    PanicToHitDistanceModifier,
    StressToHitBasePenalty,
    StressToHitDistanceModifier,
    TiredToHitBasePenalty,
    EnduranceToHitBasePenalty,
    DrunkToHitBasePenalty,
    DrunkToHitDistanceModifier,
    WindIntensityToHitPenalty,
    WindIntensityToHitAimingModifier,
    WindIntensityToHitMinimumMarksmanModifier,
    WindIntensityToHitMaximumMarksmanModifier,
    RainIntensityToHitDistanceModifier,
    FogIntensityDistanceModifier,
    PointBlankMaximumDistanceModifier,
    SightlessToHitBaseDistance,
    SightlessToHitProneModifier,
    SightlessAimDelayToHitDistanceModifier,
    PiercingBulletDamageReduction,
    FirearmRecoilMuscleStrainModifier,
    DrivebyDotOptimalAngle,
    DrivebyDotMaximumAngle,
    DrivebyDotToHitMaximumPenalty,
    GlobalMeleeDamageReductionMultiplier,
    DamagePenaltyOneHandedTwoHandedWeaponMultiplier,
    EnduranceLossTwoHandedPenaltyDivisor,
    EnduranceLossTwoHandedPenaltyScale,
    EnduranceLossFloorShoveMultiplier,
    EnduranceLossCloseKillModifier,
    EnduranceLossBaseScale,
    EnduranceLossWeightModifier,
    EnduranceLossFinalMultiplier,
    BallisticsControllerDistanceThreshold,
}

impl CombatConfigKey {
    pub const ALL: &'static [CombatConfigKey] = &[
        Self::BaseWeaponDamageMultiplier,
        Self::WeaponLevelDamageMultiplierIncrement,
        Self::PlayerReceivedDamageMultiplier,
        Self::NonPlayerReceivedDamageMultiplier,
        Self::HeadHitDamageSplitModifier,
        Self::LegHitDamageSplitModifier,
        Self::AdditionalCriticalHitChanceFromBehind,
        Self::AdditionalCriticalHitChanceDefault,
        Self::RecoilDelay,
        Self::PointBlankDistance,
        Self::LowLightThreshold,
        Self::LowLightToHitMaximumPenalty,
        Self::PointBlankToHitMaximumBonus,
        Self::PointBlankDropOffToHitPenalty,
        Self::PostShotAimingDelayRecoilModifier,
        Self::PostShotAimingDelayAimingModifier,
        Self::OptimalRangeToHitMaximumBonus,
        Self::OptimalRangeDropOffToHitPenalty,
        Self::OptimalRangeDropOffToHitPenaltyIncrement,
        Self::MinimumToHitChance,
        Self::MaximumStartToHitChance,
        Self::MaximumToHitChance,
        Self::MovingToHitPenalty,
        Self::RunningToHitPenalty,
        Self::SprintingToHitPenalty,
        Self::MarksmanTraitToHitBonus,
        Self::ArmPainToHitModifier,
        Self::PanicToHitBasePenalty,
        Self::PanicToHitDistanceModifier,
        Self::StressToHitBasePenalty,
        Self::StressToHitDistanceModifier,
        Self::TiredToHitBasePenalty,
        Self::EnduranceToHitBasePenalty,
        Self::DrunkToHitBasePenalty,
        Self::DrunkToHitDistanceModifier,
        Self::WindIntensityToHitPenalty,
        Self::WindIntensityToHitAimingModifier,
        Self::WindIntensityToHitMinimumMarksmanModifier,
        Self::WindIntensityToHitMaximumMarksmanModifier,
        Self::RainIntensityToHitDistanceModifier,
        Self::FogIntensityDistanceModifier,
        Self::PointBlankMaximumDistanceModifier,
        Self::SightlessToHitBaseDistance,
        Self::SightlessToHitProneModifier,
        Self::SightlessAimDelayToHitDistanceModifier,
        Self::PiercingBulletDamageReduction,
        Self::FirearmRecoilMuscleStrainModifier,
        Self::DrivebyDotOptimalAngle,
        Self::DrivebyDotMaximumAngle,
        Self::DrivebyDotToHitMaximumPenalty,
        Self::GlobalMeleeDamageReductionMultiplier,
        Self::DamagePenaltyOneHandedTwoHandedWeaponMultiplier,
        Self::EnduranceLossTwoHandedPenaltyDivisor,
        Self::EnduranceLossTwoHandedPenaltyScale,
        Self::EnduranceLossFloorShoveMultiplier,
        Self::EnduranceLossCloseKillModifier,
        Self::EnduranceLossBaseScale,
        Self::EnduranceLossWeightModifier,
        Self::EnduranceLossFinalMultiplier,
        Self::BallisticsControllerDistanceThreshold,
    ];

    const fn spec(self) -> (CombatConfigCategory, f32, f32, f32) {
        use CombatConfigCategory as C;
        match self {
            Self::BaseWeaponDamageMultiplier => (C::General, 0.3, 0.0, 1.0),
            Self::WeaponLevelDamageMultiplierIncrement => (C::General, 0.1, 0.0, 1.0),
            Self::PlayerReceivedDamageMultiplier => (C::General, 0.4, 0.0, 1.0),
            Self::NonPlayerReceivedDamageMultiplier => (C::General, 1.5, 0.0, 10.0),
            Self::HeadHitDamageSplitModifier => (C::General, 3.0, 0.0, 10.0),
            Self::LegHitDamageSplitModifier => (C::General, 0.05, 0.0, 1.0),
            Self::AdditionalCriticalHitChanceFromBehind => (C::General, 30.0, 0.0, 100.0),
            Self::AdditionalCriticalHitChanceDefault => (C::General, 5.0, 0.0, 100.0),
            Self::RecoilDelay => (C::Firearm, 10.0, 0.0, 100.0),
            Self::PointBlankDistance => (C::Firearm, 3.5, 0.0, 10.0),
            Self::LowLightThreshold => (C::Firearm, 0.75, 0.0, 1.0),
            Self::LowLightToHitMaximumPenalty => (C::Firearm, 50.0, 0.0, 100.0),
            Self::PointBlankToHitMaximumBonus => (C::Firearm, 40.0, 0.0, 100.0),
            Self::PointBlankDropOffToHitPenalty => (C::Firearm, 0.7, 0.0, 1.0),
            Self::PostShotAimingDelayRecoilModifier => (C::Firearm, 0.25, 0.0, 1.0),
            Self::PostShotAimingDelayAimingModifier => (C::Firearm, 0.05, 0.0, 1.0),
            Self::OptimalRangeToHitMaximumBonus => (C::Firearm, 15.0, 0.0, 100.0),
            Self::OptimalRangeDropOffToHitPenalty => (C::Firearm, 4.0, 0.0, 10.0),
            Self::OptimalRangeDropOffToHitPenaltyIncrement => (C::Firearm, 0.3, 0.0, 1.0),
            Self::MinimumToHitChance => (C::Firearm, 5.0, 0.0, 100.0),
            Self::MaximumStartToHitChance => (C::Firearm, 95.0, 0.0, 100.0),
            Self::MaximumToHitChance => (C::Firearm, 100.0, 0.0, 100.0),
            Self::MovingToHitPenalty => (C::Firearm, 5.0, 0.0, 100.0),
            Self::RunningToHitPenalty => (C::Firearm, 15.0, 0.0, 100.0),
            Self::SprintingToHitPenalty => (C::Firearm, 25.0, 0.0, 100.0),
            Self::MarksmanTraitToHitBonus => (C::Firearm, 20.0, 0.0, 100.0),
            Self::ArmPainToHitModifier => (C::Firearm, 0.1, 0.0, 1.0),
            Self::PanicToHitBasePenalty => (C::Firearm, 4.0, 0.0, 10.0),
            Self::PanicToHitDistanceModifier => (C::Firearm, 0.5, 0.0, 1.0),
            Self::StressToHitBasePenalty => (C::Firearm, 4.0, 0.0, 10.0),
            Self::StressToHitDistanceModifier => (C::Firearm, 0.5, 0.0, 1.0),
            Self::TiredToHitBasePenalty => (C::Firearm, 2.5, 0.0, 10.0),
            Self::EnduranceToHitBasePenalty => (C::Firearm, 2.5, 0.0, 10.0),
            Self::DrunkToHitBasePenalty => (C::Firearm, 4.0, 0.0, 10.0),
            Self::DrunkToHitDistanceModifier => (C::Firearm, 0.5, 0.0, 1.0),
            Self::WindIntensityToHitPenalty => (C::Firearm, 6.0, 0.0, 10.0),
            Self::WindIntensityToHitAimingModifier => (C::Firearm, 0.2, 0.0, 1.0),
            Self::WindIntensityToHitMinimumMarksmanModifier => (C::Firearm, 0.6, 0.0, 1.0),
            Self::WindIntensityToHitMaximumMarksmanModifier => (C::Firearm, 1.0, 0.0, 1.0),
            Self::RainIntensityToHitDistanceModifier => (C::Firearm, 0.5, 0.0, 1.0),
            Self::FogIntensityDistanceModifier => (C::Firearm, 10.0, 0.0, 100.0),
            Self::PointBlankMaximumDistanceModifier => (C::Firearm, 1.0, 0.0, 10.0),
            Self::SightlessToHitBaseDistance => (C::Firearm, 15.0, 0.0, 100.0),
            Self::SightlessToHitProneModifier => (C::Firearm, 2.0, 0.0, 10.0),
            Self::SightlessAimDelayToHitDistanceModifier => (C::Firearm, 0.1, 0.0, 1.0),
            Self::PiercingBulletDamageReduction => (C::Firearm, 5.0, 0.0, 100.0),
            Self::FirearmRecoilMuscleStrainModifier => (C::Firearm, 0.05, 0.0, 1.0),
            Self::DrivebyDotOptimalAngle => (C::Firearm, -0.7, -1.0, 1.0),
            Self::DrivebyDotMaximumAngle => (C::Firearm, -0.1, -1.0, 1.0),
            Self::DrivebyDotToHitMaximumPenalty => (C::Firearm, 40.0, 0.0, 100.0),
            Self::GlobalMeleeDamageReductionMultiplier => (C::Melee, 0.15, 0.0, 1.0),
            Self::DamagePenaltyOneHandedTwoHandedWeaponMultiplier => (C::Melee, 0.5, 0.0, 1.0),
            Self::EnduranceLossTwoHandedPenaltyDivisor => (C::Melee, 1.5, 0.0, 10.0),
            Self::EnduranceLossTwoHandedPenaltyScale => (C::Melee, 10.0, 0.0, 100.0),
            Self::EnduranceLossFloorShoveMultiplier => (C::Melee, 2.0, 0.0, 10.0),
            Self::EnduranceLossCloseKillModifier => (C::Melee, 0.2, 0.0, 1.0),
            Self::EnduranceLossBaseScale => (C::Melee, 0.28, 0.0, 1.0),
            Self::EnduranceLossWeightModifier => (C::Melee, 0.3, 0.0, 1.0),
            Self::EnduranceLossFinalMultiplier => (C::Melee, 0.04, 0.0, 1.0),
            Self::BallisticsControllerDistanceThreshold => (C::Ballistics, 2.75, 0.0, 10.0),
        }
    }

    /// zombie.combat.CombatConfigKey.getCategory
    pub const fn get_category(self) -> CombatConfigCategory {
        self.spec().0
    }

    /// zombie.combat.CombatConfigKey.getDefaultValue
    pub const fn get_default_value(self) -> f32 {
        self.spec().1
    }

    /// zombie.combat.CombatConfigKey.getMinimum
    pub const fn get_minimum(self) -> f32 {
        self.spec().2
    }

    /// zombie.combat.CombatConfigKey.getMaximum
    pub const fn get_maximum(self) -> f32 {
        self.spec().3
    }
}

/// zombie.combat.CombatConfig
#[derive(Clone, Debug, PartialEq)]
pub struct CombatConfig {
    values: BTreeMap<CombatConfigKey, f32>,
}

impl Default for CombatConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl CombatConfig {
    /// zombie.combat.CombatConfig.CombatConfig
    pub fn new() -> Self {
        let mut values = BTreeMap::new();
        for &key in CombatConfigKey::ALL {
            values.insert(key, key.get_default_value());
        }
        Self { values }
    }

    /// zombie.combat.CombatConfig.get
    pub fn get(&self, key: CombatConfigKey) -> f32 {
        self.values
            .get(&key)
            .copied()
            .unwrap_or_else(|| key.get_default_value())
    }

    /// zombie.combat.CombatConfig.set
    pub fn set(&mut self, key: CombatConfigKey, value: f32) {
        let clamped = value.clamp(key.get_minimum(), key.get_maximum());
        self.values.insert(key, clamped);
    }

    /// zombie.combat.CombatConfig.getByCategory
    pub fn get_by_category(
        &self,
        category: CombatConfigCategory,
    ) -> BTreeMap<CombatConfigKey, f32> {
        self.values
            .iter()
            .filter(|(k, _)| k.get_category() == category)
            .map(|(&k, &v)| (k, v))
            .collect()
    }
}

/// zombie.combat.HitReaction
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitReaction {
    None,
    Shot,
    ShotHeadFwd,
    ShotHeadFwd02,
    ShotHeadBwd,
    ShotBelly,
    ShotBellyStep,
    ShotBellyStepBehind,
    ShotChest,
    ShotChestL,
    ShotChestR,
    ShotChestStepL,
    ShotChestStepR,
    ShotShoulderL,
    ShotShoulderR,
    ShotShoulderStepL,
    ShotShoulderStepR,
    ShotLegL,
    ShotLegR,
    HeadLeft,
    HeadTop,
    Uppercut,
    KnifeDeath,
    HeadRight,
    HitSpear1,
    HitSpear2,
    OnKnees,
    Eating,
    GettingUpFront,
    Floor,
}

impl HitReaction {
    pub const ALL: &'static [HitReaction] = &[
        Self::None,
        Self::Shot,
        Self::ShotHeadFwd,
        Self::ShotHeadFwd02,
        Self::ShotHeadBwd,
        Self::ShotBelly,
        Self::ShotBellyStep,
        Self::ShotBellyStepBehind,
        Self::ShotChest,
        Self::ShotChestL,
        Self::ShotChestR,
        Self::ShotChestStepL,
        Self::ShotChestStepR,
        Self::ShotShoulderL,
        Self::ShotShoulderR,
        Self::ShotShoulderStepL,
        Self::ShotShoulderStepR,
        Self::ShotLegL,
        Self::ShotLegR,
        Self::HeadLeft,
        Self::HeadTop,
        Self::Uppercut,
        Self::KnifeDeath,
        Self::HeadRight,
        Self::HitSpear1,
        Self::HitSpear2,
        Self::OnKnees,
        Self::Eating,
        Self::GettingUpFront,
        Self::Floor,
    ];

    /// zombie.combat.HitReaction.getValue
    pub const fn get_value(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Shot => "Shot",
            Self::ShotHeadFwd => "ShotHeadFwd",
            Self::ShotHeadFwd02 => "ShotHeadFwd02",
            Self::ShotHeadBwd => "ShotHeadBwd",
            Self::ShotBelly => "ShotBelly",
            Self::ShotBellyStep => "ShotBellyStep",
            Self::ShotBellyStepBehind => "ShotBellyStepBehind",
            Self::ShotChest => "ShotChest",
            Self::ShotChestL => "ShotChestL",
            Self::ShotChestR => "ShotChestR",
            Self::ShotChestStepL => "ShotChestStepL",
            Self::ShotChestStepR => "ShotChestStepR",
            Self::ShotShoulderL => "ShotShoulderL",
            Self::ShotShoulderR => "ShotShoulderR",
            Self::ShotShoulderStepL => "ShotShoulderStepL",
            Self::ShotShoulderStepR => "ShotShoulderStepR",
            Self::ShotLegL => "ShotLegL",
            Self::ShotLegR => "ShotLegR",
            Self::HeadLeft => "HeadLeft",
            Self::HeadTop => "HeadTop",
            Self::Uppercut => "Uppercut",
            Self::KnifeDeath => "KnifeDeath",
            Self::HeadRight => "HeadRight",
            Self::HitSpear1 => "HitSpearDeath1",
            Self::HitSpear2 => "HitSpearDeath2",
            Self::OnKnees => "OnKnees",
            Self::Eating => "Eating",
            Self::GettingUpFront => "GettingUpFront",
            Self::Floor => "Floor",
        }
    }

    /// zombie.combat.HitReaction.fromString
    pub fn from_string(value: &str) -> Self {
        for &r in Self::ALL {
            if r.get_value().eq_ignore_ascii_case(value) {
                return r;
            }
        }
        Self::None
    }
}

/// zombie.combat.ShotDirection
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShotDirection {
    North,
    South,
    Left,
    Right,
}

impl ShotDirection {
    /// zombie.combat.ShotDirection.getValue
    pub const fn get_value(self) -> &'static str {
        match self {
            Self::North => "North",
            Self::South => "South",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
}

/// zombie.combat.Rect3D
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect3D {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Rect3D {
    /// zombie.combat.Rect3D.set
    pub fn set(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.min = min;
        self.max = max;
    }

    /// zombie.combat.Rect3D.setMin
    pub fn set_min(&mut self, x: f32, y: f32, z: f32) {
        self.min = [x, y, z];
    }

    /// zombie.combat.Rect3D.setMax
    pub fn set_max(&mut self, x: f32, y: f32, z: f32) {
        self.max = [x, y, z];
    }

    /// zombie.combat.Rect3D.getCorners
    pub fn get_corners(&self) -> [[f32; 3]; 8] {
        [
            [self.min[0], self.min[1], self.min[2]],
            [self.min[0], self.min[1], self.max[2]],
            [self.min[0], self.max[1], self.min[2]],
            [self.min[0], self.max[1], self.max[2]],
            [self.max[0], self.min[1], self.min[2]],
            [self.max[0], self.min[1], self.max[2]],
            [self.max[0], self.max[1], self.min[2]],
            [self.max[0], self.max[1], self.max[2]],
        ]
    }

    /// zombie.combat.Rect3D.getCenter
    pub fn get_center(&self) -> [f32; 3] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
            (self.min[2] + self.max[2]) * 0.5,
        ]
    }

    /// zombie.combat.Rect3D.rayIntersection
    pub fn ray_intersection(&self, origin: [f32; 3], direction: [f32; 3]) -> f32 {
        let mut t_min = (self.min[0] - origin[0]) / direction[0];
        let mut t_max = (self.max[0] - origin[0]) / direction[0];
        if t_min > t_max {
            std::mem::swap(&mut t_min, &mut t_max);
        }
        let mut ty_min = (self.min[1] - origin[1]) / direction[1];
        let mut ty_max = (self.max[1] - origin[1]) / direction[1];
        if ty_min > ty_max {
            std::mem::swap(&mut ty_min, &mut ty_max);
        }
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        // the Java `!(a < b)` form: also true when an operand is NaN
        if !(t_min > ty_max) && !(ty_min > t_max) {
            t_min = t_min.max(ty_min);
            t_max = t_max.min(ty_max);
            let mut tz_min = (self.min[2] - origin[2]) / direction[2];
            let mut tz_max = (self.max[2] - origin[2]) / direction[2];
            if tz_min > tz_max {
                std::mem::swap(&mut tz_min, &mut tz_max);
            }
            #[allow(clippy::neg_cmp_op_on_partial_ord)]
            // the Java `!(a < b)` form: also true when an operand is NaN
            if !(t_min > tz_max) && !(tz_min > t_max) {
                t_min = t_min.max(tz_min);
                if t_min > 0.0 {
                    t_min
                } else {
                    f32::INFINITY
                }
            } else {
                f32::INFINITY
            }
        } else {
            f32::INFINITY
        }
    }
}

/// Target metadata projected from `HitInfo` / `IsoZombie` for target sorting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TargetCandidate {
    pub dist_sq: f32,
    pub is_zombie: bool,
    pub prone: bool,
    pub getting_up: bool,
    pub crawling: bool,
}

/// zombie.combat.TargetComparator
#[derive(Clone, Copy, Debug, Default)]
pub struct TargetComparator;

impl TargetComparator {
    /// zombie.combat.TargetComparator.setBallisticsController
    pub fn set_ballistics_controller(&mut self) {}

    /// zombie.combat.TargetComparator.compare
    pub fn compare(&self, _o1: &TargetCandidate, _o2: &TargetCandidate) -> Ordering {
        Ordering::Equal
    }
}

fn compare_zombie_targets(o1: &TargetCandidate, o2: &TargetCandidate) -> Ordering {
    if o1.is_zombie && o2.is_zombie {
        if o1.getting_up && !o2.getting_up && o2.prone {
            return Ordering::Less;
        }
        if !o1.getting_up && o1.prone && o2.getting_up {
            return Ordering::Greater;
        }
        if o1.prone && o2.prone {
            if o1.crawling && !o2.crawling {
                return Ordering::Less;
            }
            if !o1.crawling && o2.crawling {
                return Ordering::Greater;
            }
        }
    }
    if o1.dist_sq > o2.dist_sq {
        Ordering::Greater
    } else if o2.dist_sq > o1.dist_sq {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

/// zombie.combat.MeleeTargetComparator
#[derive(Clone, Copy, Debug, Default)]
pub struct MeleeTargetComparator;

impl MeleeTargetComparator {
    /// zombie.combat.MeleeTargetComparator.compare
    pub fn compare(&self, o1: &TargetCandidate, o2: &TargetCandidate) -> Ordering {
        compare_zombie_targets(o1, o2)
    }
}

/// zombie.combat.RangeTargetComparator
#[derive(Clone, Copy, Debug, Default)]
pub struct RangeTargetComparator;

impl RangeTargetComparator {
    /// zombie.combat.RangeTargetComparator.compare
    pub fn compare(&self, o1: &TargetCandidate, o2: &TargetCandidate) -> Ordering {
        compare_zombie_targets(o1, o2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combat_config_defaults_clamping_and_categories() {
        let mut cfg = CombatConfig::new();
        assert_eq!(cfg.get(CombatConfigKey::BaseWeaponDamageMultiplier), 0.3);
        assert_eq!(
            cfg.get(CombatConfigKey::BallisticsControllerDistanceThreshold),
            2.75
        );
        cfg.set(CombatConfigKey::BaseWeaponDamageMultiplier, 9.0);
        assert_eq!(cfg.get(CombatConfigKey::BaseWeaponDamageMultiplier), 1.0);
        cfg.set(CombatConfigKey::BaseWeaponDamageMultiplier, -5.0);
        assert_eq!(cfg.get(CombatConfigKey::BaseWeaponDamageMultiplier), 0.0);
        assert_eq!(cfg.get_by_category(CombatConfigCategory::General).len(), 8);
        assert_eq!(cfg.get_by_category(CombatConfigCategory::Melee).len(), 9);
        assert_eq!(
            cfg.get_by_category(CombatConfigCategory::Ballistics).len(),
            1
        );
    }

    #[test]
    fn hit_reaction_and_shot_direction_roundtrip() {
        assert_eq!(
            HitReaction::from_string("shotheadfwd"),
            HitReaction::ShotHeadFwd
        );
        assert_eq!(
            HitReaction::from_string("HitSpearDeath2"),
            HitReaction::HitSpear2
        );
        assert_eq!(HitReaction::from_string("unknown"), HitReaction::None);
        assert_eq!(ShotDirection::North.get_value(), "North");
        assert_eq!(ShotDirection::Right.get_value(), "Right");
    }

    #[test]
    fn rect3d_ray_intersection_and_comparators() {
        let mut r = Rect3D::default();
        r.set_min(2.0, -1.0, -1.0);
        r.set_max(4.0, 1.0, 1.0);
        assert_eq!(r.get_center(), [3.0, 0.0, 0.0]);
        assert_eq!(r.get_corners().len(), 8);
        assert!((r.ray_intersection([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]) - 2.0).abs() < 1e-6);
        assert!(r
            .ray_intersection([0.0, 5.0, 0.0], [1.0, 0.0, 0.0])
            .is_infinite());

        let getting_up = TargetCandidate {
            dist_sq: 4.0,
            is_zombie: true,
            prone: false,
            getting_up: true,
            crawling: false,
        };
        let prone = TargetCandidate {
            dist_sq: 1.0,
            is_zombie: true,
            prone: true,
            getting_up: false,
            crawling: false,
        };
        let crawler = TargetCandidate {
            dist_sq: 3.0,
            is_zombie: true,
            prone: true,
            getting_up: false,
            crawling: true,
        };
        assert_eq!(
            MeleeTargetComparator.compare(&getting_up, &prone),
            Ordering::Less
        );
        assert_eq!(
            RangeTargetComparator.compare(&crawler, &prone),
            Ordering::Less
        );
        assert_eq!(
            TargetComparator.compare(&getting_up, &prone),
            Ordering::Equal
        );
    }
}
