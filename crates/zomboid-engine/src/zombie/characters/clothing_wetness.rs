//! zombie.characters.ClothingWetness: rain and sweat wet the clothes the player wears, layer by layer, and through them the
//! body; `Clothing.updateWetness` of a worn item and the lists `Thermoregulator.updateClothing` keeps by node. Proven by the
//! `playerday` oracle case (its scenarios with `wear=`).
//!
//! Ownership restructured, values kept: the worn items are the caller's; `WornCloth` holds what the update reads of
//! each and the wetness it changes, in the order of `getItemVisuals` (an item without a visual is not in the list).
//! NOT PORTED: what `setCondition(0)` of a `BREAK_WHEN_WET` item does to it past its condition is the owner's; a shelter's bed.
use super::body_damage::body_part_type;
use super::body_damage::thermoregulator::{ClothingLayer, Thermoregulator};
use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_complex, script_float, script_int,
};
use crate::zombie::inventory::runtime::clothing::{covered_parts, parse_blood_location};
use crate::zombie::scripting::item::Item;

/// What the body reads of the items the character wears and holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Worn {
    /// in the order of `getItemVisuals`
    pub clothes: Vec<WornCloth>,
    /// `getClothingDiscomfortModifier()`
    pub discomfort: f32,
    /// `getCorpseSicknessDefense()`
    pub corpse_sickness_defense: f32,
    /// a hand holds an item that is `ProtectFromRainWhenEquipped`
    pub umbrella: bool,
    /// a hand holds something with uses left that muffles a sneeze
    pub tissue_in_hand: bool,
}

/// zombie.characterTextures.BloodBodyPartType.MAX
const BLOOD_PARTS: usize = 18;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WornCloth {
    pub id: i32,
    /// `instanceof Clothing` (a bag has a visual too)
    pub clothing: bool,
    /// `getCoveredParts(getBloodClothingType())`, by BloodBodyPartType index; None where the item has no blood type
    pub covered: Option<Vec<usize>>,
    /// its body location is `Hat` or `Mask`
    pub on_head: bool,
    pub insulation: f32,
    pub windresistance: f32,
    pub water_resistance: f32,
    pub break_when_wet: bool,
    pub condition: i32,
    pub condition_max: i32,
    /// `getVisual().getHole(part) > 0.0F`
    pub holes: [bool; BLOOD_PARTS],
    /// `getVisual().getDirt(part) > 0.15F` and `getBlood(part) > 0.25F`
    pub dirty: [bool; BLOOD_PARTS],
    pub bloody: [bool; BLOOD_PARTS],
    pub wetness: f32,
    pub last_wetness_update: f32,
}

impl WornCloth {
    /// A new item of that script, whole, clean and dry.
    pub fn of_script(script: &Item, clothing: bool) -> WornCloth {
        let at = script_complex(script, "bodylocation").map(|v| java::trim(v).to_lowercase());
        WornCloth {
            clothing,
            covered: script_complex(script, "bloodlocation")
                .and_then(|v| covered_parts(&parse_blood_location(v)).ok()),
            on_head: matches!(at.as_deref(), Some("base:hat" | "base:mask")),
            insulation: script_float(script, "insulation"),
            windresistance: script_float(script, "windresist"),
            water_resistance: script_float(script, "waterresist"),
            break_when_wet: has_tag(script, "base:breakwhenwet"),
            condition: script_int(script, "conditionMax"),
            condition_max: script_int(script, "conditionMax"),
            last_wetness_update: -1.0,
            ..Default::default()
        }
    }

    pub fn of_item(item: &InventoryItem, script: &Item) -> WornCloth {
        let saved = match &item.kind {
            ItemKind::Clothing(c, _) => Some(c),
            _ => None,
        };
        let visual = item.visual.as_ref();
        let over = |marks: Option<[i8; BLOOD_PARTS]>, limit: f32| {
            marks.map_or([false; BLOOD_PARTS], |m| {
                m.map(|v| f32::from(v as u8) / 255.0 > limit)
            })
        };
        WornCloth {
            id: item.id,
            condition: item.condition,
            condition_max: item.condition_max,
            holes: over(visual.and_then(|v| v.holes), 0.0),
            dirty: over(visual.and_then(|v| v.dirt), 0.15),
            bloody: over(visual.and_then(|v| v.blood), 0.25),
            wetness: saved.map_or(0.0, |c| c.wetness),
            last_wetness_update: saved.and_then(|c| c.last_wetness_update).unwrap_or(-1.0),
            ..WornCloth::of_script(script, saved.is_some())
        }
    }

    /// zombie.inventory.types.Clothing.setWetness
    fn set_wetness(&mut self, percent: f32) {
        self.wetness = pz_math::clamp(percent, 0.0, 100.0);
    }

    fn check_break_when_wet(&mut self) {
        if self.break_when_wet && self.wetness >= 100.0 {
            self.condition = 0;
        }
    }

    /// zombie.inventory.types.Clothing.updateWetness(true) of a worn item; `rain`: the rain it stands in, None under a
    /// roof or without rain (`WetDryState.Dryer`)
    fn update_wetness(&mut self, world_age_hours: f32, on_square: bool, rain: Option<f32>) {
        if self.covered.is_none() {
            self.set_wetness(0.0);
            return;
        }
        // GameTime.checkHours
        self.last_wetness_update = if self.last_wetness_update < 0.0 {
            world_age_hours
        } else {
            java::math_min_f32(self.last_wetness_update, world_age_hours)
        };
        let elapsed = world_age_hours - self.last_wetness_update;
        if elapsed < 0.016666668f32 {
            return;
        }
        self.last_wetness_update = world_age_hours;
        self.check_break_when_wet();
        match rain {
            _ if !on_square => {}
            None if self.wetness > 0.0 => {
                let mut dry_amount = elapsed * 20.0f32;
                dry_amount *= 2.0f32;
                self.set_wetness(self.wetness - dry_amount);
            }
            Some(mut intensity) if self.wetness < 100.0 => {
                if intensity < 0.1f32 {
                    intensity = 0.0;
                }
                self.set_wetness(self.wetness + intensity * elapsed * 100.0f32);
            }
            _ => {}
        }
    }
}

/// zombie.characters.IsoGameCharacter.hasDirtyClothing or hasBloodyClothing (`marks`) of the body part
pub fn clothing_marked(
    worn: &[WornCloth],
    part: usize,
    marks: impl Fn(&WornCloth) -> &[bool; BLOOD_PARTS],
) -> bool {
    worn.iter()
        .any(|w| w.clothing && w.covered.iter().flatten().any(|p| *p == part) && marks(w)[part])
}

/// zombie.characters.BodyDamage.Thermoregulator.updateClothing: each node's `clothing`, in the order worn
pub fn clothe_nodes(t: &mut Thermoregulator, worn: &[WornCloth]) {
    for node in t.nodes.values_mut() {
        node.clothing.clear();
    }
    for w in worn {
        if !w.clothing || !(w.insulation > 0.0 || w.windresistance > 0.0) {
            continue;
        }
        let layer = |part: usize| ClothingLayer {
            insulation: w.insulation,
            windresistance: w.windresistance,
            wetness: w.wetness,
            condition: w.condition as f32 / w.condition_max as f32 * 100.0,
            has_hole: w.holes[part],
        };
        let mut added = false;
        for &part in w.covered.iter().flatten() {
            if let Some(node) = t.nodes.get_mut(&part) {
                added = true;
                node.clothing.push(layer(part));
            }
        }
        if !added && w.on_head {
            let head = body_part_type::HEAD;
            if let Some(node) = t.nodes.get_mut(&head) {
                node.clothing.push(layer(head));
            }
        }
    }
}

/// What `ClothingWetness.updateWetness` reads besides the clothes.
pub struct WetnessFacts {
    pub outer_inc: f32,
    pub outer_dec: f32,
    /// an umbrella in either hand (`isProtectFromRainWhileEquipped`)
    pub umbrella: bool,
    /// `ZomboidGlobals.wetnessIncrease` and `wetnessDecrease`, by the multiplier
    pub base_increase: f32,
    pub base_decrease: f32,
    pub world_age_hours: f32,
    /// the character stands on a square
    pub on_square: bool,
    /// `getRainIntensity()` when it rains and no room or roof is over the character
    pub rain: Option<f32>,
}

/// zombie.characters.ClothingWetness.updateWetness; `wetness`: `getBodyPart(...).getWetness()` by index, which
/// `BodyPart.setWetness` clamps.
pub fn update_wetness(
    worn: &mut [WornCloth],
    wetness: &mut [f32; body_part_type::MAX],
    thermo: &Thermoregulator,
    f: &WetnessFacts,
) {
    // calculateExposedItems: by part, the outermost first
    let mut lists: [Vec<usize>; body_part_type::MAX] = Default::default();
    for (i, w) in worn.iter().enumerate().rev() {
        for &part in w.covered.iter().flatten() {
            if let Some(list) = lists.get_mut(part) {
                list.push(i);
            }
        }
    }
    for w in worn.iter_mut().filter(|w| w.clothing) {
        w.check_break_when_wet();
        if w.covered.is_none() {
            w.update_wetness(f.world_age_hours, f.on_square, f.rain);
        } else if w.last_wetness_update >= 0.0 {
            // Clothing.flushWetness
            w.update_wetness(f.world_age_hours, f.on_square, f.rain);
            w.last_wetness_update = -1.0;
        }
    }
    let set = |wetness: &mut f32, v: f32| *wetness = pz_math::clamp(v, 0.0, 100.0);
    let mut perspiring = [0i32; body_part_type::MAX];
    for ix in 0..body_part_type::MAX {
        let node = &thermo.nodes[&ix];
        let mut base_delta = 0.0f32;
        let mut perspiration = pz_math::clamp(node.secondary_delta, 0.0, 1.0);
        perspiration *= perspiration;
        perspiration *= 0.2 + 0.8 * (1.0 - body_part_type::get_dist_to_core(ix));
        if perspiration > 0.1 {
            base_delta += perspiration;
        } else {
            let mut body_heat = (node.skin_celcius - 20.0) / 22.0;
            body_heat *= body_heat;
            body_heat -= f.outer_inc;
            body_heat = java::math_max_f32(0.0, body_heat);
            base_delta -= body_heat;
            if f.outer_inc > 0.0 {
                base_delta = 0.0;
            }
        }
        perspiring[ix] = i32::from(base_delta > 0.0);
        if base_delta == 0.0 {
            continue;
        }
        if base_delta > 0.0 {
            base_delta *= f.base_increase;
        } else {
            base_delta *= f.base_decrease;
        }
        let wetter = wetness[ix] + base_delta;
        set(&mut wetness[ix], wetter);
        if (base_delta > 0.0 && wetness[ix] < 25.0) || (base_delta < 0.0 && wetness[ix] > 50.0) {
            continue;
        }
        if base_delta > 0.0 {
            let mut ext_temp = thermo.external_air_temperature;
            ext_temp += 10.0;
            ext_temp = pz_math::clamp(ext_temp, 0.0, 20.0) / 20.0;
            base_delta *= 0.4 + 0.6 * ext_temp;
        }
        let (mut hole_before, mut soak_through, mut dry_before) = (false, false, false);
        // from the skin outwards: the first layer that takes the sweat, or dries
        for &j in lists[ix].iter().rev() {
            if base_delta > 0.0 {
                perspiring[ix] += 1;
            }
            let w = &mut worn[j];
            if !w.clothing {
                continue;
            }
            let mut increase_mod = 1.0f32;
            if w.holes[ix] {
                hole_before = true;
                continue;
            }
            if base_delta > 0.0 && w.wetness >= 100.0 {
                soak_through = true;
                continue;
            }
            if base_delta < 0.0 && w.wetness <= 0.0 {
                dry_before = true;
                continue;
            }
            if base_delta > 0.0 && w.water_resistance > 0.0 {
                increase_mod = pz_math::max(0.0, 1.0 - w.water_resistance);
                if increase_mod <= 0.0 {
                    perspiring[ix] -= 1;
                    break;
                }
            }
            let mut delta = base_delta;
            if base_delta > 0.0 {
                delta = base_delta * increase_mod;
            }
            if hole_before || soak_through || dry_before {
                delta /= 2.0;
            }
            w.set_wetness(w.wetness + delta);
            break;
        }
    }

    for ix in 0..body_part_type::MAX {
        let mut max_wetness = 100.0f32;
        if f.umbrella {
            max_wetness = 100.0f32 * body_part_type::get_umbrella_mod(ix);
        }
        let mut base_delta = 0.0f32;
        if f.outer_inc > 0.0 {
            base_delta = f.outer_inc * f.base_increase;
        } else {
            base_delta -= f.outer_dec * f.base_decrease;
        }
        let (mut hole_above, mut soak_through, mut dry_before) = (false, false, false);
        let mut layer_divider = 2.0f32;
        let list = &lists[ix];
        // from the outside inwards
        for (j, &at) in list.iter().enumerate() {
            let part_count = 1 + list.len() as i32 - j as i32;
            let mut increase_mod = 1.0f32;
            let w = &mut worn[at];
            if !w.clothing {
                continue;
            }
            if w.holes[ix] {
                hole_above = true;
                continue;
            }
            if base_delta > 0.0 && w.wetness >= 100.0 {
                soak_through = true;
                continue;
            }
            if base_delta < 0.0 && w.wetness <= 0.0 {
                dry_before = true;
                continue;
            }
            if base_delta > 0.0 && w.water_resistance > 0.0 {
                increase_mod = pz_math::max(0.0, 1.0 - w.water_resistance);
                if increase_mod <= 0.0 {
                    break;
                }
            }
            let num_parts = w.covered.as_ref().map_or(0, Vec::len);
            let mut delta = base_delta;
            if base_delta > 0.0 {
                delta = base_delta * increase_mod;
            }
            delta /= num_parts as f32;
            if hole_above || soak_through || dry_before {
                delta /= layer_divider;
            }
            if (base_delta < 0.0 && part_count > perspiring[ix])
                || (base_delta > 0.0 && w.wetness <= max_wetness)
            {
                w.set_wetness(w.wetness + delta);
            }
            if base_delta > 0.0 {
                break;
            }
            if dry_before {
                layer_divider *= 2.0;
            }
        }
        let part = &mut wetness[ix];
        if let Some(&bottom) = list.last() {
            let bottom = &worn[bottom];
            if bottom.clothing {
                if base_delta > 0.0
                    && perspiring[ix] == 0
                    && bottom.wetness >= 50.0
                    && *part <= max_wetness
                {
                    set(part, *part + base_delta / 2.0);
                }
                if base_delta < 0.0 && perspiring[ix] == 0 && bottom.wetness <= 50.0 {
                    set(part, *part + base_delta / 2.0);
                }
            }
        } else if (base_delta < 0.0 && perspiring[ix] == 0) || *part <= max_wetness {
            set(part, *part + base_delta);
        }
    }
}
