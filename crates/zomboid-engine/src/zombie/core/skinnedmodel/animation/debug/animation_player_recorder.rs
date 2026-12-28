//! zombie.core.skinnedmodel.animation.debug.AnimationPlayerRecorder: its switches, which an outside tool sets by writing
//! `messaging/Trigger_AnimationRecorder.xml`. NOT PORTED: the recording itself.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::zombie::util::pz_xml_util::{jaxb_parse_boolean, parse_xml};

/// The static fields of AnimationPlayerRecorder, with DebugFileWatcher's part for its one file.
#[derive(Debug, Default)]
pub struct AnimationPlayerRecorder {
    pub active_all: bool,
    pub discard: bool,
    pub selected_tab_id: Option<String>,
    /// setAnimationRecordingTriggerWatcher's path
    watched: Option<PathBuf>,
    last_modified: Option<SystemTime>,
    /// When DebugFileWatcher saw the change
    changed: Option<Instant>,
}

impl AnimationPlayerRecorder {
    /// AnimationPlayerRecorder.initMessaging: once per run, watch the trigger file of `messaging_dir`.
    pub fn init_messaging(&mut self, messaging_dir: &Path) {
        if self.watched.is_none() {
            let file = messaging_dir.join("Trigger_AnimationRecorder.xml");
            self.last_modified = modified(&file);
            self.watched = Some(file);
        }
    }

    /// zombie.DebugFileWatcher.update for the trigger file: a change is read two seconds after the last one. The
    /// original asks the system's watch service; this looks at the file's time.
    pub fn update(&mut self, now: Instant) -> Result<(), String> {
        let Some(file) = &self.watched else {
            return Ok(());
        };
        let time = modified(file);
        if time != self.last_modified {
            self.last_modified = time;
            self.changed = time.map(|_| now);
        }
        match self.changed {
            Some(at) if at + Duration::from_secs(2) <= now => {
                self.changed = None;
                let file = file.clone();
                self.on_trigger(&file)
            }
            _ => Ok(()),
        }
    }

    /// AnimationPlayerRecorder.onTrigger_setAnimationRecorderTriggerFile, after GenericPredicatedFileWatcherCallback
    /// has read the file; one it cannot read changes nothing.
    pub fn on_trigger(&mut self, xml_file: &Path) -> Result<(), String> {
        let root = parse_xml(xml_file)?;
        if root.name != "triggerSetAnimationRecorderFile" {
            return Err(format!("unexpected element {}", root.name));
        }
        // TriggerSetAnimationRecorderFile
        let (mut recording, mut discard, mut tab) = (false, false, None);
        for e in root.elements() {
            match e.name.as_str() {
                "isRecording" => recording = jaxb_parse_boolean(&e.text()).unwrap_or(recording),
                "discard" => discard = jaxb_parse_boolean(&e.text()).unwrap_or(discard),
                "selectedTabId" => tab = Some(e.text()),
                _ => {}
            }
        }
        self.active_all = recording;
        self.discard = discard;
        self.selected_tab_id = tab;
        Ok(())
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}
