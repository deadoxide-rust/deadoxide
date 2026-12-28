//! Asynchronous GPU timestamps for the main render encoder. Other submissions
//! (streaming uploads and UI) are not included in this measurement.
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    sync::mpsc,
};
const QUERIES: u32 = 4;
const BYTES: u64 = QUERIES as u64 * 8;
const SLOTS: usize = 8;
struct Slot {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    pending: Option<(u64, mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>)>,
}
pub struct GpuProfiler {
    slots: Vec<Slot>,
    active: Option<(usize, u64)>,
    /// `--gpu-profile`
    out: Option<BufWriter<File>>,
    period: f64,
    dropped: u64,
}
pub fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
    let required =
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    if adapter.features().contains(required) {
        required
    } else {
        wgpu::Features::empty()
    }
}
impl GpuProfiler {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: Option<&Path>,
    ) -> std::io::Result<Option<Self>> {
        let mut out = path.map(File::create).transpose()?.map(BufWriter::new);
        if let Some(out) = &mut out {
            writeln!(
                out,
                "frame,status,world_ms,characters_ms,translucent_and_markers_ms,render_encoder_span_ms"
            )?;
        }
        if !device.features().contains(
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        ) {
            if let Some(out) = &mut out {
                writeln!(out, ",unsupported,,,,")?;
                out.flush()?;
            }
            return Ok(None);
        }
        let slots = (0..SLOTS)
            .map(|_| Slot {
                query: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("frame timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: QUERIES,
                }),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("timestamp resolve"),
                    size: BYTES,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                read: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("timestamp readback"),
                    size: BYTES,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                pending: None,
            })
            .collect();
        Ok(Some(Self {
            slots,
            active: None,
            out,
            period: f64::from(queue.get_timestamp_period()),
            dropped: 0,
        }))
    }
    pub fn collect(&mut self, device: &wgpu::Device) {
        if let Err(e) = device.poll(wgpu::PollType::Poll) {
            log::warn!("GPU timestamp poll: {e}");
        }
        for slot in &mut self.slots {
            let Some((frame, rx)) = &slot.pending else {
                continue;
            };
            let frame = *frame;
            let result = match rx.try_recv() {
                Ok(r) => r.is_ok(),
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => false,
            };
            let row = if result {
                let times = slot
                    .read
                    .slice(..)
                    .get_mapped_range()
                    .ok()
                    .and_then(|view| {
                        let values: Vec<u64> = view
                            .as_chunks::<8>()
                            .0
                            .iter()
                            .map(|b| u64::from_ne_bytes(*b))
                            .collect();
                        durations(&values, self.period)
                    });
                slot.read.unmap();
                match times {
                    Some([a, b, c, total]) => {
                        for (name, ms) in [
                            ("GPU world", a),
                            ("GPU models", b),
                            ("GPU glass, fog, weather", c),
                        ] {
                            zomboid_engine::perf::note(name, ms);
                        }
                        format!("{frame},ok,{a:.6},{b:.6},{c:.6},{total:.6}")
                    }
                    None => format!("{frame},invalid_timestamp,,,,"),
                }
            } else {
                format!("{frame},map_failed,,,,")
            };
            slot.pending = None;
            write_row(&mut self.out, &row);
        }
    }
    pub fn begin(&mut self, device: &wgpu::Device, frame: u64) {
        self.collect(device);
        self.active = self
            .slots
            .iter()
            .position(|s| s.pending.is_none())
            .map(|i| (i, frame));
        if self.active.is_none() {
            self.dropped += 1;
            write_row(&mut self.out, &format!("{frame},ring_full,,,,"));
        }
    }
    pub fn mark(&self, enc: &mut wgpu::CommandEncoder, index: u32) {
        if let Some((i, _)) = self.active {
            enc.write_timestamp(&self.slots[i].query, index);
        }
    }
    pub fn resolve(&self, enc: &mut wgpu::CommandEncoder) {
        if let Some((i, _)) = self.active {
            let slot = &self.slots[i];
            enc.resolve_query_set(&slot.query, 0..QUERIES, &slot.resolve, 0);
            enc.copy_buffer_to_buffer(&slot.resolve, 0, &slot.read, 0, BYTES);
        }
    }
    pub fn submitted(&mut self) {
        if let Some((i, frame)) = self.active.take() {
            let slot = &mut self.slots[i];
            let (tx, rx) = mpsc::channel();
            slot.read
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
            slot.pending = Some((frame, rx));
        }
    }
    pub fn shutdown(&mut self, device: &wgpu::Device) {
        // Only after the interactive event loop has stopped.
        if let Err(e) = device.poll(wgpu::PollType::wait_indefinitely()) {
            log::warn!("GPU profiler shutdown: {e}");
        }
        self.collect(device);
        for slot in &mut self.slots {
            if let Some((frame, _)) = slot.pending.take() {
                write_row(&mut self.out, &format!("{frame},shutdown_pending,,,,"));
            }
        }
        if let Some(out) = &mut self.out {
            if let Err(e) = out.flush() {
                log::error!("GPU profile flush: {e}");
            }
            println!("GPU profile ring-full samples: {}", self.dropped);
        }
    }
}
fn write_row(out: &mut Option<BufWriter<File>>, row: &str) {
    if let Some(Err(e)) = out.as_mut().map(|out| writeln!(out, "{row}")) {
        log::error!("GPU profile output: {e}");
    }
}
fn durations(t: &[u64], period: f64) -> Option<[f64; 4]> {
    if t.len() != 4 || !period.is_finite() || period <= 0.0 {
        return None;
    }
    let ms = |a: u64, b: u64| b.checked_sub(a).map(|d| d as f64 * period / 1e6);
    Some([
        ms(t[0], t[1])?,
        ms(t[1], t[2])?,
        ms(t[2], t[3])?,
        ms(t[0], t[3])?,
    ])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converts_native_ticks() {
        assert_eq!(
            durations(&[100, 200, 400, 500], 10_000.0),
            Some([1., 2., 1., 4.])
        );
        assert!(durations(&[100, 50, 400, 500], 1.).is_none());
    }
}
