//! A command/resource cache, NOT a chunk color/depth FBO.
//!
//! FBORenderChunkManager.getFullRenderChunk/addToStore recycle original
//! per-size FBOs. Here the retained resources are instance buffers only.
//! FBORenderLevels.NLevels caches dirty flags and separate translucent
//! passes; the current direct renderer lacks those original pass boundaries.
//! A flattened color+nearest-depth image cannot reproduce arbitrary
//! interleaved alpha/depth draws. Replaying identical commands into the
//! original render pass retains each sprite's real depth and blend order.
//!
//! A faithful pixel cache needs the FBORenderCell.renderOneChunk opaque
//! admission and separate translucentFloor/NonFloor passes, chunk-local
//! depth from IsoDepthHelper, FBORenderLevels' two-level bounds (including
//! jumbo tree overhangs), zoom-specific raster sizes, dirty masks, and
//! chunkShader.frag's local-depth-plus-chunkDepth composite with the original
//! premultiplied color blending. Then a GPU oracle must compare all these
//! passes against original Java, including equal depth and zoom changes.
use std::ops::Range;

const MAX_POOL_BYTES: usize = 32 * 1024 * 1024;
const MAX_POOL_BUFFERS: usize = 32;
/// Keep cache creation spread over frames rather than recording every newly
/// visible band at once after a teleport. This is a renderer policy, not
/// a constant from the Java game.
pub(super) const BUNDLE_BUILD_BUDGET: usize = 4;

#[derive(Default)]
pub(super) struct BufferPool {
    buffers: Vec<(usize, wgpu::Buffer)>,
    bytes: usize,
}

fn best_fit(sizes: impl Iterator<Item = usize>, needed: usize) -> Option<usize> {
    sizes
        .enumerate()
        .filter(|(_, size)| *size >= needed && *size <= needed.saturating_mul(2))
        .min_by_key(|(_, size)| *size)
        .map(|(index, _)| index)
}

impl BufferPool {
    pub(super) fn acquire(
        &mut self,
        device: &wgpu::Device,
        needed: usize,
    ) -> (wgpu::Buffer, usize) {
        let capacity = needed.next_power_of_two();
        if let Some(i) = best_fit(self.buffers.iter().map(|(size, _)| *size), capacity) {
            let (size, buffer) = self.buffers.swap_remove(i);
            self.bytes -= size;
            return (buffer, size);
        }
        (
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("shared depth band"),
                size: capacity as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            capacity,
        )
    }

    /// A retired band has no retained CPU-side command bundle referencing it.
    /// As with ordinary queue.write_buffer, sync is between submitted frames.
    pub(super) fn release(&mut self, buffer: wgpu::Buffer, capacity: usize) {
        if capacity > MAX_POOL_BYTES
            || self.buffers.len() >= MAX_POOL_BUFFERS
            || self.bytes.saturating_add(capacity) > MAX_POOL_BYTES
        {
            return;
        }
        self.bytes += capacity;
        self.buffers.push((capacity, buffer));
    }
}

/// Track one exact ordered visibility pattern per band. A one-frame pattern
/// uses the direct path, avoiding needless bundle creation while scrolling.
#[derive(Default)]
struct Pattern {
    ranges: Vec<Range<u32>>,
    seen: bool,
}
impl Pattern {
    fn observe(&mut self, ranges: &[Range<u32>]) -> bool {
        if self.seen && self.ranges == ranges {
            return true;
        }
        self.ranges.clear();
        self.ranges.extend_from_slice(ranges);
        self.seen = true;
        false
    }
}

#[derive(Default)]
pub(super) struct BandCommands {
    pattern: Pattern,
    bundle: Option<wgpu::RenderBundle>,
}
impl BandCommands {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Build lazily for a repeated range pattern and only within budget.
    /// Vertex data and uniform contents remain live GPU buffers. Replacing
    /// the vertex buffer or atlas bind group MUST clear this cache; updating
    /// their contents in place is safe as the bundle replays the same draws.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        pipeline: &wgpu::RenderPipeline,
        bind: &wgpu::BindGroup,
        vertices: &wgpu::Buffer,
        ranges: &[Range<u32>],
        budget: &mut usize,
    ) {
        if !self.pattern.observe(ranges) {
            self.bundle = None;
            return;
        }
        if self.bundle.is_some() || *budget == 0 || ranges.is_empty() {
            return;
        }
        let mut enc = device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
            label: Some("cached world depth band commands"),
            color_formats: &[Some(format)],
            depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                format: wgpu::TextureFormat::Depth32Float,
                depth_read_only: false,
                stencil_read_only: true,
            }),
            sample_count: 1,
            multiview: None,
        });
        enc.set_pipeline(pipeline);
        enc.set_bind_group(0, bind, &[]);
        enc.set_vertex_buffer(0, vertices.slice(..));
        for range in ranges {
            enc.draw(0..4, range.clone());
        }
        self.bundle = Some(enc.finish(&wgpu::RenderBundleDescriptor {
            label: Some("cached world depth band"),
        }));
        *budget -= 1;
    }

    pub(super) fn get(&self, ranges: &[Range<u32>]) -> Option<&wgpu::RenderBundle> {
        if self.pattern.seen && self.pattern.ranges == ranges {
            self.bundle.as_ref()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pool_best_fit_avoids_excess_capacity() {
        assert_eq!(best_fit([64, 1024, 256, 128].into_iter(), 100), Some(3));
        assert_eq!(best_fit([64, 512].into_iter(), 100), None);
        assert_eq!(best_fit([128, 128, 256].into_iter(), 128), Some(0));
    }
    #[test]
    #[allow(clippy::single_range_in_vec_init)] // `&[0..16]` is a list holding one range, as meant
    fn cache_requires_exact_ordered_repeated_ranges() {
        let mut p = Pattern::default();
        assert!(!p.observe(&[0..8, 12..16]));
        assert!(p.observe(&[0..8, 12..16]));
        assert!(!p.observe(&[12..16, 0..8]));
        assert!(p.observe(&[12..16, 0..8]));
        assert!(!p.observe(&[0..16]));
        assert!(!Pattern::default().observe(&[0..16]));
    }
    #[test]
    fn flattening_interleaved_translucent_chunks_loses_painter_order() {
        // At one pixel, depths decrease in draw order. All three fragments
        // pass LessEqual. A1 and A2 belong to the same chunk; B is between.
        let over =
            |dst: [f32; 3], src: [f32; 3]| std::array::from_fn(|i| dst[i] * 0.5 + src[i] * 0.5);
        let red = [1., 0., 0.];
        let green = [0., 1., 0.];
        let blue = [0., 0., 1.];
        let direct = over(over(over([0.; 3], red), green), blue);
        // Flattened chunk A has alpha .75 and premultiplied color
        // [.25,0,.5]. Its nearest depth is A2's depth. Drawing it first
        // rejects B by depth; drawing it last attenuates B by .25, not .5.
        let cached_a_then_b = [0.25, 0., 0.5];
        let b_then_cached_a = [0.25, 0.125, 0.5];
        assert_eq!(direct, [0.125, 0.25, 0.5]);
        assert_ne!(direct, cached_a_then_b);
        assert_ne!(direct, b_then_cached_a);
    }
}
