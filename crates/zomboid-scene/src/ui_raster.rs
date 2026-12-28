//! Rasterizes one frame of the ported sprite renderer (zomboid_engine::zombie::core::sprite_renderer) into RGBA, as
//! the original's GL does for UI sprites: each glDraw an axis-aligned quad, its texture sampled bilinear at the pixel
//! centres (GL_LINEAR over the power-of-two TextureID its UVs refer to, edges clamped; a 1:1 quad gives the texel
//! itself; measured on the scaled logo and the menu video, docs/COMPATIBILITY.md), times the vertex colour (ABGR), blended on black with the colour factors of the last glBlendFuncSeparate
//! entry (GL_ZERO, GL_ONE, GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA; GL_SRC_ALPHA/GL_ONE_MINUS_SRC_ALPHA before any) and
//! glEnable/glDisable(GL_BLEND). Every sprite of these frames has the TransparentStyle, whose setupState runs once, so
//! the entries decide the blending (zombie.core.SpriteRenderer.RingBuffer's render). Checked against the real game:
//! the Terms of Service frame (docs/COMPATIBILITY.md, `zomboid-ctl uidraw`). The stencil entries UIElement's
//! setStencilRect / clearStencilRect / repaintStencilRect queue (GL_STENCIL_TEST, glStencilFunc, glStencilOp,
//! glStencilMask, glClear's GL_STENCIL_BUFFER_BIT, glColorMask, GL_ALPHA_TEST with glAlphaFunc) run as GL 1.x defines
//! them over an 8-bit stencil buffer cleared to 0 at the frame's start (Core.StartFrameUI: glStencilMask(255),
//! glClear(GL_STENCIL_BUFFER_BIT)); without them the stencil writes (a red 1,0,0,1 quad under glColorMask(false))
//! showed as red panels and scrolled lists were not clipped. PLACEHOLDER for anything else the renderer queues
//! (rotated quads, other blend modes, the depth buffer).
use std::collections::HashMap;

use zomboid_engine::zombie::core::sprite_renderer::GenericSpriteRenderState;
use zomboid_engine::zombie::core::textures::texture_draw::Type;

struct Image {
    rgba: Vec<u8>,
    w: usize,
    h: usize,
    whw: usize,
    hhw: usize,
    /// Changes whenever the pixels change (`set_rgba`), so a GPU copy knows when to upload again
    version: u64,
}

/// A cached image as the GPU UI renderer uploads it: `w x h` RGBA rows inside a `whw x hhw` TextureID (the rest
/// transparent padding).
pub struct ImageView<'a> {
    pub rgba: &'a [u8],
    pub w: usize,
    pub h: usize,
    pub whw: usize,
    pub hhw: usize,
    pub version: u64,
}

/// The decoded texture files, by TextureID path (a missing file draws as transparent); a pack page
/// ("@pack@/<pack>/<page>") is read from `<root>/media/texturepacks/<pack>.pack`.
#[derive(Default)]
pub struct ImageCache {
    images: HashMap<String, Option<Image>>,
    root: std::path::PathBuf,
    versions: u64,
}

impl ImageCache {
    /// A cache whose pack pages come from the game folder `root`.
    pub fn with_root(root: &std::path::Path) -> ImageCache {
        ImageCache {
            images: HashMap::new(),
            root: root.to_path_buf(),
            versions: 0,
        }
    }

    /// Sets the pixels of a TextureID filled by glTexImage2D (VideoTexture.RenderFrame): `w x h` RGBA, its UVs 0..1
    /// over the whole image (RenderFrame asks for GL_NEAREST, but the real menu shows the video bilinear).
    pub fn set_rgba(&mut self, path: &str, rgba: &[u8], w: usize, h: usize) {
        self.versions += 1;
        let version = self.versions;
        let im = self.images.entry(path.to_string()).or_insert(None);
        match im {
            Some(i) if i.w == w && i.h == h && !i.rgba.is_empty() => {
                i.rgba.copy_from_slice(&rgba[..w * h * 4]);
                i.version = version;
            }
            _ => {
                *im = Some(Image {
                    rgba: rgba[..w * h * 4].to_vec(),
                    w,
                    h,
                    whw: w,
                    hhw: h,
                    version,
                })
            }
        }
    }

    /// The image of a TextureID path (loaded on first use; None for a missing file).
    pub fn image(&mut self, path: &str) -> Option<ImageView<'_>> {
        self.get(path).map(|i| ImageView {
            rgba: &i.rgba,
            w: i.w,
            h: i.h,
            whw: i.whw,
            hhw: i.hhw,
            version: i.version,
        })
    }

    /// The version of an image loaded before, also when its pixels were given back.
    pub fn version(&self, path: &str) -> Option<u64> {
        self.images.get(path)?.as_ref().map(|i| i.version)
    }

    /// Gives back the pixels of an image read from a file, once they are on the GPU: `image` reads them again.
    pub fn release_pixels(&mut self, path: &str) {
        if let Some(Some(i)) = self.images.get_mut(path) {
            if i.version == 0 {
                i.rgba = Vec::new();
            }
        }
    }

    /// The PNG bytes of a TextureID path: the file, or the page inside its pack.
    fn png_bytes(root: &std::path::Path, path: &str) -> Option<Vec<u8>> {
        if path.starts_with("@zip@/") {
            return zomboid_engine::zombie::world_map::image_pyramid::zip_texture_bytes(path);
        }
        let Some(rest) = path.strip_prefix("@pack@/") else {
            return std::fs::read(path).ok();
        };
        let (pack, page) = rest.split_once('/')?;
        let pack = format!("media/texturepacks/{pack}.pack");
        let path = zomboid_engine::zombie::modding::loaded_mods::path(root, &pack);
        let mut file = zomboid_content::pack::PackFile::open(&path).ok()?;
        let p = file.pages().ok()?.into_iter().find(|p| p.name == page)?;
        file.read(p.png).ok()
    }

    fn get(&mut self, path: &str) -> Option<&Image> {
        let root = &self.root;
        let released = |i: &Option<Image>| i.as_ref().is_some_and(|i| i.rgba.is_empty());
        if self.images.get(path).is_none_or(released) {
            let load = || {
                let bytes = Self::png_bytes(root, path)?;
                let (px, w, h) = zomboid_content::atlas::decode_png(&bytes).ok()?;
                let (w, h) = (w as usize, h as usize);
                let ch = px.len() / (w * h).max(1);
                let mut rgba = Vec::with_capacity(w * h * 4);
                for p in px.chunks(ch.max(1)) {
                    match ch {
                        4 => rgba.extend_from_slice(p),
                        3 => rgba.extend_from_slice(&[p[0], p[1], p[2], 255]),
                        2 => rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]),
                        _ => rgba.extend_from_slice(&[p[0], p[0], p[0], 255]),
                    }
                }
                Some(Image {
                    rgba,
                    w,
                    h,
                    whw: w.max(1).next_power_of_two(),
                    hhw: h.max(1).next_power_of_two(),
                    version: 0,
                })
            };
            let image = load();
            self.images.insert(path.to_string(), image);
        }
        self.images.get(path)?.as_ref()
    }
}

/// The texel at `(sx, sy)` (texel centres at integers) blended from its four neighbours. A neighbour past the image
/// is the TextureID's padding (transparent) when the TextureID is larger than the image (a power-of-two file
/// texture), else the edge texel (the video's exact-size texture, clamped).
fn bilinear(im: &Image, sx: f32, sy: f32) -> [u8; 4] {
    let (x0, y0) = (sx.floor(), sy.floor());
    let (fx, fy) = (sx - x0, sy - y0);
    let texel = |x: f32, y: f32| -> [f32; 4] {
        let (x, y) = (x as isize, y as isize);
        let pad = (x >= im.w as isize && im.whw > im.w) || (y >= im.h as isize && im.hhw > im.h);
        if pad {
            return [0.0; 4];
        }
        let x = x.clamp(0, im.w as isize - 1) as usize;
        let y = y.clamp(0, im.h as isize - 1) as usize;
        let k = (y * im.w + x) * 4;
        core::array::from_fn(|i| f32::from(im.rgba[k + i]))
    };
    let (a, b) = (texel(x0, y0), texel(x0 + 1.0, y0));
    let (c, d) = (texel(x0, y0 + 1.0), texel(x0 + 1.0, y0 + 1.0));
    core::array::from_fn(|i| {
        let top = a[i] * (1.0 - fx) + b[i] * fx;
        let bot = c[i] * (1.0 - fx) + d[i] * fx;
        (top * (1.0 - fy) + bot * fy).round() as u8
    })
}

/// The frame's sprites drawn on a black `width` x `height` RGBA8 image (opaque).
pub fn rasterize(
    state: &GenericSpriteRenderState,
    width: usize,
    height: usize,
    cache: &mut ImageCache,
) -> Vec<u8> {
    rasterize_with_overlays(state, width, height, cache, &[])
}

/// The ordinary opaque menu frame with transparent model previews inserted into the sprite order.
pub fn rasterize_with_overlays(
    state: &GenericSpriteRenderState,
    width: usize,
    height: usize,
    cache: &mut ImageCache,
    overlays: &[UiRasterOverlay<'_>],
) -> Vec<u8> {
    draw(state, width, height, cache, overlays, opaque)
}

/// The frame's sprites as a layer over whatever is under it: premultiplied RGBA8, alpha = how much of the image under
/// it they cover (`rgb + (1 - a) * under` is what `rasterize` gives over `under`; exact while the blend factors
/// depend only on the source, as all this rasterizer models do).
pub fn rasterize_layer(
    state: &GenericSpriteRenderState,
    width: usize,
    height: usize,
    cache: &mut ImageCache,
) -> Vec<u8> {
    draw(state, width, height, cache, &[], layer)
}

/// RGBA8 of drawn rows over black, opaque.
fn opaque(fb: &[f32], _under: &[f32], out: &mut [u8]) {
    for (p, o) in fb.chunks(3).zip(out.chunks_mut(4)) {
        for (v, o) in p.iter().zip(o.iter_mut()) {
            *o = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        o[3] = 255;
    }
}

/// Premultiplied RGBA8 of drawn rows, alpha = how much they cover.
fn layer(fb: &[f32], under: &[f32], out: &mut [u8]) {
    for ((p, t), o) in fb.chunks(3).zip(under).zip(out.chunks_mut(4)) {
        for (v, o) in p.iter().zip(o.iter_mut()) {
            *o = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        o[3] = ((1.0 - t) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
}

/// How a band's drawn rows (colour, what shows through) become its RGBA8 rows.
type Finish = fn(&[f32], &[f32], &mut [u8]);

/// Premultiplied transparent preview images inserted into the UI sprite stream. `draw_index` is the
/// position in `GenericSpriteRenderState.sprite`, so ordinary UI drawn later still covers the model.
pub struct UiRasterOverlay<'a> {
    pub draw_index: usize,
    pub rect: [i32; 4],
    pub rgba: &'a [u8],
}

/// One sprite-stream entry with its texture resolved, plain data the row bands share across threads (the stream's
/// TextureDraws hold `Rc` textures). `img`: None for an untextured quad; `skip`: a texture whose file is missing.
struct Op<'c> {
    d: OpData,
    img: Option<&'c Image>,
    skip: bool,
}

#[derive(Clone, Copy)]
struct OpData {
    r#type: Type,
    a: i32,
    b: i32,
    c: i32,
    f1: f32,
    x0: f32,
    x1: f32,
    y0: f32,
    y2: f32,
    u0: f32,
    u1: f32,
    v0: f32,
    v2: f32,
    col0: i32,
    /// An untextured draw that is not a one-colour axis-aligned rectangle (the world map's drop shadow, a rotated
    /// line): its four corners and their colours, drawn as the triangles 0-1-3 and 1-2-3.
    quad: Option<[[f32; 6]; 4]>,
}

/// The corners of an untextured TextureDraw that is not a one-colour rectangle from its top left.
fn general_quad(
    d: &zomboid_engine::zombie::core::textures::texture_draw::TextureDraw,
) -> Option<[[f32; 6]; 4]> {
    let rect =
        d.x0 == d.x3 && d.x1 == d.x2 && d.y0 == d.y1 && d.y2 == d.y3 && d.x1 > d.x0 && d.y2 > d.y0;
    if d.tex.is_some() || (rect && d.single_col) {
        return None;
    }
    let c = |col: i32| {
        let col = col as u32;
        [
            (col & 0xff) as f32 / 255.0,
            (col >> 8 & 0xff) as f32 / 255.0,
            (col >> 16 & 0xff) as f32 / 255.0,
            (col >> 24 & 0xff) as f32 / 255.0,
        ]
    };
    let v = |x: f32, y: f32, col: i32| {
        let [r, g, b, a] = c(col);
        [x, y, r, g, b, a]
    };
    Some([
        v(d.x0, d.y0, d.col0),
        v(d.x1, d.y1, d.col1),
        v(d.x2, d.y2, d.col2),
        v(d.x3, d.y3, d.col3),
    ])
}

/// The draws over an empty image: the colour they leave (premultiplied, over black) and, per pixel, the fraction of
/// the image under them that still shows through (each draw scales it by its destination factor). The frame is cut
/// into bands of rows drawn on their own threads: every pixel goes through the same entries in the same order (the
/// GL state, the stencil value and the colour of a pixel depend only on that pixel and the stream), so the bands give
/// the bytes one pass gives.
fn draw(
    state: &GenericSpriteRenderState,
    width: usize,
    height: usize,
    cache: &mut ImageCache,
    overlays: &[UiRasterOverlay<'_>],
    finish: Finish,
) -> Vec<u8> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    // small frames (tests, previews) in one band
    let bands = if width * height < 1 << 16 {
        1
    } else {
        threads * 2
    };
    draw_in_bands(state, width, height, cache, overlays, bands, finish)
}

/// `draw` with the frame cut into `bands` bands of rows.
fn draw_in_bands(
    state: &GenericSpriteRenderState,
    width: usize,
    height: usize,
    cache: &mut ImageCache,
    overlays: &[UiRasterOverlay<'_>],
    bands: usize,
    finish: Finish,
) -> Vec<u8> {
    let sprites = &state.sprite[..state.num_sprites];
    // every texture loaded first: the cache is read-only while the bands draw
    let paths: Vec<Option<String>> = sprites
        .iter()
        .map(|d| {
            (d.r#type == Type::GlDraw)
                .then(|| d.tex.as_ref().map(|t| t.borrow().data_path.clone()))
                .flatten()
        })
        .collect();
    for p in paths.iter().flatten() {
        cache.get(p);
    }
    let cache = &*cache;
    let ops: Vec<Op<'_>> = sprites
        .iter()
        .zip(&paths)
        .map(|(d, path)| {
            let img = path
                .as_deref()
                .and_then(|p| cache.images.get(p).and_then(Option::as_ref));
            Op {
                d: OpData {
                    r#type: d.r#type,
                    a: d.a,
                    b: d.b,
                    c: d.c,
                    f1: d.f1,
                    x0: d.x0,
                    x1: d.x1,
                    y0: d.y0,
                    y2: d.y2,
                    u0: d.u0,
                    u1: d.u1,
                    v0: d.v0,
                    v2: d.v2,
                    col0: d.col0,
                    quad: (d.r#type == Type::GlDraw)
                        .then(|| general_quad(d))
                        .flatten(),
                },
                img,
                skip: path.is_some() && img.is_none(),
            }
        })
        .collect();
    let mut out = vec![0u8; width * height * 4];
    let bands = bands.max(1);
    let band_rows = height.div_ceil(bands).max(1);
    let ops = &ops;
    std::thread::scope(|scope| {
        for (n, out) in out.chunks_mut(band_rows * width * 4).enumerate() {
            let rows = (n * band_rows)..(n * band_rows + out.len() / (width * 4).max(1));
            let work = move || {
                let px = rows.len() * width;
                let (mut fb, mut under) = (vec![0f32; px * 3], vec![1f32; px]);
                draw_band(ops, overlays, width, rows, &mut fb, &mut under);
                finish(&fb, &under, out);
            };
            if bands == 1 {
                work();
            } else {
                scope.spawn(work);
            }
        }
    });
    out
}

/// The stream over the frame's rows `rows` (`fb`/`under` hold just those rows).
fn draw_band(
    ops: &[Op<'_>],
    overlays: &[UiRasterOverlay<'_>],
    width: usize,
    rows: std::ops::Range<usize>,
    fb: &mut [f32],
    under: &mut [f32],
) {
    let mut stencil = vec![0u8; under.len()];
    let mut gl = StencilState::default();
    let (mut src, mut dst, mut blend) = (770, 771, true);
    for (draw_index, op) in ops.iter().enumerate() {
        for overlay in overlays.iter().filter(|o| o.draw_index == draw_index) {
            composite_overlay(overlay, width, &rows, fb, under);
        }
        let d = &op.d;
        match d.r#type {
            Type::GlBlendFuncSeparate => {
                (src, dst) = (d.a, d.b);
                continue;
            }
            Type::GlEnable | Type::GlDisable => {
                let on = d.r#type == Type::GlEnable;
                match d.a {
                    3042 => blend = on,
                    2960 => gl.stencil_test = on,
                    3008 => gl.alpha_test = on,
                    _ => {}
                }
                continue;
            }
            Type::GlStencilFunc => {
                gl.func = [d.a, d.b, d.c];
                continue;
            }
            Type::GlStencilOp => {
                gl.op = [d.a, d.b, d.c];
                continue;
            }
            Type::GlStencilMask => {
                gl.write_mask = d.a as u8;
                continue;
            }
            Type::GlColorMask => {
                gl.color_mask = [d.a != 0, d.b != 0, d.c != 0, d.x0 != 0.0];
                continue;
            }
            Type::GlAlphaFunc => {
                gl.alpha_func = (d.a, d.f1);
                continue;
            }
            Type::GlClear => {
                // GL_STENCIL_BUFFER_BIT: the clear value 0 through the stencil write mask (the colour and depth bits
                // are not modelled: the frame starts black and the UI has no depth)
                if d.a & 1024 != 0 {
                    for s in &mut stencil {
                        *s &= !gl.write_mask;
                    }
                }
                continue;
            }
            // shortcut: the world map's meshes and SDF text are drawn on the GPU only (ui_gpu), when a CPU reference
            // of them is needed rasterize the runs here
            Type::DrawModel => continue,
            Type::GlDraw => {}
        }
        // the colour factor of a GL constant for this pixel's source alpha (PLACEHOLDER: other factors as SRC_ALPHA /
        // ONE_MINUS_SRC_ALPHA)
        let factor = |f: i32, sa: f32, is_src: bool| match f {
            0 => 0.0,
            1 => 1.0,
            770 => sa,
            771 => 1.0 - sa,
            _ if is_src => sa,
            _ => 1.0 - sa,
        };
        // one fragment: the per-fragment tests in GL's order (alpha test, then stencil test with its op), then the
        // blend into the frame
        let mut fragment = |px: usize, py: usize, c: [f32; 4]| {
            if gl.alpha_test && !compare(gl.alpha_func.0, c[3], gl.alpha_func.1) {
                return;
            }
            let si = (py - rows.start) * width + px;
            if gl.stencil_test && !gl.stencil_pass(&mut stencil[si]) {
                return;
            }
            let k = si * 3;
            let (fs, fd) = if blend {
                (factor(src, c[3], true), factor(dst, c[3], false))
            } else {
                (1.0, 0.0)
            };
            let mut wrote = false;
            for i in 0..3 {
                if gl.color_mask[i] {
                    fb[k + i] = (c[i] * fs + fb[k + i] * fd).min(1.0);
                    wrote = true;
                }
            }
            if wrote {
                under[si] *= fd;
            }
        };
        if let Some(q) = d.quad {
            // the triangles 0-1-3 and 1-2-3, pixel centres inside (either winding), colours interpolated
            for t in [[q[0], q[1], q[3]], [q[1], q[2], q[3]]] {
                let area = (t[1][0] - t[0][0]) * (t[2][1] - t[0][1])
                    - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1]);
                if area == 0.0 || !area.is_finite() {
                    continue;
                }
                let xs = t.map(|v| v[0]);
                let ys = t.map(|v| v[1]);
                let lo = |a: [f32; 3]| a[0].min(a[1]).min(a[2]);
                let hi = |a: [f32; 3]| a[0].max(a[1]).max(a[2]);
                let px0 = (lo(xs).floor().max(0.0) as usize).min(width);
                let px1 = (hi(xs).ceil().max(0.0) as usize).min(width);
                let py0 = (lo(ys).floor().max(0.0) as usize).max(rows.start);
                let py1 = (hi(ys).ceil().max(0.0) as usize).min(rows.end);
                for py in py0..py1 {
                    for px in px0..px1 {
                        let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
                        let w0 =
                            ((t[1][0] - x) * (t[2][1] - y) - (t[2][0] - x) * (t[1][1] - y)) / area;
                        let w1 =
                            ((t[2][0] - x) * (t[0][1] - y) - (t[0][0] - x) * (t[2][1] - y)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let mut c = [0f32; 4];
                        for (i, ci) in c.iter_mut().enumerate() {
                            *ci = w0 * t[0][2 + i] + w1 * t[1][2 + i] + w2 * t[2][2 + i];
                        }
                        fragment(px, py, c);
                    }
                }
            }
            continue;
        }
        let (qw, qh) = (d.x1 - d.x0, d.y2 - d.y0);
        if qw <= 0.0 || qh <= 0.0 || op.skip {
            continue;
        }
        let col = d.col0 as u32;
        let vc = [
            (col & 0xff) as f32 / 255.0,
            (col >> 8 & 0xff) as f32 / 255.0,
            (col >> 16 & 0xff) as f32 / 255.0,
            (col >> 24 & 0xff) as f32 / 255.0,
        ];
        let img = op.img;
        let px0 = d.x0.max(0.0) as usize;
        let px1 = (d.x1.min(width as f32).max(0.0) as usize).min(width);
        let py0 = (d.y0.max(0.0) as usize).max(rows.start);
        let py1 = (d.y2.max(0.0) as usize).min(rows.end);
        for py in py0..py1 {
            for px in px0..px1 {
                let mut c = vc;
                if let Some(im) = img {
                    let u = d.u0 + (px as f32 + 0.5 - d.x0) / qw * (d.u1 - d.u0);
                    let v = d.v0 + (py as f32 + 0.5 - d.y0) / qh * (d.v2 - d.v0);
                    let t = bilinear(im, u * im.whw as f32 - 0.5, v * im.hhw as f32 - 0.5);
                    for i in 0..4 {
                        c[i] *= f32::from(t[i]) / 255.0;
                    }
                }
                fragment(px, py, c);
            }
        }
    }
    for overlay in overlays.iter().filter(|o| o.draw_index >= ops.len()) {
        composite_overlay(overlay, width, &rows, fb, under);
    }
}

/// The GL state the stencil entries set (GL 1.x initial values: tests off, glStencilFunc(GL_ALWAYS, 0, ~0),
/// glStencilOp(GL_KEEP x3), glStencilMask(~0), glColorMask(true x4), glAlphaFunc(GL_ALWAYS, 0)).
struct StencilState {
    stencil_test: bool,
    alpha_test: bool,
    func: [i32; 3],
    op: [i32; 3],
    write_mask: u8,
    color_mask: [bool; 4],
    alpha_func: (i32, f32),
}

impl Default for StencilState {
    fn default() -> Self {
        StencilState {
            stencil_test: false,
            alpha_test: false,
            func: [519, 0, 255],
            op: [7680, 7680, 7680],
            write_mask: 255,
            color_mask: [true; 4],
            alpha_func: (519, 0.0),
        }
    }
}

/// A GL comparison function (GL_NEVER 512 .. GL_ALWAYS 519) of `a` against `b`, as `a func b`.
fn compare<T: PartialOrd>(func: i32, a: T, b: T) -> bool {
    match func {
        512 => false,
        513 => a < b,
        514 => a == b,
        515 => a <= b,
        516 => a > b,
        517 => a != b,
        518 => a >= b,
        _ => true,
    }
}

impl StencilState {
    /// The stencil test of one fragment over the stored value `s` ((ref & mask) func (s & mask)), applying
    /// glStencilOp's sfail or zpass operation through the write mask (no depth test: zfail never happens).
    fn stencil_pass(&self, s: &mut u8) -> bool {
        let [func, reference, mask] = self.func;
        let reference = reference.clamp(0, 255) as u8;
        let mask = mask as u8;
        let pass = compare(func, reference & mask, *s & mask);
        let op = if pass { self.op[2] } else { self.op[0] };
        let new = match op {
            0 => 0,
            7681 => reference,
            7682 => s.saturating_add(1),
            7683 => s.saturating_sub(1),
            5386 => !*s,
            34055 => s.wrapping_add(1),
            34056 => s.wrapping_sub(1),
            _ => *s,
        };
        *s = (*s & !self.write_mask) | (new & self.write_mask);
        pass
    }
}

/// A preview image over the frame's rows `rows` (`fb`/`under` hold just those rows).
fn composite_overlay(
    overlay: &UiRasterOverlay<'_>,
    width: usize,
    rows: &std::ops::Range<usize>,
    fb: &mut [f32],
    under: &mut [f32],
) {
    let [x, y, w, h] = overlay.rect;
    if w <= 0
        || h <= 0
        || overlay.rgba.len() != (w as usize).saturating_mul(h as usize).saturating_mul(4)
    {
        return;
    }
    let x0 = x.max(0) as usize;
    let y0 = (y.max(0) as usize).max(rows.start);
    let x1 = (i64::from(x) + i64::from(w)).clamp(0, width as i64) as usize;
    let y1 = ((i64::from(y) + i64::from(h)).clamp(0, rows.end as i64) as usize).max(y0);
    for py in y0..y1 {
        for px in x0..x1 {
            let src = (((py as i64 - i64::from(y)) as usize) * w as usize
                + (px as i64 - i64::from(x)) as usize)
                * 4;
            let dst = (py - rows.start) * width + px;
            let a = f32::from(overlay.rgba[src + 3]) / 255.0;
            for ch in 0..3 {
                fb[dst * 3 + ch] = (f32::from(overlay.rgba[src + ch]) / 255.0
                    + fb[dst * 3 + ch] * (1.0 - a))
                    .min(1.0);
            }
            under[dst] *= 1.0 - a;
        }
    }
}

#[cfg(test)]
mod layer_tests {
    use super::*;
    use zomboid_engine::zombie::core::textures::texture_draw::TextureDraw;

    /// An untextured quad (x0..x1, y0..y2) with the vertex colour ABGR.
    /// A one-colour rectangle as SpriteRenderer.render makes it: four corners from the top left, clockwise.
    fn quad(x0: f32, y0: f32, x1: f32, y1: f32, abgr: u32) -> TextureDraw {
        TextureDraw {
            r#type: Type::GlDraw,
            x0,
            x1,
            x2: x1,
            x3: x0,
            y0,
            y1: y0,
            y2: y1,
            y3: y1,
            u1: 1.0,
            v2: 1.0,
            col0: abgr as i32,
            col1: abgr as i32,
            col2: abgr as i32,
            col3: abgr as i32,
            single_col: true,
            ..Default::default()
        }
    }

    fn state(draws: Vec<TextureDraw>) -> GenericSpriteRenderState {
        let mut s = GenericSpriteRenderState::default();
        s.num_sprites = draws.len();
        s.sprite = draws;
        s
    }

    /// A GL state entry with the given ints (TextureDraw.glEnable / glStencilFunc / glStencilOp / glColorMask...).
    fn gl(t: Type, a: i32, b: i32, c: i32, x0: f32) -> TextureDraw {
        TextureDraw {
            r#type: t,
            a,
            b,
            c,
            x0,
            ..Default::default()
        }
    }

    /// UIElement.setStencilRect's queue (stencil test on, EQUAL 0, INCR on pass, colour writes off, the red 1,0,0,1
    /// quad, colour writes on, EQUAL 1), a white quad over the whole image, then clearStencilRect at level 0
    /// (stencil test off, glClear(GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT)) and a grey quad: GL leaves white
    /// only inside the stencil rect, no red anywhere, and the grey unclipped.
    #[test]
    fn set_stencil_rect_clips_and_its_red_quad_is_not_drawn() {
        let (w, h) = (8, 4);
        let mut cache = ImageCache::default();
        let draws = vec![
            gl(Type::GlStencilMask, 255, 0, 0, 0.0),
            gl(Type::GlEnable, 2960, 0, 0, 0.0),
            gl(Type::GlEnable, 3008, 0, 0, 0.0),
            gl(Type::GlStencilFunc, 514, 0, 255, 0.0),
            gl(Type::GlStencilOp, 7680, 7680, 7682, 0.0),
            gl(Type::GlColorMask, 0, 0, 0, 0.0),
            quad(2.0, 1.0, 5.0, 3.0, 0xff_00_00_ff),
            gl(Type::GlColorMask, 1, 1, 1, 1.0),
            gl(Type::GlStencilOp, 7680, 7680, 7680, 0.0),
            gl(Type::GlStencilFunc, 514, 1, 255, 0.0),
            quad(0.0, 0.0, 8.0, 4.0, 0xff_ff_ff_ff),
            gl(Type::GlDisable, 2960, 0, 0, 0.0),
            gl(Type::GlClear, 1280, 0, 0, 0.0),
            quad(0.0, 3.0, 1.0, 4.0, 0xff_80_80_80),
        ];
        let rgba = rasterize(&state(draws), w, h, &mut cache);
        for y in 0..h {
            for x in 0..w {
                let p = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 3];
                let expected: [u8; 3] = if (2..5).contains(&x) && (1..3).contains(&y) {
                    [255; 3]
                } else if x == 0 && y == 3 {
                    [0x80; 3]
                } else {
                    [0; 3]
                };
                assert_eq!(p, expected, "pixel ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_triangle_covers_the_pixel_centres_inside_it() {
        // the world map's drop-shadow triangle: corners (0,0) (8,0) (0,8), the last one repeated as the quad's fourth
        let (w, h) = (8, 8);
        let mut cache = ImageCache::default();
        let red = 0xff_00_00_ffu32 as i32;
        let tri = TextureDraw {
            r#type: Type::GlDraw,
            x1: 8.0,
            y2: 8.0,
            y3: 8.0,
            col0: red,
            col1: red,
            col2: red,
            col3: red,
            single_col: true,
            ..Default::default()
        };
        let rgba = rasterize(&state(vec![tri]), w, h, &mut cache);
        for y in 0..h {
            for x in 0..w {
                let inside = (x as f32 + 0.5) + (y as f32 + 0.5) <= 8.0;
                let p = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 3];
                let expected: [u8; 3] = if inside { [255, 0, 0] } else { [0; 3] };
                assert_eq!(p, expected, "pixel ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_layer_over_an_image_is_the_frame_drawn_on_that_image() {
        let (w, h) = (16, 8);
        let mut cache = ImageCache::default();
        // translucent and opaque quads overlapping, under the default SRC_ALPHA / ONE_MINUS_SRC_ALPHA, then ZERO/ONE
        let mut ui = vec![
            quad(1.0, 1.0, 9.0, 6.0, 0x80_20_c0_ff),
            quad(5.0, 2.0, 14.0, 7.0, 0x40_ff_40_10),
            quad(12.0, 0.0, 16.0, 3.0, 0xff_00_00_ff),
        ];
        ui.push(TextureDraw {
            r#type: Type::GlBlendFuncSeparate,
            a: 1,
            b: 771,
            ..Default::default()
        });
        ui.push(quad(0.0, 4.0, 4.0, 8.0, 0x60_10_80_30));
        // the independent reference: the same frame drawn after an opaque grey quad over the whole image
        let grey = 0xff_60_70_80u32;
        let mut full = vec![quad(0.0, 0.0, w as f32, h as f32, grey)];
        full.extend(ui.iter().cloned());
        let expected = rasterize(&state(full), w, h, &mut cache);
        let layer = rasterize_layer(&state(ui), w, h, &mut cache);
        let under = [0x80u8, 0x70, 0x60];
        for (i, (l, e)) in layer.chunks(4).zip(expected.chunks(4)).enumerate() {
            for c in 0..3 {
                let got = f32::from(l[c]) + (1.0 - f32::from(l[3]) / 255.0) * f32::from(under[c]);
                assert!(
                    (got - f32::from(e[c])).abs() <= 1.5,
                    "pixel {i} channel {c}: {got} vs {}",
                    e[c]
                );
            }
        }
        // nothing drawn: fully transparent
        assert_eq!(
            &layer[(7 * w + 10) * 4..(7 * w + 10) * 4 + 4],
            &[0, 0, 0, 0]
        );
    }

    #[test]
    fn row_bands_give_the_bytes_one_pass_gives() {
        use std::{cell::RefCell, rc::Rc};
        use zomboid_engine::zombie::core::textures::texture::Texture;
        let (w, h) = (97, 61);
        let mut cache = ImageCache::default();
        // a 5x3 texture with alpha, sampled bilinear across a quad that is not 1:1
        let px: Vec<u8> = (0..5 * 3 * 4).map(|i| (i * 37 % 256) as u8).collect();
        cache.set_rgba("tex", &px, 5, 3);
        let tex = Rc::new(RefCell::new(Texture {
            name: "tex".into(),
            width: 5,
            height: 3,
            split_x: -1,
            split_y: -1,
            split_w: 0,
            split_h: 0,
            offset_x: 0,
            offset_y: 0,
            width_orig: 5,
            height_orig: 3,
            data_path: "tex".into(),
            ready: true,
            x_start: 0.0,
            y_start: 0.0,
            x_end: 1.0,
            y_end: 1.0,
            width_hw: 5,
            height_hw: 3,
        }));
        let textured = TextureDraw {
            tex: Some(tex),
            ..quad(3.5, 2.25, 90.0, 58.5, 0xc0_ff_ff_ff)
        };
        let draws = vec![
            quad(0.0, 0.0, 97.0, 61.0, 0xff_20_40_60),
            gl(Type::GlStencilMask, 255, 0, 0, 0.0),
            gl(Type::GlEnable, 2960, 0, 0, 0.0),
            gl(Type::GlStencilFunc, 514, 0, 255, 0.0),
            gl(Type::GlStencilOp, 7680, 7680, 7682, 0.0),
            gl(Type::GlColorMask, 0, 0, 0, 0.0),
            quad(10.0, 7.0, 80.0, 50.0, 0xff_00_00_ff),
            gl(Type::GlColorMask, 1, 1, 1, 1.0),
            gl(Type::GlStencilOp, 7680, 7680, 7680, 0.0),
            gl(Type::GlStencilFunc, 514, 1, 255, 0.0),
            gl(Type::GlEnable, 3008, 0, 0, 0.0),
            gl(Type::GlAlphaFunc, 516, 0, 0, 0.0),
            textured,
            gl(Type::GlDisable, 2960, 0, 0, 0.0),
            gl(Type::GlBlendFuncSeparate, 1, 1, 0, 0.0),
            quad(30.0, 20.0, 60.0, 40.0, 0x40_10_80_f0),
            gl(Type::GlClear, 1280, 0, 0, 0.0),
        ];
        let st = state(draws);
        let ov: Vec<u8> = (0..20 * 9 * 4).map(|i| (i * 13 % 200) as u8).collect();
        let overlays = [UiRasterOverlay {
            draw_index: 12,
            rect: [40, 25, 20, 9],
            rgba: &ov,
        }];
        for finish in [opaque as Finish, layer] {
            let one = draw_in_bands(&st, w, h, &mut cache, &overlays, 1, finish);
            for bands in [2, 7, 16, 61] {
                let many = draw_in_bands(&st, w, h, &mut cache, &overlays, bands, finish);
                assert!(one == many, "{bands} bands");
            }
            // the frame is not trivial: many colours (texture, stencil clip, overlay)
            let colours: std::collections::HashSet<&[u8]> = one.chunks(4).collect();
            assert!(colours.len() > 50, "{} colours", colours.len());
        }
    }
}
