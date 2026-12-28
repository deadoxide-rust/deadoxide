//! zombie.characters.HairOutfitDefinitions: the random haircut, beard and hair colour a HumanVisual takes when it
//! has none. Only a visual without an outfit (`outfit == null`, as the main menu's SurvivorDesc) is ported: no
//! `outfitDefinition` matches a null outfit and `isHaircutValid(null, _)` is true, so the Lua table
//! `HairOutfitDefinitions` (which `checkDirty` reads into those lists) changes nothing there. An outfit name is
//! `Err` (not ported).
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::core::skinnedmodel::population::beard_styles::BeardStyle;
use crate::zombie::core::skinnedmodel::population::hair_styles::HairStyle;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;

/// How a visual's lazy getter fails: an exception of the original's Java, or a path the port has not written.
#[derive(Clone, Debug, PartialEq)]
pub enum VisualFail {
    Java {
        class: &'static str,
        message: Option<String>,
    },
    NotPorted(String),
}

fn outfit_not_ported(outfit: Option<&str>) -> Result<(), VisualFail> {
    match outfit {
        None => Ok(()),
        Some(o) => Err(VisualFail::NotPorted(format!(
            "not ported: HairOutfitDefinitions for the outfit {o}"
        ))),
    }
}

/// java.lang.IndexOutOfBoundsException of `list.get(index)` (ArrayList, Objects.checkIndex).
pub fn index_out_of_bounds(index: i32, length: usize) -> VisualFail {
    VisualFail::Java {
        class: "java.lang.IndexOutOfBoundsException",
        message: Some(format!("Index {index} out of bounds for length {length}")),
    }
}

/// java.lang.NullPointerException (no message).
pub fn null_pointer() -> VisualFail {
    VisualFail::Java {
        class: "java.lang.NullPointerException",
        message: None,
    }
}

/// zombie.characters.HairOutfitDefinitions.getValidHairStylesForOutfit with a null outfit: the styles that are not
/// `noChoose` (`isHaircutValid(null, _)` is true once `checkDirty` ran).
fn valid_styles(hair_list: &[HairStyle]) -> Vec<&HairStyle> {
    hair_list.iter().filter(|s| !s.no_choose).collect()
}

/// zombie.characters.HairOutfitDefinitions.getRandomFemaleHaircut / getRandomMaleHaircut with a null outfit: "" when
/// no style is valid, else `OutfitRNG.pickRandom(validStyles).name` (no outfit definition matches).
pub fn get_random_haircut(
    rng: &mut OutfitRng,
    outfit: Option<&str>,
    hair_list: &[HairStyle],
) -> Result<String, VisualFail> {
    outfit_not_ported(outfit)?;
    let valid = valid_styles(hair_list);
    if valid.is_empty() {
        return Ok(String::new());
    }
    let i = rng.pick_random_index(valid.len()).unwrap_or(0);
    Ok(valid[i].name.clone())
}

/// zombie.characters.HairOutfitDefinitions.getRandomBeard with a null outfit: `OutfitRNG.pickRandom(beardList).name`
/// (an empty list is the original's NullPointerException on `null.name`).
pub fn get_random_beard(
    rng: &mut OutfitRng,
    outfit: Option<&str>,
    beard_list: &[BeardStyle],
) -> Result<String, VisualFail> {
    let picked = rng.pick_random_index(beard_list.len());
    let beard = picked
        .map(|i| beard_list[i].name.clone())
        .ok_or_else(null_pointer)?;
    outfit_not_ported(outfit)?;
    Ok(beard)
}

/// zombie.characters.HairOutfitDefinitions.getRandomHaircutColor with a null outfit:
/// `SurvivorDesc.HairCommonColors.get(OutfitRNG.Next(size))` (the draw happens before the get, which throws on an
/// empty list).
pub fn get_random_haircut_color(
    rng: &mut OutfitRng,
    outfit: Option<&str>,
    hair_common_colors: &[ImmutableColor],
) -> Result<ImmutableColor, VisualFail> {
    let size = hair_common_colors.len();
    let i = rng.next(i32::try_from(size).unwrap_or(i32::MAX));
    let c = usize::try_from(i)
        .ok()
        .and_then(|u| hair_common_colors.get(u))
        .copied()
        .ok_or_else(|| index_out_of_bounds(i, size))?;
    outfit_not_ported(outfit)?;
    Ok(c)
}
