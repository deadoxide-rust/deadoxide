//! zombie.core.Core: the font size option and the version strings (the rest of the class is not ported).
use crate::zombie::core::math::pz_math;

/// zombie.core.Core.getOptionFontSizeReal: the font size option (1..6), where 6 ("auto") picks 1..5 from the screen
/// height: `floor((height - 1080) / 132f) + 1` clamped to 0..10, then 0 → 1, 1 → 2, 2-3 → 3, 4-6 → 4, 7-10 → 5.
pub fn get_option_font_size_real(option_font_size: i32, screen_height: i32) -> i32 {
    let mut size = option_font_size;
    if size == 6 {
        let scale = pz_math::floor(screen_height.wrapping_sub(1080) as f32 / 132.0) as i32 + 1;
        let scale_clamp = pz_math::clamp_i32(scale, 0, 10);
        match scale_clamp {
            0 => size = 1,
            1 => size = 2,
            2 | 3 => size = 3,
            4..=6 => size = 4,
            7..=10 => size = 5,
            _ => {}
        }
    }
    size
}

/// zombie.core.Core.gameVersion
pub const GAME_VERSION: &str = "42.23.0";

/// The git revision `Core.getGitRevisionString()` and `getGitSha()` return when `Core.IS_DEV` is false (the
/// game's own value).
pub const GIT_REVISION: &str = "bda9fe80f6";

/// zombie.core.Core.getGameAndBuildVersion: `gameVersion.toString()`.
pub fn get_game_and_build_version() -> String {
    GAME_VERSION.to_owned()
}

thread_local! {
    /// `IntegrityReport.current() != null`
    static INTEGRITY_PUBLISHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// zombie.core.IntegrityReport.collectInBackground, which MainScreenState starts: the report is published. PLACEHOLDER:
/// the verification of the jar, the class path and the agents is not ported (the port runs none of them); the
/// report is taken as the original game's, whose summary is empty.
pub fn publish_integrity_report() {
    INTEGRITY_PUBLISHED.set(true);
}

/// zombie.core.Core.getVersion: `getVersionNumber() + " " + getGitRevisionString()`, then
/// `IntegrityReport.currentSummary()` when it is not empty ("integrity=pending" before a report is published).
pub fn get_version() -> String {
    let version = format!("{} {GIT_REVISION}", get_game_and_build_version());
    if INTEGRITY_PUBLISHED.get() {
        version
    } else {
        version + " integrity=pending"
    }
}

/// zombie.core.Core.getBulletVersion: `Bullet.getPZBulletVersion()`, a native of the game's libPZBullet. MEASURED
/// (LuaGameProbe's MainScreen.version "pzBullet(1.0.0.28)"), not computed: the library is not ported.
pub const BULLET_VERSION: &str = "1.0.0.28";

/// zombie.core.Core.KeyBinding: `record KeyBinding(String name, int keyValue, int altKey, boolean shift, boolean ctrl,
/// boolean alt)`; the derived `equals` compares every component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub name: String,
    pub key_value: i32,
    pub alt_key: i32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl KeyBinding {
    /// zombie.core.Core.KEYBINDING_EMPTY: `new KeyBinding("empty", 0, 0, false, false, false)`.
    pub fn empty() -> KeyBinding {
        KeyBinding {
            name: "empty".into(),
            key_value: 0,
            alt_key: 0,
            shift: false,
            ctrl: false,
            alt: false,
        }
    }
}

/// The key binding tables of zombie.core.Core: `keyMaps` and `keyBindingByKeyValue`.
#[derive(Clone, Default)]
pub struct KeyMaps {
    key_maps: std::collections::HashMap<Option<String>, KeyBinding>,
    key_binding_by_key_value: std::collections::HashMap<i32, Vec<KeyBinding>>,
}

impl KeyMaps {
    /// zombie.core.Core.reinitKeyMaps.
    pub fn reinit(&mut self) {
        self.key_maps = std::collections::HashMap::new();
        self.key_binding_by_key_value.clear();
    }

    /// zombie.core.Core.getKeyBinding(String): `keyMaps.getOrDefault(keyName, KEYBINDING_EMPTY)`.
    pub fn get_key_binding(&self, key_name: Option<&str>) -> KeyBinding {
        self.key_maps
            .get(&key_name.map(str::to_string))
            .cloned()
            .unwrap_or_else(KeyBinding::empty)
    }

    /// zombie.input.GameKeyboard.whichKeyDown(String), 0 when the binding is not held. `down`: a key code or, from
    /// 10000 up, a mouse button.
    pub fn which_key_down(&self, name: &str, down: impl Fn(i32) -> bool) -> i32 {
        let b = self.get_key_binding(Some(name));
        let button = |n: i32| Ok::<_, std::convert::Infallible>(down(10000 + n));
        let Ok(invalid) = self.invalid_binding_shift_ctrl(&b, &down, button);
        if invalid {
            0
        } else if down(b.key_value) {
            b.key_value
        } else if down(b.alt_key) {
            b.alt_key
        } else {
            0
        }
    }

    /// Whether the binding exists (the scripts load the bindings after the start).
    pub fn has_binding(&self, name: &str) -> bool {
        self.key_maps.contains_key(&Some(name.to_string()))
    }

    /// zombie.core.Core.addKeyBinding(String, int, int, boolean, boolean, boolean).
    pub fn add_key_binding(
        &mut self,
        key_name: Option<&str>,
        key: i32,
        alt_key: i32,
        shift: bool,
        ctrl: bool,
        alt: bool,
    ) {
        let binding = KeyBinding {
            name: key_name.unwrap_or("null").to_string(),
            key_value: key,
            alt_key,
            shift,
            ctrl,
            alt,
        };
        let previous = self
            .key_maps
            .insert(key_name.map(str::to_string), binding.clone());
        if let Some(previous) = previous {
            if let Some(list) = self.key_binding_by_key_value.get_mut(&previous.key_value) {
                if let Some(i) = list.iter().position(|b| *b == previous) {
                    list.remove(i);
                }
            }
        }
        let list = self.key_binding_by_key_value.entry(key).or_default();
        if !list.contains(&binding) {
            list.push(binding);
        }
    }

    /// zombie.core.Core.invalidBindingShiftCtrl: whether the binding's modifiers rule the key out. `key_down_raw` is
    /// GameKeyboard.isKeyDownRaw, `button_down_ui_check` Mouse.isButtonDownUICheck (it can fail: a branch not
    /// ported). `other != keyB` is a reference test in Java; a list holds no two equal records (addKeyBinding's
    /// `contains`), so value inequality picks the same entries.
    pub fn invalid_binding_shift_ctrl<E>(
        &self,
        key_b: &KeyBinding,
        key_down_raw: impl Fn(i32) -> bool,
        mut button_down_ui_check: impl FnMut(i32) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let shift_down = key_down_raw(42) || key_down_raw(54);
        let ctrl_down = key_down_raw(29) || key_down_raw(157);
        let alt_down = key_down_raw(56) || key_down_raw(184);
        if key_b.alt_key >= 10000 && button_down_ui_check(key_b.alt_key - 10000)? {
            return Ok(false);
        }
        if key_b.key_value >= 10000 && button_down_ui_check(key_b.key_value - 10000)? {
            return Ok(false);
        }
        if key_b.key_value == 0 && key_b.alt_key == 0 {
            return Ok(true);
        }
        if key_b.key_value == 42 || key_b.key_value == 54 {
            return Ok(!shift_down);
        }
        if key_b.key_value == 29 || key_b.key_value == 157 {
            return Ok(!ctrl_down);
        }
        if key_b.key_value == 56 || key_b.key_value == 184 {
            return Ok(!alt_down);
        }
        if (key_b.shift && !shift_down) || (key_b.ctrl && !ctrl_down) || (key_b.alt && !alt_down) {
            return Ok(true);
        }
        let Some(list) = self.key_binding_by_key_value.get(&key_b.key_value) else {
            return Ok(false);
        };
        for other in list {
            if other != key_b
                && (other.shift != key_b.shift
                    || other.ctrl != key_b.ctrl
                    || other.alt != key_b.alt)
            {
                let matches_input =
                    key_b.shift == shift_down && key_b.ctrl == ctrl_down && key_b.alt == alt_down;
                let other_matches_input =
                    other.shift == shift_down && other.ctrl == ctrl_down && other.alt == alt_down;
                if !matches_input && other_matches_input {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// zombie.core.Core.isKey(String, Integer): `invalidBindingShiftCtrl(keyB) ? false : keyB.keyValue() == key ||
    /// keyB.altKey() == key`.
    pub fn is_key<E>(
        &self,
        key_name: Option<&str>,
        key: i32,
        key_down_raw: impl Fn(i32) -> bool,
        button_down_ui_check: impl FnMut(i32) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let key_b = self.get_key_binding(key_name);
        if self.invalid_binding_shift_ctrl(&key_b, key_down_raw, button_down_ui_check)? {
            return Ok(false);
        }
        Ok(key_b.key_value == key || key_b.alt_key == key)
    }
}

/// zombie.core.Core.setOptionActiveController: a controller in a slot gets JoypadManager.setControllerActive; no
/// slot holds one headless (see zombie::core::input::input::Controller), so nothing changes.
pub fn set_option_active_controller(controller_index: i32, _active: bool) {
    use crate::zombie::core::input::input;
    if controller_index >= 0 && controller_index < input::get_controller_count() {
        if let Some(controller) = input::get_controller(controller_index) {
            match *controller {}
        }
    }
}
