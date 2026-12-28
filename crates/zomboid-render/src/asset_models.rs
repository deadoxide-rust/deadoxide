//! Real Project Zomboid 3D character/zombie model (`.x`) and skin texture (`.png`) loading
//! and GPU buffer/texture upload for `CharacterRenderer`.
use crate::lighting::normalize3;
use crate::skinning::{classify_bone_name, BoneInfo, Skeleton, MAX_BONES};
use anyhow::{anyhow, bail, Context, Result};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use wgpu::util::DeviceExt;
use zomboid_engine::native::assimp;

/// Target standing height of a humanoid model in world-level units (1.0 level = 192 iso pixels;
/// 0.58 levels ≈ 111 px, matching Project Zomboid's isometric tile scale and the procedural mesh).
pub const CHARACTER_HEIGHT_LEVELS: f32 = 0.58;

/// GPU vertex format for real skinned `.x` character meshes (`vs_skinned` in `shader_3d.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkinnedVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub bone_indices: [u32; 4],
    pub bone_weights: [f32; 4],
}

impl SkinnedVertex {
    pub const ATTRIBS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x2,
        3 => Uint32x4,
        4 => Float32x4
    ];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// CPU-side loaded and normalized `.x` character mesh ready for GPU upload or unit testing.
#[derive(Clone, Debug)]
pub struct LoadedModelData {
    pub name: String,
    pub vertices: Vec<SkinnedVertex>,
    pub indices: Vec<u32>,
    pub skeleton: Skeleton,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

impl LoadedModelData {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Load a real Project Zomboid DirectX `.x` body model (e.g. `MaleBody.x` or `FemaleBody.x`)
/// using `zomboid_engine::native::assimp::import_file`, normalizing it into character-local
/// space (`+X` forward, `+Y` left, `+Z` up, feet at `z = 0`, height = `CHARACTER_HEIGHT_LEVELS`)
/// with outward CCW triangle winding and per-vertex bone weights.
pub fn load_x_model(path: &Path) -> Result<LoadedModelData> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read model file {}", path.display()))?;
    let path_str = path.to_string_lossy();
    let scene = assimp::import_file(&path_str, &bytes, "mesh")
        .map_err(|e| anyhow!("assimp failed to import {}: {e}", path.display()))?;

    // Compute vertical bounds across all meshes to normalize height cleanly.
    let mut raw_min_y = f32::INFINITY;
    let mut raw_max_y = f32::NEG_INFINITY;
    for mesh in &scene.meshes {
        for v in &mesh.vertices {
            raw_min_y = raw_min_y.min(v.y);
            raw_max_y = raw_max_y.max(v.y);
        }
    }
    if !raw_min_y.is_finite() || !raw_max_y.is_finite() {
        bail!("model {} contains no vertices", path.display());
    }
    let raw_height = (raw_max_y - raw_min_y).max(1.0e-4);
    // In PZ isometric projection, 1 Z-level = 192 px while 1 X/Y tile = 64 px (ratio 3.0).
    // Scale X/Y proportionally so humanoid shoulders/torso/limbs match true 1:1 PZ screen proportions.
    let scale_z = CHARACTER_HEIGHT_LEVELS / raw_height;
    let scale_xy = scale_z * 2.65;

    // Assimp `x_file_importer` converts DirectX .x to RH and `MAKE_LEFT_HANDED` restores +Z
    // forward, +Y up, +X left. Mapping (ax, ay, az) -> (az, ax, ay) is a proper rotation (det=+1)
    // into our character-local space (+X forward, +Y left, +Z up).
    let to_local_pos = |ax: f32, ay: f32, az: f32| -> [f32; 3] {
        [az * scale_xy, ax * scale_xy, (ay - raw_min_y) * scale_z]
    };
    let to_local_dir = |nx: f32, ny: f32, nz: f32| -> [f32; 3] { normalize3([nz, nx, ny]) };

    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut bone_infos = Vec::new();

    for mesh in &scene.meshes {
        let base_vertex = vertices.len() as u32;
        let num_verts = mesh.vertices.len();
        if num_verts == 0 {
            continue;
        }

        // Collect per-vertex bone influences (up to 4 largest weights per vertex).
        let mut influences: Vec<Vec<(u32, f32)>> = vec![Vec::new(); num_verts];
        for bone in &mesh.bones {
            let bone_idx = if let Some(pos) = bone_infos
                .iter()
                .position(|b: &BoneInfo| b.name == bone.name)
            {
                pos
            } else if bone_infos.len() < MAX_BONES {
                let inv = bone.offset_matrix.inverse();
                let pivot = if inv.a4.is_finite() && inv.b4.is_finite() && inv.c4.is_finite() {
                    to_local_pos(inv.a4, inv.b4, inv.c4)
                } else {
                    [0.0, 0.0, CHARACTER_HEIGHT_LEVELS * 0.5]
                };
                let idx = bone_infos.len();
                bone_infos.push(BoneInfo {
                    name: bone.name.clone(),
                    region: classify_bone_name(&bone.name),
                    rest_pivot: pivot,
                });
                idx
            } else {
                continue;
            };

            for vw in &bone.weights {
                let vid = vw.vertex_id as usize;
                if vid < num_verts && vw.weight > 0.0 {
                    influences[vid].push((bone_idx as u32, vw.weight));
                }
            }
        }

        let uvs = &mesh.texture_coords[0];
        for (i, inf) in influences.iter_mut().enumerate().take(num_verts) {
            let v = mesh.vertices[i];
            let pos = to_local_pos(v.x, v.y, v.z);
            let normal = mesh
                .normals
                .get(i)
                .map(|n| to_local_dir(n.x, n.y, n.z))
                .unwrap_or([0.0, 0.0, 1.0]);
            // `x_file_importer` flips V to OpenGL convention (`1.0 - v`); flip back to wgpu top-left.
            let uv = uvs.get(i).map(|t| [t.x, 1.0 - t.y]).unwrap_or([0.0, 0.0]);

            inf.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut bone_indices = [0u32; 4];
            let mut bone_weights = [0.0f32; 4];
            let mut sum = 0.0f32;
            for (slot, &(b_idx, w)) in inf.iter().take(4).enumerate() {
                bone_indices[slot] = b_idx;
                bone_weights[slot] = w;
                sum += w;
            }
            if sum > 1.0e-5 {
                for w in &mut bone_weights {
                    *w /= sum;
                }
            } else {
                bone_weights[0] = 1.0;
            }

            vertices.push(SkinnedVertex {
                pos,
                normal,
                uv,
                bone_indices,
                bone_weights,
            });
        }

        for face in &mesh.faces {
            if face.len() < 3 {
                continue;
            }
            let f0 = face[0];
            for k in 1..(face.len() - 1) {
                let f1 = face[k];
                let f2 = face[k + 1];
                let i0 = base_vertex + f0;
                let mut i1 = base_vertex + f1;
                let mut i2 = base_vertex + f2;

                if (i0 as usize) >= vertices.len()
                    || (i1 as usize) >= vertices.len()
                    || (i2 as usize) >= vertices.len()
                {
                    continue;
                }

                // Ensure consistent outward 3D CCW winding against vertex normals so hardware
                // backface culling (`FrontFace::Cw` in isometric NDC) is artifact-free.
                let p0 = vertices[i0 as usize].pos;
                let p1 = vertices[i1 as usize].pos;
                let p2 = vertices[i2 as usize].pos;
                let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
                let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
                let geom_n = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                let n0 = vertices[i0 as usize].normal;
                let n1 = vertices[i1 as usize].normal;
                let n2 = vertices[i2 as usize].normal;
                let avg_n = [
                    n0[0] + n1[0] + n2[0],
                    n0[1] + n1[1] + n2[1],
                    n0[2] + n1[2] + n2[2],
                ];
                let dot = geom_n[0] * avg_n[0] + geom_n[1] * avg_n[1] + geom_n[2] * avg_n[2];
                if dot < 0.0 {
                    std::mem::swap(&mut i1, &mut i2);
                }

                indices.push(i0);
                indices.push(i1);
                indices.push(i2);
            }
        }
    }

    if vertices.is_empty() || indices.is_empty() {
        bail!("model {} produced no triangles", path.display());
    }

    let mut bounds_min = [f32::INFINITY; 3];
    let mut bounds_max = [f32::NEG_INFINITY; 3];
    for v in &vertices {
        for c in 0..3 {
            bounds_min[c] = bounds_min[c].min(v.pos[c]);
            bounds_max[c] = bounds_max[c].max(v.pos[c]);
        }
    }

    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "body.x".into());

    Ok(LoadedModelData {
        name,
        vertices,
        indices,
        skeleton: Skeleton::from_bones(bone_infos),
        bounds_min,
        bounds_max,
    })
}

/// Decoded RGBA8 PNG texture data.
#[derive(Clone, Debug)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decode a PNG image from disk into tightly-packed 8-bit RGBA pixels.
pub fn load_png_rgba(path: &Path) -> Result<DecodedTexture> {
    let file =
        File::open(path).with_context(|| format!("failed to open texture {}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("failed to read PNG header {}", path.display()))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .with_context(|| format!("failed to decode PNG frame {}", path.display()))?;
    let bytes = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize) * (info.height as usize);
    let mut rgba = Vec::with_capacity(pixel_count * 4);

    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(bytes),
        png::ColorType::Rgb => {
            for px in bytes.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in bytes.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in bytes {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        other => bail!("unsupported PNG color type {other:?} in {}", path.display()),
    }

    Ok(DecodedTexture {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Alpha-composite original PZ UV clothing overlay textures (e.g. trousers, shirt, shoes)
/// onto a base body skin texture, matching `ModelInstanceTextureCreator`'s layered body atlas.
pub fn composite_clothing_layers(
    base: &mut DecodedTexture,
    game_root: &Path,
    layer_rel_paths: &[&str],
) -> usize {
    let mut applied = 0;
    let bw = base.width as usize;
    let bh = base.height as usize;
    if bw == 0 || bh == 0 {
        return 0;
    }
    for rel in layer_rel_paths {
        let path = game_root.join(rel);
        let Ok(layer) = load_png_rgba(&path) else {
            continue;
        };
        let lw = layer.width as usize;
        let lh = layer.height as usize;
        if lw == 0 || lh == 0 {
            continue;
        }
        for y in 0..bh {
            let sy = (y * lh) / bh;
            for x in 0..bw {
                let sx = (x * lw) / bw;
                let si = (sy * lw + sx) * 4;
                let sa = layer.rgba[si + 3] as f32 / 255.0;
                if sa <= 0.004 {
                    continue;
                }
                let di = (y * bw + x) * 4;
                let inv = 1.0 - sa;
                base.rgba[di] = (layer.rgba[si] as f32 * sa + base.rgba[di] as f32 * inv) as u8;
                base.rgba[di + 1] =
                    (layer.rgba[si + 1] as f32 * sa + base.rgba[di + 1] as f32 * inv) as u8;
                base.rgba[di + 2] =
                    (layer.rgba[si + 2] as f32 * sa + base.rgba[di + 2] as f32 * inv) as u8;
                base.rgba[di + 3] = 255;
            }
        }
        applied += 1;
    }
    applied
}

/// Locate a character or zombie body PNG texture under `<game_root>/media/textures/Body/`
/// (or `<game_root>/media/textures/`), trying `preferred` filenames first and then falling back
/// to the first `.png` whose filename contains `pattern_substr` (case-insensitive).
pub fn find_body_texture(
    game_root: &Path,
    preferred: &[&str],
    pattern_substr: &str,
) -> Option<PathBuf> {
    let dirs = [
        game_root.join("media/textures/Body"),
        game_root.join("media/textures"),
    ];
    for dir in &dirs {
        for &name in preferred {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    let needle = pattern_substr.to_ascii_lowercase();
    for dir in &dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
            })
            .collect();
        matches.sort();
        if let Some(first) = matches.into_iter().next() {
            return Some(first);
        }
    }
    None
}

/// Uploaded GPU vertex + index buffers and skeleton for a real `.x` character mesh.
pub struct GpuSkinnedMesh {
    pub vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    pub index_count: u32,
    pub vertex_count: usize,
    pub skeleton: Skeleton,
}

impl GpuSkinnedMesh {
    pub fn from_loaded(device: &wgpu::Device, data: &LoadedModelData) -> Self {
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("zomboid-render.vb.{}", data.name)),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("zomboid-render.ib.{}", data.name)),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertex_buf,
            index_buf,
            index_count: data.indices.len() as u32,
            vertex_count: data.vertices.len(),
            skeleton: data.skeleton.clone(),
        }
    }
}

/// Uploaded GPU 2D skin texture and its bind group (`@group(2)` in `shader_3d.wgsl`).
pub struct GpuBodyTexture {
    pub _texture: wgpu::Texture,
    pub _view: wgpu::TextureView,
    pub bind_group: wgpu::BindGroup,
    pub name: String,
}

impl GpuBodyTexture {
    pub fn from_decoded(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tex_bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        name: String,
        decoded: &DecodedTexture,
    ) -> Self {
        let size = wgpu::Extent3d {
            width: decoded.width,
            height: decoded.height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(&format!("zomboid-render.tex.{name}")),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &decoded.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(decoded.width * 4),
                rows_per_image: Some(decoded.height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&format!("zomboid-render.tex_bg.{name}")),
            layout: tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        Self {
            _texture: texture,
            _view: view,
            bind_group,
            name,
        }
    }

    /// Fallback 1x1 solid RGBA texture if a skin PNG is missing in a minimal test asset tree.
    pub fn solid_fallback(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tex_bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        name: &str,
        rgba: [u8; 4],
    ) -> Self {
        let decoded = DecodedTexture {
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
        };
        Self::from_decoded(device, queue, tex_bgl, sampler, name.into(), &decoded)
    }
}

/// Complete set of uploaded Project Zomboid 3D character/zombie models and skin textures.
pub struct GameCharacterAssets {
    pub male_body: GpuSkinnedMesh,
    pub female_body: Option<GpuSkinnedMesh>,
    pub player_tex: GpuBodyTexture,
    pub zombie_male_tex: GpuBodyTexture,
    pub zombie_female_tex: Option<GpuBodyTexture>,
}

impl GameCharacterAssets {
    /// Load `MaleBody.x` (required), `FemaleBody.x` (optional), and body skin PNGs from
    /// `game_root` and upload them to the GPU. Returns `(assets, loaded_asset_count)`.
    pub fn load_and_upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tex_bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        game_root: &Path,
    ) -> Result<(Self, usize)> {
        let male_path = game_root.join("media/models_X/skinned/MaleBody.x");
        let male_data = load_x_model(&male_path)?;
        let male_body = GpuSkinnedMesh::from_loaded(device, &male_data);
        let mut loaded_count = 1usize;

        let female_path = game_root.join("media/models_X/skinned/FemaleBody.x");
        let female_body = if female_path.is_file() {
            match load_x_model(&female_path) {
                Ok(data) => {
                    loaded_count += 1;
                    Some(GpuSkinnedMesh::from_loaded(device, &data))
                }
                Err(_) => None,
            }
        } else {
            None
        };

        let player_tex = if let Some(p) = find_body_texture(
            game_root,
            &["MaleBody01a.png", "MaleBody01.png", "MaleBody02a.png"],
            "malebody",
        ) {
            let mut decoded = load_png_rgba(&p)?;
            loaded_count += 1;
            loaded_count += composite_clothing_layers(
                &mut decoded,
                game_root,
                &[
                    "media/textures/Clothes/Trousers_Mesh/TrousersMesh_Denim.png",
                    "media/textures/Clothes/Shirt_Tshirt_Textures/Shirt_LumberjackBlue.png",
                    "media/textures/Clothes/Shoes_Socks_Textres/BlackShoes.png",
                ],
            );
            GpuBodyTexture::from_decoded(
                device,
                queue,
                tex_bgl,
                sampler,
                p.file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "player.png".into()),
                &decoded,
            )
        } else {
            GpuBodyTexture::solid_fallback(
                device,
                queue,
                tex_bgl,
                sampler,
                "player_fallback",
                [220, 184, 148, 255],
            )
        };

        let zombie_male_tex = if let Some(p) = find_body_texture(
            game_root,
            &["M_ZedBody01.png", "M_ZedBody02.png", "F_ZedBody01.png"],
            "zedbody",
        ) {
            let mut decoded = load_png_rgba(&p)?;
            loaded_count += 1;
            loaded_count += composite_clothing_layers(
                &mut decoded,
                game_root,
                &[
                    "media/textures/Clothes/Trousers_Mesh/TrousersMesh_Black.png",
                    "media/textures/Clothes/Shirt_Tshirt_Textures/TShirt_ArmyGreen.png",
                    "media/textures/Clothes/Shoes_Socks_Textres/ArmyBoots.png",
                ],
            );
            GpuBodyTexture::from_decoded(
                device,
                queue,
                tex_bgl,
                sampler,
                p.file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "m_zed.png".into()),
                &decoded,
            )
        } else {
            GpuBodyTexture::solid_fallback(
                device,
                queue,
                tex_bgl,
                sampler,
                "zombie_male_fallback",
                [140, 156, 120, 255],
            )
        };

        let zombie_female_tex = if let Some(p) = find_body_texture(
            game_root,
            &["F_ZedBody01.png", "F_ZedBody02.png"],
            "f_zedbody",
        ) {
            match load_png_rgba(&p) {
                Ok(mut decoded) => {
                    loaded_count += 1;
                    loaded_count += composite_clothing_layers(
                        &mut decoded,
                        game_root,
                        &[
                            "media/textures/Clothes/Trousers_Mesh/TrousersMesh_DenimLight.png",
                            "media/textures/Clothes/Shirt_Tshirt_Textures/Shirt_LumberjackRed.png",
                            "media/textures/Clothes/Shoes_Socks_Textres/BrownShoes.png",
                        ],
                    );
                    Some(GpuBodyTexture::from_decoded(
                        device,
                        queue,
                        tex_bgl,
                        sampler,
                        p.file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "f_zed.png".into()),
                        &decoded,
                    ))
                }
                Err(_) => None,
            }
        } else {
            None
        };

        Ok((
            Self {
                male_body,
                female_body,
                player_tex,
                zombie_male_tex,
                zombie_female_tex,
            },
            loaded_count,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_pass::project_iso;
    use crate::skinning::{
        build_model_matrix, compute_bone_matrices, mat4_transform_point, skin_point_cpu,
    };

    const REAL_GAME_ROOT: &str = "/Users/lakomoor/ported/ProjectZomboid";

    #[test]
    fn skinned_vertex_layout_is_64_bytes() {
        let layout = SkinnedVertex::layout();
        assert_eq!(layout.array_stride, 64);
        assert_eq!(
            layout.array_stride as usize,
            std::mem::size_of::<SkinnedVertex>()
        );
        assert_eq!(layout.attributes.len(), 5);
        assert_eq!(layout.attributes[0].offset, 0);
        assert_eq!(layout.attributes[1].offset, 12);
        assert_eq!(layout.attributes[2].offset, 24);
        assert_eq!(layout.attributes[3].offset, 32);
        assert_eq!(layout.attributes[4].offset, 48);
    }

    #[test]
    fn load_real_male_and_female_body_models_and_textures_when_present() {
        let root = Path::new(REAL_GAME_ROOT);
        let male_path = root.join("media/models_X/skinned/MaleBody.x");
        if !male_path.is_file() {
            return;
        }

        let male = load_x_model(&male_path).expect("MaleBody.x should load via assimp");
        eprintln!(
            "MaleBody.x: {} vertices, {} triangles, {} bones",
            male.vertices.len(),
            male.triangle_count(),
            male.skeleton.bones.len()
        );
        assert!(
            male.vertices.len() >= 500,
            "unexpected vertex count: {}",
            male.vertices.len()
        );
        assert!(
            male.triangle_count() >= 500,
            "unexpected triangle count: {}",
            male.triangle_count()
        );
        assert!(
            male.skeleton.bones.len() >= 20,
            "expected full Biped skeleton, got {} bones",
            male.skeleton.bones.len()
        );

        // Verify normalized height: feet at z ≈ 0, head at z ≈ CHARACTER_HEIGHT_LEVELS.
        assert!(
            male.bounds_min[2].abs() < 1.0e-3,
            "min_z={}",
            male.bounds_min[2]
        );
        assert!(
            (male.bounds_max[2] - CHARACTER_HEIGHT_LEVELS).abs() < 1.0e-3,
            "max_z={}",
            male.bounds_max[2]
        );
        // Nose/toes should extend farther in +X (forward) than -X (back).
        assert!(
            male.bounds_max[0] > -male.bounds_min[0],
            "expected +X forward: x in [{}, {}]",
            male.bounds_min[0],
            male.bounds_max[0]
        );
        // Every vertex should have finite attributes and normalized bone weights.
        for v in &male.vertices {
            assert!(v.pos.iter().all(|c| c.is_finite()));
            assert!(v.normal.iter().all(|c| c.is_finite()));
            assert!(v.uv.iter().all(|c| c.is_finite()));
            let wsum: f32 = v.bone_weights.iter().sum();
            assert!((wsum - 1.0).abs() < 1.0e-3, "unnormalized weights: {wsum}");
        }

        // Verify skinning drops the T-pose arms so total span along Y narrows significantly.
        let standing = crate::mesh_pass::CharacterPose {
            yaw: 0.0,
            pelvis_offset_z: 0.0,
            body_pitch: 0.0,
            body_roll: 0.0,
            left_leg_pitch: 0.0,
            right_leg_pitch: 0.0,
            left_arm_pitch: 0.0,
            right_arm_pitch: 0.0,
            left_arm_yaw: 0.0,
            right_arm_yaw: 0.0,
            weapon_swing: 0.0,
            head_pitch: 0.0,
            head_yaw: 0.0,
            hit_flash: 0.0,
            has_weapon: false,
            is_dead: false,
        };
        let bones = compute_bone_matrices(&male.skeleton, &standing);
        let model = build_model_matrix([10.0, 12.0, 0.0], &standing);
        let raw_span_y = male.bounds_max[1] - male.bounds_min[1];
        let mut skinned_min_y = f32::INFINITY;
        let mut skinned_max_y = f32::NEG_INFINITY;
        for v in &male.vertices {
            let sp = skin_point_cpu(v.pos, v.bone_indices, v.bone_weights, &bones);
            skinned_min_y = skinned_min_y.min(sp[1]);
            skinned_max_y = skinned_max_y.max(sp[1]);
            let wp = mat4_transform_point(&model, sp);
            let iso = project_iso(wp[0], wp[1], wp[2]);
            assert!(iso[0].is_finite() && iso[1].is_finite());
        }
        let skinned_span_y = skinned_max_y - skinned_min_y;
        assert!(
            skinned_span_y < raw_span_y * 0.75,
            "T-pose arms should lower: raw_span_y={raw_span_y:.3}, skinned_span_y={skinned_span_y:.3}"
        );

        // FemaleBody.x if present
        let female_path = root.join("media/models_X/skinned/FemaleBody.x");
        if female_path.is_file() {
            let female = load_x_model(&female_path).expect("FemaleBody.x should load");
            assert!(female.vertices.len() >= 500);
            assert!(female.triangle_count() >= 500);
        }

        // Real body PNG textures
        let player_tex_path =
            find_body_texture(root, &["MaleBody01a.png", "MaleBody01.png"], "malebody")
                .expect("should find MaleBody01a.png");
        let player_tex = load_png_rgba(&player_tex_path).expect("player PNG should decode");
        assert_eq!(player_tex.width, 256);
        assert_eq!(player_tex.height, 256);
        assert_eq!(player_tex.rgba.len(), 256 * 256 * 4);

        let zed_tex_path =
            find_body_texture(root, &["M_ZedBody01.png", "F_ZedBody01.png"], "zedbody")
                .expect("should find M_ZedBody01.png");
        let zed_tex = load_png_rgba(&zed_tex_path).expect("zombie PNG should decode");
        assert_eq!(zed_tex.width, 256);
        assert_eq!(zed_tex.height, 256);
        assert_eq!(zed_tex.rgba.len(), 256 * 256 * 4);
    }
}
