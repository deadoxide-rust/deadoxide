//! zombie.core.skinnedmodel.visual.HumanVisual: skin, hair, beard, blood and the body's own item visuals.
use super::item_visual::{load_color, ItemVisual, BLOOD_BODY_PART_COUNT};
use crate::java::{math_max_f32, math_min_f32};
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::characters::hair_outfit_definitions::{self, VisualFail};
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::core::skinnedmodel::population::beard_styles::BeardStyles;
use crate::zombie::core::skinnedmodel::population::hair_styles::HairStyles;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::util::string_utils;

/// zombie.core.skinnedmodel.visual.HumanVisual, the saved fields. Colours are the three unsigned bytes of
/// `new ImmutableColor(r, g, b)`; `skin_color` `None` is `ImmutableColor.white`.
#[derive(Clone, Debug, PartialEq)]
pub struct HumanVisual {
    pub skin_color: Option<[i32; 3]>,
    pub skin_texture: i32,
    pub skin_texture_name: Option<String>,
    pub zombie_rot_stage: i32,
    pub hair_color: Option<[i32; 3]>,
    pub beard_color: Option<[i32; 3]>,
    pub natural_hair_color: Option<[i32; 3]>,
    pub natural_beard_color: Option<[i32; 3]>,
    pub hair_model: Option<String>,
    pub beard_model: Option<String>,
    pub body_hair: i32,
    pub blood: [i8; BLOOD_BODY_PART_COUNT],
    pub dirt: [i8; BLOOD_BODY_PART_COUNT],
    pub holes: [i8; BLOOD_BODY_PART_COUNT],
    pub body_visuals: Vec<ItemVisual>,
    pub non_attached_hair: Option<String>,
}

impl Default for HumanVisual {
    /// zombie.core.skinnedmodel.visual.HumanVisual.clear
    fn default() -> Self {
        HumanVisual {
            skin_color: None,
            skin_texture: -1,
            skin_texture_name: None,
            zombie_rot_stage: -1,
            hair_color: None,
            beard_color: None,
            natural_hair_color: None,
            natural_beard_color: None,
            hair_model: None,
            beard_model: None,
            body_hair: -1,
            blood: [0; BLOOD_BODY_PART_COUNT],
            dirt: [0; BLOOD_BODY_PART_COUNT],
            holes: [0; BLOOD_BODY_PART_COUNT],
            body_visuals: Vec::new(),
            non_attached_hair: None,
        }
    }
}

/// `int count = input.get(); for (...) { byte amount = input.get(); if (i < arr.length) arr[i] = amount; }`
fn load_fixed(b: &mut ByteBuffer, arr: &mut [i8; BLOOD_BODY_PART_COUNT]) -> Result<(), String> {
    let count = i32::from(b.get()?);
    for i in 0..count.max(0) as usize {
        let amount = b.get()?;
        if i < arr.len() {
            arr[i] = amount;
        }
    }
    Ok(())
}

impl HumanVisual {
    /// zombie.core.skinnedmodel.visual.HumanVisual.save(ByteBuffer): optional colours and models,
    /// body-part byte arrays, ItemVisuals and natural colours in original order.
    pub fn save(&self, output: &mut ByteBufferWriter) -> Result<(), String> {
        // the original's skinColor is never null: `None` is ImmutableColor.white
        let skin_color = Some(self.skin_color.unwrap_or([255; 3]));
        let mut flags1 = 8i8;
        if self.hair_color.is_some() {
            flags1 |= 4;
        }
        if self.beard_color.is_some() {
            flags1 |= 2;
        }
        if self.beard_model.is_some() {
            flags1 |= 16;
        }
        if self.hair_model.is_some() {
            flags1 |= 32;
        }
        if self.skin_texture_name.is_some() {
            flags1 |= 64;
        }
        output.put(flags1);
        for color in [self.hair_color, self.beard_color, skin_color]
            .into_iter()
            .flatten()
        {
            for channel in color {
                output.put(channel as i8);
            }
        }
        output.put(self.body_hair as i8);
        output.put(self.skin_texture as i8);
        output.put(self.zombie_rot_stage as i8);
        if let Some(name) = &self.skin_texture_name {
            write_string(output, Some(name));
        }
        if let Some(name) = &self.beard_model {
            write_string(output, Some(name));
        }
        if let Some(name) = &self.hair_model {
            write_string(output, Some(name));
        }
        for parts in [&self.blood, &self.dirt, &self.holes] {
            output.put(parts.len() as i8);
            for &value in parts {
                output.put(value);
            }
        }
        output.put(self.body_visuals.len() as i8);
        for visual in &self.body_visuals {
            visual.save(output)?;
        }
        write_string(output, self.non_attached_hair.as_deref());
        let mut flags2 = 0i8;
        if self.natural_hair_color.is_some() {
            flags2 |= 4;
        }
        if self.natural_beard_color.is_some() {
            flags2 |= 2;
        }
        output.put(flags2);
        for color in [self.natural_hair_color, self.natural_beard_color]
            .into_iter()
            .flatten()
        {
            for channel in color {
                output.put(channel as i8);
            }
        }
        Ok(())
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.getBlood: `(blood[index] & 255) / 255.0F`.
    pub fn get_blood(&self, index: usize) -> f32 {
        f32::from(self.blood[index] as u8) / 255.0
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.setBlood: `(byte)(clamp(amount, 0, 1) * 255.0F)` at the body part's
    /// index.
    pub fn set_blood(&mut self, index: usize, amount: f32) {
        let amount = math_max_f32(0.0, math_min_f32(1.0, amount));
        self.blood[index] = (amount * 255.0) as i32 as i8;
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.randomBlood: one `OutfitRNG.Next(0.0F, 1.0F)` per body part, in
    /// index order.
    pub fn random_blood(&mut self, rng: &mut OutfitRng) {
        for i in 0..BLOOD_BODY_PART_COUNT {
            let amount = rng.next_float(0.0, 1.0);
            self.set_blood(i, amount);
        }
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.load (after `clear()`).
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut v = HumanVisual::default();
        let flags1 = i32::from(b.get()?) & 255;
        if flags1 & 4 != 0 {
            v.hair_color = Some(load_color(b)?);
        }
        if flags1 & 2 != 0 {
            v.beard_color = Some(load_color(b)?);
        }
        if flags1 & 8 != 0 {
            v.skin_color = Some(load_color(b)?);
        }
        v.body_hair = i32::from(b.get()?);
        v.skin_texture = i32::from(b.get()?);
        v.zombie_rot_stage = i32::from(b.get()?);
        if flags1 & 64 != 0 {
            v.skin_texture_name = Some(read_string(b)?);
        }
        if flags1 & 16 != 0 {
            v.beard_model = Some(read_string(b)?);
        }
        if flags1 & 32 != 0 {
            v.hair_model = Some(read_string(b)?);
        }
        load_fixed(b, &mut v.blood)?;
        load_fixed(b, &mut v.dirt)?;
        load_fixed(b, &mut v.holes)?;
        let n = b.get()?;
        for _ in 0..n.max(0) {
            v.body_visuals.push(ItemVisual::load(b)?);
        }
        // setNonAttachedHair: null or whitespace becomes null.
        let hair = read_string(b)?;
        v.non_attached_hair = if string_utils::is_null_or_whitespace(Some(&hair)) {
            None
        } else {
            Some(hair)
        };
        let flags2 = i32::from(b.get()?) & 255;
        if flags2 & 4 != 0 {
            v.natural_hair_color = Some(load_color(b)?);
        }
        if flags2 & 2 != 0 {
            v.natural_beard_color = Some(load_color(b)?);
        }
        Ok(v)
    }
}

/// What a HumanVisual's lazy getters read besides the visual: HairStyles.instance and BeardStyles.instance (`None`:
/// null), SurvivorDesc.HairCommonColors and PopTemplateManager's skin lists (empty until `PopTemplateManager.init`,
/// which ModelManager.create runs; the menu's startup here does not).
pub struct VisualRefs<'a> {
    pub hair_styles: Option<&'a HairStyles>,
    pub beard_styles: Option<&'a BeardStyles>,
    pub hair_common_colors: &'a [ImmutableColor],
    pub female_skins: &'a [String],
    pub male_skins: &'a [String],
}

/// zombie.core.skinnedmodel.visual.HumanVisual as a live object whose owner is not a zombie (a SurvivorDesc, an
/// AnimatedModel): the fields the lazy getters and `copyFrom` touch. Not modelled yet: blood, dirt, holes, the
/// forced model.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveHumanVisual {
    pub skin_color: Option<ImmutableColor>,
    pub skin_texture: i32,
    pub skin_texture_name: Option<String>,
    pub zombie_rot_stage: i32,
    pub hair_color: Option<ImmutableColor>,
    pub beard_color: Option<ImmutableColor>,
    pub natural_hair_color: Option<ImmutableColor>,
    pub natural_beard_color: Option<ImmutableColor>,
    pub hair_model: Option<String>,
    pub non_attached_hair: Option<String>,
    pub beard_model: Option<String>,
    pub body_hair: i32,
    /// `outfit`, by name (null for a visual nobody dressed)
    pub outfit: Option<String>,
    pub body_visuals: Vec<ItemVisual>,
}

impl From<&HumanVisual> for LiveHumanVisual {
    /// zombie.core.skinnedmodel.visual.HumanVisual.load: expose the loaded byte colours as ImmutableColor values.
    fn from(v: &HumanVisual) -> Self {
        let color = |[r, g, b]: [i32; 3]| {
            ImmutableColor::new_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        };
        Self {
            skin_color: Some(v.skin_color.map_or(ImmutableColor::WHITE, color)),
            skin_texture: v.skin_texture,
            skin_texture_name: v.skin_texture_name.clone(),
            zombie_rot_stage: v.zombie_rot_stage,
            hair_color: v.hair_color.map(color),
            beard_color: v.beard_color.map(color),
            natural_hair_color: v.natural_hair_color.map(color),
            natural_beard_color: v.natural_beard_color.map(color),
            hair_model: v.hair_model.clone(),
            non_attached_hair: v.non_attached_hair.clone(),
            beard_model: v.beard_model.clone(),
            body_hair: v.body_hair,
            outfit: None,
            body_visuals: v.body_visuals.clone(),
        }
    }
}

impl From<&LiveHumanVisual> for HumanVisual {
    /// zombie.core.skinnedmodel.visual.HumanVisual.copyFrom, into the values a save keeps (colours as bytes).
    fn from(v: &LiveHumanVisual) -> Self {
        let bytes = |c: &ImmutableColor| [c.r, c.g, c.b].map(|v| (v * 255.0) as i32);
        Self {
            skin_color: v.skin_color.as_ref().map(bytes),
            skin_texture: v.skin_texture,
            skin_texture_name: v.skin_texture_name.clone(),
            zombie_rot_stage: v.zombie_rot_stage,
            hair_color: v.hair_color.as_ref().map(bytes),
            beard_color: v.beard_color.as_ref().map(bytes),
            natural_hair_color: v.natural_hair_color.as_ref().map(bytes),
            natural_beard_color: v.natural_beard_color.as_ref().map(bytes),
            hair_model: v.hair_model.clone(),
            beard_model: v.beard_model.clone(),
            body_hair: v.body_hair,
            non_attached_hair: v.non_attached_hair.clone(),
            body_visuals: v.body_visuals.clone(),
            ..HumanVisual::default()
        }
    }
}

impl Default for LiveHumanVisual {
    /// zombie.core.skinnedmodel.visual.HumanVisual(IHumanVisual): the field initialisers.
    fn default() -> Self {
        LiveHumanVisual {
            skin_color: Some(ImmutableColor::WHITE),
            skin_texture: -1,
            skin_texture_name: None,
            zombie_rot_stage: -1,
            hair_color: None,
            beard_color: None,
            natural_hair_color: None,
            natural_beard_color: None,
            hair_model: None,
            non_attached_hair: None,
            beard_model: None,
            body_hair: -1,
            outfit: None,
            body_visuals: Vec::new(),
        }
    }
}

impl LiveHumanVisual {
    /// zombie.core.skinnedmodel.visual.HumanVisual.getHairColor: `HairOutfitDefinitions.getRandomHaircutColor(outfit
    /// name)` when null.
    pub fn get_hair_color(
        &mut self,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<ImmutableColor, VisualFail> {
        if let Some(c) = self.hair_color {
            return Ok(c);
        }
        let c = hair_outfit_definitions::get_random_haircut_color(
            rng,
            self.outfit.as_deref(),
            refs.hair_common_colors,
        )?;
        self.hair_color = Some(c);
        Ok(c)
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.getNaturalHairColor: `getHairColor()` when null.
    pub fn get_natural_hair_color(
        &mut self,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<ImmutableColor, VisualFail> {
        if let Some(c) = self.natural_hair_color {
            return Ok(c);
        }
        let c = self.get_hair_color(rng, refs)?;
        self.natural_hair_color = Some(c);
        Ok(c)
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.getNaturalBeardColor: `getNaturalHairColor()` when null.
    pub fn get_natural_beard_color(
        &mut self,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<ImmutableColor, VisualFail> {
        if let Some(c) = self.natural_beard_color {
            return Ok(c);
        }
        let c = self.get_natural_hair_color(rng, refs)?;
        self.natural_beard_color = Some(c);
        Ok(c)
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.getHairModel: a style the owner's gender lacks is replaced by
    /// `HairStyles.getRandomFemaleStyle`/`getRandomMaleStyle(outfit name)`.
    pub fn get_hair_model(
        &mut self,
        female: bool,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<Option<String>, VisualFail> {
        let styles = refs
            .hair_styles
            .ok_or_else(hair_outfit_definitions::null_pointer)?;
        let (found, list) = if female {
            (
                styles
                    .find_female_style(self.hair_model.as_deref())
                    .is_some(),
                &styles.female_styles,
            )
        } else {
            (
                styles.find_male_style(self.hair_model.as_deref()).is_some(),
                &styles.male_styles,
            )
        };
        if !found {
            self.hair_model = Some(hair_outfit_definitions::get_random_haircut(
                rng,
                self.outfit.as_deref(),
                list,
            )?);
        }
        Ok(self.hair_model.clone())
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.getBeardModel: null for a female owner, else a style BeardStyles
    /// lacks is replaced by `BeardStyles.getRandomStyle(outfit name)`.
    pub fn get_beard_model(
        &mut self,
        female: bool,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<Option<String>, VisualFail> {
        if female {
            self.beard_model = None;
        } else {
            let styles = refs
                .beard_styles
                .ok_or_else(hair_outfit_definitions::null_pointer)?;
            if styles.find_style(self.beard_model.as_deref()).is_none() {
                self.beard_model = Some(hair_outfit_definitions::get_random_beard(
                    rng,
                    self.outfit.as_deref(),
                    &styles.styles,
                )?);
            }
        }
        Ok(self.beard_model.clone())
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.getSkinTexture for an owner that is not a zombie: the name when
    /// set, else PopTemplateManager's female or male skins; an index equal to the size steps back one, one below 0
    /// or above the size is `OutfitRNG.Next(size)`; then `textures.get(skinTexture)` (+ "a" for a male owner with
    /// body hair), which throws IndexOutOfBounds on an empty list after the draw.
    pub fn get_skin_texture(
        &mut self,
        female: bool,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<String, VisualFail> {
        if let Some(n) = &self.skin_texture_name {
            return Ok(n.clone());
        }
        let textures = if female {
            refs.female_skins
        } else {
            refs.male_skins
        };
        let body_hair = if !female && self.body_hair >= 0 {
            "a"
        } else {
            ""
        };
        let size = i32::try_from(textures.len()).unwrap_or(i32::MAX);
        if self.skin_texture == size {
            self.skin_texture -= 1;
        } else if self.skin_texture < 0 || self.skin_texture > size {
            self.skin_texture = rng.next(size);
        }
        let t = usize::try_from(self.skin_texture)
            .ok()
            .and_then(|i| textures.get(i))
            .ok_or_else(|| {
                hair_outfit_definitions::index_out_of_bounds(self.skin_texture, textures.len())
            })?;
        Ok(format!("{t}{body_hair}"))
    }

    /// zombie.core.skinnedmodel.visual.HumanVisual.copyFrom(HumanVisual other): `other`'s lazy getters first
    /// (hair colour, natural hair and beard colours, hair and beard models, skin texture: `other` keeps what they
    /// draw even when one throws), then its fields copied into this one. `other_female` is `other`'s owner's gender.
    pub fn copy_from(
        &mut self,
        other: &mut LiveHumanVisual,
        other_female: bool,
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<(), VisualFail> {
        other.get_hair_color(rng, refs)?;
        other.get_natural_hair_color(rng, refs)?;
        other.get_natural_beard_color(rng, refs)?;
        other.get_hair_model(other_female, rng, refs)?;
        other.get_beard_model(other_female, rng, refs)?;
        other.get_skin_texture(other_female, rng, refs)?;
        *self = other.clone();
        Ok(())
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::zombie::core::skinnedmodel::population::hair_styles::HairStyle;

    fn style(name: &str, no_choose: bool) -> HairStyle {
        HairStyle {
            name: name.to_string(),
            no_choose,
            ..HairStyle::default()
        }
    }

    /// With no skins loaded the copy draws everything, keeps it in the source and stops at the skin texture: index
    /// `Next(0)` = 0, then `get(0)` on an empty list. A second copy finds index 0 == size and steps back to -1.
    #[test]
    fn copy_from_without_skins_keeps_draws_and_throws() {
        let hair = HairStyles {
            male_styles: vec![],
            female_styles: vec![style("Hidden", true), style("Bob", false)],
        };
        let colors = [ImmutableColor::new(0.5, 0.25, 0.125, 1.0)];
        let refs = VisualRefs {
            hair_styles: Some(&hair),
            beard_styles: None,
            hair_common_colors: &colors,
            female_skins: &[],
            male_skins: &[],
        };
        let mut rng = OutfitRng::default();
        let mut src = LiveHumanVisual::default();
        let mut dst = LiveHumanVisual::default();
        let e = dst.copy_from(&mut src, true, &mut rng, &refs);
        assert_eq!(e, Err(hair_outfit_definitions::index_out_of_bounds(0, 0)));
        assert_eq!(src.hair_color, Some(colors[0]));
        assert_eq!(src.natural_beard_color, Some(colors[0]));
        assert_eq!(src.hair_model.as_deref(), Some("Bob"));
        assert_eq!(src.skin_texture, 0);
        assert_eq!(dst, LiveHumanVisual::default());
        let e = dst.copy_from(&mut src, true, &mut rng, &refs);
        assert_eq!(e, Err(hair_outfit_definitions::index_out_of_bounds(-1, 0)));
        assert_eq!(src.skin_texture, -1);
    }
}
