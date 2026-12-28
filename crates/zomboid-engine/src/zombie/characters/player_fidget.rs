//! zombie.characters.IsoPlayer.updateExt and onIdlePerformFidgets: what the character does with their hands after
//! standing or sitting still for a while (the variable `Ext` of the states `ext` and `sitext`).
use crate::java::Random;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

use super::body_damage::body_part::BodyPart;
use super::moodles::moodles::Moodles;
use super::player_runtime::has_injury;

// BodyPartType ordinals
const HAND_L: usize = 0;
const HAND_R: usize = 1;
const FORE_ARM_L: usize = 2;
const FORE_ARM_R: usize = 3;
const UPPER_ARM_L: usize = 4;
const UPPER_ARM_R: usize = 5;
const TORSO_UPPER: usize = 6;
const TORSO_LOWER: usize = 7;
const HEAD: usize = 8;
const NECK: usize = 9;
const UPPER_LEG_L: usize = 11;
const UPPER_LEG_R: usize = 12;
const LOWER_LEG_L: usize = 13;
const LOWER_LEG_R: usize = 14;

/// IsoPlayer.onIdlePerformFidgets: the value of `Ext`. `unarmed` is `WeaponType.getWeaponType(this) == UNARMED`.
pub fn on_idle_perform_fidgets(
    moodles: &Moodles,
    parts: &[BodyPart],
    sit_on_ground: bool,
    unarmed: bool,
    rand: &mut RandAbstract<Random>,
) -> String {
    let level = |m| moodles.get_moodle_level(m);
    // BodyDamage.doBodyPartsHaveInjuries, areBodyPartsBleeding
    let injured = |a: usize, b: usize| has_injury(&parts[a]) || has_injury(&parts[b]);
    let bleeding =
        |a: usize, b: usize| parts[a].bleeding_time > 0.0 || parts[b].bleeding_time > 0.0;
    if level(MoodleType::Hypothermia) > 0 && rand.next_bool(7) {
        "Shiver".into()
    } else if level(MoodleType::Hyperthermia) > 0 && rand.next_bool(7) {
        "WipeBrow".into()
    } else if level(MoodleType::Sick) > 0 && rand.next_bool(7) {
        if rand.next_bool(4) {
            "Cough".into()
        } else {
            format!("PainStomach{}", rand.next(2) + 1)
        }
    } else if level(MoodleType::Endurance) > 2 && rand.next_bool(10) {
        if rand.next_bool(5) && !sit_on_ground {
            "BentDouble".into()
        } else {
            "WipeBrow".into()
        }
    } else if level(MoodleType::Tired) > 2 && rand.next_bool(10) {
        if rand.next_bool(7) {
            "TiredStretch".into()
        } else if rand.next_bool(7) {
            "Sway".into()
        } else {
            "Yawn".into()
        }
    } else if injured(HEAD, NECK) && rand.next_bool(7) {
        if bleeding(HEAD, NECK) && rand.next_bool(2) {
            "WipeHead".into()
        } else {
            format!("PainHead{}", rand.next(2) + 1)
        }
    } else if injured(UPPER_ARM_L, FORE_ARM_L) && rand.next_bool(7) {
        if bleeding(UPPER_ARM_L, FORE_ARM_L) && rand.next_bool(2) {
            "WipeArmL".into()
        } else {
            "PainArmL".into()
        }
    } else if injured(UPPER_ARM_R, FORE_ARM_R) && rand.next_bool(7) {
        if bleeding(UPPER_ARM_R, FORE_ARM_R) && rand.next_bool(2) {
            "WipeArmR".into()
        } else {
            "PainArmR".into()
        }
    } else if has_injury(&parts[HAND_L]) && rand.next_bool(7) {
        "PainHandL".into()
    } else if has_injury(&parts[HAND_R]) && rand.next_bool(7) {
        "PainHandR".into()
    } else if !sit_on_ground && injured(UPPER_LEG_L, LOWER_LEG_L) && rand.next_bool(7) {
        if bleeding(UPPER_LEG_L, LOWER_LEG_L) && rand.next_bool(2) {
            "WipeLegL".into()
        } else {
            "PainLegL".into()
        }
    } else if !sit_on_ground && injured(UPPER_LEG_R, LOWER_LEG_R) && rand.next_bool(7) {
        if bleeding(UPPER_LEG_R, LOWER_LEG_R) && rand.next_bool(2) {
            "WipeLegR".into()
        } else {
            "PainLegR".into()
        }
    } else if injured(TORSO_UPPER, TORSO_LOWER) && rand.next_bool(7) {
        if bleeding(TORSO_UPPER, TORSO_LOWER) && rand.next_bool(2) {
            format!("WipeTorso{}", rand.next(2) + 1)
        } else {
            "PainTorso".into()
        }
    } else if !unarmed {
        (rand.next(5) + 1).to_string()
    } else if rand.next_bool(10) {
        "ChewNails".into()
    } else if rand.next_bool(10) {
        "ShiftWeight".into()
    } else if rand.next_bool(10) {
        "PullAtColar".into()
    } else if rand.next_bool(10) {
        "BridgeNose".into()
    } else {
        (rand.next(5) + 1).to_string()
    }
}
