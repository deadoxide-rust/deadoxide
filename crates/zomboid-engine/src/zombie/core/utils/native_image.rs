//! zombie.core.utils.NativeImage: an RGBA8 image decoded by stb_image (LWJGL's STBImage) and resized by
//! stb_image_resize2 (STBImageResize). Ported: `read` of a PNG (decoded with the `png` crate into the same four bytes
//! per pixel `stbi_load(path, .., 4)` gives) and `resize` to the image's own size. MEASURED (tools/oracle.sh msstartup,
//! the CRC32 of the pixels): `read` + same-size `resize` of media/ui/zomboidIcon16/32/64/128.png are byte-identical
//! to the original's. NOT PORTED: `resize` to another size (`stbir_resize_uint8_srgb` with pixel layout 8,
//! STBIR_ABGR, over RGBA bytes: sRGB filtering with the alpha taken from the first byte) returns
//! `Err`; whether a same-size resize is the identity for every image (not only the four icons) is UNKNOWN; non-PNG
//! files and stb's failure reasons for undecodable files are not ported (`ReadError::NotPorted`); `writePng`,
//! `allocate` and `close` (memory) are not needed.

/// zombie.core.utils.NativeImage: `width`, `height` and the pixels (`width * height * 4` bytes, RGBA, rows top first
/// unless read with `flipVertically`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeImage {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// Why `NativeImage::read` gives no image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// the original's `null` with `STBImage.stbi_failure_reason()` (only "Unable to open file", stb's message when
    /// the file does not open, is ported)
    Failed(String),
    /// a file this port does not decode (not a PNG, or a PNG the `png` crate rejects): what stb says is not ported
    NotPorted(String),
}

impl NativeImage {
    /// zombie.core.utils.NativeImage.read: `stbi_set_flip_vertically_on_load(flipVertically)`, then
    /// `stbi_load(path, w, h, channels, 4)` (every format expanded to RGBA8: grey to `g g g 255`, grey+alpha to
    /// `g g g a`, RGB to `r g b 255`, palette and tRNS expanded, 16-bit samples to their high byte). The
    /// `ZomboidFileSystem.validatePrefix` check runs only once the file system is initialised and is not ported; the
    /// `DebugType.General.error("failed to read image %s: %s", ..)` line is the caller's to print (see
    /// `main_screen_state::load_resized_window_icon`).
    pub fn read(path: &str, flip_vertically: bool) -> Result<NativeImage, ReadError> {
        use std::io::BufReader;

        let file = std::fs::File::open(path).map_err(|error| {
            let reason = crate::zombie::game_states::main_screen_state::java_io_reason(&error);
            ReadError::Failed(format!("{path} ({reason})"))
        })?;
        let mut decoder = png::Decoder::new(BufReader::new(file));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| ReadError::NotPorted(format!("{path}: {e}")))?;
        let mut raw = vec![0u8; reader.output_buffer_size()];
        let frame = reader
            .next_frame(&mut raw)
            .map_err(|e| ReadError::NotPorted(format!("{path}: {e}")))?;
        let (w, h) = (frame.width as usize, frame.height as usize);
        let width = i32::try_from(frame.width).map_err(|_| ReadError::NotPorted("width".into()))?;
        let height =
            i32::try_from(frame.height).map_err(|_| ReadError::NotPorted("height".into()))?;
        let buffer = &raw[..frame.buffer_size()];
        let mut pixels = Vec::with_capacity(w * h * 4);
        match frame.color_type {
            png::ColorType::Rgba => pixels.extend_from_slice(buffer),
            png::ColorType::Rgb => {
                for p in buffer.as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for p in buffer.as_chunks::<2>().0 {
                    pixels.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
                }
            }
            png::ColorType::Grayscale => {
                for &g in buffer {
                    pixels.extend_from_slice(&[g, g, g, 255]);
                }
            }
            png::ColorType::Indexed => {
                return Err(ReadError::NotPorted(format!(
                    "{path}: indexed PNG was not expanded"
                )));
            }
        }
        if pixels.len() != w * h * 4 {
            return Err(ReadError::NotPorted(format!("{path}: pixel count")));
        }
        if flip_vertically {
            let row = w * 4;
            let mut flipped = Vec::with_capacity(pixels.len());
            for y in (0..h).rev() {
                flipped.extend_from_slice(&pixels[y * row..(y + 1) * row]);
            }
            pixels = flipped;
        }
        Ok(NativeImage {
            width,
            height,
            pixels,
        })
    }

    /// zombie.core.utils.NativeImage.resize: `stbir_resize_uint8_srgb(pixels, w, h, w * 4, target, tw, th, tw * 4, 8)`
    /// into a new image. Ported only for `tw == width && th == height`, where the result is a copy of the pixels
    /// (MEASURED for the four window icons; UNKNOWN for other images). Any other size: `Err` (not ported).
    pub fn resize(&self, target_width: i32, target_height: i32) -> Result<NativeImage, String> {
        if target_width == self.width && target_height == self.height {
            Ok(self.clone())
        } else {
            Err(format!(
                "NativeImage.resize {}x{} to {target_width}x{target_height}: stb_image_resize2 is not ported",
                self.width, self.height
            ))
        }
    }
}
