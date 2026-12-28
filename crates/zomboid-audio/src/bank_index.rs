//! FMOD `.bank` (`FEV ` / `FSB5`) event and stream metadata index.
//!
//! Uses `zomboid_engine::native::fmod` to parse the bank metadata headers and FSB5 sample headers
//! without reading the multi-hundred-megabyte audio payloads.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use zomboid_engine::native::fmod::fsb::Fsb5;
use zomboid_engine::native::fmod::studio::{StudioSystem, BANK_DIR};

/// Metadata for a single audio stream inside an FSB5 sample bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamMetadata {
    pub name: String,
    pub bank_name: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub samples: u32,
    pub length_ms: u64,
    pub data_offset: u64,
}

/// Indexed FMOD Studio event metadata (`event:/...`) paired with optional FSB5 stream metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMetadata {
    pub path: String,
    pub guid: [u8; 16],
    pub bank_name: String,
    pub length_ms: u64,
    pub has_sustain_points: bool,
    pub stream: Option<StreamMetadata>,
}

/// Case-insensitive index of FMOD Studio events and FSB5 streams loaded from `media/sound/banks`.
#[derive(Clone, Debug, Default)]
pub struct BankIndex {
    events: HashMap<String, EventMetadata>,
    streams: HashMap<String, StreamMetadata>,
    bank_count: usize,
    stream_count: usize,
}

impl BankIndex {
    /// Scans `game_root/media/sound/banks` and indexes all FMOD Studio events and FSB5
    /// stream headers. Missing bank directories are handled gracefully (returning an empty index).
    pub fn load(game_root: &Path) -> Result<Self> {
        let bank_dir = game_root.join(BANK_DIR);
        if !bank_dir.is_dir() {
            return Ok(Self::default());
        }

        let mut system = StudioSystem::init_banks(game_root).map_err(|e| anyhow!("{e}"))?;

        // Also pick up any additional `.bank` files in `media/sound/banks` (e.g. `radio.bank`)
        // that are not in `INIT_BANKS`, sorted deterministically by file name.
        let loaded_paths: HashSet<PathBuf> = system.paths.iter().cloned().collect();
        let mut extra_banks: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&bank_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("bank")
                    && !loaded_paths.contains(&path)
                {
                    extra_banks.push(path);
                }
            }
        }
        extra_banks.sort();
        for path in extra_banks {
            // Skip any unreadable or non-FEV extra bank gracefully rather than failing the whole load.
            let _ = system.load_bank_file(&path);
        }

        let mut index = Self {
            events: HashMap::new(),
            streams: HashMap::new(),
            bank_count: system.bank_count(),
            stream_count: 0,
        };

        // First pass: index FSB5 stream headers per bank so events can match their stream metadata.
        let mut bank_streams: Vec<HashMap<String, StreamMetadata>> =
            Vec::with_capacity(system.bank_count());
        for bank in &system.banks {
            let mut per_bank = HashMap::new();
            if let Ok(Some(fsb)) = Fsb5::open(bank) {
                for (i, s) in fsb.streams.iter().enumerate() {
                    let meta = StreamMetadata {
                        name: s.name.clone(),
                        bank_name: bank.name.clone(),
                        sample_rate: s.frequency,
                        channels: s.channels,
                        samples: s.samples,
                        length_ms: fsb.length_ms(i),
                        data_offset: s.data_offset,
                    };
                    let key = s.name.to_ascii_lowercase();
                    per_bank.entry(key.clone()).or_insert_with(|| meta.clone());
                    index.streams.entry(key).or_insert(meta);
                    index.stream_count += 1;
                }
            }
            bank_streams.push(per_bank);
        }

        // Second pass: index named Studio events from each bank.
        for (i, per_bank) in bank_streams.iter().enumerate() {
            let Ok(event_list) = system.bank_event_list(i) else {
                continue;
            };
            let Ok(details_list) = system.bank_event_details(i) else {
                continue;
            };
            let bank_name = system.banks[i].name.clone();

            for ((guid, path), details) in event_list.into_iter().zip(details_list) {
                let stream = match_stream_for_event(&path, per_bank, &index.streams);
                let key = path.to_ascii_lowercase();
                index.events.insert(
                    key,
                    EventMetadata {
                        path,
                        guid,
                        bank_name: bank_name.clone(),
                        length_ms: details.length,
                        has_sustain_points: details.has_sustain_points,
                        stream,
                    },
                );
            }
        }

        Ok(index)
    }

    /// Resolves an event path (case-insensitive). Accepts either full `event:/...` paths or
    /// relative paths without the `event:/` prefix.
    pub fn resolve(&self, event_path: &str) -> Option<&EventMetadata> {
        let lower = event_path.to_ascii_lowercase();
        if let Some(meta) = self.events.get(&lower) {
            return Some(meta);
        }
        if !lower.starts_with("event:/") {
            let prefixed = format!("event:/{lower}");
            return self.events.get(&prefixed);
        }
        None
    }

    /// Resolves an FSB5 stream by its sample name (case-insensitive).
    pub fn resolve_stream(&self, name: &str) -> Option<&StreamMetadata> {
        self.streams.get(&name.to_ascii_lowercase())
    }

    /// Number of indexed FMOD Studio events.
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// Total number of FSB5 audio streams discovered across all loaded banks.
    pub fn stream_count(&self) -> usize {
        self.stream_count
    }

    /// Number of `.bank` files loaded.
    pub fn bank_count(&self) -> usize {
        self.bank_count
    }

    /// Iterator over all indexed FMOD event paths.
    pub fn event_paths(&self) -> impl Iterator<Item = &str> {
        self.events.values().map(|e| e.path.as_str())
    }
}

/// Best-effort match of an FMOD event path (e.g. `event:/Weapon/BaseballBatSwing`) to an FSB5
/// stream header by leaf name.
fn match_stream_for_event(
    event_path: &str,
    bank_streams: &HashMap<String, StreamMetadata>,
    all_streams: &HashMap<String, StreamMetadata>,
) -> Option<StreamMetadata> {
    let leaf = event_path.rsplit('/').next()?.to_ascii_lowercase();
    if let Some(s) = bank_streams.get(&leaf) {
        return Some(s.clone());
    }
    if let Some(s) = all_streams.get(&leaf) {
        return Some(s.clone());
    }
    // Common FMOD variation suffix (e.g. `<name>1` or `<name>_01`).
    for suffix in ["1", "01", "_1", "_01"] {
        let candidate = format!("{leaf}{suffix}");
        if let Some(s) = bank_streams.get(&candidate) {
            return Some(s.clone());
        }
    }
    None
}
