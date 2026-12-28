//! zombie.ui.AtomUI, AtomUIText and AtomUITexture (the PZAPI.UI atoms: newspapers and flyers, the fishing journal):
//! the fields, the geometry and the text layout. What calls Lua or draws is in `lua::exposed_atom_ui`.
//! NOT PORTED: AtomUITextEntry and AtomUIMap, which no window of the game opens.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::text_manager::FontRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, LuaStr, Object, TableRef, Userdata};
use crate::zombie::core::fonts::angel_code_font::{AngelCodeFont, CharDef};
use crate::zombie::core::textures::texture::TextureRef;

pub const ATOM: &str = "zombie.ui.AtomUI";
pub const TEXT: &str = "zombie.ui.AtomUIText";
pub const TEXTURE: &str = "zombie.ui.AtomUITexture";

/// The Lua functions loadFromTable keeps (luaMouseButtonDown ... luaResize), by the table's key
pub const HANDLERS: [&str; 13] = [
    "onMouseButtonDown",
    "onMouseButtonUp",
    "onMouseButtonDownOutside",
    "onMouseButtonUpOutside",
    "onMouseWheel",
    "onMouseMove",
    "onMouseMoveOutside",
    "update",
    "renderUpdate",
    "onKeyPress",
    "onKeyRepeat",
    "onKeyRelease",
    "onResize",
];

/// zombie.ui.AtomUI's fields
pub struct AtomUi {
    pub stencil: bool,
    pub stencil_node: Weak<AtomUiObject>,
    pub table: Option<TableRef>,
    pub uiname: Option<LuaStr>,
    pub nodes: Vec<Rc<AtomUiObject>>,
    pub parent_node: Weak<AtomUiObject>,
    pub visible: bool,
    pub enabled: bool,
    pub always_on_top: bool,
    pub always_back: bool,
    pub anchor_left: Option<f64>,
    pub anchor_right: Option<f64>,
    pub anchor_top: Option<f64>,
    pub anchor_down: Option<f64>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub pivot_x: f64,
    pub pivot_y: f64,
    pub angle: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    /// colorR, colorG, colorB, colorA
    pub color: [f32; 4],
    pub sin_a: f64,
    pub cos_a: f64,
    pub left_side: f64,
    pub right_side: f64,
    pub top_side: f64,
    pub down_side: f64,
    /// By the order of `HANDLERS`; nil is Java's null
    pub handlers: [Object; HANDLERS.len()],
}

/// zombie.ui.AtomUIText's fields
#[derive(Default)]
pub struct AtomText {
    pub font_to_use: Option<FontRef>,
    pub text: Option<LuaStr>,
    pub text_tracking: f64,
    pub text_leading: f64,
    /// -1 is none
    pub auto_width: i32,
    pub outline_thick: f32,
    pub outline_color: [f32; 4],
    pub shadow_value: f32,
    pub layout: TextLayout,
}

/// zombie.ui.AtomUIText.CharData: the index of its CharDef in the font's `chars`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharData {
    pub def: usize,
    pub x: f64,
    pub y: f64,
}

/// What AtomUIText.updateInternalValues leaves: textData, textWidth, textHeight, realTextHeight
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayout {
    pub chars: Vec<CharData>,
    pub text_width: i32,
    pub text_height: i32,
    pub real_text_height: i32,
}

/// zombie.ui.AtomUITexture's fields
#[derive(Default)]
pub struct AtomTexture {
    pub tex: Option<TextureRef>,
    pub slice_left: f64,
    pub slice_top: f64,
    pub slice_right: f64,
    pub slice_down: f64,
    pub anim_delay: f64,
    pub anim_frame_num: i32,
    pub anim_frame_rows: i32,
    pub anim_frame_columns: i32,
    pub texture_is_ready: bool,
    pub is_slice9: bool,
    pub slices: Vec<Slice>,
    pub is_anim: bool,
    pub frame_index: i32,
    pub frame_timer: i64,
    pub before_time: i64,
    pub is_anim_play: bool,
}

/// zombie.ui.AtomUITexture.Slice: left, right, top, down
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub side: [f64; 4],
    pub uv: [f64; 4],
}

/// Which class the element is, with that class's own fields
pub enum AtomKind {
    Plain,
    Text(AtomText),
    Texture(AtomTexture),
}

/// An AtomUI (or a subclass) as a Lua value
pub struct AtomUiObject {
    me: Weak<AtomUiObject>,
    class: &'static str,
    pub atom: RefCell<AtomUi>,
    pub kind: RefCell<AtomKind>,
}

impl Userdata for AtomUiObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named(self.class)
    }
    fn java_to_string(&self) -> String {
        format!(
            "{}@{:x}",
            self.class,
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `u instanceof AtomUI`
pub fn atom_ui(u: &Rc<dyn Userdata>) -> Option<&AtomUiObject> {
    u.as_any().downcast_ref()
}

impl AtomUiObject {
    /// zombie.ui.AtomUI.<init>(KahluaTable), of `class`
    pub fn new(class: &'static str, table: Option<TableRef>) -> Rc<AtomUiObject> {
        let atom = AtomUi {
            stencil: false,
            stencil_node: Weak::new(),
            table,
            uiname: Some(Vec::new().into()),
            nodes: Vec::new(),
            parent_node: Weak::new(),
            visible: true,
            enabled: true,
            always_on_top: false,
            always_back: false,
            anchor_left: None,
            anchor_right: None,
            anchor_top: None,
            anchor_down: None,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            pivot_x: 0.5,
            pivot_y: 0.5,
            angle: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            color: [1.0; 4],
            sin_a: 0.0,
            cos_a: 1.0,
            left_side: 0.0,
            right_side: 256.0,
            top_side: 0.0,
            down_side: 256.0,
            handlers: Default::default(),
        };
        let kind = match class {
            TEXT => AtomKind::Text(AtomText {
                auto_width: -1,
                ..AtomText::default()
            }),
            TEXTURE => AtomKind::Texture(AtomTexture::default()),
            _ => AtomKind::Plain,
        };
        Rc::new_cyclic(|me| AtomUiObject {
            me: me.clone(),
            class,
            atom: RefCell::new(atom),
            kind: RefCell::new(kind),
        })
    }

    /// This object, counted
    pub fn rc(&self) -> Rc<AtomUiObject> {
        self.me.upgrade().expect("a live object holds itself")
    }

    /// zombie.ui.AtomUI.getUIName
    pub fn get_ui_name(&self) -> Object {
        match &self.atom.borrow().uiname {
            Some(name) if !name.is_empty() => Object::String(name.clone()),
            _ => Object::str(self.class.trim_start_matches("zombie.ui.")),
        }
    }

    pub fn parent(&self) -> Option<Rc<AtomUiObject>> {
        self.atom.borrow().parent_node.upgrade()
    }

    pub fn node(&self, i: usize) -> Option<Rc<AtomUiObject>> {
        self.atom.borrow().nodes.get(i).cloned()
    }

    /// A Lua function loadFromTable kept, by its key in `HANDLERS`; nil when there is none
    pub fn handler(&self, name: &str) -> Object {
        HANDLERS
            .iter()
            .position(|h| *h == name)
            .map_or(Object::Nil, |i| self.atom.borrow().handlers[i].clone())
    }

    /// zombie.ui.AtomUI.updateInternalValues and its overrides; `None` is the NullPointerException of a text without
    /// its font or its string
    pub fn update_internal_values(&self) -> Option<()> {
        let mut a = self.atom.borrow_mut();
        a.left_side = -a.pivot_x * a.width;
        a.top_side = -a.pivot_y * a.height;
        a.right_side = a.left_side + a.width;
        a.down_side = a.top_side + a.height;
        let radian = a.angle.to_radians();
        a.cos_a = radian.cos();
        a.sin_a = radian.sin();
        match &mut *self.kind.borrow_mut() {
            AtomKind::Plain => {}
            AtomKind::Text(t) => {
                let font = t.font_to_use.as_ref()?.borrow();
                t.layout = layout_text(
                    &font,
                    t.text.as_ref()?,
                    t.auto_width,
                    t.text_tracking,
                    t.text_leading,
                );
            }
            AtomKind::Texture(t) => {
                t.texture_is_ready = t.is_ready();
                t.is_slice9 = t.slice_left != 0.0
                    || t.slice_right != 0.0
                    || t.slice_top != 0.0
                    || t.slice_down != 0.0;
                t.is_anim = t.anim_delay != 0.0
                    && t.anim_frame_num != 0
                    && t.anim_frame_rows != 0
                    && t.anim_frame_columns != 0;
                t.update_slices(&a);
            }
        }
        Some(())
    }

    /// zombie.ui.AtomUI.toLocalCoordinates
    pub fn to_local_coordinates(&self, x: f64, y: f64) -> [f64; 2] {
        let a = self.atom.borrow();
        let lx = x * a.cos_a - y * a.sin_a;
        let ly = x * a.sin_a + y * a.cos_a;
        [lx / a.scale_x, ly / a.scale_y]
    }

    /// zombie.ui.AtomUI.getLocalPosition
    pub fn get_local_position(&self, absolute_x: f64, absolute_y: f64) -> [f64; 2] {
        let local = match self.parent() {
            Some(p) => p.get_local_position(absolute_x, absolute_y),
            None => [absolute_x, absolute_y],
        };
        let (x, y) = self.position();
        self.to_local_coordinates(local[0] - x, local[1] - y)
    }

    /// `x` and `y`
    pub fn position(&self) -> (f64, f64) {
        let a = self.atom.borrow();
        (a.x, a.y)
    }

    /// zombie.ui.AtomUI.getLuaParentPosition: scaled and turned, without this element's position
    pub fn get_parent_position(&self, x: f64, y: f64) -> [f64; 2] {
        let a = self.atom.borrow();
        let x = x * a.scale_x;
        let y = y * a.scale_y;
        [x * a.cos_a + y * a.sin_a, -x * a.sin_a + y * a.cos_a]
    }

    /// zombie.ui.AtomUI.getAbsolutePosition
    pub fn get_absolute_position(&self, local_x: f64, local_y: f64) -> [f64; 2] {
        let [px, py] = self.get_parent_position(local_x, local_y);
        let (x, y) = self.position();
        match self.parent() {
            Some(p) => p.get_absolute_position(px + x, py + y),
            None => [px + x, py + y],
        }
    }

    /// The absolute corners of a rectangle (left, right, top, down): left top, right top, right down, left down
    pub fn corners(&self, [left, right, top, down]: [f64; 4]) -> [[f64; 2]; 4] {
        [[left, top], [right, top], [right, down], [left, down]]
            .map(|[x, y]| self.get_absolute_position(x, y))
    }

    /// leftSide, rightSide, topSide, downSide
    pub fn sides(&self) -> [f64; 4] {
        let a = self.atom.borrow();
        [a.left_side, a.right_side, a.top_side, a.down_side]
    }

    /// `lx >= leftSide && ly >= topSide && lx < rightSide && ly < downSide`
    pub fn inside(&self, lx: f64, ly: f64) -> bool {
        let [left, right, top, down] = self.sides();
        lx >= left && ly >= top && lx < right && ly < down
    }

    /// zombie.ui.AtomUI.isOverElementLocal
    pub fn is_over_element_local(&self, x: f64, y: f64) -> bool {
        let [lx, ly] = self.to_local_coordinates(x, y);
        if self.inside(lx, ly) {
            return true;
        }
        let [left, right, top, down] = self.sides();
        if self.atom.borrow().stencil && (lx < left || ly < top || lx >= right || ly >= down) {
            return false;
        }
        self.atom.borrow().nodes.iter().any(|ui| {
            let (ux, uy) = ui.position();
            ui.is_over_element_local(lx - ux, ly - uy)
        })
    }

    /// zombie.ui.AtomUI.isOverElement, which isPointOver is too
    pub fn is_over_element(&self, mx: f64, my: f64) -> bool {
        let (visible, x, y) = {
            let a = self.atom.borrow();
            (a.visible, a.x, a.y)
        };
        visible && self.is_over_element_local(mx - x, my - y)
    }

    /// zombie.ui.AtomUI.checkStencilCollision
    pub fn check_stencil_collision(&self) -> bool {
        let Some(node) = self.atom.borrow().stencil_node.upgrade() else {
            return true;
        };
        let size = |o: &AtomUiObject| {
            let a = o.atom.borrow();
            (a.width, a.height)
        };
        let (w, h) = size(self);
        let (nw, nh) = size(&node);
        let a1 = self.get_absolute_position(0.0, 0.0);
        let a2 = self.get_absolute_position(w, h);
        let b1 = node.get_absolute_position(0.0, 0.0);
        let b2 = node.get_absolute_position(nw, nh);
        !(a1[0] > b2[0] || a1[1] > b2[1] || a2[0] < b1[0] || a2[1] < b1[1])
    }

    /// zombie.ui.AtomUIText.getSdfThreshold
    pub fn get_sdf_threshold(&self) -> f32 {
        let p0 = self.get_absolute_position(-5.0, 0.0);
        let p1 = self.get_absolute_position(5.0, 0.0);
        let distance = (p0[0] - p1[0]).hypot(p0[1] - p1[1]);
        (0.125 / (distance / 10.0)) as f32
    }
}

impl AtomTexture {
    /// `this.tex == null || this.tex.isReady()`
    pub fn is_ready(&self) -> bool {
        self.tex.as_ref().is_none_or(|t| t.borrow().ready)
    }

    /// zombie.ui.AtomUITexture.updateSlices, updateSlicesAnim and updateSlices9
    pub fn update_slices(&mut self, a: &AtomUi) {
        self.slices.clear();
        let Some(tex) = self.tex.clone() else {
            return;
        };
        let tex = tex.borrow();
        if !tex.ready {
            return;
        }
        let uvx = f64::from(tex.x_start);
        let uvy = f64::from(tex.y_start);
        let uvw = f64::from(tex.x_end) - uvx;
        let uvh = f64::from(tex.y_end) - uvy;
        if self.is_slice9 {
            let (tw, th) = (f64::from(tex.width), f64::from(tex.height));
            let (left, right) = (self.slice_left, self.slice_right);
            let (top, down) = (self.slice_top, self.slice_down);
            let x = [
                a.left_side,
                a.left_side + left,
                a.right_side - right,
                a.right_side,
            ];
            let y = [
                a.top_side,
                a.top_side + top,
                a.down_side - down,
                a.down_side,
            ];
            let u = [
                uvx,
                uvx + uvw * (left / tw),
                uvx + uvw * ((tw - right) / tw),
                uvx + uvw,
            ];
            let v = [
                uvy,
                uvy + uvh * (top / th),
                uvy + uvh * ((th - down) / th),
                uvy + uvh,
            ];
            let columns = [left != 0.0, true, right != 0.0];
            let rows = [top != 0.0, true, down != 0.0];
            for (j, row) in rows.into_iter().enumerate() {
                for (i, column) in columns.into_iter().enumerate() {
                    if row && column {
                        self.slices.push(Slice {
                            side: [x[i], x[i + 1], y[j], y[j + 1]],
                            uv: [u[i], u[i + 1], v[j], v[j + 1]],
                        });
                    }
                }
            }
        } else if self.is_anim {
            let fw = uvw / f64::from(self.anim_frame_columns);
            let fh = uvh / f64::from(self.anim_frame_rows);
            for y in 0..self.anim_frame_rows {
                for x in 0..self.anim_frame_columns {
                    if y * self.anim_frame_columns + x >= self.anim_frame_num {
                        return;
                    }
                    self.slices.push(Slice {
                        side: [0.0; 4],
                        uv: [
                            uvx + fw * f64::from(x),
                            uvx + fw * f64::from(x + 1),
                            uvy + fh * f64::from(y),
                            uvy + fh * f64::from(y + 1),
                        ],
                    });
                }
            }
        }
    }
}

/// The CharDef of a code unit: past the font's end it is '?' (63)
fn char_def(font: &AngelCodeFont, id: &mut i32) -> Option<usize> {
    if *id as usize >= font.chars.len() {
        *id = 63;
    }
    let i = *id as usize;
    font.chars.get(i)?.as_ref().map(|_| i)
}

/// zombie.ui.AtomUIText.updateInternalValues after AtomUI's: the line breaks and the justified spaces of `autoWidth`,
/// then every character's place.
pub fn layout_text(
    font: &AngelCodeFont,
    text: &[u16],
    auto_width: i32,
    text_tracking: f64,
    text_leading: f64,
) -> TextLayout {
    const NEW_LINE: u16 = 10;
    let def = |i: usize| -> &CharDef { font.chars[i].as_ref().expect("char_def found it") };
    let mut out = TextLayout {
        text_height: font.get_height(text),
        ..TextLayout::default()
    };
    let num_chars = text.len();
    let mut data = text.to_vec();
    let mut add_tracking: Vec<f64> = Vec::new();
    let mut last_space: Option<usize> = None;
    let mut start_index = 0usize;
    let mut diff = 0.0f64;
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut diff_x = 0.0f32;
    let mut last_char_def: Option<usize> = None;
    let mut space_num = 0i32;
    if auto_width != -1 {
        for i in 0..num_chars {
            let mut id = i32::from(data[i]);
            if id == 10 {
                x = 0.0;
                let more = add_tracking.len() + (start_index..=i).count();
                add_tracking.resize(more, 0.0);
                start_index = i + 1;
                last_space = None;
                space_num = 0;
                y += 1.0;
            } else {
                if id == 32 {
                    diff = f64::from(auto_width as f32 - x);
                    if y == 0.0 {
                        if let Some(l) = last_char_def {
                            diff -= f64::from(def(l).xadvance) / 2.0;
                        }
                    }
                    last_space = Some(i);
                    diff_x = x;
                    space_num += 1;
                }
                if x >= auto_width as f32 {
                    if let Some(space) = last_space {
                        data[space] = NEW_LINE;
                        let mut is_start_line_space = true;
                        for &c in &data[start_index..=space] {
                            if c == 32 {
                                if !is_start_line_space {
                                    add_tracking.push(diff / f64::from(space_num - 1));
                                } else {
                                    space_num -= 1;
                                    add_tracking.push(0.0);
                                }
                            } else {
                                is_start_line_space = false;
                                add_tracking.push(0.0);
                            }
                        }
                        start_index = space + 1;
                        last_space = None;
                        space_num = 0;
                        y += 1.0;
                        x -= diff_x;
                    }
                }
                if let Some(c) = char_def(font, &mut id) {
                    if let Some(l) = last_char_def {
                        x += def(l).get_kerning(id) as f32;
                    }
                    last_char_def = Some(c);
                    x = (f64::from(x) + (f64::from(def(c).xadvance) + text_tracking)) as f32;
                }
            }
        }
    }
    x = 0.0;
    y = 0.0;
    last_char_def = None;
    for (ix, &unit) in data.iter().enumerate() {
        let mut id = i32::from(unit);
        if id == 10 {
            out.text_width = x.max(out.text_width as f32) as i32;
            x = 0.0;
            y = (f64::from(y) + (f64::from(font.get_line_height()) + text_leading)) as f32;
        } else if let Some(c) = char_def(font, &mut id) {
            if let Some(l) = last_char_def {
                x += def(l).get_kerning(id) as f32;
            }
            last_char_def = Some(c);
            out.chars.push(CharData {
                def: c,
                x: f64::from(x),
                y: f64::from(y),
            });
            x = (f64::from(x) + (f64::from(def(c).xadvance) + text_tracking)) as f32;
            if let Some(extra) = add_tracking.get(ix) {
                x = (f64::from(x) + extra) as f32;
            }
        }
    }
    out.text_width = x.max(out.text_width as f32) as i32;
    out.real_text_height = y.max(out.text_height as f32) as i32;
    out
}
