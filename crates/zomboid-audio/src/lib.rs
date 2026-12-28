//! `zomboid-audio`: consumes `SoundEventSnapshot` events from `zomboid-game`, resolves FMOD
//! bank/FSB5 metadata via `zomboid-engine::native::fmod`, and computes 2D isometric spatial mixes.
pub mod bank_index;
pub mod spatial;

use std::path::Path;

use anyhow::Result;
use zomboid_game::SoundEventSnapshot;

pub use bank_index::{BankIndex, EventMetadata, StreamMetadata};
pub use spatial::{compute_spatial_mix, SpatialMix, SpatialParams};

/// A sound event resolved against the loaded FMOD bank index with its computed 2D spatial mix.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSound {
    pub event: String,
    pub bank_hit: bool,
    pub mix: SpatialMix,
    pub length_ms: Option<u64>,
    pub stream: Option<StreamMetadata>,
}

/// Audio backend state holding the indexed FMOD banks and spatial mixing parameters.
#[derive(Default)]
pub struct AudioEngine {
    pub played_count: u64,
    pub last_event: Option<String>,
    banks: BankIndex,
    spatial_params: SpatialParams,
}

impl AudioEngine {
    /// Scans `game_root/media/sound/banks/` using `zomboid_engine`'s FMOD `FEV`/`FSB5`
    /// parsers and indexes all FMOD Studio events and stream metadata. Returns the number of
    /// indexed events.
    pub fn load_banks(&mut self, game_root: &Path) -> Result<usize> {
        self.banks = BankIndex::load(game_root)?;
        Ok(self.banks.event_count())
    }

    /// Returns the loaded FMOD bank index.
    pub fn bank_index(&self) -> &BankIndex {
        &self.banks
    }

    /// Returns the current spatial mixing parameters.
    pub fn spatial_params(&self) -> SpatialParams {
        self.spatial_params
    }

    /// Overrides the spatial mixing parameters.
    pub fn set_spatial_params(&mut self, params: SpatialParams) {
        self.spatial_params = params;
    }

    /// Processes sound events without listener coordinates (legacy headless hook).
    pub fn process_events(&mut self, events: &[SoundEventSnapshot]) {
        for ev in events {
            self.played_count += 1;
            self.last_event = Some(ev.event.clone());
        }
    }

    /// Resolves each `SoundEventSnapshot` against the loaded FMOD banks and computes its 2D
    /// isometric stereo `SpatialMix` relative to `listener` `(px, py, pz)`.
    pub fn process_spatial(
        &mut self,
        listener: (f32, f32, i32),
        events: &[SoundEventSnapshot],
    ) -> Vec<ResolvedSound> {
        let mut out = Vec::with_capacity(events.len());
        for ev in events {
            self.played_count += 1;
            self.last_event = Some(ev.event.clone());

            let mix = compute_spatial_mix(listener, ev, &self.spatial_params);
            let resolved = self.banks.resolve(&ev.event);
            let (event, bank_hit, length_ms, stream) = match resolved {
                Some(meta) => (
                    meta.path.clone(),
                    true,
                    Some(meta.length_ms),
                    meta.stream.clone(),
                ),
                None => (ev.event.clone(), false, None, None),
            };

            out.push(ResolvedSound {
                event,
                bank_hit,
                mix,
                length_ms,
                stream,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn sound(event: &str, x: f32, y: f32, z: i32, volume: f32) -> SoundEventSnapshot {
        SoundEventSnapshot {
            event: event.to_string(),
            x,
            y,
            z,
            volume,
        }
    }

    #[test]
    fn spatial_center_and_attenuation() {
        let params = SpatialParams::default();
        let listener = (10.0, 10.0, 0);

        let at_listener =
            compute_spatial_mix(listener, &sound("event:/Test", 10.0, 10.0, 0, 1.0), &params);
        assert!((at_listener.distance - 0.0).abs() < 1e-5);
        assert!((at_listener.gain_left - at_listener.gain_right).abs() < 1e-5);
        assert!((at_listener.gain_left - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);

        let near =
            compute_spatial_mix(listener, &sound("event:/Test", 14.0, 14.0, 0, 1.0), &params);
        let far = compute_spatial_mix(listener, &sound("event:/Test", 22.0, 22.0, 0, 1.0), &params);
        let beyond =
            compute_spatial_mix(listener, &sound("event:/Test", 50.0, 50.0, 0, 1.0), &params);

        assert!(near.distance < far.distance);
        assert!(at_listener.gain_left > near.gain_left);
        assert!(near.gain_left > far.gain_left);
        assert!(far.gain_left > 0.0);
        assert_eq!(beyond.gain_left, 0.0);
        assert_eq!(beyond.gain_right, 0.0);
    }

    #[test]
    fn spatial_isometric_panning_left_right_and_vertical() {
        let params = SpatialParams::default();
        let listener = (10.0, 10.0, 0);

        // In isometric projection, (+x, -y) is screen-right and (-x, +y) is screen-left.
        let right =
            compute_spatial_mix(listener, &sound("event:/Right", 16.0, 4.0, 0, 1.0), &params);
        assert!(right.gain_right > right.gain_left);
        assert!(right.gain_left < 1e-4);

        let left = compute_spatial_mix(listener, &sound("event:/Left", 4.0, 16.0, 0, 1.0), &params);
        assert!(left.gain_left > left.gain_right);
        assert!(left.gain_right < 1e-4);

        // Directly down-screen (+x, +y) is centered.
        let down =
            compute_spatial_mix(listener, &sound("event:/Down", 15.0, 15.0, 0, 1.0), &params);
        assert!((down.gain_left - down.gain_right).abs() < 1e-5);

        // Sound on another floor is attenuated compared to same floor at same (x, y).
        let upstairs =
            compute_spatial_mix(listener, &sound("event:/Up", 10.0, 10.0, 2, 1.0), &params);
        let same_floor =
            compute_spatial_mix(listener, &sound("event:/Same", 10.0, 10.0, 0, 1.0), &params);
        assert!(upstairs.distance > same_floor.distance);
        assert!(upstairs.gain_left < same_floor.gain_left);
        assert!((upstairs.gain_left - upstairs.gain_right).abs() < 1e-5);
    }

    #[test]
    fn graceful_load_missing_banks_and_process_events() {
        let mut engine = AudioEngine::default();
        let count = engine
            .load_banks(Path::new("/nonexistent/zomboid/root"))
            .expect("missing bank dir should succeed gracefully");
        assert_eq!(count, 0);
        assert_eq!(engine.bank_index().bank_count(), 0);

        let events = vec![sound("event:/Weapon/BaseballBatSwing", 12.0, 10.0, 0, 0.8)];
        engine.process_events(&events);
        assert_eq!(engine.played_count, 1);
        assert_eq!(
            engine.last_event.as_deref(),
            Some("event:/Weapon/BaseballBatSwing")
        );

        let resolved = engine.process_spatial((10.0, 10.0, 0), &events);
        assert_eq!(resolved.len(), 1);
        assert!(!resolved[0].bank_hit);
        assert_eq!(resolved[0].event, "event:/Weapon/BaseballBatSwing");
        assert!(resolved[0].mix.gain_right > resolved[0].mix.gain_left);
        assert_eq!(engine.played_count, 2);
    }

    #[test]
    fn load_real_game_banks_if_present() {
        let game_root = Path::new("/Users/lakomoor/ported/ProjectZomboid");
        if !game_root.join("media/sound/banks").is_dir() {
            return;
        }

        let mut engine = AudioEngine::default();
        let event_count = engine
            .load_banks(game_root)
            .expect("loading real Project Zomboid FMOD banks should succeed");
        assert!(
            event_count > 1000,
            "expected thousands of real FMOD events, got {event_count}"
        );
        assert!(
            engine.bank_index().stream_count() > 1000,
            "expected thousands of FSB5 streams, got {}",
            engine.bank_index().stream_count()
        );

        // Verify at least one indexed event resolves with FSB5 stream metadata (sample_rate, channels, length).
        let with_stream = engine
            .bank_index()
            .event_paths()
            .filter_map(|p| engine.bank_index().resolve(p))
            .find(|e| e.stream.is_some());
        if let Some(ev) = with_stream {
            let s = ev.stream.as_ref().unwrap();
            assert!(s.sample_rate > 0);
            assert!(s.channels > 0);
        }

        // Pick a real indexed event path and verify case-insensitive resolution + spatial mix.
        let sample_event = engine
            .bank_index()
            .event_paths()
            .find(|p| p.starts_with("event:/"))
            .expect("should have at least one event:/ path")
            .to_string();

        let upper_query = sample_event.to_ascii_uppercase();
        let events = vec![
            sound(&sample_event, 15.0, 5.0, 0, 0.9),
            sound(&upper_query, 5.0, 15.0, 0, 0.9),
            sound("event:/DoesNotExist/FakeSound", 10.0, 10.0, 0, 0.5),
        ];

        let resolved = engine.process_spatial((10.0, 10.0, 0), &events);
        assert_eq!(resolved.len(), 3);

        assert!(resolved[0].bank_hit);
        assert_eq!(resolved[0].event, sample_event);
        assert!(resolved[0].length_ms.is_some());
        assert!(resolved[0].mix.gain_right > resolved[0].mix.gain_left);

        assert!(resolved[1].bank_hit);
        assert_eq!(resolved[1].event, sample_event);
        assert!(resolved[1].mix.gain_left > resolved[1].mix.gain_right);

        assert!(!resolved[2].bank_hit);
        assert!(resolved[2].length_ms.is_none());
    }
}
