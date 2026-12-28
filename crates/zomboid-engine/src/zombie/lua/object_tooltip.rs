//! zombie.ui.ObjectTooltip with its Layout and LayoutItem: the element an item (or a crop) draws its rows on. The
//! original keeps freed layouts and rows for later use; here they are made anew, which nothing can tell apart.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, string_arg,
    type_error, ud, want_args, CoreObject,
};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::java;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::textures::color_info::ColorInfo;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::ui_element::{UIElement, UIElementObject};
use crate::zombie::ui::ui_font::UIFont;

const TOOLTIP: &str = "zombie.ui.ObjectTooltip";
const LAYOUT: &str = "zombie.ui.ObjectTooltip$Layout";
const LAYOUT_ITEM: &str = "zombie.ui.ObjectTooltip$LayoutItem";

pub(super) type Rgba = [f32; 4];
type Value = Rc<dyn Userdata>;

/// ObjectTooltip's statics.
pub struct TooltipStatics {
    pub font: UIFont,
    font_size: String,
    pub line_spacing: i32,
    static_pad: [i32; 4],
    /// HandWeapon.bulletName by item id (`null` until the first tooltip).
    pub bullet_names: std::collections::HashMap<i32, String>,
    /// zombie.entity.components.fluids.Fluid by type name (None: no script defines it).
    pub fluids: std::collections::HashMap<String, Option<super::item_tooltip::FluidDef>>,
    /// Item.researchableRecipes of every item, made by the first tooltip.
    pub research: Option<Rc<super::item_tooltip::ResearchIndex>>,
}

impl Default for TooltipStatics {
    fn default() -> Self {
        TooltipStatics {
            font: UIFont::Small,
            font_size: "Small".to_string(),
            line_spacing: 14,
            static_pad: [-1, 0, 0, 0],
            bullet_names: Default::default(),
            fluids: Default::default(),
            research: None,
        }
    }
}

/// zombie.ui.ObjectTooltip as a Lua value. NOT PORTED: `object` and `item` (`show`, the map object's special tooltip).
pub struct ObjectTooltipObject {
    pub element: UIElementObject,
    /// padLeft, padTop, padRight, padBottom
    pad: Cell<[i32; 4]>,
    character: RefCell<Option<Rc<IsoPlayerObject>>>,
    measure_only: Cell<bool>,
    weight_of_stack: Cell<f32>,
    alpha: Cell<f32>,
    target_alpha: Cell<f32>,
    show_delay: Cell<i32>,
}

/// zombie.ui.ObjectTooltip.Layout
#[derive(Default)]
pub struct LayoutObject {
    items: RefCell<Vec<Rc<LayoutItemObject>>>,
    min_label_width: Cell<i32>,
    min_value_width: Cell<i32>,
}

/// zombie.ui.ObjectTooltip.LayoutItem
pub struct LayoutItem {
    label: Option<String>,
    c0: Rgba,
    has_value: bool,
    could_have_value: bool,
    value: Option<String>,
    right_justify: bool,
    c1: Rgba,
    progress_fraction: f32,
    label_width: i32,
    value_width: i32,
    value_width_right: i32,
    progress_width: i32,
    height: i32,
}

pub struct LayoutItemObject(RefCell<LayoutItem>);

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(ObjectTooltipObject, TOOLTIP);
userdata!(LayoutObject, LAYOUT);
userdata!(LayoutItemObject, LAYOUT_ITEM);

fn with_core<R>(s: &Rc<JavaStatics>, f: impl FnOnce(&CoreObject) -> R) -> Result<R, Fail> {
    Ok(f(&super::exposed_methods::core(s)))
}

/// The value of a Core option that is a boolean, a string, ... as its text.
pub(super) fn option_text(s: &Rc<JavaStatics>, field: &'static str) -> Result<String, Fail> {
    with_core(s, |c| c.options.borrow().get(field).value_as_string())
}

/// Core.getGoodHighlitedColor and getBadHighlitedColor
pub(super) fn highlights(s: &Rc<JavaStatics>) -> Result<[Rc<ColorInfo>; 2], Fail> {
    with_core(s, |c| {
        let options = c.options.borrow();
        [
            ("optionGoodHighlightColor", &c.good_highlited_color),
            ("optionBadHighlightColor", &c.bad_highlited_color),
        ]
        .map(|(field, color)| {
            options.get(field).array_value().value_as_color_info(color);
            color.clone()
        })
    })
}

pub(super) fn measure(s: &Rc<JavaStatics>, font: UIFont, text: &str) -> Result<i32, Fail> {
    let text: Vec<u16> = text.encode_utf16().collect();
    super::exposed_ui::with_tm(s, |tm| tm.measure_string_x(Some(font), Some(&text)))?
        .map_err(|_| npe())
}

pub(super) fn line_height(s: &Rc<JavaStatics>, font: UIFont) -> Result<i32, Fail> {
    super::exposed_ui::with_tm(s, |tm| tm.get_font_height(Some(font)))?.map_err(|_| npe())
}

/// zombie.ui.ObjectTooltip.checkFont
pub(super) fn check_font(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    let option = option_text(s, "optionTooltipFont")?;
    if s.state.tooltip.borrow().font_size != option {
        let font = match option.as_str() {
            "Large" => UIFont::Large,
            "Medium" => UIFont::Medium,
            _ => UIFont::Small,
        };
        let spacing = line_height(s, font)?;
        let mut st = s.state.tooltip.borrow_mut();
        (st.font, st.font_size, st.line_spacing) = (font, option, spacing);
    }
    let font = s.state.tooltip.borrow().font;
    let w = measure(s, font, "0")?;
    s.state.tooltip.borrow_mut().static_pad = [w, w / 2, w, w / 2];
    Ok(())
}

/// zombie.ui.ObjectTooltip.<init>
pub(super) fn new(s: &Rc<JavaStatics>) -> Result<Object, Fail> {
    let mut element = UIElement::new(None);
    (element.width, element.height) = (130.0, 130.0);
    element.default_draw = false;
    let font = s.state.tooltip.borrow().font;
    let spacing = line_height(s, font)?;
    s.state.tooltip.borrow_mut().line_spacing = spacing;
    check_font(s)?;
    Ok(ud(Rc::new(ObjectTooltipObject {
        element: UIElementObject(RefCell::new(element)),
        pad: Cell::new([5; 4]),
        character: RefCell::new(None),
        measure_only: Cell::new(false),
        weight_of_stack: Cell::new(0.0),
        alpha: Cell::new(0.0),
        target_alpha: Cell::new(0.0),
        show_delay: Cell::new(0),
    })))
}

/// The receiver tooltip, as the UI element its drawing goes to.
pub struct Tooltip<'a> {
    pub s: &'a Rc<JavaStatics>,
    pub u: &'a Value,
    t: &'a ObjectTooltipObject,
}

pub(super) fn tooltip<'a>(s: &'a Rc<JavaStatics>, u: &'a Value) -> Result<Tooltip<'a>, Fail> {
    let t = u.as_any().downcast_ref().ok_or_else(npe)?;
    Ok(Tooltip { s, u, t })
}

impl Tooltip<'_> {
    pub fn pad_left(&self) -> i32 {
        self.t.pad.get()[0]
    }
    pub fn pad_top(&self) -> i32 {
        self.t.pad.get()[1]
    }
    pub fn pad_right(&self) -> i32 {
        self.t.pad.get()[2]
    }
    pub fn pad_bottom(&self) -> i32 {
        self.t.pad.get()[3]
    }
    pub fn font(&self) -> UIFont {
        self.s.state.tooltip.borrow().font
    }
    pub fn line_spacing(&self) -> i32 {
        self.s.state.tooltip.borrow().line_spacing
    }
    pub fn character(&self) -> Option<Rc<IsoPlayerObject>> {
        self.t.character.borrow().clone()
    }
    pub fn weight_of_stack(&self) -> f32 {
        self.t.weight_of_stack.get()
    }
    pub fn width(&self) -> f32 {
        self.t.element.0.borrow().width
    }
    pub fn height(&self) -> f32 {
        self.t.element.0.borrow().height
    }
    pub fn set_width(&self, w: f64) {
        self.t.element.0.borrow_mut().set_width(w);
    }
    pub fn set_height(&self, h: f64) {
        self.t.element.0.borrow_mut().set_height(h);
    }

    /// zombie.ui.ObjectTooltip.render: nothing while `alpha <= 0`. NOT PORTED: an alpha raised by `update` (only
    /// `show` sets targetAlpha) and the element's own render then.
    pub fn render(&self) -> Result<(), Fail> {
        if self.t.element.0.borrow().visible && self.t.alpha.get() > 0.0 {
            return Err(super::item_place::not_ported(
                "ObjectTooltip.render of a shown tooltip",
            ));
        }
        Ok(())
    }

    /// zombie.ui.ObjectTooltip.DrawText(UIFont, String, ...)
    pub fn draw_text(
        &self,
        text: &str,
        (x, y): (f64, f64),
        [r, g, b, a]: Rgba,
    ) -> Result<(), Fail> {
        if self.t.measure_only.get() {
            return Ok(());
        }
        let text: Vec<u16> = text.encode_utf16().collect();
        super::exposed_ui::draw_text(
            self.s,
            self.u,
            Some(self.font()),
            Some(&text),
            (x, y),
            [r, g, b, a].map(f64::from),
        )
    }

    /// zombie.ui.ObjectTooltip.DrawTextRight(UIFont, String, ...)
    fn draw_text_right(&self, text: &str, at: (f64, f64), c: Rgba) -> Result<(), Fail> {
        if self.t.measure_only.get() {
            return Ok(());
        }
        let text: Vec<u16> = text.encode_utf16().collect();
        super::exposed_ui::draw_text_right(
            self.s,
            self.u,
            Some(self.font()),
            Some(&text),
            at,
            c.map(f64::from),
        )
    }

    /// zombie.ui.ObjectTooltip.DrawTextureScaledAspect
    pub fn draw_texture_scaled_aspect(
        &self,
        tex: Option<TextureRef>,
        rect: [f64; 4],
        c: Rgba,
    ) -> Result<(), Fail> {
        if self.t.measure_only.get() {
            return Ok(());
        }
        super::exposed_ui::draw_texture_scaled_aspect(self.s, self.u, tex, rect, c.map(f64::from))
    }

    /// zombie.ui.ObjectTooltip.DrawProgressBar
    fn draw_progress_bar(&self, [x, y, w, h]: [i32; 4], f: f32, c: [f64; 4]) -> Result<(), Fail> {
        if self.t.measure_only.get() {
            return Ok(());
        }
        let f = f.clamp(0.0, 1.0);
        let done = f64::from(w as f32 * f).floor() as i32;
        let [x, y, w, h, done] = [x, y, w, h, done].map(f64::from);
        let rect = |r, c| super::exposed_ui::draw_texture_scaled_col(self.s, self.u, None, r, c);
        rect([x - 1.0, y - 1.0, w + 2.0, h], [0.25, 0.25, 0.25, 1.0])?;
        if f != 0.0 && f != 1.0 {
            rect([x + done, y, w - done, h - 2.0], [0.5, 0.5, 0.5, 1.0])?;
        }
        rect([x, y, done, h - 2.0], c)
    }

    /// zombie.ui.ObjectTooltip.adjustWidth
    pub fn adjust_width(&self, text_x: i32, text: &str) -> Result<(), Fail> {
        let w = measure(self.s, self.font(), text)?;
        let right = text_x + w + self.pad_right();
        if right as f32 > self.width() {
            self.set_width(f64::from(right));
        }
        Ok(())
    }

    /// zombie.ui.ObjectTooltip.beginLayout
    pub fn begin_layout(&self) -> Rc<LayoutObject> {
        self.t.pad.set(self.s.state.tooltip.borrow().static_pad);
        Rc::new(LayoutObject::default())
    }

    /// zombie.ui.ObjectTooltip.update
    fn update(&self) {
        let t = self.t;
        let (alpha, target) = (t.alpha.get(), t.target_alpha.get());
        if alpha <= 0.0 && target == 0.0 {
            return;
        }
        if t.show_delay.get() > 0 {
            t.show_delay.set(t.show_delay.get() - 1);
            if t.show_delay.get() == 0 {
                t.element.0.borrow_mut().visible = true;
            }
        } else if alpha < target {
            t.alpha.set((alpha + 0.1f32).min(0.5));
        } else if alpha > target {
            t.alpha.set((alpha - 0.1f32).max(target));
        }
    }
}

impl LayoutObject {
    pub fn set_min_widths(&self, label: i32, value: i32) {
        self.min_label_width.set(label);
        self.min_value_width.set(value);
    }

    /// zombie.ui.ObjectTooltip.Layout.addItem
    pub fn add_item(&self) -> Rc<LayoutItemObject> {
        let item = Rc::new(LayoutItemObject(RefCell::new(LayoutItem {
            label: None,
            c0: [0.0; 4],
            has_value: false,
            could_have_value: false,
            value: None,
            right_justify: false,
            c1: [0.0; 4],
            progress_fraction: -1.0,
            label_width: 0,
            value_width: 0,
            value_width_right: 0,
            progress_width: 0,
            height: 0,
        })));
        self.items.borrow_mut().push(item.clone());
        item
    }

    /// zombie.ui.ObjectTooltip.Layout.render. `next` is a public field nothing sets (no nested layout).
    pub fn render(&self, left: i32, mut top: i32, ui: &Tooltip) -> Result<i32, Fail> {
        let min_label = self.min_label_width.get();
        let mut width_label = min_label;
        let mut width_value = self.min_value_width.get();
        let mut width_value_right = width_value;
        let mut width_progress = 0;
        let mut width_total = 0;
        let pad_x = measure(ui.s, ui.font(), "W")?.max(8);
        let mut mid = 0;
        let items = self.items.borrow().clone();
        for item in &items {
            item.calc_sizes(ui.s)?;
            let item = item.0.borrow();
            if item.has_value {
                width_label = width_label.max(item.label_width);
                width_value = width_value.max(item.value_width);
                width_value_right = width_value_right.max(item.value_width_right);
                width_progress = width_progress.max(item.progress_width);
                mid = mid.max(item.label_width.max(min_label) + pad_x);
                width_total = width_total.max(
                    width_label + pad_x + width_value.max(width_value_right).max(width_progress),
                );
            } else {
                if item.could_have_value {
                    width_label = width_label.max(item.label_width);
                }
                width_total = width_total.max(item.label_width);
            }
        }
        let right = left + width_total + ui.pad_right();
        if right as f32 > ui.width() {
            ui.set_width(f64::from(right));
        }
        for item in &items {
            let item = item.0.borrow();
            let right = if item.progress_fraction != -1.0 {
                item.progress_width
            } else {
                width_value_right
            };
            item.render(left, top, mid, right, ui)?;
            top += item.height;
        }
        Ok(top)
    }
}

impl LayoutItem {
    /// zombie.ui.ObjectTooltip.LayoutItem.render
    fn render(&self, x: i32, y: i32, mid: i32, right: i32, ui: &Tooltip) -> Result<(), Fail> {
        let at = |x: i32| (f64::from(x), f64::from(y));
        if let Some(label) = &self.label {
            ui.draw_text(label, at(x), self.c0)?;
        }
        if let Some(value) = &self.value {
            if self.right_justify {
                ui.draw_text_right(value, at(x + mid + right), self.c1)?;
            } else {
                ui.draw_text(value, at(x + mid), self.c1)?;
            }
        }
        if self.progress_fraction != -1.0 {
            let (h, spacing) = {
                let st = ui.s.state.tooltip.borrow();
                let h = match st.font_size.as_str() {
                    "Medium" => 6,
                    "Large" => 7,
                    _ => 5,
                };
                (h, st.line_spacing)
            };
            ui.draw_progress_bar(
                [x + mid, y + spacing / 2 - 1, right, h],
                self.progress_fraction,
                self.c1.map(f64::from),
            )?;
        }
        Ok(())
    }
}

impl LayoutItemObject {
    pub fn set_label(&self, label: String, c: Rgba) {
        let mut i = self.0.borrow_mut();
        (i.label, i.c0) = (Some(label), c);
    }

    pub fn set_value(&self, value: String, c: Rgba) {
        let mut i = self.0.borrow_mut();
        (i.value, i.c1) = (Some(value), c);
        (i.has_value, i.right_justify) = (true, true);
    }

    /// zombie.ui.ObjectTooltip.LayoutItem.setValueRight(int, boolean)
    pub fn set_value_right(
        &self,
        s: &Rc<JavaStatics>,
        value: i32,
        high_good: bool,
    ) -> Result<(), Fail> {
        let plus = if value > 0 { "+" } else { "" };
        let [good, bad] = highlights(s)?;
        let c = if (value >= 0 || !high_good) && (value <= 0 || high_good) {
            good
        } else {
            bad
        };
        self.set_value(
            format!("{plus}{value}"),
            [c.r.get(), c.g.get(), c.b.get(), 1.0],
        );
        Ok(())
    }

    /// zombie.ui.ObjectTooltip.LayoutItem.setValueRightNoPlus(float)
    pub fn set_float(&self, value: f32) {
        let value = ((value + 0.005f32) * 100.0f32) as i32 as f32 / 100.0f32;
        self.set_value(java::float_to_string(value), [1.0; 4]);
    }

    /// zombie.ui.ObjectTooltip.LayoutItem.setValueRightNoPlus(int)
    pub fn set_int(&self, value: i32) {
        self.set_value(value.to_string(), [1.0; 4]);
    }

    pub fn set_progress(&self, fraction: f32, c: Rgba) {
        let mut i = self.0.borrow_mut();
        (i.progress_fraction, i.c1, i.has_value) = (fraction, c, true);
    }

    /// zombie.ui.ObjectTooltip.LayoutItem.calcSizes
    fn calc_sizes(&self, s: &Rc<JavaStatics>) -> Result<(), Fail> {
        let (font, spacing) = {
            let st = s.state.tooltip.borrow();
            (st.font, st.line_spacing)
        };
        let mut i = self.0.borrow_mut();
        (i.label_width, i.value_width) = (0, 0);
        (i.value_width_right, i.progress_width) = (0, 0);
        let mut lines = 1;
        if let Some(label) = &i.label {
            lines = 1 + label.matches('\n').count() as i32;
            i.label_width = measure(s, font, label)?;
        }
        if i.has_value {
            if let Some(value) = &i.value {
                lines = lines.max(1 + value.matches('\n').count() as i32);
                let w = measure(s, font, value)?;
                (i.value_width, i.value_width_right) =
                    if i.right_justify { (0, w) } else { (w, 0) };
            } else if i.progress_fraction != -1.0 {
                i.progress_width = 80;
            }
        }
        i.height = lines * spacing;
        Ok(())
    }

    /// zombie.ui.ObjectTooltip.LayoutItem.reset
    fn reset(&self) {
        let mut i = self.0.borrow_mut();
        (i.label, i.value) = (None, None);
        (i.has_value, i.could_have_value, i.right_justify) = (false, false, false);
        i.progress_fraction = -1.0;
    }
}

fn me(cf: &FrameRef, i: i32) -> Result<Value, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<ObjectTooltipObject>() => Ok(u),
        o => Err(type_error("ObjectTooltip", &o)),
    }
}

fn layout_arg(cf: &FrameRef, i: i32) -> Result<Value, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<LayoutObject>() => Ok(u),
        Object::Nil => Err(npe()),
        o => Err(type_error("Layout", &o)),
    }
}

fn rgba_args(cf: &FrameRef, from: i32) -> Result<Rgba, Fail> {
    let mut c = [0.0; 4];
    for (k, v) in c.iter_mut().enumerate() {
        *v = float_arg(cf, from + k as i32)?;
    }
    Ok(c)
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (TOOLTIP, "new") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, new(s)?)
        },
        (TOOLTIP, "checkFont") => |s, _, _, n| {
            want_args(n, false, 0)?;
            check_font(s)?;
            Ok(0)
        },
        (LAYOUT, "new") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(Rc::new(LayoutObject::default())))
        },
        (LAYOUT_ITEM, "new") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(LayoutObject::default().add_item()))
        },
        _ => return None,
    })
}

/// The methods the tooltip and its nested classes have beside UIElement's.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        TOOLTIP => tooltip_method(name),
        LAYOUT => layout_method(name),
        LAYOUT_ITEM => layout_item_method(name),
        _ => None,
    }
}

fn tooltip_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setCharacter" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = me(cf, 0)?;
            let chr = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(c) => {
                    let p = c.as_any().downcast_ref::<IsoPlayerObject>();
                    Some(
                        p.and_then(|p| p.inventory.owner.upgrade())
                            .ok_or_else(npe)?,
                    )
                }
                o => return Err(type_error("IsoGameCharacter", &o)),
            };
            *tooltip(s, &u)?.t.character.borrow_mut() = chr;
            Ok(0)
        },
        "getCharacter" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let chr = tooltip(s, &me(cf, 0)?)?.character();
            ret(cf, chr.map_or(Object::Nil, |c| Object::Userdata(c)))
        },
        "setMeasureOnly" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            tooltip(s, &me(cf, 0)?)?.t.measure_only.set(b);
            Ok(0)
        },
        "isMeasureOnly" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = tooltip(s, &me(cf, 0)?)?.t.measure_only.get();
            ret_bool(cf, b)
        },
        "setWeightOfStack" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let w = float_arg(cf, 1)?;
            tooltip(s, &me(cf, 0)?)?.t.weight_of_stack.set(w);
            Ok(0)
        },
        "getWeightOfStack" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let w = tooltip(s, &me(cf, 0)?)?.weight_of_stack();
            ret_float(cf, w)
        },
        "getLineSpacing" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.tooltip.borrow().line_spacing;
            ret_int(cf, v)
        },
        "getFont" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let font = s.state.tooltip.borrow().font;
            ret(cf, s.field("zombie.ui.UIFont", font.name()))
        },
        "beginLayout" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = tooltip(s, &me(cf, 0)?)?.begin_layout();
            ret(cf, ud(l))
        },
        // endLayout(Layout): clears it (`free`) and keeps it for beginLayout
        "endLayout" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            if !matches!(cf.get(1), Object::Nil) {
                free(&layout_arg(cf, 1)?)?;
            }
            Ok(0)
        },
        "adjustWidth" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, text) = (int_arg(cf, 1)?, string_arg(cf, 2)?.unwrap_or_default());
            tooltip(s, &me(cf, 0)?)?.adjust_width(x, &text)?;
            Ok(0)
        },
        "render" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            tooltip(s, &me(cf, 0)?)?.render()?;
            Ok(0)
        },
        "update" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            tooltip(s, &me(cf, 0)?)?.update();
            Ok(0)
        },
        "hide" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf, 0)?;
            let t = tooltip(s, &u)?.t;
            t.show_delay.set(0);
            t.element.0.borrow_mut().visible = false;
            Ok(0)
        },
        // The drawing methods it overrides: nothing with measureOnly on, else UIElement's
        "DrawText" => |s, t, cf, n| gated(s, t, cf, n, "DrawText"),
        "DrawTextCentre" => |s, t, cf, n| gated(s, t, cf, n, "DrawTextCentre"),
        "DrawTextRight" => |s, t, cf, n| gated(s, t, cf, n, "DrawTextRight"),
        "DrawTextureScaled" => |s, t, cf, n| gated(s, t, cf, n, "DrawTextureScaled"),
        "DrawTextureScaledAspect" => |s, t, cf, n| gated(s, t, cf, n, "DrawTextureScaledAspect"),
        "DrawProgressBar" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            let mut r = [0; 4];
            for (k, v) in r.iter_mut().enumerate() {
                *v = int_arg(cf, k as i32 + 1)?;
            }
            let f = float_arg(cf, 5)?;
            let mut c = [0.0; 4];
            for (k, v) in c.iter_mut().enumerate() {
                *v = match cf.get(k as i32 + 6) {
                    Object::Number(d) => d,
                    o => return Err(type_error("double", &o)),
                };
            }
            tooltip(s, &me(cf, 0)?)?.draw_progress_bar(r, f, c)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn gated(
    s: &Rc<JavaStatics>,
    t: &mut crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread,
    cf: &FrameRef,
    n: i32,
    name: &str,
) -> super::exposer::Ret {
    // DrawText and its siblings without a UIFont are UIElement's own, which no measureOnly stops
    let with_font = !name.starts_with("DrawText")
        || name.starts_with("DrawTexture")
        || matches!(cf.get(1), Object::Userdata(_));
    if with_font && tooltip(s, &me(cf, 0)?)?.t.measure_only.get() {
        return Ok(0);
    }
    let f = super::exposed_ui::instance_method("zombie.ui.UIElement", name).ok_or_else(npe)?;
    f(s, t, cf, n)
}

fn free(u: &Value) -> Result<(), Fail> {
    let l = u.as_any().downcast_ref::<LayoutObject>().ok_or_else(npe)?;
    l.items.borrow_mut().clear();
    l.set_min_widths(0, 0);
    Ok(())
}

fn layout_method(name: &str) -> Option<Imp> {
    Some(match name {
        "addItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = layout_arg(cf, 0)?;
            let l = u.as_any().downcast_ref::<LayoutObject>().ok_or_else(npe)?;
            ret(cf, ud(l.add_item()))
        },
        "setMinLabelWidth" | "setMinValueWidth" => {
            if name == "setMinLabelWidth" {
                |_, _, cf, n| {
                    want_args(n, true, 1)?;
                    let (u, w) = (layout_arg(cf, 0)?, int_arg(cf, 1)?);
                    let l = u.as_any().downcast_ref::<LayoutObject>().ok_or_else(npe)?;
                    l.min_label_width.set(w);
                    Ok(0)
                }
            } else {
                |_, _, cf, n| {
                    want_args(n, true, 1)?;
                    let (u, w) = (layout_arg(cf, 0)?, int_arg(cf, 1)?);
                    let l = u.as_any().downcast_ref::<LayoutObject>().ok_or_else(npe)?;
                    l.min_value_width.set(w);
                    Ok(0)
                }
            }
        }
        "render" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (u, ui) = (layout_arg(cf, 0)?, me(cf, 3)?);
            let l = u.as_any().downcast_ref::<LayoutObject>().ok_or_else(npe)?;
            let y = l.render(int_arg(cf, 1)?, int_arg(cf, 2)?, &tooltip(s, &ui)?)?;
            ret_int(cf, y)
        },
        "free" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            free(&layout_arg(cf, 0)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn row(
    cf: &FrameRef,
    f: impl FnOnce(&LayoutItemObject) -> Result<(), Fail>,
) -> super::exposer::Ret {
    match cf.get(0) {
        Object::Userdata(u) => match u.as_any().downcast_ref::<LayoutItemObject>() {
            Some(i) => f(i).map(|()| 0),
            None => Err(type_error("LayoutItem", &Object::Userdata(u.clone()))),
        },
        o => Err(type_error("LayoutItem", &o)),
    }
}

fn layout_item_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setLabel" => |_, _, cf, n| {
            want_args(n, true, 5)?;
            let (text, c) = (string_arg(cf, 1)?, rgba_args(cf, 2)?);
            row(cf, |i| {
                let mut i = i.0.borrow_mut();
                (i.label, i.c0) = (text, c);
                Ok(())
            })
        },
        "setValue" => |_, _, cf, n| {
            want_args(n, true, 5)?;
            let (text, c) = (string_arg(cf, 1)?, rgba_args(cf, 2)?);
            row(cf, |i| {
                i.set_value(String::new(), c);
                i.0.borrow_mut().value = text;
                Ok(())
            })
        },
        "setValueRight" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (v, high_good) = (int_arg(cf, 1)?, bool_arg(cf, 2)?);
            row(cf, |i| i.set_value_right(s, v, high_good))
        },
        // setValueRightNoPlus(float) and (int): the invoker takes the first overload the number converts to, the
        // float one (the class's getMethods order in the measurement is not told; the item tooltip calls neither)
        "setValueRightNoPlus" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            row(cf, |i| {
                i.set_float(v);
                Ok(())
            })
        },
        "setProgress" => |_, _, cf, n| {
            want_args(n, true, 5)?;
            let (f, c) = (float_arg(cf, 1)?, rgba_args(cf, 2)?);
            row(cf, |i| {
                i.set_progress(f, c);
                Ok(())
            })
        },
        "calcSizes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            row(cf, |i| i.calc_sizes(s))
        },
        "reset" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            row(cf, |i| {
                i.reset();
                Ok(())
            })
        },
        "render" => |s, _, cf, n| {
            want_args(n, true, 5)?;
            let ui = me(cf, 5)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let (mid, right) = (int_arg(cf, 3)?, int_arg(cf, 4)?);
            row(cf, |i| {
                i.0.borrow().render(x, y, mid, right, &tooltip(s, &ui)?)
            })
        },
        _ => return None,
    })
}
