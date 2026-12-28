//! AngelCode BMFont text `.fnt` + `.png` atlas loader for original Project Zomboid fonts.
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

/// Metrics and atlas coordinates for a single BMFont glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BmGlyph {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub xoffset: i32,
    pub yoffset: i32,
    pub xadvance: i32,
}

/// Parsed AngelCode BMFont metadata + decoded RGBA8 atlas page.
#[derive(Clone, Debug)]
pub struct BmFont {
    pub name: String,
    pub line_height: u32,
    pub base: u32,
    pub scale_w: u32,
    pub scale_h: u32,
    pub page_file: String,
    pub glyphs: HashMap<u32, BmGlyph>,
    pub atlas_rgba: Vec<u8>,
    pub atlas_w: u32,
    pub atlas_h: u32,
}

/// Decode a PNG file on disk into straight RGBA8 pixels (`width * height * 4` bytes).
pub fn decode_png_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let file = File::open(path).with_context(|| format!("open PNG {}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("read PNG header {}", path.display()))?;
    let buf_len = reader.output_buffer_size();
    let mut buf = vec![0u8; buf_len];
    let info = reader
        .next_frame(&mut buf)
        .with_context(|| format!("decode PNG frame {}", path.display()))?;
    let bytes = &buf[..info.buffer_size()];
    let w = info.width;
    let h = info.height;

    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for chunk in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for chunk in bytes.as_chunks::<2>().0 {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => bail!(
            "unsupported expanded PNG color type {other:?} in {}",
            path.display()
        ),
    };

    Ok((w, h, rgba))
}

impl BmFont {
    /// Parse an AngelCode BMFont text `.fnt` file (without loading the PNG page yet).
    pub fn parse_fnt(text: &str) -> Result<Self> {
        let mut name = String::new();
        let mut line_height = 0u32;
        let mut base = 0u32;
        let mut scale_w = 0u32;
        let mut scale_h = 0u32;
        let mut page_file = String::new();
        let mut glyphs = HashMap::new();

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let (tag, rest) = match line.split_once(char::is_whitespace) {
                Some(pair) => pair,
                None => continue,
            };
            match tag {
                "info" => {
                    for (k, v) in parse_kv_pairs(rest) {
                        if k == "face" {
                            name = v.to_string();
                        }
                    }
                }
                "common" => {
                    for (k, v) in parse_kv_pairs(rest) {
                        match k {
                            "lineHeight" => line_height = v.parse().unwrap_or(line_height),
                            "base" => base = v.parse().unwrap_or(base),
                            "scaleW" => scale_w = v.parse().unwrap_or(scale_w),
                            "scaleH" => scale_h = v.parse().unwrap_or(scale_h),
                            _ => {}
                        }
                    }
                }
                "page" => {
                    let mut id: u32 = 0;
                    let mut file = None;
                    for (k, v) in parse_kv_pairs(rest) {
                        match k {
                            "id" => id = v.parse().unwrap_or(0),
                            "file" => file = Some(v.to_string()),
                            _ => {}
                        }
                    }
                    if id == 0 {
                        if let Some(f) = file {
                            page_file = f;
                        }
                    }
                }
                "char" => {
                    let mut id: Option<u32> = None;
                    let mut x = 0u32;
                    let mut y = 0u32;
                    let mut width = 0u32;
                    let mut height = 0u32;
                    let mut xoffset = 0i32;
                    let mut yoffset = 0i32;
                    let mut xadvance = 0i32;
                    let mut page = 0u32;
                    for (k, v) in parse_kv_pairs(rest) {
                        match k {
                            "id" => id = v.parse().ok(),
                            "x" => x = v.parse().unwrap_or(0),
                            "y" => y = v.parse().unwrap_or(0),
                            "width" => width = v.parse().unwrap_or(0),
                            "height" => height = v.parse().unwrap_or(0),
                            "xoffset" => xoffset = v.parse().unwrap_or(0),
                            "yoffset" => yoffset = v.parse().unwrap_or(0),
                            "xadvance" => xadvance = v.parse().unwrap_or(0),
                            "page" => page = v.parse().unwrap_or(0),
                            _ => {}
                        }
                    }
                    if page == 0 {
                        if let Some(gid) = id {
                            glyphs.insert(
                                gid,
                                BmGlyph {
                                    x,
                                    y,
                                    width,
                                    height,
                                    xoffset,
                                    yoffset,
                                    xadvance,
                                },
                            );
                        }
                    }
                }
                _ => {}
            }
        }

        if line_height == 0 {
            bail!("BMFont missing valid common lineHeight");
        }
        if page_file.is_empty() {
            bail!("BMFont missing page id=0 file");
        }
        if glyphs.is_empty() {
            bail!("BMFont contains no glyphs");
        }

        Ok(Self {
            name,
            line_height,
            base: if base == 0 { line_height } else { base },
            scale_w,
            scale_h,
            page_file,
            glyphs,
            atlas_rgba: Vec::new(),
            atlas_w: 0,
            atlas_h: 0,
        })
    }

    /// Load a `.fnt` file and its companion `.png` page from disk.
    pub fn load_from_fnt_path(fnt_path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(fnt_path)
            .with_context(|| format!("read BMFont {}", fnt_path.display()))?;
        let mut font = Self::parse_fnt(&text)
            .with_context(|| format!("parse BMFont {}", fnt_path.display()))?;
        let parent = fnt_path.parent().unwrap_or_else(|| Path::new("."));
        let png_path = parent.join(&font.page_file);
        let (w, h, rgba) = decode_png_rgba(&png_path)?;
        font.atlas_w = w;
        font.atlas_h = h;
        if font.scale_w == 0 {
            font.scale_w = w;
        }
        if font.scale_h == 0 {
            font.scale_h = h;
        }
        font.atlas_rgba = rgba;
        if font.name.is_empty() {
            font.name = fnt_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("bmfont")
                .to_string();
        }
        Ok(font)
    }

    /// Discover and load a readable Project Zomboid UI BMFont from `<game_root>/media/fonts/EN/1x/`.
    pub fn load_from_game_root(game_root: &Path) -> Result<Self> {
        let font_dir = game_root.join("media").join("fonts").join("EN").join("1x");
        if !font_dir.is_dir() {
            bail!("BMFont directory not found: {}", font_dir.display());
        }

        const PREFERRED: &[&str] = &[
            "zomboidMedium.fnt",
            "zomboidSmall.fnt",
            "Medium.fnt",
            "Small.fnt",
            "codeMedium.fnt",
            "codeSmall.fnt",
            "zomboidLarge.fnt",
        ];

        for filename in PREFERRED {
            let candidate = font_dir.join(filename);
            if candidate.is_file() {
                if let Ok(font) = Self::load_from_fnt_path(&candidate) {
                    return Ok(font);
                }
            }
        }

        // Fallback: first valid `.fnt` with a matching `.png` page in `font_dir`.
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&font_dir)
            .with_context(|| format!("list {}", font_dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("fnt"))
                    .unwrap_or(false)
            })
            .collect();
        entries.sort();

        for path in entries {
            if let Ok(font) = Self::load_from_fnt_path(&path) {
                return Ok(font);
            }
        }

        bail!(
            "no valid BMFont (.fnt + .png) found in {}",
            font_dir.display()
        )
    }

    /// Look up a glyph for `ch`, falling back to `'?'` if missing.
    pub fn glyph(&self, ch: char) -> Option<&BmGlyph> {
        self.glyphs
            .get(&(ch as u32))
            .or_else(|| self.glyphs.get(&(b'?' as u32)))
    }

    /// Convert a legacy 5x7 HUD text `scale` into a BMFont scaling factor.
    pub fn scale_for_hud(&self, hud_scale: f32) -> f32 {
        let target_px = (hud_scale * 11.0).max(11.0);
        target_px / (self.line_height.max(1) as f32)
    }

    /// Measure the horizontal advance width of `text` in pixels for the given HUD `scale`.
    pub fn measure_text(&self, text: &str, hud_scale: f32) -> f32 {
        let s = self.scale_for_hud(hud_scale);
        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some(g) = self.glyph(ch) {
                width += g.xadvance as f32 * s;
            } else {
                width += (self.line_height as f32 * 0.35) * s;
            }
        }
        width
    }
}

/// Parse AngelCode `key=value` pairs where `value` may be double-quoted.
fn parse_kv_pairs(input: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let key_start = i;
        while i < len && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = &input[key_start..i];
        if i >= len || bytes[i] != b'=' {
            continue;
        }
        i += 1; // skip '='
        if i >= len {
            out.push((key, ""));
            break;
        }
        if bytes[i] == b'"' {
            i += 1;
            let val_start = i;
            while i < len && bytes[i] != b'"' {
                i += 1;
            }
            let val = &input[val_start..i];
            if i < len && bytes[i] == b'"' {
                i += 1;
            }
            out.push((key, val));
        } else {
            let val_start = i;
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let val = &input[val_start..i];
            out.push((key, val));
        }
    }

    out
}
