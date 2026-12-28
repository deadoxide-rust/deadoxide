//! zombie.ui.MoodlesUI and MoodleTextureSet: the moodles at the right of the screen, one instance per game instead of
//! the static. The original keeps `moodleUiState` in a HashMap by identity-hashed MoodleType, so the order of its icons
//! changes from run to run; the registry's order is used here.
//! NOT PORTED: `isPercentageBackground` is false for every moodle, so `drawBackgroundPulse` and
//! `drawPercentageBackground` never run; `debugKeyDelay`, which nothing reads.
use std::cell::RefCell;

use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};
use crate::zombie::characters::moodles::moodle::HIGH_LEVEL;
use crate::zombie::core::color::{color_to_abgr, Color};
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::scripting::objects::moodle_type::{MoodleType, ALL_MOODLE_TYPES};
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_element::{UIElement, UIElementObject};

const OFFSCREEN_Y: f32 = 10000.0;
const MAX_MOUSE_OVER_SLOT: i32 = 1000;
/// textureSizes: the folders of media/ui/Moodles
pub const TEXTURE_SIZES: [i32; 6] = [32, 48, 64, 80, 96, 128];

/// A texture with its getWidth and getHeight
pub type SizedTexture = (TextureRef, i32, i32);

/// The file MoodleTextureSet loads for a moodle
pub fn texture_file(t: MoodleType) -> &'static str {
    match t {
        MoodleType::Endurance => "Status_DifficultyBreathing",
        MoodleType::Tired => "Mood_Sleepy",
        MoodleType::Hungry => "Status_Hunger",
        MoodleType::Panic => "Mood_Panicked",
        MoodleType::Sick => "Mood_Nauseous",
        MoodleType::Bored => "Mood_Bored",
        MoodleType::Unhappy => "Mood_Sad",
        MoodleType::Bleeding => "Status_Bleeding",
        MoodleType::Wet => "Status_Wet",
        MoodleType::HasACold => "Mood_Ill",
        MoodleType::Angry => "Mood_Angry",
        MoodleType::Stress => "Mood_Stressed",
        MoodleType::Thirst => "Status_Thirst",
        MoodleType::Injured => "Status_InjuredMinor",
        MoodleType::Pain => "Mood_Pained",
        MoodleType::HeavyLoad => "Status_HeavyLoad",
        MoodleType::Drunk => "Mood_Drunk",
        MoodleType::Dead => "Mood_Dead",
        MoodleType::Zombie => "Mood_Zombified",
        MoodleType::NoxiousSmell => "Mood_NoxiousSmell",
        MoodleType::FoodEaten => "Status_Hunger",
        MoodleType::Hyperthermia => "Status_TemperatureHot",
        MoodleType::Hypothermia => "Status_TemperatureLow",
        MoodleType::Windchill => "Status_Windchill",
        MoodleType::CantSprint => "Status_MovementRestricted",
        MoodleType::Uncomfortable => "Mood_Discomfort",
    }
}

/// zombie.ui.MoodleTextureSet: one size's textures, the moodles' in registry order. The original loads the six sizes in
/// the constructor; a size is loaded here when it is first shown.
pub struct MoodleTextureSet {
    pub size: i32,
    pub border: SizedTexture,
    pub background: SizedTexture,
    pub moodles: Vec<SizedTexture>,
}

impl MoodleTextureSet {
    /// `load` is Texture.getSharedTexture; None when a file is missing (the original would throw in `render`)
    pub fn new(size: i32, load: &mut dyn FnMut(&str) -> Option<SizedTexture>) -> Option<Self> {
        let dir = format!("media/ui/Moodles/{size}");
        Some(MoodleTextureSet {
            size,
            border: load(&format!("{dir}/_Moodles_BGoutline.png"))?,
            background: load(&format!("{dir}/_Moodles_BGsolid.png"))?,
            moodles: ALL_MOODLE_TYPES
                .iter()
                .map(|t| load(&format!("{dir}/{}.png", texture_file(*t))))
                .collect::<Option<_>>()?,
        })
    }
}

/// zombie.ui.MoodlesUI.MoodleUIData
#[derive(Clone, Copy, Debug)]
pub struct MoodleUiData {
    pub good_bad_neutral: i32,
    pub level: i32,
    pub oscillation_level: f32,
    pub slots_desired_pos: f32,
    pub slots_pos: f32,
}

/// What `render` reads outside the element
pub struct MoodlesFrame<'a> {
    /// The character's levels in registry order and their texts
    pub levels: &'a [i32],
    pub text: &'a mut dyn FnMut(&str) -> String,
    /// getMillisSinceLastRender, getLockFPS, getUIRenderFPS
    pub millis: f64,
    pub lock_fps: i32,
    pub ui_render_fps: i32,
    /// getGoodHighlitedColor, getBadHighlitedColor
    pub good: [f32; 4],
    pub bad: [f32; 4],
    /// getBlinkingMoodle
    pub blinking: Option<&'a str>,
}

/// zombie.ui.MoodlesUI
pub struct MoodlesUi {
    pub x: f64,
    pub y: f64,
    pub width: f32,
    pub height: f32,
    pub visible: bool,
    alpha: f32,
    alpha_increase: bool,
    moodle_dist_y: f32,
    mouse_over: bool,
    mouse_over_slot: i32,
    num_used_slots: i32,
    oscillator_step: f32,
    pub state: [MoodleUiData; 26],
    /// Moodles.moodlesStateChanged of the character
    pub refresh: bool,
    /// The character's levels and wiggle counts as last seen
    pub seen_levels: Vec<i32>,
    pub seen_wiggles: [u8; 26],
}

/// A MoodlesUI as an element of the UI list and a Lua value: the element holds the place, the size and `visible`.
pub struct MoodlesUiObject {
    pub element: UIElementObject,
    ui: RefCell<MoodlesUi>,
    /// currentTextureSet
    pub set: RefCell<Option<MoodleTextureSet>>,
}

impl MoodlesUiObject {
    pub fn new(ui: MoodlesUi) -> Self {
        let mut e = UIElement::new(None);
        e.x = ui.x;
        e.y = ui.y;
        e.width = ui.width;
        e.height = ui.height;
        e.visible = ui.visible;
        MoodlesUiObject {
            element: UIElementObject(RefCell::new(e)),
            ui: RefCell::new(ui),
            set: RefCell::new(None),
        }
    }

    /// The moodles with the element's place, and the width they set put back in the element
    pub fn with<R>(&self, f: impl FnOnce(&mut MoodlesUi) -> R) -> R {
        let mut ui = self.ui.borrow_mut();
        {
            let e = self.element.0.borrow();
            (ui.x, ui.y, ui.visible) = (e.x, e.y, e.visible);
        }
        let r = f(&mut ui);
        self.element.0.borrow_mut().width = ui.width;
        r
    }
}

impl Userdata for MoodlesUiObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.MoodlesUI")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.MoodlesUI@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.characters.Moodles.Moodles.GoodBadNeutral
fn good_bad_neutral(t: MoodleType) -> i32 {
    if t == MoodleType::FoodEaten {
        1
    } else {
        2
    }
}

/// zombie.characters.Moodles.Moodles.getDisplayName (`desc` empty) and getDescriptionText (`desc_`)
fn moodle_text(
    text: &mut dyn FnMut(&str) -> String,
    t: MoodleType,
    level: i32,
    desc: &str,
) -> Vec<u16> {
    let s = if level == 0 {
        "Invalid Moodle Level".to_string()
    } else {
        text(&format!(
            "Moodles_{}_{desc}lvl{}",
            t.translation_name(),
            level.min(4)
        ))
    };
    s.encode_utf16().collect()
}

/// zombie.core.Color.lerpABGR
fn lerp_abgr(a: i32, b: i32, alpha: f32) -> i32 {
    let (a, b) = (Color::abgr_to_color(a), Color::abgr_to_color(b));
    let l = |x: f32, y: f32| x * (1.0 - alpha) + y * alpha;
    color_to_abgr(l(a.r, b.r), l(a.g, b.g), l(a.b, b.b), l(a.a, b.a))
}

/// zombie.ui.MoodlesUI.getTextureSizeForOption
pub fn texture_size_for_option(option_moodle_size: i32, font_size_real: i32) -> i32 {
    let at = |i: i32| {
        usize::try_from(i)
            .ok()
            .and_then(|i| TEXTURE_SIZES.get(i).copied())
    };
    let index = option_moodle_size - 1;
    if let Some(size) = at(index) {
        return size;
    }
    if index == 6 {
        if let Some(size) = at(font_size_real - 1) {
            return size;
        }
    }
    32
}

impl MoodlesUi {
    /// zombie.ui.MoodlesUI.<init>, `width` being getTextureSizeForOption
    pub fn new(screen_width: i32, screen_height: i32, width: i32) -> Self {
        MoodlesUi {
            x: f64::from(screen_width - 10),
            y: 120.0,
            width: width as f32,
            height: screen_height as f32,
            visible: true,
            alpha: 1.0,
            alpha_increase: true,
            moodle_dist_y: 74.0,
            mouse_over: false,
            mouse_over_slot: 0,
            num_used_slots: 0,
            oscillator_step: 0.0,
            state: [MoodleUiData {
                good_bad_neutral: 0,
                level: 0,
                oscillation_level: 0.0,
                slots_desired_pos: OFFSCREEN_Y,
                slots_pos: OFFSCREEN_Y,
            }; 26],
            refresh: false,
            seen_levels: Vec::new(),
            seen_wiggles: [0; 26],
        }
    }

    /// zombie.ui.UIManager.resize for the one player's element
    pub fn resize(&mut self, screen_width: i32, visible_all_ui: bool) {
        self.x = f64::from(screen_width as f32 - (10.0 + self.width));
        self.visible = visible_all_ui;
    }

    /// zombie.ui.MoodlesUI.onMouseMove, `my` being Mouse.getYA
    pub fn on_mouse_move(&mut self, my: i32) -> bool {
        if !self.visible {
            return false;
        }
        self.mouse_over = true;
        self.mouse_over_slot = ((f64::from(my) - self.y) / f64::from(self.moodle_dist_y)) as i32;
        if self.mouse_over_slot >= self.num_used_slots {
            self.mouse_over_slot = MAX_MOUSE_OVER_SLOT;
        }
        true
    }

    /// zombie.ui.MoodlesUI.onMouseMoveOutside
    pub fn on_mouse_move_outside(&mut self) {
        self.mouse_over_slot = MAX_MOUSE_OVER_SLOT;
        self.mouse_over = false;
    }

    /// zombie.ui.MoodlesUI.wiggle
    pub fn wiggle(&mut self, t: MoodleType) {
        self.state[t as usize].oscillation_level = 1.0;
    }

    /// zombie.ui.MoodlesUI.update, `refresh_needed` being Moodles.UI_RefreshNeeded
    pub fn update(&mut self, levels: &[i32], refresh_needed: bool, lock_fps: i32) {
        self.moodle_dist_y = 10.0 + self.width;
        let fps_fraction = lock_fps as f32 / 30.0;
        for d in &mut self.state {
            d.oscillation_level -= d.oscillation_level * 0.04000002 / fps_fraction;
            if d.oscillation_level < 0.01 {
                d.oscillation_level = 0.0;
            }
        }
        if refresh_needed {
            let mut current_slot_place = 0;
            for (t, d) in ALL_MOODLE_TYPES.iter().zip(&mut self.state) {
                let level = levels[*t as usize];
                if *t == MoodleType::FoodEaten && level < HIGH_LEVEL {
                    d.slots_pos = OFFSCREEN_Y;
                    d.slots_desired_pos = OFFSCREEN_Y;
                    d.oscillation_level = 0.0;
                } else if level > 0 {
                    let mut has_changed = false;
                    if d.level != level {
                        has_changed = true;
                        d.level = level;
                        d.oscillation_level = 1.0;
                    }
                    d.slots_desired_pos = self.moodle_dist_y * current_slot_place as f32;
                    if has_changed {
                        if d.slots_pos == OFFSCREEN_Y {
                            d.slots_pos = d.slots_desired_pos + 500.0;
                            d.oscillation_level = 0.0;
                        }
                        d.good_bad_neutral = good_bad_neutral(*t);
                    } else {
                        d.oscillation_level = 0.0;
                    }
                    current_slot_place += 1;
                } else {
                    d.slots_pos = OFFSCREEN_Y;
                    d.slots_desired_pos = OFFSCREEN_Y;
                    d.oscillation_level = 0.0;
                    d.level = 0;
                }
            }
            self.num_used_slots = current_slot_place;
        }
        for d in &mut self.state {
            if (d.slots_pos - d.slots_desired_pos).abs() > 0.8 {
                d.slots_pos += (d.slots_desired_pos - d.slots_pos) * 0.15;
            } else {
                d.slots_pos = d.slots_desired_pos;
            }
        }
    }

    /// zombie.ui.UIElement.DrawTextureCol of a texture (DrawTexture is white with an alpha)
    fn draw(&self, sr: &mut SpriteRenderer, t: &SizedTexture, x: f64, y: f64, c: [f32; 4]) {
        if !self.visible {
            return;
        }
        let (dx, dy) = {
            let b = t.0.borrow();
            // getAbsoluteX/Y of an element without a parent
            (
                x + f64::from(self.x as i32) + f64::from(b.offset_x),
                y + f64::from(self.y as i32) + f64::from(b.offset_y),
            )
        };
        let top = dy as i32;
        if top + t.2 >= 0 && top <= 4096 {
            let [r, g, b, a] = c;
            sr.renderi(Some(&t.0), dx as i32, dy as i32, t.1, t.2, r, g, b, a);
        }
    }

    /// zombie.ui.MoodlesUI.render with the textures of the width that `getTextureSizeForOption` gave
    /// (`set.size`)
    pub fn render(
        &mut self,
        f: &mut MoodlesFrame,
        set: &MoodleTextureSet,
        tm: &TextManager,
        sr: &mut SpriteRenderer,
    ) -> Result<(), String> {
        self.width = set.size as f32;
        if self.moodle_dist_y != 10.0 + self.width {
            self.update(f.levels, true, f.lock_fps);
        }
        let fps_fraction = (f.millis / f64::from(33.3_f32)) as f32;
        self.oscillator_step += 0.8 * fps_fraction * 0.5;
        let oscillator = f64::from(self.oscillator_step).sin() as f32;
        let mut rendered_slot = 0;
        for (i, t) in ALL_MOODLE_TYPES.iter().enumerate() {
            let d = self.state[i];
            if d.slots_pos == OFFSCREEN_Y {
                continue;
            }
            let wiggle_offset = oscillator * 15.6 * d.oscillation_level;
            let gray = [0.5, 0.5, 0.5, 1.0];
            let towards = match d.good_bad_neutral {
                1 => Some(f.good),
                2 => Some(f.bad),
                _ => None,
            };
            let background_colour = towards.map_or(gray, |[r, g, b, a]| {
                let c = Color::abgr_to_color(lerp_abgr(
                    color_to_abgr(0.5, 0.5, 0.5, 1.0),
                    color_to_abgr(r, g, b, a),
                    d.level as f32 / 4.0,
                ));
                [c.r, c.g, c.b, c.a]
            });
            // MoodleType.toString: `base:` and the lower-case id
            let id = format!("base:{}", t.translation_name().to_lowercase());
            if f.blinking == Some(id.as_str()) {
                let step = 0.1 * (30.0 / f.ui_render_fps as f32);
                if self.alpha_increase {
                    self.alpha += step;
                    if self.alpha > 1.0 {
                        self.alpha = 1.0;
                        self.alpha_increase = false;
                    }
                } else {
                    self.alpha -= step;
                    if self.alpha < 0.0 {
                        self.alpha = 0.0;
                        self.alpha_increase = true;
                    }
                }
            }
            if f.blinking.is_none() {
                self.alpha = 1.0;
            }
            let (x, y) = (
                f64::from(wiggle_offset as i32),
                f64::from(d.slots_pos as i32),
            );
            self.draw(sr, &set.background, x, y, background_colour);
            let white = [1.0, 1.0, 1.0, self.alpha];
            self.draw(sr, &set.border, x, y, white);
            // `scale` is the width: the offset is 0
            #[allow(clippy::eq_op)]
            let offset = f64::from((self.width - self.width) / 2.0).ceil();
            let x = f64::from((f64::from(wiggle_offset) + offset) as i32);
            let y = f64::from((f64::from(d.slots_pos) + offset) as i32);
            self.draw(sr, &set.moodles[i], x, y, white);
            if self.mouse_over && rendered_slot == self.mouse_over_slot {
                self.render_text(f, *t, d.slots_pos, tm, sr)?;
            }
            rendered_slot += 1;
        }
        Ok(())
    }

    /// The name and the description beside the moodle under the cursor
    fn render_text(
        &self,
        f: &mut MoodlesFrame,
        t: MoodleType,
        slots_pos: f32,
        tm: &TextManager,
        sr: &mut SpriteRenderer,
    ) -> Result<(), String> {
        let level = f.levels[t as usize];
        let s1 = moodle_text(f.text, t, level, "");
        let s2 = moodle_text(f.text, t, level, "desc_");
        let font = tm.font.as_ref().ok_or("java.lang.NullPointerException")?;
        let (width, font_hgt) = {
            let font = font.borrow();
            (
                font.get_width(&s1).max(font.get_width(&s2)),
                font.get_line_height(),
            )
        };
        let mut y = slots_pos as i32 + 1;
        let h = (2 + font_hgt) * 2;
        if self.width > h as f32 {
            y += ((self.width - h as f32) / 2.0) as i32;
        }
        let (abs_x, abs_y) = (f64::from(self.x as i32), f64::from(self.y as i32));
        if self.visible {
            sr.renderi(
                None,
                (-10.0 - f64::from(width) - 6.0 + abs_x) as i32,
                (f64::from(y) - 2.0 + abs_y) as i32,
                width + 12,
                h,
                0.0,
                0.0,
                0.0,
                0.6,
            );
        }
        let font = font.borrow();
        for (s, y, c) in [(&s1, y, 1.0_f32), (&s2, y + font_hgt, 0.8)] {
            let x = -10.0 + abs_x - f64::from(font.get_width(s));
            let y = f64::from(y) + abs_y;
            font.draw_string(sr, x as f32, y as f32, s, c, c, c, 1.0);
        }
        Ok(())
    }
}
