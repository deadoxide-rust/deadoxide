//! Periodic logical resource accounting; not driver or allocator residency.
use crate::{byte_cache::CacheStats, DesktopPlayer, Live, Scene};
use std::{
    io::{BufWriter, Write},
    path::Path,
    time::{Duration, Instant},
};
use zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata;
const CACHES: [&str; 9] = [
    "outfit_texture",
    "body_texture",
    "outfit_geometry",
    "legacy_depth_sheet",
    "legacy_depth_tile",
    "legacy_depth_crop",
    "page_depth_sheet",
    "page_depth_tile",
    "page_depth_crop",
];
pub struct ResourceProfiler {
    file: BufWriter<std::fs::File>,
    start: Instant,
    next: Instant,
}
impl ResourceProfiler {
    pub fn new(path: &Path) -> std::io::Result<Self> {
        let mut file = BufWriter::new(std::fs::File::create(path)?);
        write!(file,"elapsed_s,frame,actor_slots,live_actors,pending_publications,pending_visuals,foreground_chunks,foreground_parked,foreground_dirty,foreground_pending_save,atlas_rgba_capacity,atlas_alpha_capacity,decoded_pages_bytes,decoded_pages_budget,decoded_pages_entries,decoded_pages_hits,decoded_pages_misses,decoded_pages_evictions,gpu_page_bytes,gpu_page_budget,gpu_page_count,gpu_page_pinned,gpu_page_evictions,fbo_bytes,fbo_pages,fbo_pool_pages,fbo_evictions,parent_depth_bytes,depth_ready_bytes,assigned_depth_bytes,unique_mesh_count,unique_mesh_bytes,unshared_mesh_bytes,character_instances,character_dynamic_bytes,character_texture_bytes,character_depth_bytes,shared_header_count,shared_header_bytes,shared_tile_definition_bytes,header_mismatches,tile_definition_mismatches")?;
        for name in CACHES {
            for suffix in ["bytes", "budget", "entries", "hits", "misses", "evictions"] {
                write!(file, ",{name}_{suffix}")?;
            }
        }
        writeln!(file)?;
        let start = Instant::now();
        Ok(Self {
            file,
            start,
            next: start,
        })
    }
    pub fn due(&self) -> bool {
        Instant::now() >= self.next
    }
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn record(
        &mut self,
        frame: u64,
        scene: &Scene,
        l: &Live,
        player: Option<&DesktopPlayer>,
        slots: usize,
        pending: usize,
        metadata: Option<&SharedWorldMetadata>,
    ) -> std::io::Result<()> {
        let now = Instant::now();
        self.next = now + Duration::from_secs(1);
        let (chunks, parked, dirty, save, alpha) = scene.memory_counts();
        let decoded = scene
            .shared_decoded_pages()
            .map_or_else(Default::default, |c| c.stats());
        let mut caches = [CacheStats::default(); 9];
        let mut instances = crate::character_renderer::InstanceResources::default();
        let (meshes, mesh_bytes) = l.character_renderer.as_ref().map_or((0, 0), |r| {
            instances.add(r.instance_resources());
            r.mesh_resources()
        });
        let mut visuals = 0;
        if let Some(z) = &l.zombie_renderers {
            instances.add(z.resource_stats());
            caches[..3].copy_from_slice(&z.cache_stats());
            visuals = z.pending_visuals();
        }
        let (pages, fbo, parent, ready, assigned) =
            l.gfx
                .world_depth
                .as_ref()
                .map_or_else(Default::default, |d| {
                    caches[3..].copy_from_slice(&d.depth_cache_stats());
                    (
                        d.page_stats(),
                        d.cache_stats(),
                        d.parent_depth_bytes(),
                        d.depth_ready_bytes(),
                        d.assigned_depth_bytes(),
                    )
                });
        let meta = metadata.map_or_else(Default::default, SharedWorldMetadata::stats);
        write!(
            self.file,
            "{:.3}",
            now.duration_since(self.start).as_secs_f64()
        )?;
        let values = [
            frame,
            slots as u64,
            player.map_or(0, |p| p.live_zombie_actors().count()) as u64,
            pending as u64,
            visuals as u64,
            chunks as u64,
            parked as u64,
            dirty as u64,
            save as u64,
            scene.atlas.rgba.capacity() as u64,
            alpha as u64,
            decoded.resident_bytes as u64,
            decoded.budget_bytes as u64,
            decoded.resident_pages as u64,
            decoded.hits,
            decoded.misses,
            decoded.evictions,
            pages.resident_bytes as u64,
            pages.budget_bytes as u64,
            pages.resident_pages as u64,
            pages.pinned_pages as u64,
            pages.evictions,
            fbo.resident_bytes,
            fbo.resident_pages as u64,
            fbo.pooled_pages as u64,
            fbo.evictions,
            parent,
            ready as u64,
            assigned as u64,
            meshes as u64,
            mesh_bytes,
            instances.geometry_bytes,
            instances.instances as u64,
            instances.dynamic_bytes,
            instances.texture_bytes,
            instances.depth_bytes,
            meta.shared_header_count as u64,
            meta.shared_header_bytes as u64,
            meta.shared_tile_definitions_bytes as u64,
            meta.header_mismatches as u64,
            meta.tile_definition_mismatches as u64,
        ];
        for value in values {
            write!(self.file, ",{value}")?;
        }
        for c in caches {
            write!(
                self.file,
                ",{},{},{},{},{},{}",
                c.bytes, c.budget, c.entries, c.hits, c.misses, c.evictions
            )?;
        }
        writeln!(self.file)?;
        self.file.flush()
    }
}
