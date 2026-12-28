//! Batch subtexture transfers with a single aligned staging allocation and
//! command submission. No atlas repack or change to source texels.
pub struct TextureRect<'a> {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub bytes: &'a [u8],
}

/// Soft per-frame transfer limits use the actual aligned staging byte size.
/// One indivisible large rectangle is always admitted to avoid starvation.
pub fn batch_end(
    patches: &[zomboid_content::atlas::AtlasPatch],
    start: usize,
    bytes: usize,
    count: usize,
) -> usize {
    let mut end = start;
    let mut total = 0usize;
    while let Some(p) = patches.get(end) {
        let row = (p.width as usize).saturating_mul(4).saturating_add(255) & !255;
        let size = row.saturating_mul(p.height as usize);
        if end > start && (end - start >= count || total.saturating_add(size) > bytes) {
            break;
        }
        total = total.saturating_add(size);
        end += 1;
    }
    end
}

struct CopyRect {
    layer: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    offset: u64,
    stride: u32,
}

fn layout(bpp: u32, rects: &[TextureRect<'_>]) -> Result<(usize, Vec<CopyRect>), String> {
    let mut total = 0usize;
    let mut copies = Vec::with_capacity(rects.len());
    for r in rects {
        if r.width == 0 || r.height == 0 || bpp == 0 {
            return Err("empty texture upload".into());
        }
        let row = r
            .width
            .checked_mul(bpp)
            .ok_or("texture upload row overflow")?;
        let stride = row
            .checked_add(255)
            .ok_or("texture upload stride overflow")?
            & !255;
        let length = (row as usize)
            .checked_mul(r.height as usize)
            .ok_or("texture upload size overflow")?;
        if length != r.bytes.len() {
            return Err("texture upload length mismatch".into());
        }
        let offset = total;
        let padded = (stride as usize)
            .checked_mul(r.height as usize)
            .and_then(|n| offset.checked_add(n))
            .ok_or("texture staging size overflow")?;
        total = padded;
        copies.push(CopyRect {
            layer: r.layer,
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
            offset: offset as u64,
            stride,
        });
    }
    Ok((total, copies))
}

fn fill(
    bpp: u32,
    rects: &[TextureRect<'_>],
    copies: &[CopyRect],
    mut write: impl FnMut(usize, &[u8]),
) {
    for (r, c) in rects.iter().zip(copies) {
        let row = r.width as usize * bpp as usize;
        let offset = c.offset as usize;
        if row == c.stride as usize {
            write(offset, r.bytes);
        } else {
            for (y, src) in r.bytes.chunks_exact(row).enumerate() {
                let dst = offset + y * c.stride as usize;
                write(dst, src);
            }
        }
    }
}

#[cfg(test)]
fn pack<'a>(
    bpp: u32,
    rects: impl IntoIterator<Item = TextureRect<'a>>,
) -> Result<(Vec<u8>, Vec<CopyRect>), String> {
    let rects: Vec<_> = rects.into_iter().collect();
    let (size, copies) = layout(bpp, &rects)?;
    let mut data = vec![0; size];
    fill(bpp, &rects, &copies, |offset, src| {
        data[offset..offset + src.len()].copy_from_slice(src)
    });
    Ok((data, copies))
}

pub fn upload_rects<'a>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    bpp: u32,
    rects: impl IntoIterator<Item = TextureRect<'a>>,
) -> Result<(), String> {
    let rects: Vec<_> = rects.into_iter().collect();
    let (size, copies) = layout(bpp, &rects)?;
    if copies.is_empty() {
        return Ok(());
    }
    let extent = texture.size();
    if copies.iter().any(|r| {
        r.layer >= extent.depth_or_array_layers
            || r.x.checked_add(r.width).is_none_or(|x| x > extent.width)
            || r.y.checked_add(r.height).is_none_or(|y| y > extent.height)
    }) {
        return Err("texture upload outside extent".into());
    }
    if size as u64 > device.limits().max_buffer_size {
        return Err("texture staging buffer exceeds device limits".into());
    }
    // A newly mapped buffer is zero-initialized by WebGPU. Write directly
    // into its aligned rows instead of allocating and copying a CPU Vec.
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stream texture upload batch"),
        size: size as u64,
        usage: wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: true,
    });
    {
        let mut mapped = staging
            .slice(..)
            .get_mapped_range_mut()
            .map_err(|e| format!("texture staging mapping: {e}"))?;
        fill(bpp, &rects, &copies, |offset, src| {
            mapped
                .slice(offset..offset + src.len())
                .copy_from_slice(src)
        });
    }
    staging.unmap();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("stream texture upload batch"),
    });
    for r in copies {
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: r.offset,
                    bytes_per_row: Some(r.stride),
                    rows_per_image: Some(r.height),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: r.x,
                    y: r.y,
                    z: r.layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: r.width,
                height: r.height,
                depth_or_array_layers: 1,
            },
        );
    }
    queue.submit([encoder.finish()]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_limits_account_for_padding_and_never_starve() {
        use zomboid_content::atlas::AtlasPatch;
        let make = |width, height| AtlasPatch {
            layer: 0,
            x: 0,
            y: 0,
            width,
            height,
            rgba: Vec::new(),
        };
        let patches = [make(1, 4), make(1, 4), make(256, 20)];
        assert_eq!(batch_end(&patches, 0, 1024, 128), 1);
        assert_eq!(batch_end(&patches, 0, 4096, 1), 1);
        assert_eq!(batch_end(&patches, 2, 1, 1), 3);
        assert_eq!(batch_end(&patches, 3, 1, 1), 3);
    }
    #[test]
    fn preserves_texels_and_aligned_offsets() {
        let (data, copies) = pack(
            1,
            [
                TextureRect {
                    layer: 0,
                    x: 5,
                    y: 6,
                    width: 3,
                    height: 2,
                    bytes: &[1, 2, 3, 4, 5, 6],
                },
                TextureRect {
                    layer: 1,
                    x: 1,
                    y: 2,
                    width: 2,
                    height: 1,
                    bytes: &[7, 8],
                },
            ],
        )
        .unwrap();
        assert_eq!(copies[0].stride, 256);
        assert_eq!(copies[1].offset, 512);
        assert_eq!(&data[..3], &[1, 2, 3]);
        assert_eq!(&data[256..259], &[4, 5, 6]);
        assert_eq!(&data[512..514], &[7, 8]);
        assert!(data[3..256].iter().all(|v| *v == 0));
        assert!(pack(
            4,
            [TextureRect {
                layer: 0,
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                bytes: &[1]
            }]
        )
        .is_err());
    }
}
