//! Original CombatManager firearm chance math and targeted hit reactions.
//! Default CombatConfig; the caller supplies measured square/weather and
//! character facts, not a substitute for the ballistic collision query.
use crate::java::JavaRandom;
use crate::zombie::{
    core::random::rand_abstract::RandAbstract,
    inventory::types::hand_weapon::HandWeaponSave,
    scripting::item::{Item, Value},
};

/// Admitted original detachable-magazine, single-projectile animation families.
/// Automatic fire, rack-after-shot, internal magazines and spread remain separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetachableFirearmFamily {
    Handgun,
    RifleSingle,
    /// a two-handed gun without a fire mode, and one that fires by itself
    Rifle,
    RifleAuto,
}
impl DetachableFirearmFamily {
    pub fn from_item(item: &Item) -> Result<Self, String> {
        let string = |key: &str| match item.get(key) {
            Some(Value::Str(Some(v))) => v.as_str(),
            _ => "",
        };
        let flag = |key: &str| matches!(item.get(key), Some(Value::Bool(true)));
        if !item.enabled
            || !flag("isAimedFirearm")
            || !flag("ranged")
            || flag("rackAfterShoot")
            || flag("rangeFalloff")
            || string("magazineType").is_empty()
            || !matches!(item.get("projectileCount"), Some(Value::I32(1)))
        {
            return Err("not ported: detachable firearm hit script".into());
        }
        match (
            item.full_name().as_str(),
            string("weaponReloadType"),
            string("fireMode"),
            flag("twoHandWeapon"),
        ) {
            ("Base.Pistol" | "Base.Pistol2" | "Base.Pistol3", "handgun", "", false) => {
                Ok(Self::Handgun)
            }
            (
                "Base.AssaultRifle2" | "Base.JS14_Rifle" | "Base.TrapperCarbine",
                "boltaction",
                "Single",
                true,
            ) => Ok(Self::RifleSingle),
            _ => Err("not ported: firearm family or fire mode".into()),
        }
    }
    pub fn weapon(self) -> &'static str {
        match self {
            Self::Handgun => "handgun",
            _ => "firearm",
        }
    }
    pub fn reload_type(self) -> &'static str {
        match self {
            Self::Handgun => "handgun",
            _ => "boltaction",
        }
    }
    pub fn fire_mode(self) -> &'static str {
        match self {
            Self::Handgun | Self::Rifle => "",
            Self::RifleSingle => "Single",
            Self::RifleAuto => "Auto",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FirearmShot {
    pub min_damage: f32,
    pub max_damage: f32,
    pub max_range: f32,
    pub min_sight: f32,
    pub max_sight: f32,
    pub hit_chance: f32,
    pub aiming_hit: f32,
    pub critical: f32,
    pub aiming_critical: f32,
    pub aiming_time: f32,
    pub recoil: f32,
    pub aiming_range: f32,
    pub family: DetachableFirearmFamily,
    /// Script fact only; callers must not assume multi-target penetration is implemented.
    pub piercing_bullets: bool,
    /// HandWeapon.maxHitCount
    pub max_hits: usize,
    /// a shotgun's (`rangeFalloff`) projectileSpread, projectileWeightCenter and projectileCount
    pub spread: Option<(f32, f32, i32)>,
}
/// Backward-compatible name for callers of the original pistol slice.
pub type PistolShot = FirearmShot;
impl FirearmShot {
    pub fn from_item(item: &Item) -> Result<Self, String> {
        Self::read(item, DetachableFirearmFamily::from_item(item)?)
    }
    /// Any aimed firearm, with the numbers the session's item has now (its parts change them).
    pub fn of_held(item: &Item, held: &HandWeaponSave) -> Result<Self, String> {
        let flag = |key: &str| matches!(item.get(key), Some(Value::Bool(true)));
        if !flag("isAimedFirearm") {
            return Err(format!("{}: not an aimed firearm", item.full_name()));
        }
        let mode = (held.fire_mode.as_deref()).or(match item.get("fireMode") {
            Some(Value::Str(Some(v))) => Some(v.as_str()),
            _ => None,
        });
        let family = match (flag("twoHandWeapon"), mode) {
            (false, _) => DetachableFirearmFamily::Handgun,
            (true, Some("Auto")) => DetachableFirearmFamily::RifleAuto,
            (true, Some("Single")) => DetachableFirearmFamily::RifleSingle,
            _ => DetachableFirearmFamily::Rifle,
        };
        let read = Self::read(item, family)?;
        Ok(Self {
            min_damage: held.min_damage,
            max_damage: held.max_damage,
            max_range: held.max_range,
            min_sight: held.min_sight_range.unwrap_or(read.min_sight),
            max_sight: held.max_sight_range.unwrap_or(read.max_sight),
            hit_chance: held.hit_chance as f32,
            aiming_time: held.aiming_time as f32,
            recoil: held.recoil_delay as f32,
            ..read
        })
    }
    fn read(item: &Item, family: DetachableFirearmFamily) -> Result<Self, String> {
        let f = |key: &str| match item.get(key) {
            Some(Value::F32(v)) if v.is_finite() => Ok(*v),
            Some(Value::I32(v)) => Ok(*v as f32),
            _ => Err(format!("invalid firearm script {key}")),
        };
        Ok(Self {
            min_damage: f("minDamage")?,
            max_damage: f("maxDamage")?,
            max_range: f("maxRange")?,
            min_sight: f("minSightRange")?,
            max_sight: f("maxSightRange")?,
            hit_chance: f("hitChance")?,
            aiming_hit: f("aimingPerkHitChanceModifier")?,
            critical: f("criticalChance")?,
            aiming_critical: f("aimingPerkCritModifier")?,
            aiming_time: f("aimingTime")?,
            recoil: f("recoilDelay")?,
            aiming_range: f("aimingPerkRangeModifier")?,
            family,
            piercing_bullets: matches!(item.get("piercingBullets"), Some(Value::Bool(true))),
            max_hits: f("maxHitCount")? as usize,
            spread: match item.get("rangeFalloff") {
                Some(Value::Bool(true)) => Some((
                    f("projectileSpread")?,
                    f("projectileWeightCenter")?,
                    f("projectileCount")? as i32,
                )),
                _ => None,
            },
        })
    }
    /// HandWeapon.getMaxRange(owner), stock weapon with no attached stat modifiers.
    pub fn effective_range(self, aiming: i32) -> f32 {
        self.max_range + self.aiming_range * (aiming as f32 / 2.0)
    }
    pub fn recoil_delay(self, aiming: i32, strength: i32, secondary_other: bool) -> f32 {
        (self.recoil
            * (1.0 - aiming as f32 / 40.0)
            * (1.0 - (-10.0 + strength as f32 * 2.0) / 40.0)
            * if secondary_other { 1.3 } else { 1.0 })
        .max(0.0) as i32 as f32
    }
    pub fn chance(self, f: ShotFacts) -> ShotChance {
        // HandWeapon.getMin/MaxSightRange(character), no attached sights.
        let min = self.min_sight * (1.0 - f.aiming as f32 / 30.0);
        let max = if f.short_sighted && !f.visual_aid {
            min
        } else {
            self.max_sight * (1.0 + f.aiming as f32 / 30.0) * if f.eagle_eyed { 1.2 } else { 1.0 }
        };
        let d = f.distance.max(f32::EPSILON);
        let delay = f.aiming_delay.max(0.0);
        let sight_bonus = distance_modifier(d, min, max) - aim_delay_penalty(delay, d, min, max);
        let sightless =
            |prone| distance_modifier_sightless(d, prone) - aim_delay_penalty_sightless(delay, d);
        let moving = f.been_moving
            * (1.0 - (f.aiming + f.nimble) as f32 / 40.0)
            * if d < 10.0 {
                d / 10.0
            } else {
                1.0 + (d - 10.0) * 0.07
            };
        let moodles = ((f.panic + f.stress + f.drunk) as f32 * (4.0 + d * 0.5)
            + (f.tired + f.endurance) as f32 * 2.5)
            * f.moodle_multiplier;
        let mut weather = 0.0;
        if f.outside {
            weather =
                f.wind * (6.0 - f.aiming as f32 * 0.2) * d * if f.marksman { 0.6 } else { 1.0 };
            weather += f.rain * d * 0.5;
            weather *= f.trait_weather_modifier;
            weather += f.fog * 10.0 * d;
            weather *= (d / 3.5).min(1.0) * f.weather_multiplier;
        }
        if let Some(light) = f.square_light {
            if light < 0.75 {
                weather += (50.0 * (1.0 - light / 0.75)).max(0.0);
            }
        }
        let mut chance = self.hit_chance.min(95.0)
            + self.aiming_hit * f.aiming as f32
            + sight_bonus.max(sightless(f.prone))
            + if f.marksman { 20.0 } else { 0.0 };
        let mut penalty = moving + moodles + weather + f.arms_pain * 0.1;
        if f.headgear_effect {
            penalty += 100.0 - 100.0 / f.vision_modifier;
        }
        if d < 3.5 {
            let base = d / 3.5;
            penalty *= base / 5.0;
            chance /= base * 1.1;
        }
        let critical = self.critical
            + self.aiming_critical * f.aiming as f32
            + sight_bonus.max(sightless(false))
            - moving
            - moodles
            - weather
            + if f.marksman { 10.0 } else { 0.0 }
            + match f.toughness {
                1 => -6.0,
                3 => 6.0,
                _ => 0.0,
            };
        ShotChance {
            hit: ((chance - penalty) as i32).clamp(5, 100),
            critical: (critical.clamp(10.0, 90.0)) as i32,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct ShotFacts {
    pub aiming: i32,
    pub nimble: i32,
    pub aiming_delay: f32,
    pub been_moving: f32,
    pub distance: f32,
    pub prone: bool,
    pub panic: i32,
    pub stress: i32,
    pub drunk: i32,
    pub tired: i32,
    pub endurance: i32,
    pub arms_pain: f32,
    pub marksman: bool,
    pub short_sighted: bool,
    pub visual_aid: bool,
    pub eagle_eyed: bool,
    pub moodle_multiplier: f32,
    pub weather_multiplier: f32,
    pub trait_weather_modifier: f32,
    pub outside: bool,
    pub wind: f32,
    pub rain: f32,
    pub fog: f32,
    pub square_light: Option<f32>,
    pub headgear_effect: bool,
    pub vision_modifier: f32,
    pub toughness: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotChance {
    pub hit: i32,
    pub critical: i32,
}

fn distance_modifier_sightless(d: f32, prone: bool) -> f32 {
    let delta = 3.5 - d;
    if d > 3.5 {
        delta * (15.0 - delta * 0.7)
    } else if d < 3.5 {
        delta / 3.5 * 40.0 * if prone { 2.0 } else { 1.0 }
    } else {
        0.0
    }
}
fn aim_delay_penalty_sightless(delay: f32, d: f32) -> f32 {
    delay
        * if d < 3.5 {
            d / 3.5
        } else if d > 3.5 {
            1.0 + (d - 3.5 * 0.1)
        } else {
            1.0
        }
}
fn distance_modifier(d: f32, min: f32, max: f32) -> f32 {
    if d < min {
        if d > 3.5 {
            let delta = d - min;
            delta * (4.0 - delta * 0.3)
        } else {
            0.0
        }
    } else if d > max {
        let delta = d - max;
        -delta * (4.0 + delta * 0.3)
    } else if max == min {
        0.0
    } else {
        let mid = (max - min) * 0.5;
        (15.0 * f64::from(-(d - (min + mid)).powi(2) / (2.0 * (max - min) / 7.0).powi(2)).exp())
            as f32
    }
}
fn aim_delay_penalty(mut delay: f32, d: f32, min: f32, max: f32) -> f32 {
    if min > -1.0 && d >= min && d <= max && max > min {
        let mid = (max - min) * 0.5;
        delay *= 1.0 - (1.0 - (d - (min + mid)).abs() / mid) * 0.25;
    } else if d > max {
        delay *= 1.0 + (d - max) * 0.1;
    }
    delay * if d < 3.5 { d / 3.5 } else { 1.0 }
}

/// RagdollBodyPart.getBodyPartType, including the original unconditional
/// secondary-location roll even when both outcomes map to the same part.
pub fn blood_part<R: JavaRandom>(part: u8, rand: &mut RandAbstract<R>) -> Result<usize, String> {
    let secondary = rand.next_bool(2);
    let pair = match part {
        0 => (7, 10),
        1 => (6, 7),
        2 => (8, 9),
        3 => (10, 11),
        4 => (13, 15),
        5 => (10, 12),
        6 => (14, 16),
        7 => (4, 4),
        8 => (2, 0),
        9 => (5, 5),
        10 => (3, 1),
        _ => return Err("unknown ragdoll body part".into()),
    };
    Ok(if secondary { pair.0 } else { pair.1 })
}
pub fn location_damage(part: u8, damage: f32, defense: f32) -> Result<f32, String> {
    let scale = match part {
        0 | 1 => 1.0,
        2 => 3.0,
        3..=10 => 0.05,
        _ => return Err("unknown ragdoll body part".into()),
    };
    Ok(damage * scale * (1.0 - defense / 100.0).abs())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotDirection {
    North,
    South,
    Left,
    Right,
}
/// CombatManager.calculateShotDirection
pub fn shot_direction<R: JavaRandom>(
    player: [f32; 2],
    target: [f32; 2],
    rand: &mut RandAbstract<R>,
) -> ShotDirection {
    use ShotDirection::*;
    let cross = player[0] * target[1] - player[1] * target[0];
    let dot = player[0] * target[0] + player[1] * target[1];
    // two unit vectors may give a little more than 1: acos is NaN then, and every test below is false
    let mut angle =
        crate::java_fdlibm::acos(f64::from(dot)) * if cross >= 0.0 { 1.0 } else { -1.0 };
    if angle < 0.0 {
        angle += std::f64::consts::TAU;
    }
    let deg = angle.to_degrees();
    if deg < 45.0 {
        match rand.next(9) {
            7..=8 => Left,
            5..=6 => Right,
            _ => South,
        }
    } else if deg < 90.0 {
        if rand.next(4) == 0 {
            South
        } else {
            Right
        }
    } else if deg < 135.0 {
        Right
    } else if deg < 180.0 {
        if rand.next(4) == 0 {
            North
        } else {
            Right
        }
    } else if deg < 225.0 {
        match rand.next(9) {
            7..=8 => Left,
            5..=6 => Right,
            _ => North,
        }
    } else if deg < 270.0 {
        if rand.next(4) == 0 {
            North
        } else {
            Left
        }
    } else if deg < 315.0 {
        Left
    } else if rand.next(4) == 0 {
        South
    } else {
        Left
    }
}
/// CombatManager.processTargetedHit, non-ragdoll animation choice.
pub fn targeted_reaction<R: JavaRandom>(
    part: u8,
    direction: ShotDirection,
    behind: bool,
    rand: &mut RandAbstract<R>,
) -> Result<&'static str, String> {
    use ShotDirection::*;
    let r = rand.next(2);
    Ok(match part {
        0 if direction == North && behind => "ShotBellyStepBehind",
        0 if direction == North && r == 0 => "ShotBelly",
        0 => "ShotBellyStep",
        1 if direction == Left => {
            if r == 0 {
                "ShotChestL"
            } else {
                "ShotChestStepL"
            }
        }
        1 if direction == Right => {
            if r == 0 {
                "ShotChestR"
            } else {
                "ShotChestStepR"
            }
        }
        1 => "ShotChest",
        2 if matches!(direction, Left | Right) && rand.next(4) == 0 => "ShotHeadBwd",
        2 => {
            if r == 0 {
                "ShotHeadFwd"
            } else {
                "ShotHeadFwd02"
            }
        }
        3 | 4 => "ShotLegL",
        5 | 6 => "ShotLegR",
        7 | 8 => {
            if behind {
                "ShotShoulderStepL"
            } else {
                "ShotShoulderL"
            }
        }
        9 | 10 => {
            if behind {
                "ShotShoulderStepR"
            } else {
                "ShotShoulderR"
            }
        }
        _ => return Err("unknown ragdoll body part".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::Random;
    #[test]
    #[ignore = "requires original game scripts (PZ_ROOT)"]
    fn real_detachable_firearm_hit_facts() {
        use crate::zombie::scripting::script_manager::ScriptManager;
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).unwrap();
        let script = |name: &str| {
            manager
                .items
                .iter()
                .find(|i| i.full_name() == name)
                .expect("installed firearm")
        };
        use DetachableFirearmFamily::*;
        for (name, family, range, recoil) in [
            ("Base.Pistol", Handgun, 15.0, 12.0),
            ("Base.Pistol2", Handgun, 12.0, 15.0),
            ("Base.Pistol3", Handgun, 17.0, 17.0),
            ("Base.AssaultRifle2", RifleSingle, 40.0, 20.0),
            ("Base.JS14_Rifle", RifleSingle, 30.0, 15.0),
            ("Base.TrapperCarbine", RifleSingle, 20.0, 12.0),
        ] {
            let shot =
                FirearmShot::from_item(script(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(shot.family, family, "{name}");
            assert_eq!(shot.max_range, range);
            assert_eq!(shot.effective_range(10), range);
            assert_eq!(shot.recoil_delay(0, 5, false), recoil);
            assert!(shot.min_damage <= shot.max_damage);
        }
        for name in [
            "Base.AssaultRifle",
            "Base.Revolver",
            "Base.Shotgun",
            "Base.HuntingRifle",
            "Base.Rifle_CapGun",
        ] {
            assert!(FirearmShot::from_item(script(name)).is_err(), "{name}");
        }
        let mut altered = script("Base.Pistol").clone();
        altered.do_param("AimingPerkRangeModifier", "0.75").unwrap();
        assert_eq!(
            FirearmShot::from_item(&altered).unwrap().effective_range(6),
            17.25
        );
    }

    #[test]
    fn targeted_body_location_and_reaction() {
        let mut rng = RandAbstract::new(Random::new(42));
        assert_eq!(location_damage(2, 1.0, 20.0).unwrap(), 2.4);
        assert_eq!(location_damage(4, 1.0, 0.0).unwrap(), 0.05);
        assert_eq!(
            targeted_reaction(4, ShotDirection::South, false, &mut rng).unwrap(),
            "ShotLegL"
        );
        assert_eq!(
            targeted_reaction(10, ShotDirection::North, true, &mut rng).unwrap(),
            "ShotShoulderStepR"
        );
        assert!([8, 9].contains(&blood_part(2, &mut rng).unwrap()));
    }
}
