//! zombie.ui.Clock: the wristwatch the player sees in the top right of the screen (a Java `UIElement`, no Lua).
//! `render`, `renderDisplay`, `assignTextures`, the two offset sets, `timeDigits`, `dateDigits`, `tempDigits` and
//! `resize`'s size are ported literally; the UIElement base calls it makes (`DrawTexture`, `DrawTextureCol`,
//! `getAbsoluteX/Y`, `isVisible`) are the ones for an element with no parent and no scroll.
//!
//! Not ported here: `resize`'s search of the players' worn items for an AlarmClock / AlarmClockClothing (it sets
//! `visible`, `digital`, `isAlarmSet`, `isAlarmRinging` and `clockPlayer`), `onMouseDown` (alarm toggling), and
//! `ClimateManager.getAirTemperatureForCharacter` (`ClockEnv::air_temperature`, supplied by the host). The host
//! passes what `resize` would have found in `ClockState`.

use crate::zombie::core::color::Color;
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::{PngSize, TextureRef, Textures};
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// What `resize` finds out from the players' items (the fields it sets).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockState {
    /// `UIElement.visible`
    pub visible: bool,
    /// `digital`: some worn clock has ItemTag.DIGITAL
    pub digital: bool,
    pub is_alarm_set: bool,
    pub is_alarm_ringing: bool,
    /// `clockPlayer != null`
    pub has_clock_player: bool,
}

/// What `render` reads from the singletons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockEnv {
    /// Core.getOptionClockSize() (2: large)
    pub option_clock_size: i32,
    /// Core.getOptionClock24Hour()
    pub option_clock_24_hour: bool,
    /// Core.getOptionClockFormat() (1: month first)
    pub option_clock_format: i32,
    /// Core.getOptionTemperatureDisplayCelsius()
    pub option_temperature_celsius: bool,
    /// GameTime.getInstance().getTimeOfDay()
    pub time_of_day: f32,
    /// GameTime.getInstance().getDay() / getMonth() (0-based)
    pub day: i32,
    pub month: i32,
    /// ClimateManager.getInstance().getAirTemperatureForCharacter(clockPlayer, false)
    pub air_temperature: f32,
}

#[derive(Default)]
struct Offsets {
    ux_original: i32,
    uy_original: i32,
    large_digit_spacing: i32,
    small_digit_spacing: i32,
    colon_spacing: i32,
    ampm_spacing: i32,
    alarm_bell_spacing: i32,
    decimal_spacing: i32,
    degree_spacing: i32,
    slash_spacing: i32,
    temp_date_spacing: i32,
    date_offset: i32,
    minus_offset: i32,
    am_vertical_spacing: i32,
    pm_vertical_spacing: i32,
    alarm_bell_vertical_spacing: i32,
    display_vertical_spacing: i32,
    decimal_vertical_spacing: i32,
}

struct Tex {
    background: Option<TextureRef>,
    digits_large: Vec<Option<TextureRef>>,
    digits_small: Vec<Option<TextureRef>>,
    colon: Option<TextureRef>,
    slash: Option<TextureRef>,
    minus: Option<TextureRef>,
    dot: Option<TextureRef>,
    temp_c: Option<TextureRef>,
    temp_f: Option<TextureRef>,
    temp_e: Option<TextureRef>,
    tex_am: Option<TextureRef>,
    tex_pm: Option<TextureRef>,
    alarm_on: Option<TextureRef>,
    alarm_ringing: Option<TextureRef>,
}

/// zombie.ui.Clock
pub struct Clock {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub state: ClockState,
    large_textures: bool,
    tex: Option<Tex>,
    o: Offsets,
    display_colour: Color,
    ghost_colour: Color,
}

/// What the textures need: the lookup, the file system and the PNG header reader.
pub struct ClockTextures<'a> {
    pub textures: &'a mut Textures,
    pub fs: &'a ZomboidFileSystem,
}

impl ClockTextures<'_> {
    fn get(&mut self, name: &str) -> Option<TextureRef> {
        self.textures.get_shared_texture(self.fs, Some(name))
    }
    fn size(&mut self, t: &Option<TextureRef>) -> (i32, i32) {
        match t {
            Some(t) => {
                let root = self.textures.root().to_path_buf();
                let mut t = t.borrow_mut();
                let png: &mut PngSize = &mut self.textures.png_size;
                (t.get_width(&root, png), t.get_height(&root, png))
            }
            None => (0, 0),
        }
    }
}

impl Clock {
    /// `new Clock(x, y)`
    pub fn new(x: i32, y: i32) -> Clock {
        Clock {
            x: f64::from(x),
            y: f64::from(y),
            width: 0.0,
            height: 0.0,
            state: ClockState::default(),
            large_textures: false,
            tex: None,
            o: Offsets::default(),
            display_colour: Color::from_ints(100, 200, 210, 255),
            ghost_colour: Color::from_ints(40, 40, 40, 128),
        }
    }

    /// UIManager.java:223-227 (`UIManager.init`): x = offscreenWidth - 166 (clock size 2) or - 91, y = 10.
    pub fn for_screen(offscreen_width: i32, option_clock_size: i32) -> Clock {
        if option_clock_size == 2 {
            Clock::new(offscreen_width - 166, 10)
        } else {
            Clock::new(offscreen_width - 91, 10)
        }
    }

    /// Clock.resize's last part: `background` (when null) by the clock size, then `setHeight` / `setWidth` from it.
    pub fn resize_size(&mut self, tx: &mut ClockTextures<'_>, option_clock_size: i32) {
        let tex = self.tex.get_or_insert_with(Tex::empty);
        if tex.background.is_none() {
            tex.background = if option_clock_size == 2 {
                tx.get("media/ui/ClockAssets/ClockLargeBackground.png")
            } else {
                tx.get("media/ui/ClockAssets/ClockSmallBackground.png")
            };
        }
        let (w, h) = tx.size(&tex.background);
        self.height = f64::from(h);
        self.width = f64::from(w);
    }

    /// Clock.isDateVisible
    pub fn is_date_visible(&self) -> bool {
        self.state.visible && self.state.digital
    }

    /// Clock.render (UIElement.render's own part draws nothing for an element with no table and no controls).
    pub fn render(&mut self, env: &ClockEnv, tx: &mut ClockTextures<'_>, sr: &mut SpriteRenderer) {
        if self.state.visible {
            self.assign_textures(tx, env.option_clock_size == 2);
            let background = self.tex.as_ref().and_then(|t| t.background.clone());
            self.draw_texture(tx, sr, &background, 0.0, 0.0, 0.75);
            let ghost = self.ghost_colour;
            let display = self.display_colour;
            self.render_display(env, tx, sr, true, &ghost);
            self.render_display(env, tx, sr, false, &display);
        }
    }

    /// UIElement.getAbsoluteX/Y with no parent: `getX().intValue()`
    fn abs(&self) -> (f64, f64) {
        (f64::from(self.x as i32), f64::from(self.y as i32))
    }

    /// UIElement.DrawTexture(Texture, double x, double y, double alpha), no scroll
    fn draw_texture(
        &self,
        tx: &mut ClockTextures<'_>,
        sr: &mut SpriteRenderer,
        tex: &Option<TextureRef>,
        x: f64,
        y: f64,
        alpha: f64,
    ) {
        if !self.state.visible {
            return;
        }
        let (ax, ay) = self.abs();
        let (mut dx, mut dy) = (x + ax, y + ay);
        let (mut get_height, mut width, mut height) = (0.0, 0.0, 0.0);
        if let Some(t) = tex {
            let (ox, oy) = {
                let t = t.borrow();
                (t.offset_x, t.offset_y)
            };
            dx += f64::from(ox);
            dy += f64::from(oy);
            let (w, h) = tx.size(tex);
            get_height = f64::from(h);
            width = f64::from(w);
            height = f64::from(h);
        }
        let top = dy as i32;
        // the Java `!(top + h < 0.0)` (NaN-safe form kept literally)
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let on_screen = !(f64::from(top) + get_height < 0.0) && top <= 4096;
        if on_screen {
            sr.renderi(
                tex.as_ref(),
                dx as i32,
                dy as i32,
                width as i32,
                height as i32,
                1.0,
                1.0,
                1.0,
                alpha as f32,
            );
        }
    }

    /// UIElement.DrawTextureCol(Texture, double x, double y, Color), no scroll
    fn draw_col(
        &self,
        tx: &mut ClockTextures<'_>,
        sr: &mut SpriteRenderer,
        tex: &Option<TextureRef>,
        x: i32,
        y: i32,
        col: &Color,
    ) {
        if !self.state.visible {
            return;
        }
        let (ax, ay) = self.abs();
        let (mut dx, mut dy) = (f64::from(x) + ax, f64::from(y) + ay);
        let (mut wid, mut hei) = (0, 0);
        if let Some(t) = tex {
            let (ox, oy) = {
                let t = t.borrow();
                (t.offset_x, t.offset_y)
            };
            dx += f64::from(ox);
            dy += f64::from(oy);
            let (w, h) = tx.size(tex);
            wid = w;
            hei = h;
        }
        let top = dy as i32;
        if top + hei >= 0 && top <= 4096 {
            sr.renderi(
                tex.as_ref(),
                dx as i32,
                dy as i32,
                wid,
                hei,
                col.r,
                col.g,
                col.b,
                col.a,
            );
        }
    }

    fn render_display(
        &self,
        env: &ClockEnv,
        tx: &mut ClockTextures<'_>,
        sr: &mut SpriteRenderer,
        ghost_display: bool,
        color: &Color,
    ) {
        let Some(t) = self.tex.as_ref() else { return };
        let o = &self.o;
        let state = &self.state;
        let mut ux = o.ux_original;
        let mut uy = o.uy_original;
        let dl0 = t.digits_large[0].clone();
        let (dl_w, dl_h) = tx.size(&dl0);
        for i in 0..4 {
            let time_digits = time_digits(env);
            if ghost_display {
                self.draw_col(tx, sr, &t.digits_large[8], ux, uy, color);
            } else {
                self.draw_col(
                    tx,
                    sr,
                    &t.digits_large[time_digits[i] as usize],
                    ux,
                    uy,
                    color,
                );
            }
            ux += dl_w;
            if i == 1 {
                ux += o.colon_spacing;
                self.draw_col(tx, sr, &t.colon, ux, uy, color);
                ux += tx.size(&t.colon).0 + o.colon_spacing;
            } else if i < 3 {
                ux += o.large_digit_spacing;
            }
        }
        ux += o.ampm_spacing;
        if !env.option_clock_24_hour || ghost_display {
            if ghost_display {
                self.draw_col(tx, sr, &t.tex_am, ux, uy + o.am_vertical_spacing, color);
                self.draw_col(tx, sr, &t.tex_pm, ux, uy + o.pm_vertical_spacing, color);
            } else if env.time_of_day < 12.0 {
                self.draw_col(tx, sr, &t.tex_am, ux, uy + o.am_vertical_spacing, color);
            } else {
                self.draw_col(tx, sr, &t.tex_pm, ux, uy + o.pm_vertical_spacing, color);
            }
        }
        let am_w = tx.size(&t.tex_am).0;
        if state.is_alarm_ringing || ghost_display {
            self.draw_col(
                tx,
                sr,
                &t.alarm_ringing,
                ux + am_w + o.alarm_bell_spacing,
                uy + o.alarm_bell_vertical_spacing,
                color,
            );
        } else if state.is_alarm_set {
            self.draw_col(
                tx,
                sr,
                &t.alarm_on,
                ux + am_w + o.alarm_bell_spacing,
                uy + o.alarm_bell_vertical_spacing,
                color,
            );
        }
        if state.digital || ghost_display {
            ux = o.ux_original;
            uy += dl_h + o.display_vertical_spacing;
            let ds0 = t.digits_small[0].clone();
            let ds_w = tx.size(&ds0).0;
            if !state.has_clock_player {
                ux += o.date_offset;
            } else {
                let temp_digits = temp_digits(env);
                if temp_digits[0] == 1 || ghost_display {
                    self.draw_col(tx, sr, &t.minus, ux, uy, color);
                }
                ux += o.minus_offset;
                if temp_digits[1] == 1 || ghost_display {
                    self.draw_col(tx, sr, &t.digits_small[1], ux, uy, color);
                }
                ux += ds_w + o.small_digit_spacing;
                for i in 2..5 {
                    if ghost_display {
                        self.draw_col(tx, sr, &t.digits_small[8], ux, uy, color);
                    } else {
                        self.draw_col(
                            tx,
                            sr,
                            &t.digits_small[temp_digits[i] as usize],
                            ux,
                            uy,
                            color,
                        );
                    }
                    ux += ds_w;
                    if i == 3 {
                        ux += o.decimal_spacing;
                        self.draw_col(tx, sr, &t.dot, ux, uy + o.decimal_vertical_spacing, color);
                        ux += tx.size(&t.dot).0 + o.decimal_spacing;
                    } else if i < 4 {
                        ux += o.small_digit_spacing;
                    }
                }
                ux += o.degree_spacing;
                self.draw_col(tx, sr, &t.dot, ux, uy, color);
                ux += tx.size(&t.dot).0 + o.degree_spacing;
                if ghost_display {
                    self.draw_col(tx, sr, &t.temp_e, ux, uy, color);
                } else if temp_digits[5] == 0 {
                    self.draw_col(tx, sr, &t.temp_c, ux, uy, color);
                } else {
                    self.draw_col(tx, sr, &t.temp_f, ux, uy, color);
                }
                ux += ds_w + o.temp_date_spacing;
            }
            let date_digits = date_digits(env);
            for i in 0..4 {
                if ghost_display {
                    self.draw_col(tx, sr, &t.digits_small[8], ux, uy, color);
                } else {
                    self.draw_col(
                        tx,
                        sr,
                        &t.digits_small[date_digits[i] as usize],
                        ux,
                        uy,
                        color,
                    );
                }
                ux += ds_w;
                if i == 1 {
                    ux += o.slash_spacing;
                    self.draw_col(tx, sr, &t.slash, ux, uy, color);
                    ux += tx.size(&t.slash).0 + o.slash_spacing;
                } else if i < 3 {
                    ux += o.small_digit_spacing;
                }
            }
        }
    }

    fn assign_textures(&mut self, tx: &mut ClockTextures<'_>, large_textures: bool) {
        let has_digits = self
            .tex
            .as_ref()
            .is_some_and(|t| !t.digits_large.is_empty());
        if has_digits && self.large_textures == large_textures {
            return;
        }
        self.large_textures = large_textures;
        let background = if large_textures {
            tx.get("media/ui/ClockAssets/ClockLargeBackground.png")
        } else {
            tx.get("media/ui/ClockAssets/ClockSmallBackground.png")
        };
        let (mut large_tex, mut small_tex) = ("Medium", "Small");
        if large_textures {
            large_tex = "Large";
            small_tex = "Medium";
            self.o = large_offsets();
        } else {
            self.o = small_offsets();
        }
        let p = "media/ui/ClockAssets/";
        let mut digits_large = Vec::new();
        let mut digits_small = Vec::new();
        for n in 0..10 {
            digits_large.push(tx.get(&format!("{p}ClockDigits{large_tex}{n}.png")));
            digits_small.push(tx.get(&format!("{p}ClockDigits{small_tex}{n}.png")));
        }
        self.tex = Some(Tex {
            background,
            digits_large,
            digits_small,
            colon: tx.get(&format!("{p}ClockDivide{large_tex}.png")),
            slash: tx.get(&format!("{p}DateDivide{small_tex}.png")),
            minus: tx.get(&format!("{p}ClockDigits{small_tex}Minus.png")),
            dot: tx.get(&format!("{p}ClockDigits{small_tex}Dot.png")),
            temp_c: tx.get(&format!("{p}ClockDigits{small_tex}C.png")),
            temp_f: tx.get(&format!("{p}ClockDigits{small_tex}F.png")),
            temp_e: tx.get(&format!("{p}ClockDigits{small_tex}E.png")),
            tex_am: tx.get(&format!("{p}ClockAm{large_tex}.png")),
            tex_pm: tx.get(&format!("{p}ClockPm{large_tex}.png")),
            alarm_on: tx.get(&format!("{p}ClockAlarm{large_tex}Set.png")),
            alarm_ringing: tx.get(&format!("{p}ClockAlarm{large_tex}Sound.png")),
        });
    }
}

impl Tex {
    fn empty() -> Tex {
        Tex {
            background: None,
            digits_large: Vec::new(),
            digits_small: Vec::new(),
            colon: None,
            slash: None,
            minus: None,
            dot: None,
            temp_c: None,
            temp_f: None,
            temp_e: None,
            tex_am: None,
            tex_pm: None,
            alarm_on: None,
            alarm_ringing: None,
        }
    }
}

/// Clock.assignSmallOffsets
fn small_offsets() -> Offsets {
    Offsets {
        ux_original: 3,
        uy_original: 3,
        large_digit_spacing: 1,
        small_digit_spacing: 1,
        colon_spacing: 1,
        ampm_spacing: 1,
        alarm_bell_spacing: 1,
        decimal_spacing: 1,
        degree_spacing: 1,
        slash_spacing: 1,
        temp_date_spacing: 5,
        date_offset: 33,
        minus_offset: 0,
        am_vertical_spacing: 7,
        pm_vertical_spacing: 12,
        alarm_bell_vertical_spacing: 1,
        display_vertical_spacing: 2,
        decimal_vertical_spacing: 6,
    }
}

/// Clock.assignLargeOffsets
fn large_offsets() -> Offsets {
    Offsets {
        ux_original: 3,
        uy_original: 3,
        large_digit_spacing: 2,
        small_digit_spacing: 1,
        colon_spacing: 3,
        ampm_spacing: 3,
        alarm_bell_spacing: 5,
        decimal_spacing: 2,
        degree_spacing: 2,
        slash_spacing: 2,
        temp_date_spacing: 8,
        date_offset: 65,
        minus_offset: -2,
        am_vertical_spacing: 15,
        pm_vertical_spacing: 25,
        alarm_bell_vertical_spacing: 1,
        display_vertical_spacing: 5,
        decimal_vertical_spacing: 15,
    }
}

/// Clock.timeDigits (the GameClient fast-forward branch is single player's: not taken)
pub fn time_digits(env: &ClockEnv) -> [i32; 4] {
    let mut time = env.time_of_day;
    if !env.option_clock_24_hour {
        if time >= 13.0 {
            time -= 12.0;
        }
        if time < 1.0 {
            time += 12.0;
        }
    }
    let hours = time as i32;
    let minutes = (time - (time as i32) as f32) * 60.0;
    let hour_tens = hours / 10;
    let hour_unit = hours % 10;
    let min_tens = (minutes / 10.0) as i32;
    [hour_tens, hour_unit, min_tens, 0]
}

/// Clock.dateDigits
pub fn date_digits(env: &ClockEnv) -> [i32; 4] {
    let day_tens = (env.day + 1) / 10;
    let day_unit = (env.day + 1) % 10;
    let month_tens = (env.month + 1) / 10;
    let month_unit = (env.month + 1) % 10;
    if env.option_clock_format == 1 {
        [month_tens, month_unit, day_tens, day_unit]
    } else {
        [day_tens, day_unit, month_tens, month_unit]
    }
}

/// Clock.tempDigits
pub fn temp_digits(env: &ClockEnv) -> [i32; 6] {
    let mut temperature = env.air_temperature;
    let mut negative = 0;
    let mut fahrenheit = 0;
    if !env.option_temperature_celsius {
        temperature = temperature * 1.8 + 32.0;
        fahrenheit = 1;
    }
    if temperature < 0.0 {
        negative = 1;
        temperature *= -1.0;
    }
    let temp_hund = temperature as i32 / 100;
    let temp_tens = (temperature % 100.0) as i32 / 10;
    let temp_unit = temperature as i32 % 10;
    let temp_deci = (temperature * 10.0) as i32 % 10;
    [
        negative, temp_hund, temp_tens, temp_unit, temp_deci, fahrenheit,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(time: f32) -> ClockEnv {
        ClockEnv {
            option_clock_size: 2,
            option_clock_24_hour: false,
            option_clock_format: 0,
            option_temperature_celsius: true,
            time_of_day: time,
            day: 12,
            month: 6,
            air_temperature: -3.5,
        }
    }

    /// Java's int division and float modulo: 12 h clock at 0:30 shows 12, 13:45 shows 1:4x
    #[test]
    fn digits_follow_the_java_arithmetic() {
        assert_eq!(time_digits(&env(0.5)), [1, 2, 3, 0]);
        assert_eq!(time_digits(&env(13.75)), [0, 1, 4, 0]);
        assert_eq!(date_digits(&env(0.0)), [1, 3, 0, 7]);
        assert_eq!(temp_digits(&env(0.0)), [1, 0, 0, 3, 5, 0]);
    }
}
