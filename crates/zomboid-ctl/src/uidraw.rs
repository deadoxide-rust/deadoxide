//! `uidraw <list> <out.png> <width> <height>`: rasterizes the TextureDraw list of `pz-dump menudraw-ready` (one
//! frame of the ported UIManager.render) on a black screen, as the original's GL does for these sprites: each glDraw
//! an axis-aligned quad, its texture sampled at the pixel centres (nearest texel of the power-of-two TextureID the
//! UVs refer to: the UI quads are drawn 1:1, so nearest and linear agree), times the vertex colour (ABGR), blended
//! with glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA). GL state entries (enable/disable/blend func) are the
//! ones this frame sets once; they are not interpreted. PLACEHOLDER: only what the main menu's first frame queues.
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashMap;
use std::path::Path;

struct Image {
    rgba: Vec<u8>,
    w: usize,
    h: usize,
    /// TextureID.widthHw / heightHw
    whw: usize,
    hhw: usize,
}

fn pow2(n: usize) -> usize {
    n.max(1).next_power_of_two()
}

fn load(path: &str) -> Result<Image> {
    let bytes = std::fs::read(path).with_context(|| format!("read {path}"))?;
    let (px, w, h) = zomboid_content::atlas::decode_png(&bytes).map_err(|e| anyhow!(e))?;
    let (w, h) = (w as usize, h as usize);
    let ch = px.len() / (w * h);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for p in px.chunks(ch) {
        match ch {
            4 => rgba.extend_from_slice(p),
            3 => rgba.extend_from_slice(&[p[0], p[1], p[2], 255]),
            2 => rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]),
            _ => rgba.extend_from_slice(&[p[0], p[0], p[0], 255]),
        }
    }
    Ok(Image {
        rgba,
        w,
        h,
        whw: pow2(w),
        hhw: pow2(h),
    })
}

pub fn run(list: &Path, out: &Path, width: usize, height: usize) -> Result<()> {
    let text = std::fs::read_to_string(list)?;
    let mut fb = vec![0f32; width * height * 3];
    let mut images: HashMap<String, Image> = HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        if f.len() < 31 || f[0] != "DRAW" {
            bail!("not a menudraw-ready line: {line}");
        }
        if f[3] != "glDraw" {
            continue;
        }
        let fl = |i: usize| -> Result<f32> { Ok(f32::from_bits(u32::from_str_radix(f[i], 16)?)) };
        let (x0, x1, y0, y2) = (fl(5)?, fl(6)?, fl(9)?, fl(11)?);
        let (u0, u1, v0, v2) = (fl(13)?, fl(14)?, fl(17)?, fl(19)?);
        let col = u32::from_str_radix(f[21], 16)?;
        let vc = [
            (col & 0xff) as f32 / 255.0,
            (col >> 8 & 0xff) as f32 / 255.0,
            (col >> 16 & 0xff) as f32 / 255.0,
            (col >> 24 & 0xff) as f32 / 255.0,
        ];
        let path = f[30];
        if path != "-" && !images.contains_key(path) {
            images.insert(path.to_string(), load(path)?);
        }
        let img = images.get(path);
        let (qw, qh) = (x1 - x0, y2 - y0);
        if qw <= 0.0 || qh <= 0.0 {
            continue;
        }
        let (px0, px1) = (
            x0.max(0.0) as usize,
            (x1.min(width as f32)).max(0.0) as usize,
        );
        let (py0, py1) = (
            y0.max(0.0) as usize,
            (y2.min(height as f32)).max(0.0) as usize,
        );
        for py in py0..py1 {
            for px in px0..px1 {
                let mut c = vc;
                if let Some(im) = img {
                    let u = u0 + (px as f32 + 0.5 - x0) / qw * (u1 - u0);
                    let v = v0 + (py as f32 + 0.5 - y0) / qh * (v2 - v0);
                    let tx = (u * im.whw as f32).floor() as isize;
                    let ty = (v * im.hhw as f32).floor() as isize;
                    let t = if tx >= 0 && ty >= 0 && (tx as usize) < im.w && (ty as usize) < im.h {
                        let k = (ty as usize * im.w + tx as usize) * 4;
                        [im.rgba[k], im.rgba[k + 1], im.rgba[k + 2], im.rgba[k + 3]]
                    } else {
                        [0, 0, 0, 0]
                    };
                    for i in 0..4 {
                        c[i] *= t[i] as f32 / 255.0;
                    }
                }
                let k = (py * width + px) * 3;
                for i in 0..3 {
                    fb[k + i] = c[i] * c[3] + fb[k + i] * (1.0 - c[3]);
                }
            }
        }
    }
    let bytes: Vec<u8> = fb
        .iter()
        .map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8)
        .collect();
    let file = std::io::BufWriter::new(std::fs::File::create(out)?);
    let mut enc = png::Encoder::new(file, width as u32, height as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&bytes)?;
    Ok(())
}
