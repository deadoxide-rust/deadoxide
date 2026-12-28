//! zombie.ui.TextDrawObject: a text of several lines with colours, fonts and pictures in it (`[col=r,g,b]`, `[img=..]`,
//! `[fnt=..]`, `[br/]`, `[cdt=..]`), drawn over the world: the halo notes and the spoken lines.
use crate::java;
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::text_manager::{FontRef, TextManager};
use crate::zombie::ui::ui_font::UIFont;

/// `Texture.getSharedTexture(name)` with its getWidth and getHeight
pub type SharedTexture<'a> = &'a mut dyn FnMut(&str) -> Option<(TextureRef, i32, i32)>;

/// zombie.ui.TextDrawHorizontal
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextDrawHorizontal {
    Left,
    Center,
    Right,
}

/// zombie.ui.TextDrawObject.DrawElement (`charWidth` is written and never read)
#[derive(Clone)]
struct DrawElement {
    text: Vec<u16>,
    scramble_text: Vec<u16>,
    current_scramble_val: f32,
    font: Option<FontRef>,
    r: f32,
    g: f32,
    b: f32,
    w: i32,
    h: i32,
    is_image: bool,
    use_font: bool,
    use_color: bool,
    tex: Option<(TextureRef, i32, i32)>,
    is_text_image: bool,
}

impl DrawElement {
    fn new() -> DrawElement {
        DrawElement {
            text: Vec::new(),
            scramble_text: Vec::new(),
            current_scramble_val: 0.0,
            font: None,
            r: 1.0,
            g: 1.0,
            b: 1.0,
            w: 0,
            h: 0,
            is_image: false,
            use_font: false,
            use_color: false,
            tex: None,
            is_text_image: false,
        }
    }

    /// zombie.ui.TextDrawObject.DrawElement.reset: `currentScrambleVal` stays
    fn reset(&mut self) {
        *self = DrawElement {
            current_scramble_val: self.current_scramble_val,
            ..DrawElement::new()
        };
    }

    /// zombie.ui.TextDrawObject.DrawElement.scrambleText, `next` being Rand.Next(int)
    fn scramble_text(&mut self, scramble_val: f32, next: &mut dyn FnMut(i32) -> i32) {
        if scramble_val == self.current_scramble_val {
            return;
        }
        self.current_scramble_val = scramble_val;
        let threshold = (scramble_val * 100.0) as i32;
        let text = s(&self.text);
        let mut out = Vec::new();
        for word in java::split_whitespace_regex(&text) {
            if next(100) > threshold {
                out.extend(word.encode_utf16());
            } else {
                out.extend(word.encode_utf16().map(|_| u16::from(b'.')));
            }
            out.push(u16::from(b' '));
        }
        self.scramble_text = out;
    }

    /// zombie.ui.TextDrawObject.DrawElement.softclone
    fn softclone(&self) -> DrawElement {
        let mut c = DrawElement::new();
        if self.use_color {
            c.r = self.r;
            c.g = self.g;
            c.b = self.b;
            c.use_color = self.use_color;
        }
        if self.use_font {
            c.font = self.font.clone();
            c.use_font = self.use_font;
        }
        c
    }
}

/// zombie.ui.TextDrawObject.DrawLine
#[derive(Clone, Default)]
struct DrawLine {
    elements: Vec<DrawElement>,
    h: i32,
    w: i32,
    char_w: i32,
}

#[derive(Clone)]
pub struct TextDrawObject {
    pub valid_images: Vec<String>,
    pub valid_fonts: Vec<String>,
    lines: Vec<DrawLine>,
    width: i32,
    height: i32,
    max_chars_line: i32,
    default_font_enum: UIFont,
    default_font: Option<FontRef>,
    original: String,
    unformatted: Vec<u16>,
    has_opened: bool,
    draw_background: bool,
    allow_images: bool,
    allow_chat_icons: bool,
    allow_colors: bool,
    allow_fonts: bool,
    allow_bbcode: bool,
    allow_any_image: bool,
    allow_line_breaks: bool,
    equalize_line_heights: bool,
    enabled: bool,
    pub visible_radius: i32,
    scramble_val: f32,
    outline: [f32; 4],
    default: [f32; 4],
    hear_range: i32,
    internal_clock: f32,
    custom_tag: String,
    custom_image_max_dim: i32,
    default_horz: TextDrawHorizontal,
}

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn s(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}

/// zombie.ui.TextDrawObject.tryColorInt
fn try_color_int(str: &str) -> i32 {
    let n = str.encode_utf16().count();
    if n > 0 && n <= 3 {
        match java::parse_int(str) {
            Some(i) if (0..256).contains(&i) => i,
            _ => -1,
        }
    } else {
        -1
    }
}

/// zombie.ui.TextDrawObject.readTagValue
fn read_tag_value(chars: &[u16], pos: usize) -> Option<Vec<u16>> {
    if chars[pos] == u16::from(b'=') {
        let rest = &chars[pos + 1..];
        let end = rest.iter().position(|c| *c == u16::from(b']'))?;
        return Some(rest[..end].to_vec());
    }
    None
}

impl TextDrawObject {
    /// zombie.ui.TextDrawObject.<init>(int, int, int, boolean x6)
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        r: i32,
        g: i32,
        b: i32,
        allow_bbcode: bool,
        allow_images: bool,
        allow_chat_icons: bool,
        allow_colors: bool,
        allow_fonts: bool,
        equalize_line_heights: bool,
    ) -> TextDrawObject {
        let list = |l: &[&str]| l.iter().map(|v| v.to_string()).collect();
        let mut t = TextDrawObject {
            valid_images: list(&[
                "Icon_music_notes",
                "media/ui/CarKey.png",
                "media/ui/ArrowUp.png",
                "media/ui/ArrowDown.png",
            ]),
            valid_fonts: list(&["Small", "Dialogue", "Medium", "Code", "Large", "Massive"]),
            lines: Vec::new(),
            width: 0,
            height: 0,
            max_chars_line: -1,
            default_font_enum: UIFont::Dialogue,
            default_font: None,
            original: String::new(),
            unformatted: Vec::new(),
            has_opened: false,
            draw_background: false,
            allow_images: true,
            allow_chat_icons: true,
            allow_colors: true,
            allow_fonts: true,
            allow_bbcode: true,
            allow_any_image: false,
            allow_line_breaks: true,
            equalize_line_heights: false,
            enabled: true,
            visible_radius: -1,
            scramble_val: 0.0,
            outline: [0.0, 0.0, 0.0, 1.0],
            default: [1.0; 4],
            hear_range: -1,
            internal_clock: 0.0,
            custom_tag: "default".into(),
            custom_image_max_dim: 18,
            default_horz: TextDrawHorizontal::Center,
        };
        t.set_settings(
            allow_bbcode,
            allow_images,
            allow_chat_icons,
            allow_colors,
            allow_fonts,
            equalize_line_heights,
        );
        t.set_default_colors_int(r, g, b, 255);
        t
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
    pub fn get_enabled(&self) -> bool {
        self.enabled
    }
    pub fn set_draw_background(&mut self, draw: bool) {
        self.draw_background = draw;
    }
    pub fn set_allow_images(&mut self, v: bool) {
        self.allow_images = v;
    }
    pub fn set_allow_any_image(&mut self, v: bool) {
        self.allow_any_image = v;
    }
    pub fn set_allow_line_breaks(&mut self, v: bool) {
        self.allow_line_breaks = v;
    }
    /// zombie.ui.TextDrawObject.setEqualizeLineHeights
    pub fn set_equalize_line_heights(&mut self, v: bool) {
        self.equalize_line_heights = v;
        self.calculate_dimensions();
    }
    /// zombie.ui.TextDrawObject.setSettings
    pub fn set_settings(
        &mut self,
        allow_bbcode: bool,
        allow_images: bool,
        allow_chat_icons: bool,
        allow_colors: bool,
        allow_fonts: bool,
        equalize_line_heights: bool,
    ) {
        self.allow_images = allow_images;
        self.allow_chat_icons = allow_chat_icons;
        self.allow_colors = allow_colors;
        self.allow_fonts = allow_fonts;
        self.allow_bbcode = allow_bbcode;
        self.equalize_line_heights = equalize_line_heights;
    }
    pub fn set_custom_tag(&mut self, tag: &str) {
        self.custom_tag = tag.to_string();
    }
    pub fn get_custom_tag(&self) -> &str {
        &self.custom_tag
    }
    /// zombie.ui.TextDrawObject.setMaxCharsPerLine
    pub fn set_max_chars_per_line(&mut self, n: i32, tm: &TextManager, texture: SharedTexture<'_>) {
        if n > 0 {
            let original = self.original.clone();
            self.read_string_font(self.default_font_enum, Some(&original), n, tm, texture);
        }
    }
    /// zombie.ui.TextDrawObject.setCustomImageMaxDimensions
    pub fn set_custom_image_max_dimensions(&mut self, dim: i32) {
        if dim >= 1 {
            self.custom_image_max_dim = dim;
            self.calculate_dimensions();
        }
    }
    pub fn set_outline_colors(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.outline = [r, g, b, a];
    }
    /// zombie.ui.TextDrawObject.setDefaultColors(int, int, int, int)
    pub fn set_default_colors_int(&mut self, r: i32, g: i32, b: i32, a: i32) {
        self.default = [r, g, b, a].map(|v| v as f32 / 255.0);
    }
    pub fn set_default_colors(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.default = [r, g, b, a];
    }
    pub fn set_horizontal_align(&mut self, horz: TextDrawHorizontal) {
        self.default_horz = horz;
    }
    pub fn get_original(&self) -> &str {
        &self.original
    }
    /// zombie.ui.TextDrawObject.getUnformatted
    pub fn get_unformatted(&self) -> String {
        if self.scramble_val > 0.0 {
            let elems = self.lines.iter().flat_map(|l| &l.elements);
            let text: Vec<u16> = elems
                .filter(|e| !e.is_image)
                .flat_map(|e| e.scramble_text.clone())
                .collect();
            s(&text)
        } else {
            s(&self.unformatted)
        }
    }
    pub fn get_width(&self) -> i32 {
        self.width
    }
    pub fn get_height(&self) -> i32 {
        self.height
    }
    pub fn get_default_font_enum(&self) -> UIFont {
        self.default_font_enum
    }
    pub fn get_internal_clock(&self) -> f32 {
        self.internal_clock
    }
    /// zombie.ui.TextDrawObject.setInternalTickClock
    pub fn set_internal_tick_clock(&mut self, ticks: f32) {
        if ticks > 0.0 {
            self.internal_clock = ticks;
        }
    }
    /// zombie.ui.TextDrawObject.updateInternalTickClock(float); without an argument it is `1.25F * getMultiplier()`
    pub fn update_internal_tick_clock(&mut self, delta: f32) -> f32 {
        if self.internal_clock <= 0.0 {
            return 0.0;
        }
        self.internal_clock -= delta;
        if self.internal_clock <= 0.0 {
            self.internal_clock = 0.0;
        }
        self.internal_clock
    }
    /// zombie.ui.TextDrawObject.setScrambleVal, `next` being Rand.Next(int)
    pub fn set_scramble_val(&mut self, value: f32, next: &mut dyn FnMut(i32) -> i32) {
        if self.scramble_val != value {
            self.scramble_val = value;
            if self.scramble_val > 0.0 {
                for elem in self.lines.iter_mut().flat_map(|l| &mut l.elements) {
                    if !elem.is_image {
                        elem.scramble_text(value, next);
                    }
                }
            }
        }
    }
    pub fn set_hear_range(&mut self, range: i32) {
        self.hear_range = range.max(0);
    }
    pub fn get_hear_range(&self) -> i32 {
        self.hear_range
    }

    /// zombie.ui.TextDrawObject.Clear
    pub fn clear(&mut self) {
        self.original.clear();
        self.unformatted.clear();
        self.reset();
    }

    /// zombie.ui.TextDrawObject.reset: `currentLine` is the last line, `currentElement` its last element
    fn reset(&mut self) {
        self.lines.clear();
        self.lines.push(DrawLine {
            elements: vec![DrawElement::new()],
            ..DrawLine::default()
        });
        self.enabled = true;
        self.scramble_val = 0.0;
    }

    fn line(&mut self) -> &mut DrawLine {
        if self.lines.is_empty() {
            self.lines.push(DrawLine::default());
        }
        let n = self.lines.len() - 1;
        &mut self.lines[n]
    }

    fn element(&mut self) -> &mut DrawElement {
        let line = self.line();
        if line.elements.is_empty() {
            line.elements.push(DrawElement::new());
        }
        let n = line.elements.len() - 1;
        &mut line.elements[n]
    }

    /// zombie.ui.TextDrawObject.addNewLine
    fn add_new_line(&mut self) {
        let e = self.element().softclone();
        self.lines.push(DrawLine {
            elements: vec![e],
            ..DrawLine::default()
        });
    }

    /// zombie.ui.TextDrawObject.addText
    fn add_text(&mut self, word: &[u16]) {
        self.element().text.extend_from_slice(word);
        self.line().char_w += word.len() as i32;
    }

    /// zombie.ui.TextDrawObject.addWord
    fn add_word(&mut self, word: &[u16]) {
        let len = word.len() as i32;
        if self.max_chars_line > 0 && self.line().char_w + len >= self.max_chars_line {
            for i in 0..len / self.max_chars_line + 1 {
                let start = i * self.max_chars_line;
                let end = (start + self.max_chars_line).min(len);
                let part = &word[start as usize..end as usize];
                if !part.is_empty() {
                    if i > 0 || self.line().char_w != 0 {
                        self.add_new_line();
                    }
                    self.add_text(part);
                }
            }
        } else {
            self.add_text(word);
        }
    }

    /// zombie.ui.TextDrawObject.addNewElement
    fn add_new_element(&mut self) {
        if self.element().text.is_empty() {
            self.element().reset();
        } else {
            self.line().elements.push(DrawElement::new());
        }
    }

    fn set_element_color(&mut self, [r, g, b]: [i32; 3]) {
        let e = self.element();
        e.use_color = true;
        e.r = r as f32 / 255.0;
        e.g = g as f32 / 255.0;
        e.b = b as f32 / 255.0;
    }

    /// zombie.ui.TextDrawObject.readTag: the position after the tag, None when it is not one (-1)
    fn read_tag(
        &mut self,
        chars: &[u16],
        pos: usize,
        tag: &str,
        tm: &TextManager,
        texture: SharedTexture<'_>,
    ) -> Option<usize> {
        if self.allow_fonts && tag == "fnt" {
            let val = read_tag_value(chars, pos)?;
            let name = s(&val);
            // isValidFont
            if !self.valid_fonts.contains(&name) {
                return None;
            }
            let f = UIFont::from_string(&name)?;
            self.add_new_element();
            let e = self.element();
            e.use_font = true;
            e.font = tm.get_font_from_enum(Some(f));
            self.has_opened = true;
            return Some(pos + val.len() + 1);
        } else if (self.allow_images || self.allow_chat_icons) && tag == "img" {
            let img = read_tag_value(chars, pos)?;
            let mut name = s(&img);
            if java::trim(&name).is_empty() {
                return None;
            }
            self.add_new_element();
            let cols: Vec<String> = java::split_char(&name, ',')
                .iter()
                .map(|c| c.to_string())
                .collect();
            if cols.len() > 1 {
                name = cols[0].clone();
            }
            let mut text = java::trim(&name).to_string();
            if text == "music" {
                text = "Icon_music_notes".into();
            }
            let (mut tex, mut is_text_image) = (None, false);
            if self.allow_chat_icons && self.valid_images.contains(&text) {
                tex = texture(&text);
                is_text_image = true;
            } else if self.allow_images {
                tex = texture(&format!("Item_{text}"));
                if tex.is_none() {
                    tex = texture(&format!("media/ui/Container_{text}"));
                }
                if tex.is_some() {
                    is_text_image = false;
                    text = format!("Item_{text}");
                }
            }
            if self.allow_any_image && tex.is_none() {
                tex = texture(&text);
                if tex.is_some() {
                    is_text_image = false;
                }
            }
            let e = self.element();
            e.is_image = true;
            e.text = u(&text);
            e.tex = tex;
            e.is_text_image = is_text_image;
            if cols.len() == 4 {
                let c = [1, 2, 3].map(|i| try_color_int(&cols[i]));
                if !c.contains(&-1) {
                    self.set_element_color(c);
                }
            }
            self.add_new_element();
            return Some(pos + img.len() + 1);
        } else if self.allow_colors && tag == "col" {
            let color = read_tag_value(chars, pos)?;
            let name = s(&color);
            let cols = java::split_char(&name, ',');
            if cols.len() == 3 {
                let c = [0, 1, 2].map(|i| try_color_int(cols[i]));
                if !c.contains(&-1) {
                    self.add_new_element();
                    self.set_element_color(c);
                    self.has_opened = true;
                    return Some(pos + color.len() + 1);
                }
            }
        } else if tag == "cdt" {
            let time = read_tag_value(chars, pos)?;
            // the NumberFormatException is printed and the clock stays
            if let Some(v) = java::parse_float(&s(&time)) {
                self.internal_clock = v * 60.0;
            }
            return Some(pos + time.len() + 1);
        }
        None
    }

    /// zombie.ui.TextDrawObject.setDefaultFont
    pub fn set_default_font(&mut self, f: UIFont, tm: &TextManager, texture: SharedTexture<'_>) {
        if f != self.default_font_enum {
            let original = self.original.clone();
            self.read_string_font(f, Some(&original), self.max_chars_line, tm, texture);
        }
    }

    /// zombie.ui.TextDrawObject.ReadString(String)
    pub fn read_string(&mut self, str: Option<&str>, tm: &TextManager, texture: SharedTexture<'_>) {
        self.read_string_font(
            self.default_font_enum,
            str,
            self.max_chars_line,
            tm,
            texture,
        );
    }

    /// zombie.ui.TextDrawObject.ReadString(UIFont, String, int)
    pub fn read_string_font(
        &mut self,
        font: UIFont,
        str: Option<&str>,
        max_line_width: i32,
        tm: &TextManager,
        texture: SharedTexture<'_>,
    ) {
        let str = str.unwrap_or("");
        self.reset();
        // setDefaultFontInternal
        if self.default_font.is_none() || font != self.default_font_enum {
            self.default_font_enum = font;
            self.default_font = tm.get_font_from_enum(Some(font));
        }
        if self.default_font.is_none() {
            return;
        }
        self.max_chars_line = max_line_width;
        self.original = str.to_string();
        let chars = u(str);
        self.has_opened = false;
        let mut word: Vec<u16> = Vec::new();
        let at = |i: usize, c: u8| chars[i] == u16::from(c);
        let white = |i: usize| char::from_u32(chars[i].into()).is_some_and(java::is_whitespace);
        let mut i = 0;
        while i < chars.len() {
            if self.allow_bbcode && at(i, b'[') {
                if !word.is_empty() {
                    self.add_word(&word);
                    word.clear();
                }
                if i + 4 < chars.len() {
                    let tag = java::to_lower_case(&s(&chars[i + 1..i + 4]));
                    if self.allow_line_breaks && tag == "br/" {
                        self.add_new_line();
                        i += 5;
                        continue;
                    }
                    if !self.has_opened {
                        if let Some(pos) = self.read_tag(&chars, i + 4, &tag, tm, &mut *texture) {
                            i = pos + 1;
                            continue;
                        }
                    }
                }
                if self.has_opened && i + 2 < chars.len() && at(i + 1, b'/') && at(i + 2, b']') {
                    self.has_opened = false;
                    self.add_new_element();
                    i += 3;
                    continue;
                }
            }
            if white(i) && i > 0 && !white(i - 1) {
                self.add_word(&word);
                word.clear();
            }
            word.push(chars[i]);
            self.unformatted.push(chars[i]);
            i += 1;
        }
        if !word.is_empty() {
            self.add_word(&word);
        }
        self.calculate_dimensions();
    }

    /// zombie.ui.TextDrawObject.calculateDimensions
    pub fn calculate_dimensions(&mut self) {
        self.width = 0;
        self.height = 0;
        let mut max_height = 0;
        for d in &mut self.lines {
            d.h = 0;
            d.w = 0;
            for de in &mut d.elements {
                de.w = 0;
                de.h = 0;
                let font = match &de.font {
                    Some(f) if de.use_font => Some(f),
                    _ => self.default_font.as_ref(),
                };
                if let (true, Some((_, w, h))) = (de.is_image, &de.tex) {
                    if de.is_text_image {
                        de.w = *w;
                        de.h = *h;
                    } else {
                        de.w = (*w as f32 * 0.75) as i32;
                        de.h = (*h as f32 * 0.75) as i32;
                    }
                } else if let Some(f) = font {
                    let f = f.borrow();
                    de.w = f.get_width(&de.text);
                    de.h = f.get_height(&de.text);
                }
                d.w += de.w;
                d.h = d.h.max(de.h);
            }
            self.width = self.width.max(d.w);
            self.height += d.h;
            max_height = max_height.max(d.h);
        }
        if self.equalize_line_heights {
            self.height = 0;
            for line in &mut self.lines {
                line.h = max_height;
                self.height += max_height;
            }
        }
    }

    /// zombie.ui.TextDrawObject.Draw(double, double, boolean, float): the default colours with that alpha
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        sr: &mut SpriteRenderer,
        screen: (i32, i32),
        backdrop: Option<&crate::zombie::chat::nine_grid_texture::NineGridTexture>,
        x: f64,
        y: f64,
        draw_outlines: bool,
        alpha: f32,
    ) {
        let [r, g, b, _] = self.default;
        let c = [r, g, b, alpha];
        self.draw_raw(
            sr,
            screen,
            backdrop,
            self.default_horz,
            x,
            y,
            c,
            draw_outlines,
        );
    }

    /// zombie.ui.TextDrawObject.DrawRaw, `screen` being Core's width and height and `backdrop`
    /// ChatElement.backdropTexture. The host draws the text into the layer of the UI, so the blend is the one of
    /// `UIManager.useUiFbo` (the alpha is kept) and not `glBlendFunc(770, 771)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_raw(
        &self,
        sr: &mut SpriteRenderer,
        (screen_width, screen_height): (i32, i32),
        backdrop: Option<&crate::zombie::chat::nine_grid_texture::NineGridTexture>,
        horz: TextDrawHorizontal,
        x: f64,
        y: f64,
        [r, g, b, a]: [f32; 4],
        draw_outlines: bool,
    ) {
        let aligned = |w: i32, half: i32| match horz {
            TextDrawHorizontal::Center => x - f64::from(half),
            TextDrawHorizontal::Right => x - f64::from(w),
            TextDrawHorizontal::Left => x,
        };
        let mut draw_x = aligned(self.width, self.width / 2);
        let mut draw_y = y;
        if draw_x - 20.0 >= f64::from(screen_width)
            || draw_x + f64::from(self.width) + 20.0 <= 0.0
            || y - 20.0 >= f64::from(screen_height)
            || y + f64::from(self.height) + 20.0 <= 0.0
        {
            return;
        }
        sr.indie_gl_blend_func_separate(770, 771, 1, 771);
        if let (true, Some(bd)) = (self.draw_background, backdrop) {
            bd.render_inner_based(
                sr,
                [draw_x as i32, y as i32, self.width, self.height],
                [0.0, 0.0, 0.0, 0.4 * a],
            );
        }
        let [or, og, ob, mut outline_alpha] = self.outline;
        if draw_outlines && a < 1.0 {
            outline_alpha *= a;
        }
        // the order of the four outline passes
        const AROUND: [(f64, f64); 4] = [(-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)];
        for line in &self.lines {
            draw_x = aligned(line.w, line.w / 2);
            for elem in &line.elements {
                let y_offset = f64::from(line.h / 2 - elem.h / 2);
                let text = if self.scramble_val > 0.0 {
                    &elem.scramble_text
                } else {
                    &elem.text
                };
                if let (true, Some((tex, _, _))) = (elem.is_image, &elem.tex) {
                    let mut image = |dx: f64, dy: f64, [r, g, b, a]: [f32; 4]| {
                        sr.renderi(
                            Some(tex),
                            (draw_x + dx) as i32,
                            (draw_y + y_offset + dy) as i32,
                            elem.w,
                            elem.h,
                            r,
                            g,
                            b,
                            a,
                        );
                    };
                    if draw_outlines && elem.is_text_image {
                        for (dx, dy) in AROUND {
                            image(dx, dy, [or, og, ob, outline_alpha]);
                        }
                    }
                    if elem.use_color {
                        image(0.0, 0.0, [elem.r, elem.g, elem.b, a]);
                    } else if elem.is_text_image {
                        image(0.0, 0.0, [r, g, b, a]);
                    } else {
                        image(0.0, 0.0, [1.0, 1.0, 1.0, a]);
                    }
                } else {
                    let own = elem.font.as_ref().filter(|_| elem.use_font);
                    if let Some(font) = own.or(self.default_font.as_ref()) {
                        let font = font.borrow();
                        let mut write = |dx: f64, dy: f64, [r, g, b, a]: [f32; 4]| {
                            font.draw_string(
                                sr,
                                (draw_x + dx) as f32,
                                (draw_y + y_offset + dy) as f32,
                                text,
                                r,
                                g,
                                b,
                                a,
                            );
                        };
                        if draw_outlines {
                            for (dx, dy) in AROUND {
                                write(dx, dy, [or, og, ob, outline_alpha]);
                            }
                        }
                        // an element with its own font ignores its colour
                        if own.is_none() && elem.use_color {
                            write(0.0, 0.0, [elem.r, elem.g, elem.b, a]);
                        } else {
                            write(0.0, 0.0, [r, g, b, a]);
                        }
                    }
                }
                draw_x += f64::from(elem.w);
            }
            draw_y += f64::from(line.h);
        }
    }

    /// What `calculateDimensions` leaves of each line, for the comparison with the original: (w, h, charW) and, for
    /// each element, its text, size, colour (when it has one) and whether it is an image
    #[allow(clippy::type_complexity)]
    pub fn describe(
        &self,
    ) -> Vec<(
        (i32, i32, i32),
        Vec<(String, i32, i32, Option<[f32; 3]>, bool)>,
    )> {
        let elem = |e: &DrawElement| {
            let c = e.use_color.then_some([e.r, e.g, e.b]);
            (s(&e.text), e.w, e.h, c, e.is_image)
        };
        let lines = self.lines.iter();
        lines
            .map(|l| ((l.w, l.h, l.char_w), l.elements.iter().map(elem).collect()))
            .collect()
    }
}
