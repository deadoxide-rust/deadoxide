//! Original ModelInstanceTextureCreator/PopTemplateManager clean clothing
//! path: resolve actual clothing XML, combine UV texture layers and mask the
//! body and each separately skinned garment. The owner supplies original
//! ItemVisuals in BodyLocationGroup render order (innermost first).
use crate::character_renderer::{
    equipment_visual::{asset_path, tint_texture, EquipmentAssetLoader, EquipmentVisual},
    load_body_texture,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use zomboid_engine::zombie::core::skinnedmodel::{
    model::skinning_data::SkinningData,
    population::beard_styles::BeardStyles,
    population::clothing_item::{ClothingItem, MASKS_FOLDER_DEFAULT},
    population::hair_styles::HairStyles,
    visual::{human_visual::HumanVisual, item_visual::ItemVisual},
};
use zomboid_engine::zombie::util::pz_xml_util::parse_xml;

/// CharacterSmartTexture.MaskFiles, indexed by BloodBodyPartType (0..MAX).
const DAMAGE_MASKS: [&str; 18] = [
    "BloodMaskHandL",
    "BloodMaskHandR",
    "BloodMaskLArmL",
    "BloodMaskLArmR",
    "BloodMaskUArmL",
    "BloodMaskUArmR",
    "BloodMaskChest",
    "BloodMaskStomach",
    "BloodMaskHead",
    "BloodMaskNeck",
    "BloodMaskGroin",
    "BloodMaskULegL",
    "BloodMaskULegR",
    "BloodMaskLLegL",
    "BloodMaskLLegR",
    "BloodMaskFootL",
    "BloodMaskFootR",
    "BloodMaskBack",
];

/// CharacterMask.Part values. Torso and Pelvis are subdivided.
const PARTS: [(usize, &str); 14] = [
    (0, "Head"),
    (3, "LeftArm"),
    (4, "LeftHand"),
    (5, "RightArm"),
    (6, "RightHand"),
    (7, "LeftLeg"),
    (8, "LeftFoot"),
    (9, "RightLeg"),
    (10, "RightFoot"),
    (11, "Dress"),
    (12, "Chest"),
    (13, "Waist"),
    (14, "Belt"),
    (15, "Crotch"),
];
#[derive(Clone, Copy)]
struct BodyMask([bool; 16]);
impl BodyMask {
    fn all() -> Self {
        Self([true; 16])
    }
    fn is_all(self) -> bool {
        PARTS.iter().all(|&(i, _)| self.0[i])
    }
    fn hide(&mut self, part: i32) {
        match part {
            1 => {
                self.0[12] = false;
                self.0[13] = false;
            }
            2 => {
                self.0[14] = false;
                self.0[15] = false;
            }
            0..=15 => self.0[part as usize] = false,
            _ => {}
        }
    }
}

#[derive(Clone)]
pub(crate) struct Rgba {
    pub(crate) pixels: Vec<u8>,
    pub(crate) size: (u32, u32),
}
impl Rgba {
    fn clear(size: (u32, u32)) -> Self {
        Self {
            pixels: vec![0; (size.0 as usize) * (size.1 as usize) * 4],
            size,
        }
    }
    // TextureCombiner explicitly sets nearest filtering on mask textures.
    fn mask_alpha(&self, x: u32, y: u32, size: (u32, u32)) -> f32 {
        if self.size == size {
            return f32::from(self.pixels[(y as usize * size.0 as usize + x as usize) * 4 + 3])
                / 255.0;
        }
        let sx =
            ((u64::from(x) * 2 + 1) * u64::from(self.size.0) / (2 * u64::from(size.0))) as usize;
        let sy =
            ((u64::from(y) * 2 + 1) * u64::from(self.size.1) / (2 * u64::from(size.1))) as usize;
        f32::from(self.pixels[(sy * self.size.0 as usize + sx) * 4 + 3]) / 255.0
    }
    // Pixel centers on the common body UV square; linear filtering for
    // diffuse texture resampling when the original dimensions differ.
    fn sample(&self, x: u32, y: u32, size: (u32, u32)) -> [f32; 4] {
        if self.size == size {
            let i = (y as usize * self.size.0 as usize + x as usize) * 4;
            return std::array::from_fn(|n| f32::from(self.pixels[i + n]) / 255.0);
        }
        let sx = ((x as f32 + 0.5) * self.size.0 as f32 / size.0 as f32 - 0.5)
            .clamp(0.0, (self.size.0 - 1) as f32);
        let sy = ((y as f32 + 0.5) * self.size.1 as f32 / size.1 as f32 - 0.5)
            .clamp(0.0, (self.size.1 - 1) as f32);
        let (x0, y0) = (sx.floor() as u32, sy.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(self.size.0 - 1), (y0 + 1).min(self.size.1 - 1));
        let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
        let pixel = |x: u32, y: u32, n: usize| {
            f32::from(self.pixels[(y as usize * self.size.0 as usize + x as usize) * 4 + n]) / 255.0
        };
        std::array::from_fn(|n| {
            let top = pixel(x0, y0, n) * (1.0 - fx) + pixel(x1, y0, n) * fx;
            let bot = pixel(x0, y1, n) * (1.0 - fx) + pixel(x1, y1, n) * fx;
            top * (1.0 - fy) + bot * fy
        })
    }
}

fn byte(f: f32) -> u8 {
    (f.clamp(0.0, 1.0) * 255.0).round() as u8
}
/// util/hueShift.glsl: HSV hue offset, retaining saturation and value.
fn hue_shift(rgb: [f32; 3], offset: f32) -> [f32; 3] {
    let [r, g, b] = rgb;
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    if d == 0.0 {
        return rgb;
    }
    let h = if v == r {
        (g - b) / d
    } else if v == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let h = (h / 6.0 + offset).rem_euclid(1.0);
    let s = d / v;
    [1.0, 2.0 / 3.0, 1.0 / 3.0].map(|k| {
        let p = ((h + k).rem_euclid(1.0) * 6.0 - 3.0).abs();
        v * ((1.0 - s) + s * (p - 1.0).clamp(0.0, 1.0))
    })
}
pub(crate) fn colorize(image: &mut Rgba, tint: [i32; 3], hue: f32) {
    // SmartTexture.addTexture gives non-white tint precedence over hue.
    if tint == [255; 3] && hue.abs() <= 0.0001 {
        return;
    }
    for pixel in image.pixels.as_chunks_mut::<4>().0.iter_mut() {
        let rgb = std::array::from_fn(|n| f32::from(pixel[n]) / 255.0);
        let rgb = if tint != [255; 3] {
            std::array::from_fn(|n| rgb[n] * tint[n] as f32 / 255.0)
        } else {
            hue_shift(rgb, hue)
        };
        for n in 0..3 {
            pixel[n] = byte(rgb[n]);
        }
    }
}

/// TextureCombinerCommand default GL_SRC_ALPHA, ONE_MINUS_SRC_ALPHA,
/// and separate alpha ONE, ONE_MINUS_SRC_ALPHA. For each visible part the
/// original bodyMask shader emits diffuse alpha times mask alpha.
pub(crate) fn blend(dst: &mut Rgba, src: &Rgba, mask: Option<&Rgba>) {
    let size = dst.size;
    if src.size == size && mask.is_none_or(|m| m.size == size) {
        for (i, (d, p)) in dst
            .pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.pixels.as_chunks::<4>().0.iter())
            .enumerate()
        {
            let a = (f32::from(p[3]) / 255.0)
                * mask.map_or(1.0, |m| f32::from(m.pixels[i * 4 + 3]) / 255.0);
            if a <= 0.0 {
                continue;
            }
            for n in 0..3 {
                d[n] = byte((f32::from(p[n]) / 255.0) * a + f32::from(d[n]) / 255.0 * (1.0 - a));
            }
            d[3] = byte(a + f32::from(d[3]) / 255.0 * (1.0 - a));
        }
        return;
    }
    for y in 0..size.1 {
        for x in 0..size.0 {
            let mask_alpha = mask.map_or(1.0, |m| m.mask_alpha(x, y, size));
            if mask_alpha <= 0.0 {
                continue;
            }
            let p = src.sample(x, y, size);
            let a = p[3] * mask_alpha;
            if a <= 0.0 {
                continue;
            }
            let i = (y as usize * size.0 as usize + x as usize) * 4;
            for n in 0..3 {
                dst.pixels[i + n] =
                    byte(p[n] * a + f32::from(dst.pixels[i + n]) / 255.0 * (1.0 - a));
            }
            dst.pixels[i + 3] = byte(a + f32::from(dst.pixels[i + 3]) / 255.0 * (1.0 - a));
        }
    }
}

/// SmartTexture overlayMask.frag / dirtMask.frag, with the actual blend
/// factors GL_DST_COLOR, GL_ONE_MINUS_SRC_ALPHA and, for alpha,
/// GL_DST_ALPHA, GL_ONE_MINUS_SRC_ALPHA. Both shaders output premultiplied
/// RGB, but the RGB blending uses the destination color as its source factor.
pub(crate) fn stain(dst: &mut Rgba, overlay: &Rgba, mask: &Rgba, intensity: f32, blood: bool) {
    let intensity = intensity.clamp(0.0, 1.0);
    if intensity <= 0.0 {
        return;
    }
    let size = dst.size;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let m = mask.mask_alpha(x, y, size);
            if m == 0.0 && intensity.is_finite() {
                continue;
            }
            let diffuse = overlay.sample(x, y, size);
            let a = 1.0 - (1.0 - diffuse[3]).powi(3);
            let ma = 1.0 - (1.0 - m).powi(3);
            let fa = a * ma;
            // In the installed shader intensity2 is clamped to [0,0.6].
            let fa = (fa - (1.0 - intensity)).clamp(0.0, 1.0) / intensity;
            if fa <= 0.0 {
                continue;
            }
            let i = (y as usize * size.0 as usize + x as usize) * 4;
            let dst_a = f32::from(dst.pixels[i + 3]) / 255.0;
            for n in 0..3 {
                let src = if blood && n == 0 { 0.5 } else { diffuse[n] };
                let old = f32::from(dst.pixels[i + n]) / 255.0;
                dst.pixels[i + n] = byte(src * fa * old + old * (1.0 - fa));
            }
            dst.pixels[i + 3] = byte(fa * dst_a + dst_a * (1.0 - fa));
        }
    }
}

/// addHole.frag: cutoffMin=0.20, cutoffMax=0.55. Retain the
/// original RGB and attenuate alpha with the authored hole UV mask.
fn add_hole(dst: &mut Rgba, mask: &Rgba) {
    let size = dst.size;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let a = mask.mask_alpha(x, y, size);
            let hole = 1.0 - ((a - 0.20) / 0.35).clamp(0.0, 1.0);
            let i = (y as usize * size.0 as usize + x as usize) * 4 + 3;
            dst.pixels[i] = byte(f32::from(dst.pixels[i]) / 255.0 * hole);
        }
    }
}

/// removeHole.frag, transparent skin region restored from the full body
/// texture. samplePaddedMaskAlpha uses the maximum of the center and the eight
/// neighbours at UV distance 1/64. The near-zero cutoff is a binary mask.
fn restore_hole(dst: &mut Rgba, skin: &Rgba, mask: &Rgba) {
    let size = dst.size;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let uv_x = (x as f32 + 0.5) / size.0 as f32;
            let uv_y = (y as f32 + 0.5) / size.1 as f32;
            let mut alpha = 0.0f32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let fx = ((uv_x + dx as f32 / 64.0).clamp(0.0, 1.0) * mask.size.0 as f32)
                        .floor()
                        .min((mask.size.0 - 1) as f32) as usize;
                    let fy = ((uv_y + dy as f32 / 64.0).clamp(0.0, 1.0) * mask.size.1 as f32)
                        .floor()
                        .min((mask.size.1 - 1) as f32) as usize;
                    alpha = alpha.max(
                        f32::from(mask.pixels[(fy * mask.size.0 as usize + fx) * 4 + 3]) / 255.0,
                    );
                }
            }
            if alpha <= 0.0 {
                continue;
            }
            let s = skin.sample(x, y, size);
            let i = (y as usize * size.0 as usize + x as usize) * 4;
            let a = s[3];
            for n in 0..3 {
                dst.pixels[i + n] =
                    byte(s[n] * a + f32::from(dst.pixels[i + n]) / 255.0 * (1.0 - a));
            }
            dst.pixels[i + 3] = byte(a + f32::from(dst.pixels[i + 3]) / 255.0 * (1.0 - a));
        }
    }
}

/// CharacterMask.isBloodBodyPartVisible: a covered part can still be visible
/// through another associated CharacterMask leaf (notably the upper legs).
fn damage_part_visible(mask: BodyMask, index: usize) -> bool {
    let parts: &[usize] = match index {
        0 => &[4],
        1 => &[6],
        2 | 4 => &[3],
        3 | 5 => &[5],
        6 => &[12],
        7 => &[13],
        8 | 9 => &[0],
        10 => &[15],
        11 => &[7, 14],
        12 => &[9, 14],
        13 => &[7],
        14 => &[9],
        15 => &[8],
        16 => &[10],
        17 => &[12, 13],
        _ => &[],
    };
    parts.iter().any(|&part| mask.0[part])
}

/// ModelInstanceTextureCreator.init tracks holes outside-in. A garment mask
/// with an intact corresponding part suppresses the opening from outer layers.
fn update_body_holes(
    holes: &mut [bool; 18],
    visible: BodyMask,
    garment: &ClothingItem,
    item: &ItemVisual,
) {
    for (i, hole) in holes.iter_mut().enumerate() {
        if item.holes.as_ref().is_some_and(|bytes| bytes[i] != 0) && damage_part_visible(visible, i)
        {
            *hole = true;
        }
    }
    // CharacterMask.Part.getBloodBodyPartTypes maps each explicit mask to
    // its body parts; the Java mask-reset loop uses these exact indices.
    for &part in &garment.masks {
        let mapped: &[usize] = match part {
            0 => &[8],
            1 => &[6, 7],
            2 => &[10, 11, 12],
            3 => &[4, 2],
            4 => &[0],
            5 => &[5, 3],
            6 => &[1],
            7 => &[11, 13],
            8 => &[15],
            9 => &[12, 14],
            10 => &[16],
            12 => &[6],
            13 => &[7],
            14 => &[11, 12],
            15 => &[10],
            _ => &[],
        };
        for &i in mapped {
            if !item.holes.as_ref().is_some_and(|bytes| bytes[i] != 0) {
                holes[i] = false;
            }
        }
    }
}

/// SmartTexture.addRect / TextureCombiner: decal coordinates are authored
/// on the 256x256 UV canvas, independent of the backing texture dimensions.
fn blend_decal(dst: &mut Rgba, src: &Rgba, rect: [u32; 4]) {
    let [left, top, width, height] = rect;
    let scale = |n: u32, size: u32| (u64::from(n) * u64::from(size) / 256) as u32;
    let x0 = scale(left, dst.size.0);
    let y0 = scale(top, dst.size.1);
    let x1 = scale(left.saturating_add(width), dst.size.0);
    let y1 = scale(top.saturating_add(height), dst.size.1);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let size = (x1 - x0, y1 - y0);
    for y in y0..y1.min(dst.size.1) {
        for x in x0..x1.min(dst.size.0) {
            let p = src.sample(x - x0, y - y0, size);
            let a = p[3];
            let i = (y as usize * dst.size.0 as usize + x as usize) * 4;
            for n in 0..3 {
                dst.pixels[i + n] =
                    byte(p[n] * a + f32::from(dst.pixels[i + n]) / 255.0 * (1.0 - a));
            }
            dst.pixels[i + 3] = byte(a + f32::from(dst.pixels[i + 3]) / 255.0 * (1.0 - a));
        }
    }
}

fn selected(textures: &[String], index: i32) -> Result<&str, String> {
    if textures.len() == 1 && index <= 0 {
        return Ok(&textures[0]);
    }
    usize::try_from(index)
        .ok()
        .and_then(|i| textures.get(i))
        .map(String::as_str)
        .ok_or_else(|| {
            format!(
                "unresolved clothing texture choice {index} of {}",
                textures.len()
            )
        })
}
/// ItemVisual.getTint / getHue(ClothingItem) of a resolved visual: white and 0 unless the asset allows its own.
fn item_colors(clothing: &ClothingItem, item: &ItemVisual) -> Result<([i32; 3], f32), String> {
    let tint = if clothing.allow_random_tint {
        item.tint.ok_or("outfit tint not resolved")?
    } else {
        [255; 3]
    };
    let hue = if clothing.allow_random_hue {
        if !item.hue.is_finite() {
            return Err("outfit hue not resolved".into());
        }
        item.hue
    } else {
        0.0
    };
    Ok((tint, hue))
}
fn model_name(clothing: &ClothingItem, female: bool) -> Option<&str> {
    let name = if female {
        &clothing.female_model
    } else {
        &clothing.male_model
    };
    name.as_deref()
        .filter(|n| !n.trim().is_empty() && !n.eq_ignore_ascii_case("null"))
}
struct Layer {
    texture: Rgba,
    mask: BodyMask,
    folder: String,
    geometry: Option<EquipmentVisual>,
}

#[derive(Clone)]
pub struct ZombieOutfitVisual {
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
    pub equipment: Vec<EquipmentVisual>,
    /// Items not admitted by this bounded texture/mesh implementation.
    /// Their masks are not applied, so a failed asset cannot erase the skin.
    pub omitted: Vec<String>,
}

/// The pictures and masks of `media/textures` that were decoded, which the loaders of several threads can share
pub(crate) type SharedTextures = Arc<Mutex<crate::byte_cache::ByteCache<String, Arc<Rgba>>>>;

pub struct ZombieOutfitVisualLoader {
    root: PathBuf,
    male: EquipmentAssetLoader,
    female: Option<EquipmentAssetLoader>,
    clothing: HashMap<String, ClothingItem>,
    decals: HashMap<String, (String, [u32; 4])>,
    textures: SharedTextures,
    body_textures: crate::byte_cache::ByteCache<String, Rc<Rgba>>,
    geometry: crate::byte_cache::ByteCache<(bool, String, Option<String>), EquipmentVisual>,
    /// `HairStyles.instance` and `BeardStyles.instance`, once asked for
    styles: Option<(Option<HairStyles>, Option<BeardStyles>)>,
}
impl ZombieOutfitVisualLoader {
    pub fn new(root: &Path) -> Result<Self, String> {
        Self::sharing(root, 1, Self::shared_textures())
    }
    /// 64 MiB: about 250 pictures of 256 x 256, some 70 of them the masks every zombie needs
    pub(crate) fn shared_textures() -> SharedTextures {
        let cache = crate::byte_cache::ByteCache::new(64 * 1024 * 1024, 4096);
        Arc::new(Mutex::new(cache))
    }
    /// One of `loaders` that together keep no more in memory than one alone.
    pub(crate) fn sharing(
        root: &Path,
        loaders: usize,
        textures: SharedTextures,
    ) -> Result<Self, String> {
        let mb = |n: usize| n * 1024 * 1024 / loaders;
        Ok(Self {
            root: root.to_owned(),
            male: EquipmentAssetLoader::new(root, false)?,
            female: None,
            clothing: HashMap::new(),
            decals: HashMap::new(),
            textures,
            body_textures: crate::byte_cache::ByteCache::new(mb(32), 256),
            geometry: crate::byte_cache::ByteCache::new(mb(64), 1024),
            styles: None,
        })
    }
    /// ModelManager.addHairAndBeard: the hair the hat leaves and the beard the mask leaves
    pub fn hair(
        &mut self,
        female: bool,
        human: &HumanVisual,
        items: &[ItemVisual],
        skinning: &SkinningData,
    ) -> Vec<EquipmentVisual> {
        let (mut hat, mut mask) = (None, None);
        for item in items {
            let Ok(c) = self.clothing(&item.clothing_item_name) else {
                continue;
            };
            // a garment over the head hides both
            if c.masks.contains(&0) {
                return Vec::new();
            }
            if hat.is_none() && c.is_hat() {
                hat.clone_from(&c.hat_category);
            }
            if mask.is_none() && c.is_mask() {
                mask = c.hat_category;
            }
        }
        let root = &self.root;
        let (hairs, beards) = self
            .styles
            .get_or_insert_with(|| (HairStyles::init(root), BeardStyles::init(root)));
        let name = human.hair_model.as_deref();
        let hair = hairs.as_ref().and_then(|h| match &hat {
            Some(category) => h.alternate_for_hat(female, name, category),
            None if female => h.find_female_style(name),
            None => h.find_male_style(name),
        });
        let shaved = female || mask.is_some_and(|c| c.contains("nobeard"));
        let beard = beards.as_ref().filter(|_| !shaved);
        let beard = beard.and_then(|b| b.find_style(human.beard_model.as_deref()));
        let beard_color = human.beard_color.or(human.hair_color);
        let features = [
            hair.map(|s| (s.model.clone(), s.texture.clone(), human.hair_color)),
            beard.map(|s| (s.model.clone(), s.texture.clone(), beard_color)),
        ];
        let mut out = Vec::new();
        for (model, texture, color) in features.into_iter().flatten() {
            let given = |v: Option<String>| v.filter(|v| !v.is_empty());
            let (Some(model), Some(texture)) = (given(model), given(texture)) else {
                continue;
            };
            let tint = color.unwrap_or([255; 3]).map(|v| v.clamp(0, 255) as u8);
            match self.hair_model(&model, &texture, tint, female, skinning) {
                Ok(v) => out.push(v),
                Err(e) => log::warn!("the hair {model}: {e}"),
            }
        }
        out
    }
    /// EquipmentAssetLoader::load_menu_feature from the caches: a crowd shares few hair models
    fn hair_model(
        &mut self,
        model: &str,
        texture: &str,
        tint: [u8; 3],
        female: bool,
        skinning: &SkinningData,
    ) -> Result<EquipmentVisual, String> {
        let mesh = self.garment_geometry(&ClothingItem::default(), model, female, skinning)?;
        let texture = self.texture(&format!("media/textures/{texture}.png"))?;
        let mut pixels = texture.pixels.clone();
        tint_texture(&mut pixels, tint);
        Ok(mesh.with_texture(pixels, texture.size))
    }
    pub(crate) fn cache_stats(&self) -> [crate::byte_cache::CacheStats; 3] {
        [
            self.lock_textures().stats(),
            self.body_textures.stats(),
            self.geometry.stats(),
        ]
    }
    fn lock_textures(&self) -> MutexGuard<'_, crate::byte_cache::ByteCache<String, Arc<Rgba>>> {
        self.textures.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn texture(&mut self, name: &str) -> Result<Arc<Rgba>, String> {
        let key = name.to_ascii_lowercase();
        if let Some(t) = self.lock_textures().get(&key) {
            return Ok(Arc::clone(t));
        }
        let path = asset_path(&self.root, name)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (pixels, w, h) = zomboid_content::atlas::decode_png(&bytes)?;
        if w == 0 || h == 0 {
            return Err(format!("empty clothing texture {name}"));
        }
        let img = Arc::new(Rgba {
            pixels,
            size: (w, h),
        });
        let bytes = key.capacity() + img.pixels.capacity();
        self.lock_textures().insert(key, Arc::clone(&img), bytes);
        Ok(img)
    }
    fn clothing(&mut self, name: &str) -> Result<ClothingItem, String> {
        if let Some(c) = self.clothing.get(name) {
            return Ok(c.clone());
        }
        let c = self.male.load_clothing_item(name)?;
        self.clothing.insert(name.to_owned(), c.clone());
        Ok(c)
    }
    fn decal(&mut self, name: &str, texture: &mut Rgba) -> Result<(), String> {
        if name.is_empty() || name.contains(['/', '\\', ':', '.']) {
            return Err("invalid clothing decal name".into());
        }
        let (path, rect) = if let Some(d) = self.decals.get(name) {
            d.clone()
        } else {
            let path = asset_path(
                &self.root,
                &format!("media/clothing/clothingDecals/{name}.xml"),
            )?;
            let xml = parse_xml(&path)?;
            if xml.name != "clothingDecal" {
                return Err("invalid clothing decal XML".into());
            }
            let field = |key: &str| xml.elements().find(|e| e.name == key).map(|e| e.text());
            let number = |key: &str| {
                field(key)
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .ok_or_else(|| format!("invalid decal {key}"))
            };
            let file = field("texture")
                .filter(|s| !s.trim().is_empty())
                .ok_or("missing decal texture")?;
            let rect = [
                number("x")?,
                number("y")?,
                number("width")?,
                number("height")?,
            ];
            if rect[2] == 0 || rect[3] == 0 {
                return Err("empty decal rectangle".into());
            }
            let data = (format!("media/textures/{file}.png"), rect);
            self.decals.insert(name.into(), data.clone());
            data
        };
        let decal = self.texture(&path)?;
        blend_decal(texture, &decal, rect);
        Ok(())
    }
    fn garment_geometry(
        &mut self,
        clothing: &ClothingItem,
        name: &str,
        female: bool,
        skin: &SkinningData,
    ) -> Result<EquipmentVisual, String> {
        let key = (
            female,
            name.to_ascii_lowercase(),
            clothing.attach_bone.clone(),
        );
        if let Some(g) = self.geometry.get(&key) {
            return Ok(g.clone());
        }
        if female && self.female.is_none() {
            self.female = Some(EquipmentAssetLoader::new(&self.root, true)?);
        }
        let loader = if female {
            self.female
                .as_ref()
                .ok_or("missing female clothing loader")?
        } else {
            &self.male
        };
        let geometry = loader.load_worn_geometry(clothing, name, skin)?;
        let bytes =
            key.1.capacity() + key.2.as_ref().map_or(0, String::capacity) + geometry.cache_bytes();
        self.geometry.insert(key, geometry.clone(), bytes);
        Ok(geometry)
    }
    /// CharacterSmartTexture / ItemSmartTexture: apply dirt then blood in
    /// BloodBodyPartType order, and resolve each matching original UV mask.
    fn stains(
        &mut self,
        texture: &mut Rgba,
        blood: &[i8; 18],
        dirt: &[i8; 18],
    ) -> Result<(), String> {
        let has_blood = blood.iter().any(|&v| v != 0);
        let has_dirt = dirt.iter().any(|&v| v != 0);
        if !has_blood && !has_dirt {
            return Ok(());
        }
        let blood_overlay = if has_blood {
            Some(self.texture("media/textures/BloodTextures/BloodOverlay.png")?)
        } else {
            None
        };
        let dirt_overlay = if has_dirt {
            Some(self.texture("media/textures/BloodTextures/GrimeOverlay.png")?)
        } else {
            None
        };
        for (i, name) in DAMAGE_MASKS.iter().enumerate() {
            let d = f32::from(dirt[i] as u8) / 255.0;
            let b = f32::from(blood[i] as u8) / 255.0;
            if d <= 0.0 && b <= 0.0 {
                continue;
            }
            let mask = self.texture(&format!("media/textures/BloodTextures/{name}.png"))?;
            if d > 0.0 {
                if let Some(overlay) = dirt_overlay.as_ref() {
                    stain(texture, overlay, &mask, d, false);
                }
            }
            if b > 0.0 {
                if let Some(overlay) = blood_overlay.as_ref() {
                    stain(texture, overlay, &mask, b, true);
                }
            }
        }
        Ok(())
    }
    /// ItemSmartTexture.addHole, in the original part iteration order.
    fn holes(&mut self, texture: &mut Rgba, holes: &[bool; 18]) -> Result<(), String> {
        for (i, name) in DAMAGE_MASKS.iter().enumerate() {
            if !holes[i] {
                continue;
            }
            let mask = self.texture(&format!("media/textures/HoleTextures/{name}.png"))?;
            add_hole(texture, &mask);
        }
        Ok(())
    }
    fn visible_masks(&mut self, mask: BodyMask, folder: &str) -> Result<Vec<Arc<Rgba>>, String> {
        if mask.is_all() {
            return Ok(Vec::new());
        }
        PARTS
            .iter()
            .filter(|&&(i, _)| mask.0[i])
            .map(|&(_, name)| self.texture(&format!("{folder}/{name}.png")))
            .collect()
    }
    fn apply_layer(
        &mut self,
        dst: &mut Rgba,
        texture: &Rgba,
        mask: BodyMask,
        folder: &str,
    ) -> Result<(), String> {
        if mask.is_all() {
            blend(dst, texture, None);
        } else {
            for part in self.visible_masks(mask, folder)? {
                blend(dst, texture, Some(&part));
            }
        }
        Ok(())
    }
    fn make_layer(
        &mut self,
        clothing: &ClothingItem,
        item: &ItemVisual,
        female: bool,
        skin: &SkinningData,
        visible: BodyMask,
        underlay: &str,
    ) -> Result<Layer, String> {
        if !item.alternate_model_name.is_empty() {
            return Err("alternate hand/drainable clothing item".into());
        }
        let name = model_name(clothing, female);
        let texture_name = if name.is_some() {
            selected(&clothing.texture_choices, item.texture_choice)?
        } else {
            selected(&clothing.base_textures, item.base_texture)?
        };
        let mut texture = (*self.texture(&format!("media/textures/{texture_name}.png"))?).clone();
        let (tint, hue) = item_colors(clothing, item)?;
        colorize(&mut texture, tint, hue);
        if let Some(decal) = item.decal.as_deref().filter(|d| !d.is_empty()) {
            // Missing optional prints must not remove the underlying garment.
            if let Err(e) = self.decal(decal, &mut texture) {
                log::warn!("zombie clothing decal {decal}: {e}");
            }
        }
        self.stains(
            &mut texture,
            &item.blood.unwrap_or([0; 18]),
            &item.dirt.unwrap_or([0; 18]),
        )?;
        let patches = item
            .basic_patches
            .iter()
            .chain(item.denim_patches.iter())
            .chain(item.leather_patches.iter())
            .any(|parts| parts.iter().any(|&v| v != 0));
        if patches {
            return Err("unsupported clothing repair patches".into());
        }
        let holes = item.holes.unwrap_or([0; 18]).map(|v| v != 0);
        self.holes(&mut texture, &holes)?;
        let geometry = name
            .map(|n| self.garment_geometry(clothing, n, female, skin))
            .transpose()?;
        let mut folder = clothing
            .masks_folder
            .as_deref()
            .unwrap_or(MASKS_FOLDER_DEFAULT);
        if folder.eq_ignore_ascii_case(MASKS_FOLDER_DEFAULT) {
            folder = underlay;
        }
        let mask = if folder.eq_ignore_ascii_case("none")
            || folder.to_ascii_lowercase().contains("clothes/hat/masks")
        {
            BodyMask::all()
        } else {
            visible
        };
        // Resolve all mask assets before committing this garment's body mask.
        self.visible_masks(mask, folder)?;
        Ok(Layer {
            texture,
            mask,
            folder: folder.to_owned(),
            geometry,
        })
    }
    /// ModelInstanceTextureCreator.addClothingItem for one of HumanVisual's body visuals: the base texture with the
    /// visual's tint and hue, its blood, dirt and holes. One with a model is NOT PORTED (the original draws the
    /// model AnimatedModel adds for it).
    fn body_visual(&mut self, item: &ItemVisual, female: bool) -> Result<Rgba, String> {
        let clothing = self.clothing(&item.clothing_item_name)?;
        if model_name(&clothing, female).is_some() {
            return Err("a body visual with a model".into());
        }
        let texture = selected(&clothing.base_textures, item.base_texture)?;
        let mut source = (*self.texture(&format!("media/textures/{texture}.png"))?).clone();
        let (tint, hue) = item_colors(&clothing, item)?;
        colorize(&mut source, tint, hue);
        self.stains(
            &mut source,
            &item.blood.unwrap_or([0; 18]),
            &item.dirt.unwrap_or([0; 18]),
        )?;
        self.holes(&mut source, &item.holes.unwrap_or([0; 18]).map(|v| v != 0))?;
        Ok(source)
    }
    /// ModelInstanceTextureCreator.init/render: resolve outside-in visibility,
    /// then composite the resulting layers from the skin to the outside.
    fn compose(
        &mut self,
        female: bool,
        skin_name: &str,
        items: &[ItemVisual],
        skinning: &SkinningData,
        human: Option<&HumanVisual>,
    ) -> Result<ZombieOutfitVisual, String> {
        // ModelInstanceTextureCreator.createFullCharacterTexture composites
        // all character stains before applying the clothing visibility mask.
        let base = if let Some(base) = self.body_textures.get(&skin_name.to_owned()) {
            Rc::clone(base)
        } else {
            let (pixels, w, h) = load_body_texture(&self.root, skin_name)?;
            let base = Rc::new(Rgba {
                pixels,
                size: (w, h),
            });
            self.body_textures.insert(
                skin_name.to_owned(),
                Rc::clone(&base),
                skin_name.len() + base.pixels.capacity(),
            );
            base
        };
        let mut skin = (*base).clone();
        if let Some(h) = human {
            self.stains(&mut skin, &h.blood, &h.dirt)?;
        }
        // ModelInstanceTextureCreator.init supplies body visuals as layers
        // closest to the skin, before the ordinary worn garments. Keeping
        // this inside the skin compositor prevents wounds crossing clothes.
        let mut omitted = Vec::new();
        if let Some(human) = human {
            for item in human.body_visuals.iter().rev() {
                match self.body_visual(item, female) {
                    Ok(source) => blend(&mut skin, &source, None),
                    Err(e) => omitted.push(format!(
                        "body visual {} ({}): {e}",
                        item.full_type, item.clothing_item_name
                    )),
                }
            }
        }
        let mut mask = BodyMask::all();
        let mut underlay = MASKS_FOLDER_DEFAULT.to_owned();
        let mut layers = Vec::new();
        let mut body_holes = [false; 18];
        for item in items.iter().rev() {
            let result = (|| {
                let c = self.clothing(&item.clothing_item_name)?;
                let layer = self.make_layer(&c, item, female, skinning, mask, &underlay)?;
                let mut next_mask = mask;
                let mut next_holes = body_holes;
                update_body_holes(&mut next_holes, mask, &c, item);
                for &part in &c.masks {
                    next_mask.hide(part);
                }
                let next_folder = c
                    .underlay_masks_folder
                    .as_deref()
                    .filter(|f| !f.eq_ignore_ascii_case(MASKS_FOLDER_DEFAULT))
                    .unwrap_or(&underlay)
                    .to_owned();
                self.visible_masks(next_mask, &next_folder)?;
                Ok::<_, String>((layer, next_mask, next_folder, next_holes))
            })();
            match result {
                Ok((layer, next_mask, next_folder, next_holes)) => {
                    mask = next_mask;
                    underlay = next_folder;
                    body_holes = next_holes;
                    layers.push(layer);
                }
                Err(e) => omitted.push(format!(
                    "{} ({}): {e}",
                    item.full_type, item.clothing_item_name
                )),
            }
        }
        let mut size = skin.size;
        for layer in &layers {
            if layer.geometry.is_none() {
                size = (
                    size.0.max(layer.texture.size.0),
                    size.1.max(layer.texture.size.1),
                );
            }
        }
        let mut body = Rgba::clear(size);
        self.apply_layer(&mut body, &skin, mask, &underlay)?;
        // ModelInstanceTextureCreator.applyCharacterTexture: the exposed
        // original skin fills transparent worn-item openings.
        for (i, &hole) in body_holes.iter().enumerate() {
            if !hole {
                continue;
            }
            let hole_tex = self.texture(&format!(
                "media/textures/HoleTextures/{}.png",
                DAMAGE_MASKS[i]
            ))?;
            restore_hole(&mut body, &skin, &hole_tex);
        }
        let mut equipment = Vec::new();
        for layer in layers.into_iter().rev() {
            if let Some(mesh) = layer.geometry {
                let texture = if layer.mask.is_all() {
                    layer.texture
                } else {
                    let mut out = Rgba::clear(layer.texture.size);
                    self.apply_layer(&mut out, &layer.texture, layer.mask, &layer.folder)?;
                    out
                };
                equipment.push(mesh.with_texture(texture.pixels, texture.size));
            } else {
                self.apply_layer(&mut body, &layer.texture, layer.mask, &layer.folder)?;
            }
        }
        Ok(ZombieOutfitVisual {
            rgba: body.pixels,
            size: body.size,
            equipment,
            omitted,
        })
    }

    /// ModelInstanceTextureCreator.init/render: retained clean API used by
    /// callers without an attached HumanVisual.
    pub fn load(
        &mut self,
        female: bool,
        skin_name: &str,
        items: &[ItemVisual],
        skinning: &SkinningData,
    ) -> Result<ZombieOutfitVisual, String> {
        self.compose(female, skin_name, items, skinning, None)
    }

    /// Native character visual entry point. The ordinary clothing compositor
    /// still owns BodyLocationGroup masking. These extra body visuals are
    /// original damage skin overlays, not another worn item hiding clothing.
    /// Unsupported overlay features stay explicit rather than inventing a
    /// replacement visual or consuming extra gameplay RNG.
    pub fn load_with_human(
        &mut self,
        female: bool,
        human: &HumanVisual,
        items: &[ItemVisual],
        skinning: &SkinningData,
    ) -> Result<ZombieOutfitVisual, String> {
        let skin_name = human
            .skin_texture_name
            .as_deref()
            .ok_or("native human skin texture unavailable")?;
        self.compose(female, skin_name, items, skinning, Some(human))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optimized_blend_and_stain_match_reference_bytes() {
        fn texture(size: (u32, u32), salt: usize) -> Rgba {
            let pixels = (0..(size.0 * size.1 * 4) as usize)
                .map(|i| {
                    if i % 13 == 0 {
                        0
                    } else {
                        ((i * 73 + salt * 37) % 256) as u8
                    }
                })
                .collect();
            Rgba { pixels, size }
        }
        fn mask_reference(m: &Rgba, x: u32, y: u32, size: (u32, u32)) -> f32 {
            let sx =
                ((u64::from(x) * 2 + 1) * u64::from(m.size.0) / (2 * u64::from(size.0))) as usize;
            let sy =
                ((u64::from(y) * 2 + 1) * u64::from(m.size.1) / (2 * u64::from(size.1))) as usize;
            f32::from(m.pixels[(sy * m.size.0 as usize + sx) * 4 + 3]) / 255.
        }
        let size = (17, 11);
        for src_size in [size, (8, 19)] {
            for mask_size in [size, (7, 5)] {
                let source = texture(src_size, 2);
                let mask = texture(mask_size, 3);
                for mask in [None, Some(&mask)] {
                    let mut reference = texture(size, 1);
                    let mut optimized = reference.clone();
                    for y in 0..size.1 {
                        for x in 0..size.0 {
                            let ma = mask.map_or(1., |m| mask_reference(m, x, y, size));
                            if ma <= 0. {
                                continue;
                            }
                            let p = source.sample(x, y, size);
                            let a = p[3] * ma;
                            if a <= 0. {
                                continue;
                            }
                            let i = (y as usize * size.0 as usize + x as usize) * 4;
                            for n in 0..3 {
                                reference.pixels[i + n] = byte(
                                    p[n] * a + f32::from(reference.pixels[i + n]) / 255. * (1. - a),
                                );
                            }
                            reference.pixels[i + 3] =
                                byte(a + f32::from(reference.pixels[i + 3]) / 255. * (1. - a));
                        }
                    }
                    blend(&mut optimized, &source, mask);
                    assert_eq!(optimized.pixels, reference.pixels);
                }
                for intensity in [0.01, 0.2, 0.6, 1.] {
                    for blood in [false, true] {
                        let mut reference = texture(size, 1);
                        let mut optimized = reference.clone();
                        for y in 0..size.1 {
                            for x in 0..size.0 {
                                let diffuse = source.sample(x, y, size);
                                let m = mask_reference(&mask, x, y, size);
                                let a = 1. - (1. - diffuse[3]).powi(3);
                                let ma = 1. - (1. - m).powi(3);
                                let fa = (a * ma - (1. - intensity)).clamp(0., 1.) / intensity;
                                if fa <= 0. {
                                    continue;
                                }
                                let i = (y as usize * size.0 as usize + x as usize) * 4;
                                let dst_a = f32::from(reference.pixels[i + 3]) / 255.;
                                for n in 0..3 {
                                    let src = if blood && n == 0 { 0.5 } else { diffuse[n] };
                                    let old = f32::from(reference.pixels[i + n]) / 255.;
                                    reference.pixels[i + n] =
                                        byte(src * fa * old + old * (1. - fa));
                                }
                                reference.pixels[i + 3] = byte(fa * dst_a + dst_a * (1. - fa));
                            }
                        }
                        stain(&mut optimized, &source, &mask, intensity, blood);
                        assert_eq!(optimized.pixels, reference.pixels);
                    }
                }
            }
        }
    }

    #[test]
    fn body_mask_subdivisions_and_texture_compositing() {
        let mut mask = BodyMask::all();
        mask.hide(1);
        mask.hide(2);
        assert!(!mask.0[12] && !mask.0[13] && !mask.0[14] && !mask.0[15]);
        assert!(mask.0[0] && mask.0[7] && mask.0[9]);
        let src = Rgba {
            pixels: vec![200, 100, 50, 255, 200, 100, 50, 255],
            size: (2, 1),
        };
        let mask = Rgba {
            pixels: vec![0, 0, 0, 255, 0, 0, 0, 0],
            size: (2, 1),
        };
        let mut dst = Rgba::clear((2, 1));
        blend(&mut dst, &src, Some(&mask));
        assert_eq!(dst.pixels, [200, 100, 50, 255, 0, 0, 0, 0]);
        colorize(&mut dst, [128, 255, 255], 0.5);
        assert_eq!(dst.pixels, [100, 100, 50, 255, 0, 0, 0, 0]);
        let mut red = Rgba {
            pixels: vec![255, 0, 0, 255],
            size: (1, 1),
        };
        colorize(&mut red, [255; 3], 1.0 / 3.0);
        assert_eq!(red.pixels, [0, 255, 0, 255]);
        let mut decal_canvas = Rgba::clear((256, 256));
        blend_decal(&mut decal_canvas, &red, [20, 30, 10, 8]);
        let at =
            |x: usize, y: usize| &decal_canvas.pixels[(y * 256 + x) * 4..(y * 256 + x) * 4 + 4];
        assert_eq!(at(20, 30), [0, 255, 0, 255]);
        assert_eq!(at(29, 37), [0, 255, 0, 255]);
        assert_eq!(at(30, 37), [0, 0, 0, 0]);
    }
    #[test]
    fn original_shader_overlay_alpha_and_rgb_blend_factors() {
        let overlay = Rgba {
            pixels: vec![204, 102, 51, 255, 204, 102, 51, 255],
            size: (2, 1),
        };
        let mask = Rgba {
            pixels: vec![0, 0, 0, 255, 0, 0, 0, 0],
            size: (2, 1),
        };
        let original = [200, 100, 50, 255, 200, 100, 50, 255];
        let mut blood = Rgba {
            pixels: original.into(),
            size: (2, 1),
        };
        stain(&mut blood, &overlay, &mask, 1.0, true);
        // GL_DST_COLOR times premultiplied overlay, with bloodDark=0.5.
        assert_eq!(blood.pixels, [100, 40, 10, 255, 200, 100, 50, 255]);
        let mut dirt = Rgba {
            pixels: original.into(),
            size: (2, 1),
        };
        stain(&mut dirt, &overlay, &mask, 1.0, false);
        assert_eq!(dirt.pixels, [160, 40, 10, 255, 200, 100, 50, 255]);
        let mut zero = Rgba {
            pixels: original.into(),
            size: (2, 1),
        };
        stain(&mut zero, &overlay, &mask, 0.0, true);
        assert_eq!(zero.pixels, original);
    }

    #[test]
    fn authored_hole_cutoff_and_restoration_from_body() {
        let mask = Rgba {
            pixels: vec![0, 0, 0, 0, 0, 0, 0, 64, 0, 0, 0, 255],
            size: (3, 1),
        };
        let mut cloth = Rgba {
            pixels: [40, 80, 120, 255].repeat(3),
            size: (3, 1),
        };
        add_hole(&mut cloth, &mask);
        assert_eq!(
            [cloth.pixels[3], cloth.pixels[7], cloth.pixels[11]],
            [255, 218, 0]
        );
        let skin = Rgba {
            pixels: [210, 175, 140, 255].repeat(3),
            size: (3, 1),
        };
        restore_hole(&mut cloth, &skin, &mask);
        assert_eq!(&cloth.pixels[8..12], [210, 175, 140, 255]);
    }

    #[test]
    fn original_body_hole_mask_keeps_blood_part_visibility() {
        let mut coverage = BodyMask::all();
        coverage.hide(7);
        assert!(damage_part_visible(coverage, 11)); // pelvis still shows thigh
        coverage.hide(14);
        assert!(!damage_part_visible(coverage, 11));
        let garment = ClothingItem::default();
        let mut holes = [false; 18];
        let mut bytes = [0; 18];
        bytes[11] = -1;
        let item = ItemVisual {
            holes: Some(bytes),
            ..Default::default()
        };
        update_body_holes(&mut holes, BodyMask::all(), &garment, &item);
        assert!(holes[11]);
    }

    #[test]
    fn body_damage_is_covered_by_opaque_shirt() {
        // ModelInstanceTextureCreator renders body visuals before wearing
        // the opaque shirt, so the red wound cannot tint the shirt pixels.
        let mut skin = Rgba {
            pixels: vec![180, 140, 100, 255],
            size: (1, 1),
        };
        let wound = Rgba {
            pixels: vec![200, 0, 0, 255],
            size: (1, 1),
        };
        let shirt = Rgba {
            pixels: vec![30, 80, 150, 255],
            size: (1, 1),
        };
        blend(&mut skin, &wound, None);
        assert_eq!(skin.pixels, [200, 0, 0, 255]);
        let mut result = Rgba::clear((1, 1));
        blend(&mut result, &skin, None);
        blend(&mut result, &shirt, None);
        assert_eq!(result.pixels, [30, 80, 150, 255]);
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn original_blood_and_hole_masks_are_present() {
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        for name in DAMAGE_MASKS {
            for folder in ["BloodTextures", "HoleTextures"] {
                let path =
                    asset_path(&root, &format!("media/textures/{folder}/{name}.png")).unwrap();
                let (rgba, w, h) =
                    zomboid_content::atlas::decode_png(&std::fs::read(path).unwrap()).unwrap();
                assert_eq!((w, h), (256, 256));
                assert_eq!(rgba.len(), (w * h * 4) as usize);
            }
        }
    }
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn original_zombie_outfit_uv_and_trousers() {
        use zomboid_engine::zombie::{
            core::skinnedmodel::animation::animation_clips::AnimationClips,
            zomboid_file_system::ZomboidFileSystem,
        };
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let fs = ZomboidFileSystem::init(&root).unwrap();
        let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human").unwrap();
        let source = clips.skinning_data().unwrap();
        let mut loader = ZombieOutfitVisualLoader::new(&root).unwrap();
        let item = |name: &str| ItemVisual {
            clothing_item_name: name.into(),
            base_texture: 0,
            texture_choice: 0,
            tint: Some([128, 192, 255]),
            hue: 0.0,
            ..Default::default()
        };
        let items = [
            item("Tshirt_DefaultTEXTURE_TINT"),
            item("Shoes_Random"),
            item("Trousers_Denim"),
        ];
        for (female, skin) in [(false, "M_ZedBody01_level1"), (true, "F_ZedBody01_level1")] {
            let (naked, _, _) = load_body_texture(&root, skin).unwrap();
            let rendered = loader.load(female, skin, &items, source).unwrap();
            assert!(rendered.omitted.is_empty(), "{:?}", rendered.omitted);
            assert_eq!(rendered.equipment.len(), 1);
            assert_eq!(rendered.size, (256, 256));
            assert_ne!(rendered.rgba, naked);
            // Pants hide the original leg/body UV, their mesh supplies the
            // visible surface. T-shirt/shoes remain actual opaque UV layers.
            assert!(rendered
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(naked.as_chunks::<4>().0.iter())
                .any(|(a, b)| a[3] == 0 && b[3] == 255));
            assert!(rendered
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(naked.as_chunks::<4>().0.iter())
                .any(|(a, b)| a[3] == 255 && b[3] == 255 && a[..3] != b[..3]));
            // Actual authored TShirtRJ print changes the clothing texture
            // without altering the selected trousers mesh.
            let mut printed = items.clone();
            printed[0].decal = Some("TShirtRJ".into());
            let printed = loader.load(female, skin, &printed, source).unwrap();
            assert!(printed.omitted.is_empty());
            assert_eq!(printed.equipment.len(), 1);
            assert_ne!(printed.rgba, rendered.rgba);
        }
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 body, clothing and animation assets (PZ_ROOT)"]
    fn original_body_damage_texture_respects_clothing_visibility() -> Result<(), String> {
        use zomboid_engine::zombie::{
            core::skinnedmodel::animation::animation_clips::AnimationClips,
            zomboid_file_system::ZomboidFileSystem,
        };
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let fs = ZomboidFileSystem::init(&root)?;
        let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human")?;
        let skinning = clips
            .skinning_data()
            .ok_or("missing original Human skeleton")?;
        let mut loader = ZombieOutfitVisualLoader::new(&root)?;
        let mut human = HumanVisual {
            skin_texture_name: Some("M_ZedBody01_level1".into()),
            ..Default::default()
        };
        let naked = loader.load_with_human(false, &human, &[], skinning)?;
        human.body_visuals.push(ItemVisual {
            full_type: "Base.ZedDmg_CHEST_Slash".into(),
            clothing_item_name: "ZedDmg_CHEST_Slash".into(),
            base_texture: 0,
            ..Default::default()
        });
        let damaged = loader.load_with_human(false, &human, &[], skinning)?;
        let difference = |a: &[u8], b: &[u8]| {
            a.as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0.iter())
                .filter(|(p, q)| p != q)
                .count()
        };
        let bare_difference = difference(&naked.rgba, &damaged.rgba);
        if bare_difference == 0 {
            return Err("original body-damage UV did not change exposed skin".into());
        }
        let tshirt = ItemVisual {
            full_type: "Base.Tshirt_DefaultTEXTURE_TINT".into(),
            clothing_item_name: "Tshirt_DefaultTEXTURE_TINT".into(),
            base_texture: 0,
            texture_choice: 0,
            tint: Some([128, 192, 255]),
            hue: 0.0,
            ..Default::default()
        };
        human.body_visuals.clear();
        let covered =
            loader.load_with_human(false, &human, std::slice::from_ref(&tshirt), skinning)?;
        human.body_visuals.push(ItemVisual {
            full_type: "Base.ZedDmg_CHEST_Slash".into(),
            clothing_item_name: "ZedDmg_CHEST_Slash".into(),
            base_texture: 0,
            ..Default::default()
        });
        let covered_damaged = loader.load_with_human(false, &human, &[tshirt], skinning)?;
        let covered_difference = difference(&covered.rgba, &covered_damaged.rgba);
        // a body visual whose asset has its own colour (Skirt_Long: base texture, random tint) composes with it
        let mut skirt = |tint: [i32; 3]| {
            human.body_visuals = vec![ItemVisual {
                full_type: "Base.Skirt_Long".into(),
                clothing_item_name: "Skirt_Long".into(),
                base_texture: 0,
                tint: Some(tint),
                ..Default::default()
            }];
            loader.load_with_human(true, &human, &[], skinning)
        };
        let (white, red) = (skirt([255; 3])?, skirt([255, 0, 0])?);
        if !white.omitted.is_empty() || difference(&white.rgba, &red.rgba) == 0 {
            return Err(format!("tinted body visual: {:?}", white.omitted));
        }
        if covered_difference >= bare_difference {
            return Err(format!("original opaque shirt did not cover skin wound: naked {bare_difference}, clothed {covered_difference}"));
        }
        Ok(())
    }
}
