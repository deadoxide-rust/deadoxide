//! zombie.core.skinnedmodel.visual.ItemVisual: how a worn item looks (tint, texture choice, blood, holes, patches).
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};

/// zombie.characterTextures.BloodBodyPartType.MAX.index(): the length of the per-body-part arrays.
pub const BLOOD_BODY_PART_COUNT: usize = 18;

/// zombie.core.skinnedmodel.visual.ItemVisual, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemVisual {
    pub full_type: String,
    pub alternate_model_name: String,
    pub clothing_item_name: String,
    /// `new ImmutableColor(r, g, b)` from three unsigned bytes.
    pub tint: Option<[i32; 3]>,
    pub base_texture: i32,
    pub texture_choice: i32,
    pub hue: f32,
    pub decal: Option<String>,
    pub blood: Option<[i8; BLOOD_BODY_PART_COUNT]>,
    pub dirt: Option<[i8; BLOOD_BODY_PART_COUNT]>,
    pub holes: Option<[i8; BLOOD_BODY_PART_COUNT]>,
    pub basic_patches: Option<[i8; BLOOD_BODY_PART_COUNT]>,
    pub denim_patches: Option<[i8; BLOOD_BODY_PART_COUNT]>,
    pub leather_patches: Option<[i8; BLOOD_BODY_PART_COUNT]>,
}

impl Default for ItemVisual {
    /// The field initialisers of zombie.core.skinnedmodel.visual.ItemVisual.
    fn default() -> Self {
        ItemVisual {
            full_type: String::new(),
            alternate_model_name: String::new(),
            clothing_item_name: String::new(),
            tint: None,
            base_texture: -1,
            texture_choice: -1,
            hue: f32::INFINITY,
            decal: None,
            blood: None,
            dirt: None,
            holes: None,
            basic_patches: None,
            denim_patches: None,
            leather_patches: None,
        }
    }
}

/// `int count = input.get(); if (count > 0 && arr == null) arr = new byte[MAX]; for (...) if (i < arr.length) arr[i] = b`
pub(crate) fn load_part_bytes(
    b: &mut ByteBuffer,
    arr: &mut Option<[i8; BLOOD_BODY_PART_COUNT]>,
) -> Result<(), String> {
    let count = i32::from(b.get()?);
    if count > 0 && arr.is_none() {
        *arr = Some([0; BLOOD_BODY_PART_COUNT]);
    }
    for i in 0..count.max(0) as usize {
        let amount = b.get()?;
        if let Some(a) = arr.as_mut() {
            if i < a.len() {
                a[i] = amount;
            }
        }
    }
    Ok(())
}

/// Three unsigned bytes, as `new ImmutableColor(r, g, b)` reads them.
pub(crate) fn load_color(b: &mut ByteBuffer) -> Result<[i32; 3], String> {
    Ok([
        i32::from(b.get()?) & 255,
        i32::from(b.get()?) & 255,
        i32::from(b.get()?) & 255,
    ])
}

impl ItemVisual {
    /// zombie.core.skinnedmodel.visual.ItemVisual.save, v249.
    pub fn save(&self, w: &mut ByteBufferWriter) -> Result<(), String> {
        let mut flags = 0i8;
        if self.tint.is_some() {
            flags |= 1;
        }
        if self.base_texture != -1 {
            flags |= 2;
        }
        if self.texture_choice != -1 {
            flags |= 4;
        }
        if self.hue != f32::INFINITY {
            flags |= 8;
        }
        let decal = self.decal.as_deref().filter(|s| !s.trim().is_empty());
        if decal.is_some() {
            flags |= 16;
        }
        w.put(flags);
        write_string(w, Some(&self.full_type));
        write_string(w, Some(&self.alternate_model_name));
        write_string(w, Some(&self.clothing_item_name));
        if let Some(t) = self.tint {
            for v in t {
                w.put(u8::try_from(v).map_err(|_| "invalid visual tint")? as i8);
            }
        }
        if flags & 2 != 0 {
            w.put(i8::try_from(self.base_texture).map_err(|_| "visual texture index overflow")?);
        }
        if flags & 4 != 0 {
            w.put(i8::try_from(self.texture_choice).map_err(|_| "visual choice index overflow")?);
        }
        if flags & 8 != 0 {
            if !self.hue.is_finite() {
                return Err("invalid visual hue".into());
            }
            w.put_float(self.hue);
        }
        if let Some(d) = decal {
            write_string(w, Some(d));
        }
        for arr in [
            &self.blood,
            &self.dirt,
            &self.holes,
            &self.basic_patches,
            &self.denim_patches,
            &self.leather_patches,
        ] {
            if let Some(a) = arr {
                w.put(a.len() as i8);
                for &v in a {
                    w.put(v);
                }
            } else {
                w.put(0);
            }
        }
        Ok(())
    }

    /// zombie.core.skinnedmodel.visual.ItemVisual.load
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut v = ItemVisual::default();
        let flags1 = i32::from(b.get()?) & 255;
        v.full_type = read_string(b)?;
        v.alternate_model_name = read_string(b)?;
        v.clothing_item_name = read_string(b)?;
        if flags1 & 1 != 0 {
            v.tint = Some(load_color(b)?);
        }
        if flags1 & 2 != 0 {
            v.base_texture = i32::from(b.get()?);
        }
        if flags1 & 4 != 0 {
            v.texture_choice = i32::from(b.get()?);
        }
        if flags1 & 8 != 0 {
            v.hue = b.get_float()?;
        }
        if flags1 & 16 != 0 {
            v.decal = Some(read_string(b)?);
        }
        load_part_bytes(b, &mut v.blood)?;
        load_part_bytes(b, &mut v.dirt)?;
        load_part_bytes(b, &mut v.holes)?;
        load_part_bytes(b, &mut v.basic_patches)?;
        load_part_bytes(b, &mut v.denim_patches)?;
        load_part_bytes(b, &mut v.leather_patches)?;
        Ok(v)
    }
}
