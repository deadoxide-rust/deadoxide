//! zombie.core.textures.ImageData: the part NinePatchTextureAssetManager.startLoading uses, `new ImageData(InputStream,
//! false)` (PNGDecoder decoding RGBA into a power-of-two buffer), and with `bDoMask` (FileTask_LoadPackImage,
//! FileTask_LoadImageData): PNGDecoder's `mask`, and the animated PNG's `frames` (PNGDecoder.decodeFrame's composite:
//! blend and dispose ops). Not ported: the NativeImage constructor, mipmaps, alpha padding, premultiplied alpha.
use crate::zombie::core::textures::texture::smallest_encompassing_power_of_two;

/// zombie.core.textures.ImageData: `width`/`height`, their power-of-two sizes and `data` (MipMapLevel level 0:
/// `width_hw * height_hw` RGBA pixels, row stride `width_hw * 4`, the padding left zero).
#[derive(Clone, Debug)]
pub struct ImageData {
    pub width: i32,
    pub height: i32,
    pub width_hw: i32,
    pub height_hw: i32,
    pub data: Vec<u8>,
    /// zombie.core.textures.ImageData.mask (PNGDecoder.mask, a BooleanGrid `width x height`, index `x + y * width`):
    /// `None` unless decoded with `bDoMask`.
    pub mask: Option<Vec<bool>>,
    /// zombie.core.textures.ImageData.frames: one full composited frame per APNG frame (empty for a still PNG).
    pub frames: Vec<ImageDataFrame>,
}

/// zombie.core.textures.APNGFrame: the fcTL fields PNGDecoder.readfcTL keeps for the frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApngFrame {
    pub sequence_number: i32,
    pub width: i32,
    pub height: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    /// `short` (the chunk's 16 bits cast as Java does)
    pub delay_num: i16,
    pub delay_den: i16,
    pub dispose_op: i8,
    pub blend_op: i8,
}

/// zombie.core.textures.ImageDataFrame: the frame's `widthHw x heightHw` RGBA buffer (row stride `widthHw * 4`, the
/// whole image composited as PNGDecoder.decodeFrame leaves it) and its APNGFrame.
#[derive(Clone, Debug)]
pub struct ImageDataFrame {
    pub width_hw: i32,
    pub height_hw: i32,
    pub data: Vec<u8>,
    pub apng_frame: ApngFrame,
}

impl ImageData {
    /// zombie.core.textures.ImageData.ImageData(InputStream, boolean) with bDoMask false, a still PNG: PNGDecoder.decode
    /// into `4 * widthHw` stride as RGBA (palette through PLTE and tRNS, alpha 0xFF where the file has none; the png
    /// crate's EXPAND does the same expansion). 16-bit samples are cut to their high byte (STRIP_16). An animated PNG
    /// (acTL) decodes into `frames` and leaves `data` null, so `getData()` hands out a fresh zeroed `widthHw x heightHw`
    /// buffer: `data` here is that buffer (measured on media/ui/Progress/*.png, oracle case `texturepacks`); the
    /// frames are the oracle case `animatedtexture`.
    pub fn from_png(bytes: &[u8]) -> Result<ImageData, String> {
        Self::from_png_mask(bytes, false)
    }

    /// zombie.core.textures.ImageData.ImageData(InputStream, boolean): `from_png` plus, with `do_mask`, PNGDecoder's
    /// mask from the decoded RGBA row. PNGDecoder marks alpha != 0 for every source colour type.
    pub fn from_png_mask(bytes: &[u8], do_mask: bool) -> Result<ImageData, String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let source_color = reader.info().color_type;
        let trns: Option<Vec<u8>> = reader.info().trns.as_ref().map(|t| t.to_vec());
        let mut raw = vec![0u8; reader.output_buffer_size()];
        let frame = reader.next_frame(&mut raw).map_err(|e| e.to_string())?;
        // PNGDecoder.getWidth/getHeight: IHDR's (the first APNG frame may be smaller)
        let width = i32::try_from(reader.info().width).map_err(|_| "png width overflow")?;
        let height = i32::try_from(reader.info().height).map_err(|_| "png height overflow")?;
        let width_hw = smallest_encompassing_power_of_two(width);
        let height_hw = smallest_encompassing_power_of_two(height);
        let mut data = vec![0u8; width_hw as usize * height_hw as usize * 4];
        let animation = reader.info().animation_control;
        let channels = match frame.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Grayscale => 1,
            png::ColorType::Indexed => return Err("indexed png after EXPAND".into()),
        };
        let rgba_of = |p: &[u8]| -> [u8; 4] {
            match channels {
                2 if source_color == png::ColorType::Grayscale => {
                    let t = trns.as_ref().and_then(|t| t.first().copied());
                    [p[0], p[0], p[0], if Some(p[0]) == t { 0 } else { 0xFF }]
                }
                4 => [p[0], p[1], p[2], p[3]],
                3 => [p[0], p[1], p[2], 0xFF],
                2 => [p[0], p[0], p[0], p[1]],
                _ => [p[0], p[0], p[0], 0xFF],
            }
        };
        let (whw, hhw) = (width_hw as usize, height_hw as usize);
        let mut frames = Vec::new();
        let mut mask = do_mask.then(|| vec![false; width as usize * height as usize]);
        if let Some(animation) = animation {
            // ImageData(InputStream, boolean), the isAnimated branch: ImageData.data stays null (the zeroed buffer
            // above); frame 0 decodes at (0,0) as `PNGDecoder.decode`, then each next frame is the composite so far
            // with its rectangle decoded over it (decodeFrame).
            let mut composite = vec![0u8; whw * hhw * 4];
            for i in 0..animation.num_frames {
                if i > 0 {
                    reader.next_frame(&mut raw).map_err(|e| e.to_string())?;
                }
                let fc = reader
                    .info()
                    .frame_control
                    .ok_or("animated png frame without fcTL")?;
                let apng = ApngFrame {
                    sequence_number: fc.sequence_number as i32,
                    width: fc.width as i32,
                    height: fc.height as i32,
                    x_offset: fc.x_offset as i32,
                    y_offset: fc.y_offset as i32,
                    delay_num: fc.delay_num as i16,
                    delay_den: fc.delay_den as i16,
                    dispose_op: fc.dispose_op as u8 as i8,
                    blend_op: fc.blend_op as u8 as i8,
                };
                let (fw, fh) = (fc.width as usize, fc.height as usize);
                let line = fw * channels;
                if raw.len() < line * fh {
                    return Err("animated png frame larger than the image".into());
                }
                // PNGDecoder.decodeFrame marks the raw rectangle before compositing.
                // Its mask persists across frames and uses frame-local coordinates.
                if let Some(m) = &mut mask {
                    for y in 0..fh.min(height as usize) {
                        for x in 0..fw.min(width as usize) {
                            let p = y * line + x * channels;
                            m[y * width as usize + x] |= rgba_of(&raw[p..p + channels])[3] != 0;
                        }
                    }
                }
                let mut data;
                if i == 0 {
                    // decode(buffer at 0, stride, png.getHeight() rows): the first frame ignores its offsets
                    data = vec![0u8; whw * hhw * 4];
                    if fw > whw || fh > hhw {
                        return Err("animated png first frame larger than the image".into());
                    }
                    for y in 0..fh {
                        for x in 0..fw {
                            let o = (y * whw + x) * 4;
                            let k = y * line + x * channels;
                            data[o..o + 4].copy_from_slice(&rgba_of(&raw[k..k + channels]));
                        }
                    }
                    if apng.dispose_op == 0 {
                        composite.copy_from_slice(&data);
                    }
                } else {
                    // decodeFrame: the composite copied into the frame's buffer, the frame's rows decoded at its
                    // offset (APNG_BLEND_OP_SOURCE), then blended and disposed into the composite
                    data = composite.clone();
                    let (xo, yo) = (fc.x_offset as usize, fc.y_offset as usize);
                    if xo + fw > whw || yo + fh > hhw {
                        return Err("animated png frame outside the image".into());
                    }
                    for y in 0..fh {
                        for x in 0..fw {
                            let o = ((yo + y) * whw + xo + x) * 4;
                            let k = y * line + x * channels;
                            data[o..o + 4].copy_from_slice(&rgba_of(&raw[k..k + channels]));
                        }
                    }
                    if apng.blend_op == 1 {
                        for y in 0..fh {
                            for x in 0..fw {
                                let o = ((yo + y) * whw + xo + x) * 4;
                                let a_src = f32::from(data[o + 3]) / 255.0;
                                let a_dst = f32::from(composite[o + 3]) / 255.0;
                                for c in 0..3 {
                                    let src = f32::from(data[o + c]);
                                    let dst = f32::from(composite[o + c]);
                                    data[o + c] = (src * a_src + dst * (1.0 - a_src)) as i32 as u8;
                                }
                                data[o + 3] = if a_src > 0.0 || a_dst > 0.0 { 255 } else { 0 };
                            }
                        }
                    }
                    match apng.dispose_op {
                        0 => {
                            for y in 0..fh {
                                let o = ((yo + y) * whw + xo) * 4;
                                composite[o..o + fw * 4].copy_from_slice(&data[o..o + fw * 4]);
                            }
                        }
                        1 => {
                            for y in 0..fh {
                                let o = ((yo + y) * whw + xo) * 4;
                                composite[o..o + fw * 4].fill(0);
                            }
                        }
                        _ => {}
                    }
                }
                frames.push(ImageDataFrame {
                    width_hw,
                    height_hw,
                    data,
                    apng_frame: apng,
                });
            }
        } else {
            let line = frame.line_size;
            for y in 0..height as usize {
                let row = &raw[y * line..];
                for x in 0..width as usize {
                    let o = (y * whw + x) * 4;
                    data[o..o + 4]
                        .copy_from_slice(&rgba_of(&row[x * channels..x * channels + channels]));
                }
            }
        }
        if let (None, Some(m)) = (animation, &mut mask) {
            let w = width as usize;
            let alpha = |i: usize| data[((i / w) * width_hw as usize + i % w) * 4 + 3];
            for (i, v) in m.iter_mut().enumerate() {
                *v = alpha(i) != 0;
            }
        }
        Ok(ImageData {
            width,
            height,
            width_hw,
            height_hw,
            data,
            mask,
            frames,
        })
    }
}
