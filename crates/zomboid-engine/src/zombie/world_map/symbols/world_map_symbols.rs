//! zombie.worldMap.symbols.WorldMapSymbols: the symbols (notes and stamps) a player draws on a map item, and how a
//! save stores them. The layout, collision, visibility and drawing of each are in the other files of this folder.
//! NOT PORTED (the multiplayer branches): a symbol's WorldMapSymbolNetworkInfo (no symbol is ever shared here, so
//! `isShared` is false and every send is the no-op the original does outside a client).
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::textures::texture::TextureRef;

/// The `symbols` field of one MapItem: shared with the map views that show it.
pub type SymbolsRef = Rc<RefCell<WorldMapSymbols>>;

/// The symbols as WorldMapSymbols.save writes them: what an item holds, since items cross threads and textures do not
#[derive(Clone, Debug, PartialEq)]
pub struct SavedSymbols(Vec<u8>);

impl Default for SavedSymbols {
    fn default() -> Self {
        SavedSymbols::of(&WorldMapSymbols::default())
    }
}

impl SavedSymbols {
    pub fn of(symbols: &WorldMapSymbols) -> Self {
        let mut w = ByteBufferWriter::new();
        symbols.save(&mut w);
        SavedSymbols(w.bytes().to_vec())
    }
    pub fn symbols(&self) -> Result<WorldMapSymbols, String> {
        WorldMapSymbols::load(&mut ByteBuffer::wrap(&self.0))
    }
    /// zombie.worldMap.symbols.WorldMapSymbols.save
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_bytes(&self.0);
    }
    /// zombie.worldMap.symbols.WorldMapSymbols.load
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        WorldMapSymbols::load(b).map(|s| SavedSymbols::of(&s))
    }
}

/// The object identity the original's HashMaps and API wrappers use. Not part of a symbol's value.
#[derive(Clone, Copy, Debug)]
pub struct SymbolId(pub u64);

impl PartialEq for SymbolId {
    fn eq(&self, _: &SymbolId) -> bool {
        true
    }
}

impl SymbolId {
    fn next() -> SymbolId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        SymbolId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What `MapSymbolDefinitions.getSymbolById` and `Texture.getSharedTexture` give for a symbol id: the error texture
/// and 18x18 where the original falls back to them.
#[derive(Clone, Debug, Default)]
pub struct SymbolTexture {
    pub texture: Option<TextureRef>,
    pub width: f32,
    pub height: f32,
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapBaseSymbol {
    pub id: SymbolId,
    /// `width` and `height`, unscaled: set by the layout (text) or `checkTexture` (texture)
    pub width: f32,
    pub height: f32,
    pub visible: bool,
    pub user_defined: bool,
    pub x: f32,
    pub y: f32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub scale: f32,
    /// `setRotation`: wrapped into [0, 360).
    pub rotation: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
    pub collide: bool,
    pub match_perspective: bool,
    pub apply_zoom: bool,
    /// `None` keeps the field initialiser.
    pub min_zoom: Option<f32>,
    pub max_zoom: Option<f32>,
}

/// zombie.worldMap.symbols.WorldMapSymbols.WorldMapSymbolType: the text and texture symbol classes.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldMapSymbol {
    /// zombie.worldMap.symbols.WorldMapTextSymbol
    Text {
        base: WorldMapBaseSymbol,
        text: String,
        translated: bool,
        /// `None` before symbols version 2 (the field initialiser stays).
        layer_id: Option<String>,
    },
    /// zombie.worldMap.symbols.WorldMapTextureSymbol
    Texture {
        base: WorldMapBaseSymbol,
        symbol_id: String,
        texture: Option<TextureRef>,
    },
}

impl Default for WorldMapBaseSymbol {
    /// zombie.worldMap.symbols.WorldMapBaseSymbol.<init>: the field initialisers.
    fn default() -> Self {
        WorldMapBaseSymbol {
            id: SymbolId::next(),
            width: 0.0,
            height: 0.0,
            visible: true,
            user_defined: true,
            x: 0.0,
            y: 0.0,
            anchor_x: 0.0,
            anchor_y: 0.0,
            scale: 0.666,
            rotation: 0.0,
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
            collide: false,
            match_perspective: false,
            apply_zoom: true,
            min_zoom: None,
            max_zoom: None,
        }
    }
}

impl WorldMapSymbol {
    pub fn base(&self) -> &WorldMapBaseSymbol {
        match self {
            WorldMapSymbol::Text { base, .. } | WorldMapSymbol::Texture { base, .. } => base,
        }
    }

    pub fn base_mut(&mut self) -> &mut WorldMapBaseSymbol {
        match self {
            WorldMapSymbol::Text { base, .. } | WorldMapSymbol::Texture { base, .. } => base,
        }
    }

    pub fn id(&self) -> u64 {
        self.base().id.0
    }

    /// zombie.worldMap.symbols.WorldMapTextSymbol.getLayerID
    pub fn layer_id(&self) -> &str {
        match self {
            WorldMapSymbol::Text { layer_id, .. } => layer_id.as_deref().unwrap_or("text-note"),
            WorldMapSymbol::Texture { .. } => "text-note",
        }
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.hasCustomColor and WorldMapTextSymbol's (`a > 0`)
    pub fn has_custom_color(&self) -> bool {
        match self {
            WorldMapSymbol::Text { base, .. } => base.a > 0.0,
            WorldMapSymbol::Texture { .. } => true,
        }
    }

    /// zombie.worldMap.symbols.WorldMapTextureSymbol.checkTexture (nothing for a text symbol)
    pub fn check_texture(&mut self, resolve: &dyn Fn(&str) -> SymbolTexture) {
        let WorldMapSymbol::Texture {
            base,
            symbol_id,
            texture,
        } = self
        else {
            return;
        };
        if texture.is_none() {
            let t = resolve(symbol_id);
            base.width = t.width;
            base.height = t.height;
            *texture = t.texture;
        }
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.createCopy/initCopy: the copy keeps every field (here its identity
    /// too is replaced).
    pub fn create_copy(&self) -> WorldMapSymbol {
        let mut copy = self.clone();
        copy.base_mut().id = SymbolId::next();
        copy
    }
}

/// zombie.worldMap.symbols.WorldMapSymbols. Its listeners (the API objects' parallel lists) are not kept: the API
/// looks a symbol up by its id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldMapSymbols {
    pub symbols: Vec<WorldMapSymbol>,
    pub user_editing: bool,
    pub modification_count: i64,
}

/// zombie.worldMap.symbols.SymbolSaveData: the font names that text symbols refer to by index.
struct SymbolSaveData {
    symbols_version: i16,
    index_to_font_name: Vec<String>,
}

impl SymbolSaveData {
    /// zombie.worldMap.symbols.SymbolSaveData.load: an unsigned byte count, then the names.
    fn load(&mut self, b: &mut ByteBuffer) -> Result<(), String> {
        let num_fonts = i32::from(b.get()?) & 255;
        for _ in 0..num_fonts {
            self.index_to_font_name.push(read_string(b)?);
        }
        Ok(())
    }
}

impl WorldMapBaseSymbol {
    /// zombie.worldMap.symbols.WorldMapBaseSymbol.setAnchor
    pub fn set_anchor(&mut self, x: f32, y: f32) {
        self.anchor_x = pz_math::clamp(x, 0.0, 1.0);
        self.anchor_y = pz_math::clamp(y, 0.0, 1.0);
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.setRotation
    pub fn set_rotation(&mut self, degrees: f32) {
        self.rotation = pz_math::wrap(degrees, 0.0, 360.0);
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.getCosA and getSinA (what setRotation computes)
    pub fn cos_sin(&self) -> (f64, f64) {
        if self.rotation > 0.0 && self.rotation < 360.0 {
            let radians = f64::from(self.rotation * (std::f64::consts::PI / 180.0) as f32);
            (radians.cos(), radians.sin())
        } else {
            (1.0, 0.0)
        }
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.setRGBA
    pub fn set_rgba(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.r = pz_math::clamp_01(r);
        self.g = pz_math::clamp_01(g);
        self.b = pz_math::clamp_01(b);
        self.a = pz_math::clamp_01(a);
    }

    pub fn min_zoom(&self) -> f32 {
        self.min_zoom.unwrap_or(0.0)
    }

    pub fn max_zoom(&self) -> f32 {
        self.max_zoom.unwrap_or(24.0)
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.load
    fn load(b: &mut ByteBuffer, save_data: &SymbolSaveData) -> Result<Self, String> {
        let x = b.get_float()?;
        let y = b.get_float()?;
        let anchor_x = b.get_float()?;
        let anchor_y = b.get_float()?;
        let scale = b.get_float()?;
        let rotation = if save_data.symbols_version >= 2 {
            pz_math::wrap(b.get_float()?, 0.0, 360.0)
        } else {
            0.0
        };
        let unit = |v: i8| (i32::from(v) & 255) as f32 / 255.0;
        let r = unit(b.get()?);
        let g = unit(b.get()?);
        let bl = unit(b.get()?);
        let a = unit(b.get()?);
        let collide = b.get()? != 0;
        let mut s = WorldMapBaseSymbol {
            x,
            y,
            anchor_x,
            anchor_y,
            scale,
            rotation,
            r,
            g,
            b: bl,
            a,
            collide,
            match_perspective: false,
            // field initialiser
            apply_zoom: true,
            min_zoom: None,
            max_zoom: None,
            ..WorldMapBaseSymbol::default()
        };
        if save_data.symbols_version >= 2 {
            let flags = i32::from(b.get()?) & 255;
            s.match_perspective = flags & 1 != 0;
            s.apply_zoom = flags & 2 != 0;
            if flags & 4 != 0 {
                s.min_zoom = Some(pz_math::clamp(b.get_float()?, 0.0, 24.0));
            }
            if flags & 8 != 0 {
                s.max_zoom = Some(pz_math::clamp(b.get_float()?, 0.0, 24.0));
            }
        }
        Ok(s)
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.save
    fn save(&self, w: &mut ByteBufferWriter) {
        w.put_float(self.x);
        w.put_float(self.y);
        w.put_float(self.anchor_x);
        w.put_float(self.anchor_y);
        w.put_float(self.scale);
        w.put_float(self.rotation);
        w.put((self.r * 255.0f32) as i32 as i8);
        w.put((self.g * 255.0f32) as i32 as i8);
        w.put((self.b * 255.0f32) as i32 as i8);
        w.put((self.a * 255.0f32) as i32 as i8);
        w.put(i8::from(self.collide));
        let min_zoom = self.min_zoom.unwrap_or(0.0f32);
        let max_zoom = self.max_zoom.unwrap_or(24.0f32);
        let mut flags: i8 = 0;
        if self.match_perspective {
            flags |= 1;
        }
        if self.apply_zoom {
            flags |= 2;
        }
        if min_zoom != 0.0f32 {
            flags |= 4;
        }
        if max_zoom != 24.0f32 {
            flags |= 8;
        }
        w.put(flags);
        if min_zoom != 0.0f32 {
            w.put_float(min_zoom);
        }
        if max_zoom != 24.0f32 {
            w.put_float(max_zoom);
        }
    }
}

/// zombie.worldMap.symbols.WorldMapSymbols.addText and addTexture's common arguments
#[derive(Clone, Copy, Debug)]
pub struct NewSymbol {
    pub x: f32,
    pub y: f32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub scale: f32,
    pub rgba: [f32; 4],
}

impl NewSymbol {
    /// The short overloads: anchor (0, 0), scale 0.666
    pub fn at(x: f32, y: f32, rgba: [f32; 4]) -> NewSymbol {
        NewSymbol {
            x,
            y,
            anchor_x: 0.0,
            anchor_y: 0.0,
            scale: 0.666,
            rgba,
        }
    }

    fn base(self) -> WorldMapBaseSymbol {
        let mut base = WorldMapBaseSymbol {
            x: self.x,
            y: self.y,
            scale: self.scale,
            r: self.rgba[0],
            g: self.rgba[1],
            b: self.rgba[2],
            a: self.rgba[3],
            ..WorldMapBaseSymbol::default()
        };
        base.set_anchor(self.anchor_x, self.anchor_y);
        base
    }
}

/// zombie.worldMap.symbols.WorldMapSymbols.getDefaultTextLayerID
pub const DEFAULT_TEXT_LAYER_ID: &str = "text-note";

impl WorldMapSymbols {
    /// zombie.worldMap.symbols.WorldMapSymbols.addText: the new symbol's index
    pub fn add_text(
        &mut self,
        text: &str,
        translated: bool,
        layer_id: Option<&str>,
        at: NewSymbol,
    ) -> usize {
        let layer_id = layer_id
            .filter(|l| !crate::zombie::util::string_utils::is_null_or_whitespace(Some(l)))
            .unwrap_or(DEFAULT_TEXT_LAYER_ID);
        self.add_symbol(WorldMapSymbol::Text {
            base: at.base(),
            text: text.to_string(),
            translated,
            layer_id: Some(layer_id.to_string()),
        })
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.addTexture
    pub fn add_texture(&mut self, symbol_id: &str, at: NewSymbol, t: SymbolTexture) -> usize {
        let mut base = at.base();
        base.width = t.width;
        base.height = t.height;
        self.add_symbol(WorldMapSymbol::Texture {
            base,
            symbol_id: symbol_id.to_string(),
            texture: t.texture,
        })
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.addSymbol
    pub fn add_symbol(&mut self, symbol: WorldMapSymbol) -> usize {
        self.modification_count += 1;
        self.symbols.push(symbol);
        self.symbols.len() - 1
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.indexOf
    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.symbols.iter().position(|s| s.id() == id)
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.removeSymbolByIndex: false where `ArrayList.get` throws (the count
    /// has already grown)
    pub fn remove_symbol_by_index(&mut self, index: i32) -> bool {
        self.modification_count += 1;
        match usize::try_from(index) {
            Ok(i) if i < self.symbols.len() => {
                self.symbols.remove(i);
                true
            }
            _ => false,
        }
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.clear
    pub fn clear(&mut self) {
        self.modification_count += 1;
        self.symbols.clear();
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.clearDefaultAnnotations
    pub fn clear_default_annotations(&mut self) {
        for i in (0..self.symbols.len()).rev() {
            if !self.symbols[i].base().user_defined {
                self.remove_symbol_by_index(i as i32);
            }
        }
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.clearUserAnnotations
    pub fn clear_user_annotations(&mut self) {
        for i in (0..self.symbols.len()).rev() {
            if self.symbols[i].base().user_defined {
                self.remove_symbol_by_index(i as i32);
            }
        }
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.invalidateLayout
    pub fn invalidate_layout(&mut self) {
        self.modification_count += 1;
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.load into a new list (a map item's own symbols).
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut out = WorldMapSymbols::default();
        out.load_into(b)?;
        Ok(out)
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.save (version 2 + `SymbolSaveData.save` font table).
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_short(2);
        let mut unique_fonts: Vec<&str> = Vec::new();
        for sym in &self.symbols {
            if let WorldMapSymbol::Text { layer_id, .. } = sym {
                let id = layer_id.as_deref().unwrap_or("text-note");
                if !unique_fonts.contains(&id) {
                    unique_fonts.push(id);
                }
            }
        }
        let ordered_indices = crate::java::hash_map_order(&unique_fonts);
        let ordered_fonts: Vec<&str> = ordered_indices.iter().map(|&i| unique_fonts[i]).collect();
        w.put(ordered_fonts.len() as i8);
        for &font in &ordered_fonts {
            write_string(w, Some(font));
        }
        // only the user's own (a shared symbol has network info: none here)
        let count = self
            .symbols
            .iter()
            .filter(|s| s.base().user_defined)
            .count();
        w.put_int(count as i32);
        for sym in self.symbols.iter().filter(|s| s.base().user_defined) {
            match sym {
                WorldMapSymbol::Text {
                    base,
                    text,
                    translated,
                    layer_id,
                } => {
                    w.put(0);
                    base.save(w);
                    write_string(w, Some(text.as_str()));
                    w.put(i8::from(*translated));
                    let lid = layer_id.as_deref().unwrap_or("text-note");
                    let idx = ordered_fonts.iter().position(|&f| f == lid).unwrap_or(0);
                    w.put(idx as i8);
                }
                WorldMapSymbol::Texture {
                    base, symbol_id, ..
                } => {
                    w.put(1);
                    base.save(w);
                    write_string(w, Some(symbol_id.as_str()));
                }
            }
        }
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.load: a version (1 or 2), the font table (version 2), then the
    /// symbols, each a type byte (0 text, 1 texture) and its fields. The symbols are appended to the ones the list
    /// has, one at a time: a failure part-way keeps the symbols read before it (the original adds a symbol only
    /// after its own `load` returned).
    pub fn load_into(&mut self, b: &mut ByteBuffer) -> Result<(), String> {
        let symbols_version = b.get_short()?;
        if !(1..=2).contains(&symbols_version) {
            return Err(format!(
                "java.io.IOException: unknown map symbols version {symbols_version}"
            ));
        }
        let mut save_data = SymbolSaveData {
            symbols_version,
            index_to_font_name: Vec::new(),
        };
        if symbols_version >= 2 {
            save_data.load(b)?;
        }
        let symbol_count = b.get_int()?;
        for _ in 0..symbol_count.max(0) {
            let symbol_type = b.get()?;
            let symbol = match symbol_type {
                // WorldMapTextSymbol.load
                0 => {
                    let base = WorldMapBaseSymbol::load(b, &save_data)?;
                    let text = read_string(b)?;
                    let translated = b.get()? != 0;
                    let layer_id = if symbols_version >= 2 {
                        let font_index = (i32::from(b.get()?) & 255) as usize;
                        Some(
                            save_data
                                .index_to_font_name
                                .get(font_index)
                                .cloned()
                                .unwrap_or_else(|| "text-note".to_string()),
                        )
                    } else {
                        None
                    };
                    WorldMapSymbol::Text {
                        base,
                        text,
                        translated,
                        layer_id,
                    }
                }
                // WorldMapTextureSymbol.load
                1 => {
                    let base = WorldMapBaseSymbol::load(b, &save_data)?;
                    WorldMapSymbol::Texture {
                        base,
                        symbol_id: read_string(b)?,
                        texture: None,
                    }
                }
                t => return Err(format!("java.io.IOException: unknown map symbol type {t}")),
            };
            self.symbols.push(symbol);
        }
        Ok(())
    }

    /// zombie.inventory.types.MapItem.LoadWorldMap over the bytes of `map_symbols.bin` (`None` is a missing file):
    /// the "WMSY" magic, the world version, then `load` into the world map's symbols. The original logs a failure
    /// and keeps what was loaded; this returns the error.
    pub fn load_world_map(&mut self, data: Option<&[u8]>) -> Result<(), String> {
        let Some(data) = data else {
            return Ok(());
        };
        // read into SliceY.SliceBuffer, limited to the file's length
        let mut b = ByteBuffer::wrap_slice_buffer(data);
        if b.get_bytes(4)? != b"WMSY" {
            return Err("java.io.IOException: does not appear to be map_symbols.bin".to_string());
        }
        let _world_version = b.get_int()?;
        self.load_into(&mut b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_users_symbols_are_saved_and_a_save_loads_back_the_same() {
        let mut s = WorldMapSymbols::default();
        s.add_text("a note", true, None, NewSymbol::at(10.0, 20.0, [1.0; 4]));
        let i = s.add_text(
            "annotation",
            true,
            Some("text-note"),
            NewSymbol::at(0.0, 0.0, [1.0; 4]),
        );
        s.symbols[i].base_mut().user_defined = false;
        let mut w = ByteBufferWriter::new();
        s.save(&mut w);
        let loaded = WorldMapSymbols::load(&mut ByteBuffer::wrap_slice_buffer(w.bytes())).unwrap();
        assert_eq!(loaded.symbols, s.symbols[..1].to_vec());
        assert_eq!(s.modification_count, 2);
        s.clear_default_annotations();
        assert_eq!(s.symbols.len(), 1);
    }
}
