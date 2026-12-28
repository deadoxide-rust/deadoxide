//! What lies on the ground of a chunk between its floor and what stands on it: the snow (`FBORenderSnow.RenderSnow`), the
//! blood (`FBORenderCell.renderOneLevel_Blood`), then the puddles (world_puddles.rs).
//! It is painted into the chunk's own picture, so it costs nothing in a frame that does not repaint the chunk.
//!
//! Its sprites have one small texture of their own: the pack pages they come from are whole pages of tiles nothing else on
//! the screen may need.
//!
//! NOT PORTED: the blacked-out building, whose blood is black (`isBlackedOutBuildingSquare`), and what lies on a chunk the
//! renderer draws without its picture (`direct_fallback_groups`).
use super::world_puddles::{load_heights, Painted, Puddle};
use crate::gpu_pages::PageHandle;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use zomboid_content::atlas::PackPageCatalog;
use zomboid_engine::zombie::iso::floor_blood::{self, FLOOR_BLOOD_TYPES};
use zomboid_engine::zombie::iso::iso_puddles::PuddlesNow;
use zomboid_scene::cutaway_view::{CutawayFrame, LightMap};
use zomboid_scene::scene::snow::Snow;
use zomboid_scene::scene::{iso, Scene, SceneState};

const SIDE: u32 = 1024;
/// The tiles of e_newsnow_ground_1
const SNOW_TILES: usize = 48;

/// Which chunks are to be painted again
#[derive(Debug, PartialEq)]
pub(super) enum Repaint {
    No,
    Blood,
    All,
}

/// One quad on the ground, in the picture of its chunk
#[derive(Clone, Debug)]
pub(super) struct GroundQuad {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    /// The chunk and the level it is painted in
    pub square: [i32; 3],
    pub col: [u32; 4],
    pub alpha: f32,
    /// `FloorShaperDiamond`
    pub diamond: bool,
    /// a puddle, whose page is the heights'
    pub puddle: Option<Puddle>,
}

#[derive(Clone, Copy)]
struct GroundSprite {
    uv: [f32; 4],
    size: [f32; 2],
    offset: [f32; 2],
}

struct Sheet {
    rgba: Vec<u8>,
    sprites: HashMap<String, GroundSprite>,
    snow: Vec<Option<GroundSprite>>,
    /// puddles_hm.png
    heights: Option<Vec<u8>>,
}

fn snow_name(tile: usize) -> String {
    format!("e_newsnow_ground_1_{tile}")
}

/// Packs the sprites in rows, with premultiplied alpha as `TextureID` uploads them; the blood once more by its alpha, for
/// `IsoSprite.renderBloodSplat` blends that premultiplied texture with GL_SRC_ALPHA (770) where the picture's blend is 1.
fn load_sheet(packs: &PackPageCatalog) -> Result<Sheet, String> {
    let blood = FLOOR_BLOOD_TYPES.iter().map(|n| n.to_string());
    let snow = (0..SNOW_TILES).map(snow_name);
    let mut wanted: Vec<_> = (blood.map(|n| (n, true)))
        .chain(snow.map(|n| (n, false)))
        .filter_map(|(n, blood)| Some((packs.resolve(&n)?.clone(), n, blood)))
        .collect();
    // by page: each is decoded once
    wanted.sort_by(|a, b| a.0.page.cmp(&b.0.page).then(a.0.tile.h.cmp(&b.0.tile.h)));
    let mut sheet = Sheet {
        rgba: Vec::new(),
        sprites: HashMap::new(),
        snow: Vec::new(),
        heights: None,
    };
    let (mut x, mut y, mut row) = (0u32, 0u32, 0u32);
    let mut page = None;
    for (s, name, blood) in wanted {
        if page.as_ref().is_none_or(|(id, _)| *id != s.page) {
            page = Some((s.page.clone(), packs.decode(&s.page)?));
        }
        let Some((_, pixels)) = &page else { continue };
        s.uv(pixels.width, pixels.height)?;
        let t = &s.tile;
        let (w, h) = (t.w as u32, t.h as u32);
        if x + w > SIDE {
            (x, y, row) = (0, y + row + 1, 0);
        }
        if w > SIDE || y + h > SIDE * 4 {
            return Err("the ground's sprites do not fit their texture".into());
        }
        let bytes = ((y + h) * SIDE * 4) as usize;
        if sheet.rgba.len() < bytes {
            sheet.rgba.resize(bytes, 0);
        }
        for line in 0..h {
            let from = ((t.y as u32 + line) * pixels.width + t.x as u32) as usize * 4;
            let to = ((y + line) * SIDE + x) as usize * 4;
            let from = &pixels.rgba[from..from + w as usize * 4];
            for (p, q) in from
                .as_chunks::<4>()
                .0
                .iter()
                .zip(sheet.rgba[to..].as_chunks_mut::<4>().0.iter_mut())
            {
                let a = u32::from(p[3]);
                let again = if blood { a } else { 255 };
                for i in 0..3 {
                    q[i] = (u32::from(p[i]) * a / 255 * again / 255) as u8;
                }
                q[3] = p[3];
            }
        }
        // the height is not known yet: in pixels until the end
        let side = SIDE as f32;
        sheet.sprites.insert(
            name,
            GroundSprite {
                uv: [
                    x as f32 / side,
                    y as f32,
                    (x + w) as f32 / side,
                    (y + h) as f32,
                ],
                size: [w as f32, h as f32],
                offset: [t.off_x as f32, t.off_y as f32],
            },
        );
        x += w + 1;
        row = row.max(h);
    }
    let height = (sheet.rgba.len() / (SIDE as usize * 4)).max(1) as f32;
    for s in sheet.sprites.values_mut() {
        s.uv[1] /= height;
        s.uv[3] /= height;
    }
    sheet.snow = (0..SNOW_TILES)
        .map(|i| sheet.sprites.remove(&snow_name(i)))
        .collect();
    Ok(sheet)
}

pub(super) struct Ground {
    loading: Option<Receiver<Result<Sheet, String>>>,
    sprites: HashMap<String, GroundSprite>,
    snow_sprites: Vec<Option<GroundSprite>>,
    texture: Option<wgpu::Texture>,
    handle: Option<PageHandle>,
    heights: Option<(PageHandle, wgpu::Texture)>,
    puddles: Painted,
    /// `Core.getOptionBloodDecals`
    decals: i32,
    world_age: f32,
    snow: Snow,
}

impl Ground {
    /// The sprites are read on a thread of their own; there is nothing on the ground until they are here.
    pub(super) fn new(packs: Arc<PackPageCatalog>, root: std::path::PathBuf) -> Self {
        // no page of the packs has this generation, so the handle is no other texture's
        let handle = packs.resolve(FLOOR_BLOOD_TYPES[0]).map(|s| PageHandle {
            id: s.page.clone(),
            generation: u64::MAX,
        });
        let (send, loading) = channel();
        let started = std::thread::Builder::new()
            .name("ground sprites".into())
            .spawn(move || {
                let sheet = load_sheet(&packs).map(|sheet| Sheet {
                    heights: load_heights(&root)
                        .inspect_err(|e| log::error!("the puddles: {e}"))
                        .ok(),
                    ..sheet
                });
                send.send(sheet)
            });
        if let Err(e) = &started {
            log::error!("the blood on the ground: {e}");
        }
        Ground {
            loading: Some(loading),
            sprites: HashMap::new(),
            snow_sprites: Vec::new(),
            texture: None,
            handle,
            heights: None,
            puddles: Painted::default(),
            decals: 10,
            world_age: 0.0,
            snow: Snow::default(),
        }
    }

    pub(super) fn texture(&self) -> Option<(&PageHandle, &wgpu::Texture)> {
        self.handle.as_ref().zip(self.texture.as_ref())
    }

    pub(super) fn heights(&self) -> Option<(&PageHandle, &wgpu::Texture)> {
        self.heights.as_ref().map(|(h, t)| (h, t))
    }

    /// Takes the sprites when they are read, the option BloodDecals, the time, the snow and the puddles.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (decals, world_age, snow, puddles): (i32, f32, Snow, PuddlesNow),
    ) -> Repaint {
        self.world_age = world_age;
        let mut again = self.decals != decals;
        self.decals = decals;
        // FBORenderCell.renderInternal: another target, and the chunks of the snow are painted anew
        let mut all = self.snow != snow && (self.snow.lies() || snow.lies());
        self.snow = snow;
        let answer = self.loading.as_ref().map(Receiver::try_recv);
        match answer {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => self.loading = None,
            Some(Ok(Err(e))) => {
                self.loading = None;
                log::error!("the blood on the ground: {e}");
            }
            Some(Ok(Ok(sheet))) => {
                self.loading = None;
                self.texture = Some(upload(device, queue, &sheet.rgba));
                self.sprites = sheet.sprites;
                self.snow_sprites = sheet.snow;
                let handle = self.handle.as_ref();
                self.heights = sheet.heights.zip(handle).map(|(rgba, h)| {
                    let page = PageHandle {
                        id: h.id.clone(),
                        generation: u64::MAX - 1,
                    };
                    (page, upload(device, queue, &rgba))
                });
                (again, all) = (true, all || snow.lies());
            }
        }
        if self.heights.is_some() && self.puddles.follow(puddles, snow.target) {
            all = true;
        }
        match () {
            _ if self.texture.is_none() => Repaint::No,
            _ if all => Repaint::All,
            _ if again => Repaint::Blood,
            _ => Repaint::No,
        }
    }

    /// The part of FBORenderSnow.RenderSnow that draws: `renderSnowTileBase` of each tile, with the square's corner lights
    fn snow(
        &self,
        state: &SceneState,
        (wx, wy): (i32, i32),
        level: i32,
        cut: &CutawayFrame,
        light: Option<&LightMap>,
        out: &mut Vec<GroundQuad>,
    ) {
        let corner = iso((wx * 8) as f32, (wy * 8) as f32, 0);
        for s in state.snow_tiles((wx, wy), level) {
            if cut.hidden.contains(&s.at) {
                continue;
            }
            let v = light.and_then(|l| l.get(&s.at));
            let v = v.map_or([u32::MAX; 4], |l| {
                [0, 1, 2, 3].map(|i| l.verts[i] | 255 << 24)
            });
            let mut col = v;
            let at = iso((s.at.0 - wx * 8) as f32, (s.at.1 - wy * 8) as f32, 0);
            let up = 192.0 + s.raise + (level * zomboid_scene::scene::LEVEL_PX) as f32;
            for t in &s.tiles {
                // the tiles over the seam with the next chunk; the tile after them keeps their lights, as in the original
                match (t.tile, t.dx) {
                    (28, -64) => col = [v[3], v[2], v[2], v[3]],
                    (29, 64) => col = [v[1], v[1], v[2], v[2]],
                    _ => {}
                }
                let Some(Some(sprite)) = self.snow_sprites.get(t.tile as usize) else {
                    continue;
                };
                out.push(GroundQuad {
                    rect: [
                        corner[0] + (at[0] - 64.0).trunc() + t.dx as f32 + sprite.offset[0],
                        corner[1] + (at[1] - up).trunc() + t.dy as f32 + sprite.offset[1],
                        sprite.size[0],
                        sprite.size[1],
                    ],
                    uv: sprite.uv,
                    square: [wx * 8, wy * 8, level],
                    col,
                    alpha: 1.0,
                    diamond: t.diamond,
                    puddle: None,
                });
            }
        }
    }

    /// The snow of the chunks, and FBORenderCell.renderOneLevel_Blood: each one's own, then what reaches in from its neighbours.
    pub(super) fn quads(
        &self,
        scene: &Scene,
        chunks: &HashSet<(i32, i32)>,
        cut: &CutawayFrame,
        light: Option<&LightMap>,
    ) -> Vec<GroundQuad> {
        const AROUND: [(i32, i32); 9] = [
            (0, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ];
        let mut out = Vec::new();
        let Some(state) = scene.state.as_ref().filter(|_| self.texture.is_some()) else {
            return out;
        };
        for &(wx, wy) in chunks {
            let near = AROUND.map(|(dx, dy)| {
                let c = state.chunk_at(wx + dx, wy + dy);
                c.filter(|c| !c.blood().is_empty())
            });
            if near.iter().all(Option::is_none) && !self.snow.lies() && !self.puddles.any() {
                continue;
            }
            let Some(own) = state.chunk_at(wx, wy) else {
                continue;
            };
            for level in own.get_min_level()..=own.get_max_level() {
                self.snow(state, (wx, wy), level, cut, light, &mut out);
                for (i, chunk) in near.iter().enumerate() {
                    let Some(chunk) = chunk else { continue };
                    let by = i32::from(i > 0);
                    let area = [
                        wx * 8 - by,
                        wy * 8 - by,
                        (wx + 1) * 8 + by,
                        (wy + 1) * 8 + by,
                    ];
                    for b in floor_blood::drawn(chunk, level, area, self.decals) {
                        let square = (
                            chunk.wx * 8 + b.x.floor() as i32,
                            chunk.wy * 8 + b.y.floor() as i32,
                            level,
                        );
                        if cut.hidden.contains(&square) {
                            continue;
                        }
                        let name = FLOOR_BLOOD_TYPES[b.r#type as usize];
                        let Some(sprite) = self.sprites.get(name) else {
                            continue;
                        };
                        let c = floor_blood::colour(b, self.world_age);
                        let lit = light.and_then(|l| l.get(&square));
                        let channel = |i: usize| {
                            let by = lit.map_or(1.0, |l| {
                                let of = |v: &u32| (*v >> (8 * i) & 255) as f32 / 255.0;
                                l.verts[..4].iter().map(of).sum::<f32>() / 4.0
                            });
                            ((c[i] * by).clamp(0.0, 1.0) * 255.0) as u32
                        };
                        let col = channel(0) | channel(1) << 8 | channel(2) << 16 | 255 << 24;
                        // the screen place is cut to whole pixels from the painted chunk's corner
                        let corner = iso((wx * 8) as f32, (wy * 8) as f32, 0);
                        let x = ((chunk.wx - wx) * 8) as f32 + b.x;
                        let y = ((chunk.wy - wy) * 8) as f32 + b.y;
                        let at = iso(x, y, 0);
                        let sy = (at[1] - b.z * zomboid_scene::scene::LEVEL_PX as f32).trunc();
                        let [w, h] = sprite.size;
                        out.push(GroundQuad {
                            rect: [
                                corner[0] + at[0].trunc() - w + sprite.offset[0],
                                corner[1] + sy - h + sprite.offset[1],
                                w,
                                h,
                            ],
                            uv: sprite.uv,
                            square: [wx * 8, wy * 8, level],
                            col: [col; 4],
                            alpha: c[3],
                            diamond: false,
                            puddle: None,
                        });
                    }
                }
                if self.puddles.any() {
                    let chunk = (wx, wy);
                    self.puddles
                        .quads(state, chunk, level, cut, light, &mut out);
                }
            }
        }
        out
    }
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, rgba: &[u8]) -> wgpu::Texture {
    use wgpu::util::DeviceExt;
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("ground sprites"),
            size: wgpu::Extent3d {
                width: SIDE,
                height: rgba.len() as u32 / (SIDE * 4),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba,
    )
}
