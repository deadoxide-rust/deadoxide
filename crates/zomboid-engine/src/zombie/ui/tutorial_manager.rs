//! zombie.ui.TutorialManager: the old tutorial's state. Its `init` and `update` do nothing; NOT PORTED: `CreateQuests`
//! (`radio`, the last IsoRadio of the cell's static updaters) and the objects nothing sets (`wife`, `gunnut`, `zombie`,
//! `tutorialStove`, `tutBuilding`: null).

/// zombie.ui.TutorialManager
#[derive(Clone, Debug, PartialEq)]
pub struct TutorialManager {
    pub active: bool,
    pub active_control_zombies: bool,
    pub target_zombies: f32,
    /// `stage`: the constant's name
    pub stage: &'static str,
    pub doors_locked: bool,
    pub barricade_count: i32,
    pub steal_control: bool,
    pub alarm_time: i32,
    pub profanity_filter: bool,
    pub timer: i32,
    pub alarm_tick_time: i32,
    pub done_first_sleep: bool,
    pub wife_killed_by_earl: bool,
    pub warned_hammer: bool,
    pub trigger_fire: bool,
    pub can_drag_wife: bool,
    pub allow_sleep: bool,
    pub skipped: bool,
    pub do_gunnut_dead_talk: bool,
    pub milling_tune: String,
}

impl Default for TutorialManager {
    /// zombie.ui.TutorialManager(): the field initialisers.
    fn default() -> Self {
        TutorialManager {
            active: false,
            active_control_zombies: false,
            target_zombies: 0.0,
            stage: "getBelt",
            doors_locked: true,
            barricade_count: 0,
            steal_control: false,
            alarm_time: 0,
            profanity_filter: false,
            timer: 0,
            alarm_tick_time: 160,
            done_first_sleep: false,
            wife_killed_by_earl: false,
            warned_hammer: false,
            trigger_fire: false,
            can_drag_wife: false,
            allow_sleep: false,
            skipped: false,
            do_gunnut_dead_talk: true,
            milling_tune: "tune1.ogg".into(),
        }
    }
}
