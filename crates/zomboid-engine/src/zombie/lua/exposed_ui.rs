//! The exposed zombie.ui.UIElement and zombie.ui.UIManager: the Java side of the Lua UI (ISUIElement's
//! `javaObject`), over `zombie::ui::ui_element` and `zombie::ui::ui_manager`. Drawing: UIManager.render and
//! UIElement.render with the Draw* methods the main menu's first frame reaches (see `ui_manager_render`); stencils,
//! outlines and input are not ported.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_methods::{
    float_arg, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, this, type_error, ud,
    want_args,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Throwable, Userdata};
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue;
use crate::zombie::ui::atom_ui::atom_ui;
use crate::zombie::ui::ui_3d_model::{UI3DModel, UI3DModelObject};
use crate::zombie::ui::ui_element::{self as ue, ui_element, UIElement, UIElementObject};
use crate::zombie::ui::ui_text_box2::{UITextBox2, UITextBox2Object};
use crate::zombie::ui::ui_transition::UITransition;

/// zombie.ui.UITransition as a Lua value.
#[derive(Default)]
pub struct UITransitionObject(pub RefCell<UITransition>);

impl Userdata for UITransitionObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.ui.UITransition")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.UITransition@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Runs `f` on a UITransition receiver.
fn with_fade<T>(cf: &FrameRef, f: impl FnOnce(&mut UITransition) -> T) -> Result<T, Fail> {
    let u = this::<UITransitionObject>(cf)?;
    let t = u
        .as_any()
        .downcast_ref::<UITransitionObject>()
        .ok_or_else(npe)?;
    let r = f(&mut t.0.borrow_mut());
    Ok(r)
}

/// UITransition's instance methods.
fn transition_method(name: &str) -> Option<Imp> {
    Some(match name {
        "init" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let d = super::exposed_methods::float_arg(cf, 1)?;
            let out = boolean_arg(cf, 2)?;
            with_fade(cf, |t| t.init(d, out))?;
            Ok(0)
        },
        "update" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let clock = ui_manager(s).borrow().transition_clock;
            with_fade(cf, |t| t.update(clock))?;
            Ok(0)
        },
        "fraction" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_fade(cf, |t| t.fraction())?;
            ret(cf, Object::Number(f64::from(v)))
        },
        "setFadeIn" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_fade(cf, |t| t.set_fade_in(v))?;
            Ok(0)
        },
        "reset" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_fade(cf, |t| t.elapsed = 0.0)?;
            Ok(0)
        },
        "setIgnoreUpdateTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_fade(cf, |t| t.ignore_update_time = v)?;
            Ok(0)
        },
        "getElapsed" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_fade(cf, |t| t.elapsed)?;
            ret(cf, Object::Number(f64::from(v)))
        },
        "setElapsed" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_fade(cf, |t| t.elapsed = v)?;
            Ok(0)
        },
        _ => return None,
    })
}

impl Userdata for UIElementObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.ui.UIElement")
    }
    /// UIElement.toString is `tostring(table)` when it has one; this prints Object.toString (UNKNOWN whether a
    /// script prints it; the dumps do not).
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.UIElement@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A double parameter: a Lua number.
pub(super) fn double_arg(cf: &FrameRef, i: i32) -> Result<f64, Fail> {
    match cf.get(i) {
        Object::Number(d) => Ok(d),
        o => Err(type_error("double", &o)),
    }
}

/// A boolean parameter: a Lua boolean.
fn boolean_arg(cf: &FrameRef, i: i32) -> Result<bool, Fail> {
    match cf.get(i) {
        Object::Boolean(b) => Ok(b),
        o => Err(type_error("boolean", &o)),
    }
}

/// A UIElement (or UIElementInterface) parameter: a UIElement value, or null for nil.
fn element_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if ui_element(&u).is_some() => Ok(Some(u)),
        o => Err(type_error("UIElement", &o)),
    }
}

/// A UIElementInterface parameter: a UIElement or an AtomUI, or null for nil.
fn interface_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if atom_ui(&u).is_some() => Ok(Some(u)),
        _ => element_arg(cf, i),
    }
}

/// zombie.ui.UIManager.pushToTop: `toTop.add(aThis)`, the public static ArrayList the exposer published
pub(super) fn push_to_top(s: &Rc<JavaStatics>, u: Rc<dyn Userdata>) -> Result<(), Fail> {
    if let Object::Userdata(l) = s.field("zombie.ui.UIManager", "toTop") {
        if let Some(l) = l
            .as_any()
            .downcast_ref::<super::exposed_methods::ArrayListObject>()
        {
            l.0.borrow_mut().push(Object::Userdata(u));
            return Ok(());
        }
    }
    Err(Fail::Lua(Throwable::runtime(
        "not ported: UIManager.pushToTop without the UIManager.toTop list",
    )))
}

/// The receiver, a UIElement (or a subclass).
pub(super) fn me(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if ui_element(&u).is_some() => Ok(u),
        o => Err(type_error("zombie.ui.UIElement", &o)),
    }
}

/// Runs `f` on the receiver's fields.
fn with<T>(cf: &FrameRef, f: impl FnOnce(&mut UIElement) -> T) -> Result<T, Fail> {
    let u = me(cf)?;
    let e = ui_element(&u).ok_or_else(npe)?;
    let r = f(&mut e.0.borrow_mut());
    Ok(r)
}

fn ret_double(cf: &FrameRef, v: f64) -> Ret {
    ret(cf, Object::Number(v))
}

/// UIManager.tableget(table, key): `table.rawget(key)` (null for a null table).
pub(super) fn tableget(t: &Option<TableRef>, key: &str) -> Result<Object, Fail> {
    match t {
        Some(t) => KahluaTableImpl::rawget(t, &Object::str(key)).map_err(Fail::Lua),
        None => Ok(Object::Nil),
    }
}

/// LuaManager.caller.protectedCallVoid / pcallvoid of a table's function: errors are kept by the thread's pcall and
/// do not reach the caller.
pub(super) fn call_void(
    thread: &mut KahluaThread,
    f: &Object,
    args: &[Object],
) -> Result<(), Fail> {
    let r = thread.pcall_args(f, args).map_err(Fail::Lua)?;
    report_failure(&r);
    Ok(())
}

/// The failure of a protected call of the UI on stderr with its Lua stack, each distinct one once (a drawing function
/// fails every frame; the original logs each time, as this does with ZRS_LUA_ERRORS set).
pub(super) fn report_failure(r: &[Object]) {
    static SEEN: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    if matches!(r.first(), Some(Object::Boolean(true))) {
        return;
    }
    let text = |i: usize| r.get(i).map(Object::java_to_string).unwrap_or_default();
    let error = format!("UI Lua error: {}\n{}", text(1), text(2));
    let new = SEEN.lock().is_ok_and(|mut s| s.insert(error.clone()));
    if new || std::env::var_os("ZRS_LUA_ERRORS").is_some() {
        eprintln!("{error}");
    }
}

/// UIElement.invokeOnScrollPosChanged: the table's `onScrollPosChanged(table, xScroll, yScroll)`.
fn invoke_on_scroll_pos_changed(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let (table, xs, ys) = {
        let e = e.0.borrow();
        (e.table.clone(), e.x_scroll, e.y_scroll)
    };
    let f = tableget(&table, "onScrollPosChanged")?;
    if !f.is_nil() {
        let t = table.map_or(Object::Nil, Object::Table);
        call_void(thread, &f, &[t, Object::Number(xs), Object::Number(ys)])?;
    }
    Ok(())
}

/// zombie.ui.UIElement.onResize: the anchored resize against a dirty parent, the table's `onResize(table, w, h)`,
/// the children (last first), then the size is clean.
pub fn on_resize(thread: &mut KahluaThread, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let parent = e.0.borrow().parent();
    if let Some(p) = parent.as_ref().and_then(ui_element) {
        let (dirty, pw, plw, ph, plh) = {
            let p = p.0.borrow();
            (
                p.resize_dirty,
                f64::from(p.width),
                p.lastwidth,
                f64::from(p.height),
                p.lastheight,
            )
        };
        if dirty {
            let difx = pw - plw;
            let dify = ph - plh;
            let mut m = e.0.borrow_mut();
            if !m.anchor_top && m.anchor_bottom {
                let y = m.y + dify;
                m.set_y(y);
            }
            if m.anchor_top && m.anchor_bottom {
                let h = f64::from(m.height) + dify;
                m.set_height(h);
            }
            if !m.anchor_left && m.anchor_right {
                let x = m.x + difx;
                m.set_x(x);
            }
            if m.anchor_left && m.anchor_right {
                let w = f64::from(m.width) + difx;
                m.set_width(w);
            }
        }
    }
    let (table, w, h) = {
        let m = e.0.borrow();
        (m.table.clone(), f64::from(m.width), f64::from(m.height))
    };
    let f = tableget(&table, "onResize")?;
    if !f.is_nil() {
        let t = table.map_or(Object::Nil, Object::Table);
        call_void(thread, &f, &[t, Object::Number(w), Object::Number(h)])?;
    }
    let n = e.0.borrow().controls.len();
    for i in (0..n).rev() {
        let child = e.0.borrow().controls.get(i).cloned();
        if let Some(c) = child {
            on_resize(thread, &c)?;
        }
    }
    let mut m = e.0.borrow_mut();
    m.resize_dirty = false;
    m.lastwidth = f64::from(m.width);
    m.lastheight = f64::from(m.height);
    Ok(())
}

/// The UIManager lists of this Lua state.
pub fn ui_manager(s: &Rc<JavaStatics>) -> &RefCell<crate::zombie::ui::ui_manager::UIManager> {
    &s.state.ui_manager
}

/// UIElement's and UIManager's static methods this module owns. UIManager's are shared with the desktop Lua UI
/// runtime (`lua::ui_runtime`, from upstream): a name only it answers goes there; a name both answer is chosen per
/// call (see `live_or_ported_static`).
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    let ported = ported_static_method(class, name);
    if class != "zombie.ui.UIManager" {
        return ported;
    }
    match (ported, super::ui_runtime::static_method(name)) {
        (Some(p), Some(_)) => Some(live_or_ported_static(name).unwrap_or(p)),
        (p, l) => p.or(l),
    }
}

/// Defines `$fun(name)`: for each listed name both the ported table and ui_runtime's answer, an Imp that runs
/// ui_runtime's while its live viewport is set (the desktop client's Lua UI) and the ported one otherwise (the
/// headless probes and the menu, whose oracles hold the ported behaviour).
macro_rules! live_or_ported {
    ($fun:ident, $live:path, $ported:expr, [$($n:literal),* $(,)?]) => {
        fn $fun(name: &str) -> Option<Imp> {
            match name {
                $($n => Some(|s, t, cf, n| {
                    let live = s.state.ui_runtime.borrow().viewport.is_some();
                    let f = if live { $live($n) } else { ($ported)($n) };
                    match f {
                        Some(f) => f(s, t, cf, n),
                        None => Err(Fail::Lua(Throwable::runtime(concat!("not ported: ", $n)))),
                    }
                }),)*
                _ => None,
            }
        }
    };
}

live_or_ported!(
    live_or_ported_static,
    super::ui_runtime::static_method,
    |n| ported_static_method("zombie.ui.UIManager", n),
    [
        "getMillisSinceLastRender",
        "getSecondsSinceLastRender",
        "getMillisSinceLastUpdate",
        "getSecondsSinceLastUpdate",
        "getUI",
        "isModalVisible",
        "isShowPausedMessage",
        "setShowPausedMessage",
        "setVisibleAllUI",
        "setPlayerInventory",
        "setPlayerInventoryTooltip",
    ]
);

live_or_ported!(
    live_or_ported_element,
    super::ui_runtime::instance_method,
    ported_element_method,
    [
        "DrawText",
        "DrawTextCentre",
        "DrawTexture",
        "DrawTextureColor",
        "DrawTextureScaledCol",
        "DrawTextureScaledAspect",
        "DrawTextureScaledAspect2",
        "DrawTextureScaledColor",
        "DrawItemIcon",
        "isMouseOver",
        "isPointOver",
        "setStencilRect",
        "clearStencilRect",
        "repaintStencilRect",
        "suspendStencil",
        "resumeStencil",
    ]
);

fn ported_static_method(class: &str, name: &str) -> Option<Imp> {
    if let Some(m) = super::object_tooltip::static_method(class, name) {
        return Some(m);
    }
    Some(match (class, name) {
        // UIElement() and UIElement(KahluaTable) (a MultiLuaJavaInvoker: the table one for one argument).
        ("zombie.ui.UIElement", "new") => |_, _, cf, n| {
            let table: Option<TableRef> = match (n, cf.get(0)) {
                (0, _) => None,
                (1, Object::Nil) => None,
                (1, Object::Table(t)) => Some(t),
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: UIElement.new with these arguments",
                    )));
                }
            };
            ret(
                cf,
                ud(Rc::new(UIElementObject(RefCell::new(UIElement::new(
                    table,
                ))))),
            )
        },
        // UI3DModel(KahluaTable), its only constructor
        ("zombie.ui.UI3DModel", "new") => |_, _, cf, n| {
            let table = match (n, cf.get(0)) {
                (1, Object::Nil) => None,
                (1, Object::Table(t)) => Some(t),
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: UI3DModel.new with these arguments",
                    )))
                }
            };
            let (element, model) = UI3DModel::new(table);
            ret(
                cf,
                ud(Rc::new(UI3DModelObject {
                    element: UIElementObject(RefCell::new(element)),
                    model: RefCell::new(model),
                    avatar: RefCell::default(),
                })),
            )
        },
        // UITextBox2(UIFont, int, int, int, int, String, boolean), its only constructor (zombie::ui::ui_text_box2)
        ("zombie.ui.UITextBox2", "new") => |s, thread, cf, n| {
            static_args(n, 7)?;
            let font = super::exposed_game::font_arg(cf, 0)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let (w, h) = (int_arg(cf, 3)?, int_arg(cf, 4)?);
            let text = string_arg(cf, 5)?;
            let has_frame = boolean_arg(cf, 6)?;
            let client = s.state.client.borrow().clone();
            let has_clear_texture = client.is_some_and(|c| {
                c.textures
                    .borrow_mut()
                    .get_shared_texture(&c.fs, Some("media/ui/inventoryPanes/Button_Close.png"))
                    .is_some()
            });
            let r = with_tm(s, |tm| {
                UITextBox2::new(
                    tm,
                    font,
                    x,
                    y,
                    w,
                    h,
                    text.as_deref(),
                    has_frame,
                    has_clear_texture,
                )
            })?;
            let (element, boxed) = r.map_err(box_fail)?;
            let o: Rc<dyn Userdata> = Rc::new(UITextBox2Object {
                element: UIElementObject(RefCell::new(element)),
                boxed: RefCell::new(boxed),
            });
            // `Core.currentTextEntryBox = this`
            ui_manager(s).borrow_mut().current_text_entry_box = Some(o.clone());
            // the constructor's SetText ran on a table-less element: setYScroll's callback finds nothing
            let _ = thread;
            ret(cf, Object::Userdata(o))
        },
        ("zombie.ui.UITransition", "new") => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, ud(Rc::new(UITransitionObject::default())))
        },
        ("zombie.core.Clipboard", "getClipboard") => |s, _, cf, n| {
            static_args(n, 0)?;
            let text = s.state.clipboard.borrow_mut().get();
            ret_str(cf, Some(&text))
        },
        ("zombie.core.Clipboard", "setClipboard") => |s, _, cf, n| {
            static_args(n, 1)?;
            let text = string_arg(cf, 0)?.ok_or_else(npe)?;
            s.state.clipboard.borrow_mut().set(&text);
            Ok(0)
        },
        ("zombie.GameWindow", "doRenderEvent") => |s, _, cf, n| {
            static_args(n, 1)?;
            let b = boolean_arg(cf, 0)?;
            s.state.do_render_event.set(b);
            Ok(0)
        },
        ("zombie.ui.UIManager", "AddUI") => |s, _, cf, n| {
            static_args(n, 1)?;
            let el = interface_arg(cf, 0)?.ok_or_else(npe)?;
            ui_manager(s).borrow_mut().add_ui(&el);
            Ok(0)
        },
        ("zombie.ui.UIManager", "RemoveElement") => |s, _, cf, n| {
            static_args(n, 1)?;
            let el = interface_arg(cf, 0)?.ok_or_else(npe)?;
            ui_manager(s).borrow_mut().remove_element(&el);
            Ok(0)
        },
        // zombie.ui.UIManager.setVisibleAllUI: `visibleAllUi = visible`
        ("zombie.ui.UIManager", "setVisibleAllUI") => |s, _, cf, n| {
            static_args(n, 1)?;
            let b = boolean_arg(cf, 0)?;
            ui_manager(s).borrow_mut().visible_all_ui = b;
            Ok(0)
        },
        ("zombie.ui.UIManager", "setShowPausedMessage") => |s, _, cf, n| {
            static_args(n, 1)?;
            let b = boolean_arg(cf, 0)?;
            ui_manager(s).borrow_mut().show_paused_message = b;
            Ok(0)
        },
        // UIManager.speedControls: null until the in-game UI is made (UIManager.init), which the menu never does
        ("zombie.ui.UIManager", "getSpeedControls") => |s, _, cf, n| {
            static_args(n, 0)?;
            let c = ui_manager(s).borrow().speed_controls.clone();
            ret(cf, c.map_or(Object::Nil, Object::Userdata))
        },
        // UIManager.getMoodleUI(double): `MoodleUI[(int)index]`, the one player's (the other three stay out of the list)
        ("zombie.ui.UIManager", "getMoodleUI") => |s, _, cf, n| {
            static_args(n, 1)?;
            let i = int_arg(cf, 0)?;
            let m = ui_manager(s).borrow().moodle_ui.clone().filter(|_| i == 0);
            ret(cf, m.map_or(Object::Nil, |m| Object::Userdata(m)))
        },
        // zombie.ui.UIManager.getMillisSinceLastRender: `uiRenderIntervalMS`
        ("zombie.ui.UIManager", "getMillisSinceLastRender") => |s, _, cf, n| {
            static_args(n, 0)?;
            let ms = ui_manager(s).borrow().ui_render_interval_ms;
            ret(cf, Object::Number(ms as f64))
        },
        // zombie.ui.UIManager.getSecondsSinceLastRender: `uiRenderIntervalMS / 1000.0`
        ("zombie.ui.UIManager", "getSecondsSinceLastRender") => |s, _, cf, n| {
            static_args(n, 0)?;
            let ms = ui_manager(s).borrow().ui_render_interval_ms;
            ret(cf, Object::Number(ms as f64 / 1000.0))
        },
        // zombie.ui.UIManager.getMillisSinceLastUpdate, getSecondsSinceLastUpdate: `uiUpdateIntervalMS`
        ("zombie.ui.UIManager", "getMillisSinceLastUpdate") => |s, _, cf, n| {
            static_args(n, 0)?;
            let ms = ui_manager(s).borrow().ui_update_interval_ms;
            ret(cf, Object::Number(ms as f64))
        },
        ("zombie.ui.UIManager", "getSecondsSinceLastUpdate") => |s, _, cf, n| {
            static_args(n, 0)?;
            let ms = ui_manager(s).borrow().ui_update_interval_ms;
            ret(cf, Object::Number(ms as f64 / 1000.0))
        },
        // zombie.ui.UIManager.getUI: the `UI` list. A copy (an ArrayList of the same elements): the Lua that reads it
        // in the menu (ISScrollingListBox.updateTooltip, ISUIHandler) only walks it with size/get.
        ("zombie.ui.UIManager", "getUI") => |s, _, cf, n| {
            static_args(n, 0)?;
            let ui: Vec<Object> = ui_manager(s)
                .borrow()
                .ui
                .iter()
                .map(|u| Object::Userdata(u.clone()))
                .collect();
            ret(
                cf,
                Object::Userdata(Rc::new(super::exposed_methods::ArrayListObject(
                    RefCell::new(ui),
                ))),
            )
        },
        // zombie.ui.UIManager.isModalVisible: any element of `UI` whose isModalVisible holds
        ("zombie.ui.UIManager", "isModalVisible") => |s, _, cf, n| {
            static_args(n, 0)?;
            let ui = ui_manager(s).borrow().ui.clone();
            ret_bool(cf, ui.iter().any(|u| ue::is_modal_visible(u, &ui)))
        },
        // FadeIn/FadeOut(double seconds) and (double playerIndex, double seconds)
        ("zombie.ui.UIManager", "FadeIn") => |s, _, cf, n| fade(s, cf, n, false),
        ("zombie.ui.UIManager", "FadeOut") => |s, _, cf, n| fade(s, cf, n, true),
        ("zombie.ui.UIManager", "setFadeBeforeUI") => |s, _, cf, n| {
            static_args(n, 2)?;
            let (p, b) = (int_arg(cf, 0)?, boolean_arg(cf, 1)?);
            let m = &mut ui_manager(s).borrow_mut();
            m.fades
                .player_fade_info
                .get_mut(p as usize)
                .ok_or_else(npe)?
                .fade_before_ui = b;
            Ok(0)
        },
        ("zombie.ui.UIManager", "setbFadeBeforeUI") => |s, _, cf, n| {
            static_args(n, 1)?;
            let b = boolean_arg(cf, 0)?;
            ui_manager(s).borrow_mut().fades.fade_before_ui = b;
            Ok(0)
        },
        ("zombie.ui.UIManager", "isShowPausedMessage") => |s, _, cf, n| {
            static_args(n, 0)?;
            let b = ui_manager(s).borrow().show_paused_message;
            ret_bool(cf, b)
        },
        // zombie.ui.UIManager.setPlayerInventory: only player 0's pages are kept (`playerInventoryUI`, `playerLootUI`)
        ("zombie.ui.UIManager", "setPlayerInventory") => |s, _, cf, n| {
            static_args(n, 3)?;
            let index = int_arg(cf, 0)?;
            let (inventory, loot) = (element_arg(cf, 1)?, element_arg(cf, 2)?);
            if index == 0 {
                let mut m = ui_manager(s).borrow_mut();
                m.player_inventory_ui = inventory;
                m.player_loot_ui = loot;
            }
            Ok(0)
        },
        // zombie.ui.UIManager.setPlayerInventoryTooltip: player 0's (`playerInventoryTooltip`, `playerLootTooltip`)
        ("zombie.ui.UIManager", "setPlayerInventoryTooltip") => |s, _, cf, n| {
            static_args(n, 3)?;
            let index = int_arg(cf, 0)?;
            let (inventory, loot) = (element_arg(cf, 1)?, element_arg(cf, 2)?);
            if index == 0 {
                let mut m = ui_manager(s).borrow_mut();
                m.player_inventory_tooltip = inventory;
                m.player_loot_tooltip = loot;
            }
            Ok(0)
        },
        ("zombie.ui.UIManager", "clearArrays") => |s, _, _, n| {
            static_args(n, 0)?;
            ui_manager(s).borrow_mut().clear_arrays();
            Ok(0)
        },
        _ => return None,
    })
}

/// UIElement's instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.ui.UITransition" {
        return transition_method(name);
    }
    // UI3DModel's table has UIElement's public methods too (getMethods); its own ones are not ported (they reach
    // the AnimatedModel, see zombie::ui::ui_3d_model).
    if class == "zombie.ui.UITextBox2" {
        if let Some(m) = text_box_method(name) {
            return Some(m);
        }
    }
    if let Some(m) = super::object_tooltip::instance_method(class, name) {
        return Some(m);
    }
    if class != "zombie.ui.UIElement"
        && class != "zombie.ui.ObjectTooltip"
        && class != "zombie.ui.NewHealthPanel"
        && class != "zombie.ui.RadialMenu"
        && class != "zombie.ui.VehicleGauge"
        && class != "zombie.ui.SpeedControls"
        && class != "zombie.ui.MoodlesUI"
        && class != "zombie.ui.UI3DModel"
        && class != "zombie.ui.UITextBox2"
        && class != "zombie.worldMap.UIWorldMap"
    {
        return None;
    }
    match (
        ported_element_method(name),
        super::ui_runtime::instance_method(name),
    ) {
        (Some(p), Some(_)) => Some(live_or_ported_element(name).unwrap_or(p)),
        (p, l) => p.or(l),
    }
}

/// UIElement's ported instance methods (the menu's oracles: luagame, menudraw, menuinput).
fn ported_element_method(name: &str) -> Option<Imp> {
    Some(match name {
        // ---- children ----
        "AddChild" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let el = element_arg(cf, 1)?;
            let u = me(cf)?;
            match el {
                Some(el) => ue::add_child(&u, &el).map_err(|_| npe())?,
                // controls.add(null), then null.setParent(this)
                None => {
                    return Err(npe());
                }
            }
            Ok(0)
        },
        "RemoveChild" | "RemoveControl" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let el = element_arg(cf, 1)?.ok_or_else(npe)?;
            let u = me(cf)?;
            ue::remove_child(ui_element(&u).ok_or_else(npe)?, &el).map_err(|_| npe())?;
            Ok(0)
        },
        "ClearChildren" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with(cf, |e| e.controls.clear())?;
            Ok(0)
        },
        "BringToTop" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let el = element_arg(cf, 1)?;
            let u = me(cf)?;
            let e = ui_element(&u).ok_or_else(npe)?;
            let mut m = e.0.borrow_mut();
            if let Some(el) = &el {
                ue::list_remove(&mut m.controls, el);
                m.controls.push(el.clone());
            }
            Ok(0)
        },
        // UIManager.pushToTop(this), and the parent's toTop list (addBringToTop)
        "bringToTop" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            push_to_top(s, u.clone())?;
            let parent = ui_element(&u).ok_or_else(npe)?.0.borrow().parent();
            if let Some(p) = parent.as_ref().and_then(ui_element) {
                p.0.borrow_mut().to_top.push(u.clone());
            }
            Ok(0)
        },
        "getParent" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = with(cf, |e| e.parent())?;
            ret(cf, p.map_or(Object::Nil, Object::Userdata))
        },
        "setParent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = element_arg(cf, 1)?;
            with(cf, |e| e.parent = p.as_ref().map(Rc::downgrade))?;
            Ok(0)
        },
        "getTable" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with(cf, |e| e.table.clone())?;
            ret(cf, t.map_or(Object::Nil, Object::Table))
        },
        "setTable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let t = match cf.get(1) {
                Object::Nil => None,
                Object::Table(t) => Some(t),
                o => return Err(type_error("KahluaTable", &o)),
            };
            with(cf, |e| e.table = t)?;
            Ok(0)
        },
        // ---- position and size ----
        "getX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.x)?;
            ret_double(cf, v)
        },
        "getY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.y)?;
            ret_double(cf, v)
        },
        "getWidth" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| f64::from(e.width))?;
            ret_double(cf, v)
        },
        "getHeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| f64::from(e.height))?;
            ret_double(cf, v)
        },
        "setX" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_x(v))?;
            Ok(0)
        },
        "setY" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_y(v))?;
            Ok(0)
        },
        "setWidth" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_width(v))?;
            Ok(0)
        },
        "setHeight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_height(v))?;
            Ok(0)
        },
        "setWidthSilent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_width_silent(v))?;
            Ok(0)
        },
        "setHeightSilent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_height_silent(v))?;
            Ok(0)
        },
        "setWidthOnly" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_width_only(v))?;
            Ok(0)
        },
        "setHeightOnly" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_height_only(v))?;
            Ok(0)
        },
        "ignoreWidthChange" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with(cf, |e| e.ignore_width_change())?;
            Ok(0)
        },
        "ignoreHeightChange" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with(cf, |e| e.ignore_height_change())?;
            Ok(0)
        },
        "getAbsoluteX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            ret_double(cf, ue::get_absolute_x(ui_element(&u).ok_or_else(npe)?))
        },
        "getAbsoluteY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            ret_double(cf, ue::get_absolute_y(ui_element(&u).ok_or_else(npe)?))
        },
        "clampToParentX" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            let u = me(cf)?;
            ret_double(
                cf,
                ue::clamp_to_parent_x(ui_element(&u).ok_or_else(npe)?, v),
            )
        },
        "clampToParentY" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            let u = me(cf)?;
            ret_double(
                cf,
                ue::clamp_to_parent_y(ui_element(&u).ok_or_else(npe)?, v),
            )
        },
        // ---- stencil (IndieGL through GLState, queued as TextureDraws) ----
        "setStencilRect" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let r = [
                double_arg(cf, 1)?,
                double_arg(cf, 2)?,
                double_arg(cf, 3)?,
                double_arg(cf, 4)?,
            ];
            set_stencil_rect(s, &me(cf)?, r)?;
            Ok(0)
        },
        "clearStencilRect" => |s, _, _, n| {
            want_args(n, true, 0)?;
            clear_stencil_rect(s);
            Ok(0)
        },
        "repaintStencilRect" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let r = [
                double_arg(cf, 1)?,
                double_arg(cf, 2)?,
                double_arg(cf, 3)?,
                double_arg(cf, 4)?,
            ];
            repaint_stencil_rect(s, &me(cf)?, r)?;
            Ok(0)
        },
        // zombie.ui.UIElement.suspendStencil: IndieGL.disableStencilTest, disableAlphaTest
        "suspendStencil" => |s, _, _, n| {
            want_args(n, true, 0)?;
            let mut sr = s.state.sprite_renderer.borrow_mut();
            sr.indie_stencil_test(false);
            sr.indie_alpha_test(false);
            Ok(0)
        },
        // zombie.ui.UIElement.resumeStencil: IndieGL.enableStencilTest, enableAlphaTest
        "resumeStencil" => |s, _, _, n| {
            want_args(n, true, 0)?;
            let mut sr = s.state.sprite_renderer.borrow_mut();
            sr.indie_stencil_test(true);
            sr.indie_alpha_test(true);
            Ok(0)
        },
        "onResize" => |_, thread, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            on_resize(thread, &u)?;
            Ok(0)
        },
        "onresize" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            Ok(0)
        },
        // ---- anchors ----
        "setAnchorTop" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.set_anchor_top(v))?;
            Ok(0)
        },
        "setAnchorLeft" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.set_anchor_left(v))?;
            Ok(0)
        },
        "setAnchorRight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.set_anchor_right(v))?;
            Ok(0)
        },
        "setAnchorBottom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.set_anchor_bottom(v))?;
            Ok(0)
        },
        "isAnchorTop" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.anchor_top)?;
            ret_bool(cf, v)
        },
        "isAnchorLeft" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.anchor_left)?;
            ret_bool(cf, v)
        },
        "isAnchorRight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.anchor_right)?;
            ret_bool(cf, v)
        },
        "isAnchorBottom" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.anchor_bottom)?;
            ret_bool(cf, v)
        },
        // ---- scrolling ----
        "getXScroll" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.x_scroll)?;
            ret_double(cf, v)
        },
        "getYScroll" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.y_scroll)?;
            ret_double(cf, v)
        },
        // a change calls the table's onScrollPosChanged
        "setXScroll" => |_, thread, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            let changed = with(cf, |e| {
                let c = e.x_scroll != v;
                if c {
                    e.x_scroll = v;
                }
                c
            })?;
            if changed {
                invoke_on_scroll_pos_changed(thread, &me(cf)?)?;
            }
            Ok(0)
        },
        "setYScroll" => |_, thread, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            let changed = with(cf, |e| {
                let c = e.y_scroll != v;
                if c {
                    e.y_scroll = v;
                }
                c
            })?;
            if changed {
                invoke_on_scroll_pos_changed(thread, &me(cf)?)?;
            }
            Ok(0)
        },
        "getScrollHeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| f64::from(e.scroll_height))?;
            ret_double(cf, v)
        },
        "setScrollHeight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_scroll_height(v))?;
            Ok(0)
        },
        "getScrollChildren" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.scroll_children)?;
            ret_bool(cf, v)
        },
        "setScrollChildren" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.scroll_children = v)?;
            Ok(0)
        },
        "getScrollWithParent" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.scroll_with_parent)?;
            ret_bool(cf, v)
        },
        "setScrollWithParent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.scroll_with_parent = v)?;
            Ok(0)
        },
        "getMaxDrawHeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| f64::from(e.max_draw_height))?;
            ret_double(cf, v)
        },
        "setMaxDrawHeight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = double_arg(cf, 1)?;
            with(cf, |e| e.set_max_draw_height(v))?;
            Ok(0)
        },
        "clearMaxDrawHeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with(cf, |e| e.max_draw_height = -1)?;
            Ok(0)
        },
        "setRenderClippedChildren" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.render_clipped_children = v)?;
            Ok(0)
        },
        // ---- flags ----
        "isVisible" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.visible)?;
            ret_bool(cf, v)
        },
        "setVisible" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.visible = v)?;
            Ok(0)
        },
        "isReallyVisible" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            let ui = ui_manager(s).borrow().ui.clone();
            ret_bool(cf, ue::is_really_visible(&u, &ui))
        },
        "isEnabled" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.enabled)?;
            ret_bool(cf, v)
        },
        "setEnabled" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.enabled = v)?;
            Ok(0)
        },
        "isCapture" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.capture)?;
            ret_bool(cf, v)
        },
        "setCapture" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.capture = v)?;
            Ok(0)
        },
        "isAlwaysOnTop" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.always_on_top)?;
            ret_bool(cf, v)
        },
        "setAlwaysOnTop" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.always_on_top = v)?;
            Ok(0)
        },
        "backMost" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with(cf, |e| e.always_back = true)?;
            Ok(0)
        },
        "isBackMost" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.always_back)?;
            ret_bool(cf, v)
        },
        "isFollowGameWorld" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.follow_game_world)?;
            ret_bool(cf, v)
        },
        "setFollowGameWorld" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.follow_game_world = v)?;
            Ok(0)
        },
        "isDefaultDraw" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.default_draw)?;
            ret_bool(cf, v)
        },
        "setDefaultDraw" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.default_draw = v)?;
            Ok(0)
        },
        "isIgnoreLossControl" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.ignore_loss_control)?;
            ret_bool(cf, v)
        },
        "setIgnoreLossControl" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.ignore_loss_control = v)?;
            Ok(0)
        },
        "getRenderThisPlayerOnly" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.render_this_player_only)?;
            ret_int(cf, v)
        },
        "setRenderThisPlayerOnly" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with(cf, |e| e.render_this_player_only = v)?;
            Ok(0)
        },
        "getPlayerContext" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.player_context)?;
            ret_int(cf, v)
        },
        "setPlayerContext" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            with(cf, |e| e.player_context = v)?;
            Ok(0)
        },
        "isConsumeMouseEvents" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.consume_mouse_events)?;
            ret_bool(cf, v)
        },
        "setConsumeMouseEvents" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.consume_mouse_events = v)?;
            Ok(0)
        },
        "isWantKeyEvents" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.want_key_events)?;
            ret_bool(cf, v)
        },
        "setWantKeyEvents" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.want_key_events = v)?;
            Ok(0)
        },
        "isWantExtraMouseEvents" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.want_extra_mouse_events)?;
            ret_bool(cf, v)
        },
        "setWantExtraMouseEvents" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.want_extra_mouse_events = v)?;
            Ok(0)
        },
        "isForceCursorVisible" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.force_cursor_visible)?;
            ret_bool(cf, v)
        },
        "setForceCursorVisible" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with(cf, |e| e.force_cursor_visible = v)?;
            Ok(0)
        },
        "getClickedValue" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(cf, |e| e.clicked_value.clone())?;
            ret_str(cf, v.as_deref())
        },
        "setClickedValue" | "ButtonClicked" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with(cf, |e| e.clicked_value = v)?;
            Ok(0)
        },
        "setUIName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with(cf, |e| e.set_ui_name(v))?;
            Ok(0)
        },
        // the name, else the table's "Type: name" / "Type" (as `toString` of the values), else "UI: " + hashCode
        "getUIName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (name, table) = with(cf, |e| (e.uiname.clone(), e.table.clone()))?;
            if !name.is_empty() {
                return ret_str(cf, Some(&name));
            }
            if let Some(t) = &table {
                let rg = KahluaTableImpl::rawget(t, &Object::str("name")).map_err(Fail::Lua)?;
                let ty = KahluaTableImpl::rawget(t, &Object::str("Type")).map_err(Fail::Lua)?;
                if !ty.is_nil() {
                    let s = if rg.is_nil() {
                        ty.java_to_string()
                    } else {
                        format!("{}: {}", ty.java_to_string(), rg.java_to_string())
                    };
                    return ret_str(cf, Some(&s));
                }
            }
            Err(Fail::Lua(Throwable::runtime(
                "not ported: UIElement.getUIName of an element without a name (its identity hash)",
            )))
        },
        // ---- drawing (UIManager.render's frame) ----
        // DrawTextureScaledColor(Texture, Double x, y, width, height, r, g, b, a) = DrawTextureScaledCol
        "DrawTextureScaledColor" | "DrawTextureScaledCol" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            let tex = texture_arg(cf, 1)?;
            let v: Vec<f64> = (2..10)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            draw_texture_scaled_col(
                s,
                &u,
                tex,
                [v[0], v[1], v[2], v[3]],
                [v[4], v[5], v[6], v[7]],
            )?;
            Ok(0)
        },
        // DrawLine(Texture, double x1, y1, x2, y2, float thickness, double r, g, b, a): a visible element queues
        // SpriteRenderer.renderline at the absolute ends plus the scroll, cast to int
        "DrawLine" => |s, _, cf, n| {
            want_args(n, true, 10)?;
            let tex = texture_arg(cf, 1)?;
            let [x1, y1, x2, y2] = [
                double_arg(cf, 2)?,
                double_arg(cf, 3)?,
                double_arg(cf, 4)?,
                double_arg(cf, 5)?,
            ];
            let thickness = super::exposed_methods::float_arg(cf, 6)?;
            let [r, g, b, a] = [
                double_arg(cf, 7)?,
                double_arg(cf, 8)?,
                double_arg(cf, 9)?,
                double_arg(cf, 10)?,
            ];
            let u = me(cf)?;
            let e = ui_element(&u).ok_or_else(npe)?;
            if !e.0.borrow().visible {
                return Ok(0);
            }
            let (ax, ay) = (ue::get_absolute_x(e), ue::get_absolute_y(e));
            let (xs, ys) = {
                let m = e.0.borrow();
                (m.x_scroll, m.y_scroll)
            };
            let ends = [
                ((x1 + ax) + xs) as i32 as f32,
                ((y1 + ay) + ys) as i32 as f32,
                ((x2 + ax) + xs) as i32 as f32,
                ((y2 + ay) + ys) as i32 as f32,
            ];
            s.state
                .sprite_renderer
                .borrow_mut()
                .populating
                .get_active_state()
                .renderline(
                    tex.as_ref(),
                    ends,
                    r as f32,
                    g as f32,
                    b as f32,
                    a as f32,
                    thickness,
                );
            Ok(0)
        },
        // DrawSubTextureRGBA(Texture, double subX, subY, subW, subH, x, y, w, h, r, g, b, a)
        "DrawSubTextureRGBA" => |s, _, cf, n| {
            want_args(n, true, 13)?;
            let tex = texture_arg(cf, 1)?;
            let v: Vec<f64> = (2..14)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            draw_sub_texture_rgba(
                s,
                &u,
                tex,
                [v[0], v[1], v[2], v[3]],
                [v[4], v[5], v[6], v[7]],
                [v[8], v[9], v[10], v[11]],
            )?;
            Ok(0)
        },
        // (Texture, double x, y, w, h, r, g, b, a): the texture repeated at its own size, the last ones cut
        "DrawTextureTiled" => |s, _, cf, n| draw_tiled(s, cf, n, true, true),
        "DrawTextureTiledX" => |s, _, cf, n| draw_tiled(s, cf, n, true, false),
        "DrawTextureTiledY" => |s, _, cf, n| draw_tiled(s, cf, n, false, true),
        // DrawTextureTiledYOffset: down only, `w` wide, the first one starting where `y` falls in the texture
        "DrawTextureTiledYOffset" => |s, _, cf, n| {
            let Some((u, tex, [x, y, w, h], col)) = tiled_args(cf, n)? else {
                return Ok(0);
            };
            let height = f64::from(tex.borrow().height);
            let mut sub_y = y % height;
            let mut y1 = y;
            while y1 < y + h {
                let mut height1 = height - sub_y;
                if height1 == 0.0 {
                    sub_y = 0.0;
                    height1 = height;
                }
                if y1 + height1 > y + h {
                    height1 = y + h - y1;
                }
                let sub = [0.0, sub_y, w, height1];
                draw_sub_texture_rgba(s, &u, Some(tex.clone()), sub, [x, y1, w, height1], col)?;
                y1 += height1;
                sub_y = 0.0;
            }
            Ok(0)
        },
        // DrawScriptItemIcon(Item, double x, y, alpha, width, height)
        "DrawScriptItemIcon" => |s, t, cf, n| {
            want_args(n, true, 6)?;
            let item = cf.get(1);
            let v: Vec<f64> = (2..7)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            if !ui_element(&u).ok_or_else(npe)?.0.borrow().visible || item.is_nil() {
                return Ok(0);
            }
            let class = "zombie.scripting.objects.Item";
            let mut get =
                |name| super::world_object::call(s, t, class, name, std::slice::from_ref(&item));
            let tex = get("getNormalTexture")?;
            let mut rgba = [0.0, 0.0, 0.0, v[2]];
            for (c, name) in rgba.iter_mut().zip(["getR", "getG", "getB"]) {
                *c = super::world_object::float_of(&get(name)?).into();
            }
            let tex = match &tex {
                Object::Userdata(t) => t
                    .as_any()
                    .downcast_ref::<super::exposed_game::TextureObject>()
                    .map(|t| t.0.clone()),
                _ => None,
            };
            draw_texture_scaled_aspect(s, &u, tex, [v[0], v[1], v[3], v[4]], rgba)?;
            Ok(0)
        },
        // DrawPolygon(Texture, double x1, y1 .. x4, y4, r, g, b, a), seen or not. Every script passes no texture.
        "DrawPolygon" => |s, _, cf, n| {
            want_args(n, true, 13)?;
            if texture_arg(cf, 1)?.is_some() {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: UIElement.DrawPolygon with a texture",
                )));
            }
            let mut v = [0.0f64; 12];
            for (v, i) in v.iter_mut().zip(2..) {
                *v = double_arg(cf, i)?;
            }
            let u = me(cf)?;
            let e = ui_element(&u).ok_or_else(npe)?;
            let (xs, ys) = {
                let m = e.0.borrow();
                (m.x_scroll, m.y_scroll)
            };
            let d = [ue::get_absolute_x(e) + xs, ue::get_absolute_y(e) + ys];
            let xy = std::array::from_fn(|i| (v[i] + d[i % 2]) as f32);
            let [r, g, b, a] = std::array::from_fn(|i| v[8 + i] as f32);
            let mut renderer = s.state.sprite_renderer.borrow_mut();
            renderer.render_poly(xy, r, g, b, a);
            Ok(0)
        },
        // UIElement.StartOutline(Texture, float, float, float, float, float); no texture keeps the shader's first step
        "StartOutline" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            let thickness = float_arg(cf, 2)?;
            let step = match texture_arg(cf, 1)? {
                Some(t) => {
                    let [_, _, w, h] = texture_sizes(s, &t)?;
                    [thickness / w as f32, thickness / h as f32]
                }
                None => [0.001; 2],
            };
            let [x, y] = step;
            let c = [
                float_arg(cf, 3)?,
                float_arg(cf, 4)?,
                float_arg(cf, 5)?,
                float_arg(cf, 6)?,
            ];
            let mut sr = s.state.sprite_renderer.borrow_mut();
            sr.populating
                .main
                .start_outline([x, y, c[0], c[1], c[2], c[3]]);
            Ok(0)
        },
        "EndOutline" => |s, _, _, n| {
            want_args(n, true, 0)?;
            s.state
                .sprite_renderer
                .borrow_mut()
                .populating
                .main
                .end_outline();
            Ok(0)
        },
        // DrawTextureScaledAspect(Texture, double x, y, width, height, r, g, b, alpha)
        "DrawTextureScaledAspect" => |s, _, cf, n| scaled_aspect(s, cf, n, true),
        "DrawTextureScaledAspect2" => |s, _, cf, n| scaled_aspect(s, cf, n, false),
        // DrawItemIcon(InventoryItem, double x, y, alpha, width, height): see `item_icon`
        "DrawItemIcon" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            let item = match cf.get(1) {
                Object::Nil => return Ok(0),
                Object::Userdata(u) => u,
                o => return Err(type_error("zombie.inventory.InventoryItem", &o)),
            };
            let v: Vec<f64> = (2..7)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            if !ui_element(&u).ok_or_else(npe)?.0.borrow().visible {
                return Ok(0);
            }
            let icon = super::exposed_inventory_item::item_icon(s, &item)?;
            let Some(tex) = icon.tex else {
                return Ok(0);
            };
            let rect = [v[0], v[1], v[3], v[4]];
            let rgba = |c: [f32; 3]| [c[0].into(), c[1].into(), c[2].into(), v[2]];
            let white = icon.color_mask.is_some();
            let col = rgba(if white { [1.0; 3] } else { icon.color });
            match &icon.fluid_mask {
                Some((mask, ratio, fluid)) => {
                    draw_texture_icon(s, &u, &tex, rect, col)?;
                    draw_texture_icon_mask(s, &u, mask, f64::from(*ratio), rect, rgba(*fluid))?;
                }
                None => draw_texture_scaled_aspect(s, &u, Some(tex), rect, col)?,
            }
            if let Some(mask) = &icon.color_mask {
                draw_texture_icon_mask(s, &u, mask, 1.0, rect, rgba(icon.color))?;
            }
            Ok(0)
        },
        // DrawTexture(Texture, double x, y, alpha): the drawing of DrawTextureCol in white. The overload with four
        // corners is NOT PORTED.
        "DrawTexture" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let tex = texture_arg(cf, 1)?;
            let (x, y) = (double_arg(cf, 2)?, double_arg(cf, 3)?);
            let alpha = double_arg(cf, 4)? as f32;
            draw_texture_col(s, &me(cf)?, tex, (x, y), [1.0, 1.0, 1.0, alpha])?;
            Ok(0)
        },
        // DrawTextureColor(Texture, double x, y, r, g, b, a): DrawTextureCol with tempcol
        "DrawTextureColor" => |s, _, cf, n| {
            want_args(n, true, 7)?;
            let tex = texture_arg(cf, 1)?;
            let v: Vec<f64> = (2..8)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            let col = [v[2] as f32, v[3] as f32, v[4] as f32, v[5] as f32];
            draw_texture_col(s, &u, tex, (v[0], v[1]), col)?;
            Ok(0)
        },
        // DrawText(UIFont, String, double x, y, r, g, b, alpha) (the other overloads are not ported)
        "DrawText" => |s, _, cf, n| {
            if n != 9 {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: UIElement.DrawText without a UIFont",
                )));
            }
            let font = super::exposed_game::font_arg(cf, 1)?;
            let text = text_arg(cf, 2)?;
            let v: Vec<f64> = (3..9)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            draw_text(
                s,
                &u,
                font,
                text.as_deref(),
                (v[0], v[1]),
                [v[2], v[3], v[4], v[5]],
            )?;
            Ok(0)
        },
        // DrawTextCentre(UIFont, String, double x, y, r, g, b, alpha) (the other overloads are not ported)
        "DrawTextCentre" => |s, _, cf, n| {
            if n != 9 {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: UIElement.DrawTextCentre without a UIFont",
                )));
            }
            let font = super::exposed_game::font_arg(cf, 1)?;
            let text = text_arg(cf, 2)?;
            let v: Vec<f64> = (3..9)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let u = me(cf)?;
            let e = ui_element(&u).ok_or_else(npe)?;
            let (ax, ay) = (ue::get_absolute_x(e), ue::get_absolute_y(e));
            let (xs, ys) = {
                let m = e.0.borrow();
                (m.x_scroll, m.y_scroll)
            };
            with_text_manager(s, |tm, sr| {
                tm.draw_string_centre(
                    sr,
                    font,
                    (v[0] + ax + xs, v[1] + ay + ys),
                    text.as_deref(),
                    [v[2], v[3], v[4], v[5]],
                )
            })?;
            Ok(0)
        },
        // DrawTextRight(UIFont, String, double x, y, r, g, b, alpha): TextManager.DrawStringRight at the element's
        // absolute position plus its scroll (the overload without a font is not ported)
        "DrawTextRight" => |s, _, cf, n| {
            if n != 9 {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: UIElement.DrawTextRight without a UIFont",
                )));
            }
            let font = super::exposed_game::font_arg(cf, 1)?;
            let text = text_arg(cf, 2)?;
            let v: Vec<f64> = (3..9)
                .map(|i| double_arg(cf, i))
                .collect::<Result<_, _>>()?;
            let rgba = [v[2], v[3], v[4], v[5]];
            draw_text_right(s, &me(cf)?, font, text.as_deref(), (v[0], v[1]), rgba)?;
            Ok(0)
        },
        // UIElement.isMouseOver / isPointOver(screenX, screenY)
        "isMouseOver" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            ret_bool(cf, super::ui_input::is_mouse_over(s, &u))
        },
        "isPointOver" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (double_arg(cf, 1)?, double_arg(cf, 2)?);
            let u = me(cf)?;
            ret_bool(cf, super::ui_input::is_point_over(s, &u, x, y))
        },
        // ---- UI3DModel's own methods (the simple AnimatedModel setters; see zombie::ui::ui_3d_model) ----
        "setState" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with_model(cf, |m| m.animated_model.state = v)?;
            Ok(0)
        },
        // UI3DModel.setOutfitName(String, boolean, boolean): AnimatedModel.setOutfitName, `outfitName`, `female`
        // and `zombie` (the model is made from them when it is drawn)
        "setOutfitName" => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let name = string_arg(cf, 1)?;
            let (female, zombie) = (boolean_arg(cf, 2)?, boolean_arg(cf, 3)?);
            with_model(cf, |m| {
                m.animated_model.outfit_name = name;
                m.animated_model.female = female;
                m.animated_model.zombie = zombie;
            })?;
            Ok(0)
        },
        "getState" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_model(cf, |m| m.animated_model.state.clone())?;
            ret_str(cf, v.as_deref())
        },
        // zombie.ui.UI3DModel.getDirection: the selected enum constant.
        "getDirection" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let direction = with_model(cf, |m| m.dir)?;
            let value = direction.map_or(Object::Nil, |name| {
                s.field("zombie.iso.IsoDirections", name)
            });
            ret(cf, value)
        },
        // zombie.ui.UI3DModel.setCharacter: `animatedModel.setCharacter(character)`; null leaves a person's model as it
        // is (NOT PORTED)
        "setCharacter" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let animal = match cf.get(1) {
                Object::Userdata(u) => {
                    let a = u
                        .as_any()
                        .downcast_ref::<super::animals::animal::AnimalObject>();
                    a.map(|a| a.key)
                }
                _ => None,
            };
            let state = with_model(cf, |m| m.animated_model.state.clone())?;
            with_avatar(cf, |a| match animal {
                Some(key) => a.set_animal(s, key, state.as_deref()),
                None => {
                    a.clear_animal();
                    Ok(())
                }
            })??;
            with_model(cf, |m| match cf.get(1) {
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<super::exposed_player::IsoPlayerObject>()
                    .map_or(Ok(()), |p| {
                        super::character_spawn::character_appearance(s, p, &mut m.animated_model)
                    }),
                _ => Ok(()),
            })??;
            Ok(0)
        },
        // null for a person: NOT PORTED
        "getCharacter" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let key = with_avatar(cf, |a| a.character)?;
            ret(cf, super::animals::object_or_nil(s, key))
        },
        "setAnimSetName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let name = name.filter(|n| !crate::java::trim(n).is_empty());
            let name = name.ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "IllegalArgumentException: invalid AnimSet",
                ))
            })?;
            with_avatar(cf, |a| a.anim_set = Some(name))?;
            Ok(0)
        },
        "setVariable" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            let value = match cf.get(2) {
                Object::Nil => SlotValue::String(None),
                Object::Boolean(v) => SlotValue::Bool(v),
                Object::Number(v) => SlotValue::Float(v as f32),
                Object::String(v) => SlotValue::String(Some(String::from_utf16_lossy(&v))),
                o => return Err(type_error("java.lang.String", &o)),
            };
            with_avatar(cf, |a| a.vars.set(&name, value))?;
            Ok(0)
        },
        // the slot itself (an IAnimationVariableSlot): the scripts compare it with a string, which is never equal
        "getVariable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            let slot = with_avatar(cf, |a| a.vars.slot(&name))?;
            let slot = slot.map(|_| {
                ud(Rc::new(super::exposer::JavaObject {
                    class: &crate::se::krka::kahlua::vm::object::classes::OBJECT,
                    id: "IAnimationVariableSlot",
                }))
            });
            ret(cf, slot.unwrap_or(Object::Nil))
        },
        "clearVariable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            with_avatar(cf, |a| a.vars.clear(&name))?;
            Ok(0)
        },
        "clearVariables" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_avatar(cf, |a| a.vars = Default::default())?;
            Ok(0)
        },
        "reportEvent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.unwrap_or_default();
            if !crate::java::trim(&name).is_empty() {
                with_avatar(cf, |a| a.report_event(&name))?;
            }
            Ok(0)
        },
        // setDirection(IsoDirections): `dir`, and the model's angle from IsoDirections.ToVector unless null
        "setDirection" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d =
                super::exposed_world::enum_arg(cf, 1, "zombie.iso.IsoDirections", "IsoDirections")?
                    .and_then(|u| {
                        u.as_any()
                            .downcast_ref::<super::exposer::JavaEnum>()
                            .and_then(|e| {
                                crate::zombie::iso::iso_directions::IsoDirections::from_string(
                                    e.name,
                                )
                            })
                    });
            with_model(cf, |m| {
                m.dir = d.map(|d| d.name());
                if let Some(d) = d {
                    m.animated_model.angle = d.to_vector();
                }
            })?;
            Ok(0)
        },
        "setIsometric" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_model(cf, |m| m.animated_model.isometric = v)?;
            Ok(0)
        },
        "setAnimate" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_model(cf, |m| m.animated_model.animate = v)?;
            Ok(0)
        },
        "setDoRandomExtAnimations" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_model(cf, |m| m.do_ext = v)?;
            Ok(0)
        },
        // setSurvivorDesc(SurvivorDesc): AnimatedModel.setSurvivorDesc (zombie::ui::ui_3d_model)
        "setSurvivorDesc" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let desc = match cf.get(1) {
                Object::Userdata(u)
                    if u.as_any().is::<super::exposed_boot::SurvivorDescObject>() =>
                {
                    u
                }
                Object::Nil => return Err(npe()),
                o => return Err(type_error("SurvivorDesc", &o)),
            };
            let desc = desc
                .as_any()
                .downcast_ref::<super::exposed_boot::SurvivorDescObject>()
                .ok_or_else(npe)?;
            with_model(cf, |m| {
                super::character_spawn::copy_appearance(s, desc, &mut m.animated_model)
            })??;
            Ok(0)
        },
        "setZoom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_model(cf, |m| m.zoom = v)?;
            Ok(0)
        },
        "setYOffset" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_model(cf, |m| m.y_offset = v)?;
            Ok(0)
        },
        "setXOffset" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::float_arg(cf, 1)?;
            with_model(cf, |m| m.x_offset = v)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// A Texture parameter: null for nil.
pub(super) fn texture_arg(
    cf: &FrameRef,
    i: i32,
) -> Result<Option<crate::zombie::core::textures::texture::TextureRef>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u
            .as_any()
            .downcast_ref::<super::exposed_game::TextureObject>()
        {
            Some(t) => Ok(Some(t.0.clone())),
            // a VideoTexture is a Texture
            None => match u
                .as_any()
                .downcast_ref::<super::exposed_io::VideoTextureObject>()
            {
                Some(v) => Ok(Some(v.tex.clone())),
                None => Err(type_error("Texture", &Object::Userdata(u.clone()))),
            },
        },
        o => Err(type_error("Texture", &o)),
    }
}

/// A String parameter as Java's UTF-16 text (null for nil).
pub(super) fn text_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<[u16]>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::String(s) => Ok(Some(s)),
        o => Err(type_error("String", &o)),
    }
}

/// Runs `f` with TextManager.instance and SpriteRenderer.instance; a ported TextManager error is the Java exception.
pub(super) fn with_text_manager(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(
        &crate::zombie::ui::text_manager::TextManager,
        &mut crate::zombie::core::sprite_renderer::SpriteRenderer,
    ) -> Result<(), String>,
) -> Result<(), Fail> {
    let o = super::exposed_methods::singleton(s, class_named("zombie.ui.TextManager"));
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    let tm = u
        .as_any()
        .downcast_ref::<super::exposed_client::TextManagerObject>()
        .ok_or_else(npe)?;
    let r = f(&tm.0.borrow(), &mut s.state.sprite_renderer.borrow_mut());
    r.map_err(|m| {
        if m == "java.lang.NullPointerException" {
            npe()
        } else {
            Fail::Lua(Throwable::runtime(m))
        }
    })
}

/// zombie.ui.UIElement.DrawTextureScaledCol: a visible element queues `renderi` at its absolute position plus the
/// scroll (ints), unless the top is above the screen by more than the height or below 4096.
pub(super) fn draw_texture_scaled_col(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    tex: Option<crate::zombie::core::textures::texture::TextureRef>,
    [x, y, width, height]: [f64; 4],
    [r, g, b, a]: [f64; 4],
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    if !e.0.borrow().visible {
        return Ok(());
    }
    let dx = x + ue::get_absolute_x(e);
    let dy = y + ue::get_absolute_y(e);
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    let top = (dy + ys) as i32;
    // `!(top + height < 0.0)`: a NaN height draws, as in Java
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    if !(f64::from(top) + height < 0.0) && top <= 4096 {
        s.state.sprite_renderer.borrow_mut().renderi(
            tex.as_ref(),
            (dx + xs) as i32,
            (dy + ys) as i32,
            width as i32,
            height as i32,
            r as f32,
            g as f32,
            b as f32,
            a as f32,
        );
    }
    Ok(())
}

type Tiled = (
    Rc<dyn Userdata>,
    crate::zombie::core::textures::texture::TextureRef,
    [f64; 4],
    [f64; 4],
);

/// The arguments of the DrawTextureTiled methods, or None when they draw nothing
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn tiled_args(cf: &FrameRef, n: i32) -> Result<Option<Tiled>, Fail> {
    want_args(n, true, 9)?;
    let tex = texture_arg(cf, 1)?;
    let mut v = [0.0f64; 8];
    for (v, i) in v.iter_mut().zip(2..) {
        *v = double_arg(cf, i)?;
    }
    let [x, y, w, h, r, g, b, a] = v;
    let u = me(cf)?;
    let visible = ui_element(&u).ok_or_else(npe)?.0.borrow().visible;
    // shortcut: an empty texture would hang the original; here it draws nothing
    let tex = tex.filter(|t| t.borrow().width > 0 && t.borrow().height > 0);
    Ok(match tex {
        Some(tex) if visible && !(w <= 0.0) && !(h <= 0.0) => {
            Some((u, tex, [x, y, w, h], [r, g, b, a]))
        }
        _ => None,
    })
}

/// zombie.ui.UIElement.DrawTextureTiled, DrawTextureTiledX (`across`) and DrawTextureTiledY (`down`)
fn draw_tiled(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, across: bool, down: bool) -> Ret {
    let Some((u, tex, [x, y, w, h], col)) = tiled_args(cf, n)? else {
        return Ok(0);
    };
    let (width, height) = {
        let t = tex.borrow();
        (f64::from(t.width), f64::from(t.height))
    };
    let mut y1 = y;
    while y1 < y + h {
        let height1 = if down && y1 + height > y + h {
            y + h - y1
        } else {
            height
        };
        let mut x1 = x;
        while x1 < x + w {
            let width1 = if across && x1 + width > x + w {
                x + w - x1
            } else {
                width
            };
            let sub = [0.0, 0.0, width1, height1];
            draw_sub_texture_rgba(
                s,
                &u,
                Some(tex.clone()),
                sub,
                [x1, y1, width1, height1],
                col,
            )?;
            if !across {
                break;
            }
            x1 += width;
        }
        if !down {
            break;
        }
        y1 += height;
    }
    Ok(0)
}

/// zombie.ui.UIElement.DrawSubTextureRGBA: a texture, a visible element and positive sizes; the absolute position
/// plus the scroll and the texture's offset; on screen when `!(drawY + h < 0) && !(drawY > 4096)`; the sub-rectangle
/// clamped to the texture (floats), its UVs mapped into xStart..xEnd / yStart..yEnd, then the UV render.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn draw_sub_texture_rgba(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    tex: Option<crate::zombie::core::textures::texture::TextureRef>,
    [sub_x, sub_y, sub_w, sub_h]: [f64; 4],
    [x, y, w, h]: [f64; 4],
    [r, g, b, a]: [f64; 4],
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let Some(t) = tex else {
        return Ok(());
    };
    if !(e.0.borrow().visible && !(sub_w <= 0.0) && !(sub_h <= 0.0) && !(w <= 0.0) && !(h <= 0.0)) {
        return Ok(());
    }
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    let mut draw_x = x + ue::get_absolute_x(e) + xs;
    let mut draw_y = y + ue::get_absolute_y(e) + ys;
    let (tw, th, x_start, x_end, y_start, y_end) = {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut tb = t.borrow_mut();
        draw_x += f64::from(tb.offset_x);
        draw_y += f64::from(tb.offset_y);
        if draw_y + h < 0.0 || draw_y > 4096.0 {
            return Ok(());
        }
        let tw = tb.get_width(&root, &mut textures.png_size) as f32;
        let th = tb.get_height(&root, &mut textures.png_size) as f32;
        (tw, th, tb.x_start, tb.x_end, tb.y_start, tb.y_end)
    };
    use crate::zombie::core::math::pz_math::clamp;
    let fsub_x = clamp(sub_x as f32, 0.0, tw);
    let fsub_y = clamp(sub_y as f32, 0.0, th);
    let fsub_w = clamp((f64::from(fsub_x) + sub_w) as f32, 0.0, tw) - fsub_x;
    let fsub_h = clamp((f64::from(fsub_y) + sub_h) as f32, 0.0, th) - fsub_y;
    let mut u0 = fsub_x / tw;
    let mut v0 = fsub_y / th;
    let mut u1 = (fsub_x + fsub_w) / tw;
    let mut v1 = (fsub_y + fsub_h) / th;
    let u_span = x_end - x_start;
    let v_span = y_end - y_start;
    u0 = x_start + u0 * u_span;
    u1 = x_start + u1 * u_span;
    v0 = y_start + v0 * v_span;
    v1 = y_start + v1 * v_span;
    s.state
        .sprite_renderer
        .borrow_mut()
        .populating
        .get_active_state()
        .render_uv(
            Some(&t),
            draw_x as f32,
            draw_y as f32,
            w as f32,
            h as f32,
            r as f32,
            g as f32,
            b as f32,
            a as f32,
            [u0, v0, u1, v0, u1, v1, u0, v1],
        );
    Ok(())
}

/// Texture.getWidth, getHeight, getWidthOrig and getHeightOrig
pub(super) fn texture_sizes(
    s: &JavaStatics,
    t: &crate::zombie::core::textures::texture::TextureRef,
) -> Result<[i32; 4], Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let mut textures = client.textures.borrow_mut();
    let root = textures.root().to_path_buf();
    let mut tb = t.borrow_mut();
    let sizes = &mut textures.png_size;
    Ok([
        tb.get_width(&root, sizes),
        tb.get_height(&root, sizes),
        tb.get_width_orig(&root, sizes),
        tb.get_height_orig(&root, sizes),
    ])
}

/// Where DrawTextureIcon and DrawTextureIconMask put a texture in the box: fitted by its original size, moved by its
/// offset, each a whole number of pixels (x, y with the element's position, width, height).
fn icon_box(
    s: &JavaStatics,
    u: &Rc<dyn Userdata>,
    t: &crate::zombie::core::textures::texture::TextureRef,
    [x, y, width, height]: [f64; 4],
) -> Result<[f64; 4], Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let dx = x + ue::get_absolute_x(e);
    let dy = y + ue::get_absolute_y(e);
    let [w, h, wo, ho] = texture_sizes(s, t)?;
    if !(w > 0 && h > 0 && width > 0.0 && height > 0.0) {
        return Ok([dx, dy, width, height]);
    }
    let ratio = (width / f64::from(wo)).min(height / f64::from(ho));
    let whole = |v: f64| f64::from((v * ratio) as i32);
    let tb = t.borrow();
    Ok([
        dx + whole(f64::from(tb.offset_x)),
        dy + whole(f64::from(tb.offset_y)),
        whole(f64::from(w)),
        whole(f64::from(h)),
    ])
}

/// zombie.ui.UIElement.DrawTextureIcon (the caller asked isVisible)
fn draw_texture_icon(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    t: &crate::zombie::core::textures::texture::TextureRef,
    rect: [f64; 4],
    [r, g, b, a]: [f64; 4],
) -> Result<(), Fail> {
    let [dx, dy, width, height] = icon_box(s, u, t, rect)?;
    let (xs, ys) = {
        let m = ui_element(u).ok_or_else(npe)?.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    s.state.sprite_renderer.borrow_mut().renderi(
        Some(t),
        (dx + xs) as i32,
        (dy + ys) as i32,
        width as i32,
        height as i32,
        r as f32,
        g as f32,
        b as f32,
        a as f32,
    );
    Ok(())
}

/// zombie.ui.UIElement.DrawTextureIconMask (the caller asked isVisible): the lower `y_ratio` of the texture (0.15 at
/// least), as high as that part of the box (`height = h`, which Vineflower leaves out)
fn draw_texture_icon_mask(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    t: &crate::zombie::core::textures::texture::TextureRef,
    y_ratio: f64,
    rect: [f64; 4],
    [r, g, b, a]: [f64; 4],
) -> Result<(), Fail> {
    use crate::zombie::core::math::pz_math::{clamp, max};
    let [mut dx, mut dy, width, height] = icon_box(s, u, t, rect)?;
    let [tw, th, ..] = texture_sizes(s, t)?;
    let y_ratio = f64::from(max(0.15f32, y_ratio as f32));
    let shown = f64::from((height * y_ratio) as i32);
    dy += height - shown;
    let h = f64::from((f64::from(th) * y_ratio) as i32);
    let sub_y = f64::from(th) - h;
    {
        let m = ui_element(u).ok_or_else(npe)?.0.borrow();
        dx += m.x_scroll;
        dy += m.y_scroll;
    }
    let (dx, dy) = (f64::from(dx as i32), f64::from(dy as i32));
    if dy + shown < 0.0 || dy > 4096.0 {
        return Ok(());
    }
    let (tw, th) = (tw as f32, th as f32);
    let fsub_x = clamp(0.0f32, 0.0, tw);
    let fsub_y = clamp(sub_y as f32, 0.0, th);
    let fsub_w = clamp((f64::from(fsub_x) + f64::from(tw)) as f32, 0.0, tw) - fsub_x;
    let fsub_h = clamp((f64::from(fsub_y) + h) as f32, 0.0, th) - fsub_y;
    let (x_start, x_end, y_start, y_end) = {
        let tb = t.borrow();
        (tb.x_start, tb.x_end, tb.y_start, tb.y_end)
    };
    let (u_span, v_span) = (x_end - x_start, y_end - y_start);
    let u0 = x_start + fsub_x / tw * u_span;
    let u1 = x_start + (fsub_x + fsub_w) / tw * u_span;
    let v0 = y_start + fsub_y / th * v_span;
    let v1 = y_start + (fsub_y + fsub_h) / th * v_span;
    s.state
        .sprite_renderer
        .borrow_mut()
        .populating
        .get_active_state()
        .render_uv(
            Some(t),
            dx as f32,
            dy as f32,
            width as f32,
            shown as f32,
            r as f32,
            g as f32,
            b as f32,
            a as f32,
            [u0, v0, u1, v0, u1, v1, u0, v1],
        );
    Ok(())
}

/// zombie.ui.UIElement.DrawTextureScaledAspect: a visible element with a texture fits it in the box keeping the
/// aspect (the ratio against getWidthOrig/getHeightOrig, the size from getWidth/getHeight, centred), then queues
/// `renderi` at the absolute position plus the scroll (ints), without DrawTextureScaledCol's on-screen test.
pub(super) fn draw_texture_scaled_aspect(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    tex: Option<crate::zombie::core::textures::texture::TextureRef>,
    rect: [f64; 4],
    color: [f64; 4],
) -> Result<(), Fail> {
    draw_fitted(s, u, tex, rect, color, true)
}

/// The Lua call of DrawTextureScaledAspect (`orig`) and DrawTextureScaledAspect2
fn scaled_aspect(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, orig: bool) -> Result<i32, Fail> {
    want_args(n, true, 9)?;
    let tex = texture_arg(cf, 1)?;
    let v: Vec<f64> = (2..10)
        .map(|i| double_arg(cf, i))
        .collect::<Result<_, _>>()?;
    let (rect, color) = ([v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], v[7]]);
    draw_fitted(s, &me(cf)?, tex, rect, color, orig)?;
    Ok(0)
}

/// zombie.ui.UIElement.DrawTextureScaledAspect and, without `orig`, DrawTextureScaledAspect2: its ratio is against
/// getWidth/getHeight (its SpriteRenderer.render takes the same ints as `renderi`).
fn draw_fitted(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    tex: Option<crate::zombie::core::textures::texture::TextureRef>,
    [x, y, mut width, mut height]: [f64; 4],
    [r, g, b, a]: [f64; 4],
    orig: bool,
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let Some(t) = tex else {
        return Ok(());
    };
    if !e.0.borrow().visible {
        return Ok(());
    }
    let mut dx = x + ue::get_absolute_x(e);
    let mut dy = y + ue::get_absolute_y(e);
    {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut tb = t.borrow_mut();
        let w = tb.get_width(&root, &mut textures.png_size);
        let h = tb.get_height(&root, &mut textures.png_size);
        if w > 0 && h > 0 && width > 0.0 && height > 0.0 {
            let (wo, ho) = if orig {
                (
                    tb.get_width_orig(&root, &mut textures.png_size),
                    tb.get_height_orig(&root, &mut textures.png_size),
                )
            } else {
                (w, h)
            };
            let ratio = (width / f64::from(wo)).min(height / f64::from(ho));
            let (old_width, old_height) = (width, height);
            width = f64::from(w) * ratio;
            height = f64::from(h) * ratio;
            dx -= (width - old_width) / 2.0;
            dy -= (height - old_height) / 2.0;
        }
    }
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    s.state.sprite_renderer.borrow_mut().renderi(
        Some(&t),
        (dx + xs) as i32,
        (dy + ys) as i32,
        width as i32,
        height as i32,
        r as f32,
        g as f32,
        b as f32,
        a as f32,
    );
    Ok(())
}

/// zombie.ui.UIElement.DrawTextureCol: like DrawTextureScaledCol at the texture's offset and size (getWidth and
/// getHeight, which read a file texture's size when it is not loaded); a null texture is 0 by 0.
pub(super) fn draw_texture_col(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    tex: Option<crate::zombie::core::textures::texture::TextureRef>,
    (x, y): (f64, f64),
    [r, g, b, a]: [f32; 4],
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    if !e.0.borrow().visible {
        return Ok(());
    }
    let mut dx = x + ue::get_absolute_x(e);
    let mut dy = y + ue::get_absolute_y(e);
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    let (mut wid, mut hei) = (0, 0);
    if let Some(t) = &tex {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut t = t.borrow_mut();
        dx += f64::from(t.offset_x);
        dy += f64::from(t.offset_y);
        wid = t.get_width(&root, &mut textures.png_size);
        hei = t.get_height(&root, &mut textures.png_size);
    }
    let top = (dy + ys) as i32;
    if top + hei >= 0 && top <= 4096 {
        s.state.sprite_renderer.borrow_mut().renderi(
            tex.as_ref(),
            (dx + xs) as i32,
            (dy + ys) as i32,
            wid,
            hei,
            r,
            g,
            b,
            a,
        );
    }
    Ok(())
}

/// zombie.ui.UIElement.DrawText(UIFont, String, double x, y, r, g, b, alpha): a non-null text whose top is on the
/// screen (with 100 to spare) goes to TextManager.DrawString at the absolute position plus the scroll.
pub(super) fn draw_text(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    font: Option<crate::zombie::ui::ui_font::UIFont>,
    text: Option<&[u16]>,
    (x, y): (f64, f64),
    rgba: [f64; 4],
) -> Result<(), Fail> {
    let Some(text) = text else {
        return Ok(());
    };
    let e = ui_element(u).ok_or_else(npe)?;
    let (ax, ay) = (ue::get_absolute_x(e), ue::get_absolute_y(e));
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    let top = (y + ay + ys) as i32;
    if top + 100 >= 0 && top <= 4096 {
        with_text_manager(s, |tm, sr| {
            tm.draw_string(sr, font, (x + ax + xs, y + ay + ys), Some(text), rgba)
        })?;
    }
    Ok(())
}

/// zombie.ui.UIElement.DrawTextRight(UIFont, String, double x, y, r, g, b, alpha)
pub(super) fn draw_text_right(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    font: Option<crate::zombie::ui::ui_font::UIFont>,
    text: Option<&[u16]>,
    (x, y): (f64, f64),
    rgba: [f64; 4],
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let (ax, ay) = (ue::get_absolute_x(e), ue::get_absolute_y(e));
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    with_text_manager(s, |tm, sr| {
        tm.draw_string_right(sr, font, (x + ax + xs, y + ay + ys), text, rgba)
    })
}

/// zombie.ui.UIElement.render: an enabled, visible element that its parent does not clip runs its table's
/// `prerender`, its children, then `render` (protected calls: an error stays in the thread's pcall). Core.debug is
/// false, so the outline is never drawn.
pub fn render(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    if u.as_any().is::<UITextBox2Object>() {
        return text_box2_render(s, thread, u);
    }
    // RadialMenu.render replaces UIElement.render
    if u.as_any()
        .is::<crate::zombie::ui::radial_menu::RadialMenuObject>()
    {
        return super::exposed_radial_menu::render(s, u);
    }
    // VehicleGauge.render: UIElement.render (`super.render()`), then the dial and the needle
    if u.as_any()
        .is::<crate::zombie::ui::vehicle_gauge::VehicleGaugeObject>()
    {
        render_element(s, thread, u)?;
        return super::exposed_vehicle_gauge::render_own(s, u);
    }
    // SpeedControls.render: UIElement.render, then the tutorial check and SetCorrectIconStates
    if u.as_any()
        .is::<crate::zombie::ui::speed_controls::SpeedControlsObject>()
    {
        return super::exposed_speed_controls::render(s, thread, u);
    }
    // MoodlesUI.render: the moodles, then UIElement.render
    if u.as_any()
        .is::<crate::zombie::ui::moodles_ui::MoodlesUiObject>()
    {
        return super::exposed_moodles_ui::render(s, thread, u);
    }
    // HUDButton.render (SCButton.render)
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::HudButtonObject>()
    {
        return super::exposed_speed_controls::hud_button_render(s, thread, u);
    }
    // NewHealthPanel.render replaces UIElement.render (it draws its body parts itself)
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::NewHealthPanelObject>()
    {
        return super::exposed_health_panel::render(s, u);
    }
    render_element(s, thread, u)
}

/// zombie.ui.UIElement.render, the body every element shares (see `render`).
pub(super) fn render_element(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    // UIWorldMap.render draws the map, then runs UIElement.render (`super.render()`), the body below
    if let Some(m) = u
        .as_any()
        .downcast_ref::<crate::zombie::world_map::ui_world_map::UIWorldMapObject>()
    {
        world_map_render(s, u, m)?;
    }
    let (enabled, visible, y, height, table, parent) = {
        let m = e.0.borrow();
        (
            m.enabled,
            m.visible,
            m.y,
            m.height,
            m.table.clone(),
            m.parent(),
        )
    };
    if !enabled || !visible {
        return Ok(());
    }
    if let Some(p) = parent.as_ref().and_then(ui_element) {
        let (max_draw_height, clipped, p_height) = {
            let m = p.0.borrow();
            (m.max_draw_height, m.render_clipped_children, m.height)
        };
        if max_draw_height != -1 && f64::from(max_draw_height) <= y {
            return Ok(());
        }
        if !clipped {
            let parent_abs_y = ue::get_absolute_y(p);
            let abs_y = ue::get_absolute_y(e);
            if abs_y + f64::from(height) <= parent_abs_y
                || abs_y >= parent_abs_y + f64::from(p_height)
            {
                return Ok(());
            }
        }
    }
    let t = table.clone().map_or(Object::Nil, Object::Table);
    if table.is_some() {
        let prerender = tableget(&table, "prerender")?;
        if !prerender.is_nil() {
            call_void(thread, &prerender, std::slice::from_ref(&t))?;
        }
    }
    let mut i = 0;
    loop {
        let child = e.0.borrow().controls.get(i).cloned();
        let Some(c) = child else {
            break;
        };
        render(s, thread, &c)?;
        i += 1;
    }
    if table.is_some() {
        let render = tableget(&table, "render")?;
        if !render.is_nil() {
            call_void(thread, &render, std::slice::from_ref(&t))?;
        }
    }
    if let Some(model) = u.as_any().downcast_ref::<UI3DModelObject>() {
        let animate = model.model.borrow().animated_model.animate;
        let shown = s.state.sprite_renderer.borrow().avatar_previews;
        // the time delta of an update under `useUiFbo`: the UI's own frame
        let dt = ui_manager(s).borrow().ui_render_interval_ms as f32 / 1000.0;
        let animal = shown
            .then(|| model.avatar.borrow_mut().draw(s, animate, dt))
            .flatten();
        let mut sprites = s.state.sprite_renderer.borrow_mut();
        if sprites.avatar_previews {
            if let Some(avatar) = model.menu_avatar(sprites.populating.main.num_sprites, animal) {
                sprites.menu_avatars.push(avatar);
            }
        }
    }
    Ok(())
}

/// A GL quad (drawn whatever its winding) as the UI's TextureDraw corners: an axis-aligned one as its rectangle from
/// the top left (the UI renderers draw a rectangle only that way round), any other as it is.
pub(super) fn gl_quad(q: [f32; 8]) -> [f32; 8] {
    let [x0, y0, x1, y1, x2, y2, x3, y3] = q;
    let rect = (x0 == x3 && x1 == x2 && y0 == y1 && y2 == y3)
        || (x0 == x1 && x2 == x3 && y0 == y3 && y1 == y2);
    if !rect {
        return q;
    }
    let (l, r) = (x0.min(x2), x0.max(x2));
    let (t, b) = (y0.min(y2), y0.max(y2));
    [l, t, r, t, r, b, l, b]
}

/// zombie.worldMap.UIWorldMap.render, its part before `super.render()`: a visible map its parent does not cut off
/// (`maxDrawHeight`) sets its stencil to its rectangle clamped to the parents, fills itself with its `color`, gives the
/// renderer its place, updates the view (UIManager.getMillisSinceLastRender, System.currentTimeMillis) and draws
/// (WorldMapRenderer.render: the Drawer, here between WorldMapImages.startFrame and endFrame as the render thread
/// does, after GameWindow's WorldMapImages.checkLoadingQueue of the frame), then clears and repaints the stencil.
/// NOT PORTED: the debug overlays.
fn world_map_render(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    m: &crate::zombie::world_map::ui_world_map::UIWorldMapObject,
) -> Result<(), Fail> {
    use crate::zombie::world_map::world_map_renderer::{Drawer, MapDraw};
    let e = &m.element;
    let (visible, y, width, height, parent) = {
        let b = e.0.borrow();
        (b.visible, b.y, b.width, b.height, b.parent())
    };
    if !visible {
        return Ok(());
    }
    if let Some(p) = parent.as_ref().and_then(ui_element) {
        let mdh = p.0.borrow().max_draw_height;
        if mdh != -1 && f64::from(mdh) <= y {
            return Ok(());
        }
    }
    let abs_x = f64::from(ue::get_absolute_x(e) as i32);
    let abs_y = f64::from(ue::get_absolute_y(e) as i32);
    let (w, h) = (f64::from(width), f64::from(height));
    let sx1 = ue::clamp_to_parent_x(e, abs_x);
    let sx2 = ue::clamp_to_parent_x(e, abs_x + w);
    let sy1 = ue::clamp_to_parent_y(e, abs_y);
    let sy2 = ue::clamp_to_parent_y(e, abs_y + h);
    let do_stencil = m.map.borrow().do_stencil;
    if do_stencil {
        let (x1, x2) = (f64::from(sx1 as i32), f64::from(sx2 as i32));
        let (y1, y2) = (f64::from(sy1 as i32), f64::from(sy2 as i32));
        set_stencil_rect(s, u, [x1 - abs_x, y1 - abs_y, x2 - x1, y2 - y1])?;
    }
    // UIWorldMap.color
    let color = m.map.borrow().color;
    draw_texture_scaled_col(s, u, None, [0.0, 0.0, w, h], color.map(f64::from))?;
    let ms = ui_manager(s).borrow().ui_render_interval_ms as f64;
    let now = s.platform.current_time_millis.get();
    let mut map = m.map.borrow_mut();
    let bounds = map.bounds;
    map.renderer
        .set_map(abs_x as i32, abs_y as i32, width as i32, height as i32);
    map.renderer.update_view(&bounds, ms, now);
    let mut drawer = Drawer::default();
    drawer.init(&map.renderer, &bounds, color);
    super::exposed_map_windows::draw_content(s, m, &map, &mut drawer)?;
    drop(map);
    {
        let (ox, oy) = (abs_x as f32, abs_y as f32);
        let mut sr_ref = s.state.sprite_renderer.borrow_mut();
        let sr = sr_ref.populating.get_active_state();
        for d in &drawer.draws {
            match d {
                MapDraw::Runs(runs) => sr.draw_generic(runs.clone()),
                MapDraw::Tile {
                    texture,
                    xy,
                    uv,
                    rgba,
                    min_filter,
                    mag_filter,
                } => {
                    let upright = xy[0][1] == xy[1][1]
                        && xy[1][0] == xy[2][0]
                        && xy[2][1] == xy[3][1]
                        && xy[3][0] == xy[0][0];
                    if !upright {
                        let xy = xy.map(|[x, y]| [ox + x, oy + y]);
                        let filters = (*min_filter, *mag_filter);
                        sr.draw_generic(super::exposed_map_windows::quad_run(
                            texture, xy, *uv, *rgba, filters,
                        ));
                        continue;
                    }
                    let tex = Rc::new(RefCell::new(
                        crate::zombie::core::textures::texture::Texture::from_texture_id(
                            texture, 256, 256,
                        ),
                    ));
                    let [r, g, b, a] = *rgba;
                    sr.render_uv(
                        Some(&tex),
                        ox + xy[0][0],
                        oy + xy[0][1],
                        xy[2][0] - xy[0][0],
                        xy[2][1] - xy[0][1],
                        r,
                        g,
                        b,
                        a,
                        [
                            uv[0][0], uv[0][1], uv[1][0], uv[1][1], uv[2][0], uv[2][1], uv[3][0],
                            uv[3][1],
                        ],
                    );
                }
                MapDraw::Quad { xy, rgba } => sr.render_quad_colors(
                    gl_quad([
                        ox + xy[0][0],
                        oy + xy[0][1],
                        ox + xy[1][0],
                        oy + xy[1][1],
                        ox + xy[2][0],
                        oy + xy[2][1],
                        ox + xy[3][0],
                        oy + xy[3][1],
                    ]),
                    *rgba,
                ),
                MapDraw::Triangle { xy, rgba } => sr.render_quad_colors(
                    [
                        ox + xy[0][0],
                        oy + xy[0][1],
                        ox + xy[1][0],
                        oy + xy[1][1],
                        ox + xy[2][0],
                        oy + xy[2][1],
                        ox + xy[2][0],
                        oy + xy[2][1],
                    ],
                    [rgba[0], rgba[1], rgba[2], rgba[2]],
                ),
                // a GL line `width` pixels wide: the quad around the segment, half the width each side
                MapDraw::Line { xy, width, rgba } => {
                    let [x1, y1] = [ox + xy[0][0], oy + xy[0][1]];
                    let [x2, y2] = [ox + xy[1][0], oy + xy[1][1]];
                    let (dx, dy) = (x2 - x1, y2 - y1);
                    let len = (dx * dx + dy * dy).sqrt();
                    if len > 0.0 {
                        let (nx, ny) = (-dy / len * width / 2.0, dx / len * width / 2.0);
                        sr.render_quad_colors(
                            gl_quad([
                                x1 + nx,
                                y1 + ny,
                                x2 + nx,
                                y2 + ny,
                                x2 - nx,
                                y2 - ny,
                                x1 - nx,
                                y1 - ny,
                            ]),
                            [*rgba; 4],
                        );
                    }
                }
            }
        }
    }
    {
        let map = m.map.borrow();
        let at = [ue::get_absolute_x(e), ue::get_absolute_y(e)];
        super::exposed_map_windows::draw_markers(s, m, &map, at);
        super::exposed_map_windows::draw_players(s, u, &map)?;
        super::exposed_map_windows::draw_street_label(s, m, &map)?;
    }
    if do_stencil {
        clear_stencil_rect(s);
        repaint_stencil_rect(s, u, [0.0, 0.0, w, h])?;
    }
    Ok(())
}

/// zombie.ui.UITextBox2.render: a visible box its parent does not cut off (`maxDrawHeight`) shows its text
/// (masked as '*'s), runs UIElement.render, Paginate, then draws its lines inside a stencil of its inset rectangle
/// (clamped to the parents), the cursor and the selection of a box typed in, the placeholder when empty, and clears the
/// stencil. Not ported: highlight lines (nothing sets one: all 0, no draw). `consoleHasFocus` (a static nothing in the menu reads) is not kept.
fn text_box2_render(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let tb = u
        .as_any()
        .downcast_ref::<UITextBox2Object>()
        .ok_or_else(npe)?;
    let (visible, y, parent) = {
        let m = e.0.borrow();
        (m.visible, m.y, m.parent())
    };
    if !visible {
        return Ok(());
    }
    if let Some(p) = parent.as_ref().and_then(ui_element) {
        let max_draw_height = p.0.borrow().max_draw_height;
        if max_draw_height != -1 && f64::from(max_draw_height) <= y {
            return Ok(());
        }
    }
    tb.boxed.borrow_mut().show_text();
    render_element(s, thread, u)?;
    let mut line_height = 0;
    let mut y_inset = 0;
    let x_inset;
    {
        let b = &tb.boxed;
        let el = &e.0;
        with_text_manager(s, |tm, _| {
            let mut b = b.borrow_mut();
            b.paginate(&el.borrow(), tm)?;
            line_height = tm
                .get_font_from_enum(b.font)
                .ok_or("java.lang.NullPointerException")?
                .borrow()
                .get_line_height();
            y_inset = b.get_inset();
            if b.center_vertically {
                let internal: Vec<u16> = b.internal_text.encode_utf16().collect();
                let h = tm.measure_string_y(b.font, Some(&internal))?;
                y_inset = ((f64::from(el.borrow().height) - f64::from(h)) / 2.0) as i32;
            }
            Ok(())
        })?;
        x_inset = tb.boxed.borrow().get_inset();
    }
    let (width, height) = {
        let m = e.0.borrow();
        (m.width, m.height)
    };
    with_tm(s, |tm| {
        let mut b = tb.boxed.borrow_mut();
        b.keep_cursor_visible(tm, width as i32)
    })?
    .map_err(box_fail)?;
    let mut right = width as i32 - x_inset;
    let clear_button = {
        let b = tb.boxed.borrow();
        b.clear_button && b.clear_button_texture && !b.lines.is_empty()
    };
    if clear_button {
        let size = tb.boxed.borrow().clear_button_size;
        right -= 2 + size + 2;
        let over_clear = !tb.boxed.borrow().selecting_range
            && super::ui_input::is_mouse_over(s, u)
            && s.state.mouse.borrow().x >= (ue::get_absolute_x(e) as i32 + right);
        let alpha = if over_clear { 1.0_f32 } else { 0.5_f32 };
        let fraction = {
            let clock = ui_manager(s).borrow().transition_clock;
            let mut b = tb.boxed.borrow_mut();
            b.clear_button_fade.set_fade_in(over_clear);
            b.clear_button_fade.update(clock);
            b.clear_button_fade.fraction()
        };
        if let Some(client) = s.state.client.borrow().clone() {
            let texture = client
                .textures
                .borrow_mut()
                .get_shared_texture(&client.fs, Some("media/ui/inventoryPanes/Button_Close.png"));
            draw_texture_scaled_aspect(
                s,
                u,
                texture,
                [
                    f64::from(width as i32 - x_inset - 2 - size),
                    f64::from(y_inset + (line_height - size) / 2),
                    f64::from(size),
                    f64::from(size),
                ],
                [
                    1.0,
                    1.0,
                    1.0,
                    f64::from(alpha * fraction + 0.35 * (1.0 - fraction)),
                ],
            )?;
        }
    }
    let ax = ue::get_absolute_x(e) as i32;
    let ay = ue::get_absolute_y(e) as i32;
    let sx1 = ue::clamp_to_parent_x(e, f64::from(ax + x_inset)) as i32;
    let sx2 = ue::clamp_to_parent_x(e, f64::from(ax + right)) as i32;
    let sy1 = ue::clamp_to_parent_y(e, f64::from(ay + y_inset)) as i32;
    let sy2 = ue::clamp_to_parent_y(e, f64::from(ay + height as i32 - y_inset)) as i32;
    let rect = [
        f64::from(sx1 - ax),
        f64::from(sy1 - ay),
        f64::from(sx2 - sx1),
        f64::from(sy2 - sy1),
    ];
    set_stencil_rect(s, u, rect)?;
    let b = tb.boxed.borrow().clone();
    if !b.lines.is_empty() {
        let mut y = y_inset;
        let mut line_index = b.top_line_index;
        while line_index < b.top_line_index + b.num_visible_lines
            && line_index < i32::try_from(b.lines.len()).unwrap_or(i32::MAX)
        {
            let text: Vec<u16> = usize::try_from(line_index)
                .ok()
                .and_then(|i| b.lines.get(i))
                .ok_or_else(|| {
                    Fail::Lua(Throwable::runtime(format!(
                        "java.lang.IndexOutOfBoundsException: Index {line_index} out of bounds for length {}",
                        b.lines.len()
                    )))
                })?
                .encode_utf16()
                .collect();
            let [r, g, bl, _] = b.text_color;
            with_text_manager(s, |tm, sr| {
                tm.draw_string(
                    sr,
                    b.font,
                    (f64::from(-b.x_offset + ax + x_inset), f64::from(ay + y)),
                    Some(&text),
                    [f64::from(r), f64::from(g), f64::from(bl), 1.0],
                )
            })?;
            y += line_height;
            line_index += 1;
        }
    }
    let doing_text_entry = {
        let mut b = tb.boxed.borrow_mut();
        b.clamp_cursor_to_text();
        b.cursor_line = b.to_display_line(b.text_entry_cursor_pos);
        b.doing_text_entry
    };
    if doing_text_entry {
        draw_text_entry(s, u, tb, [x_inset, y_inset, line_height])?;
    } else if b.internal_text.is_empty() {
        if let Some(placeholder) = &b.placeholder_text {
            let text: Vec<u16> = placeholder.encode_utf16().collect();
            let [r, g, bl, _] = b.placeholder_text_color;
            with_text_manager(s, |tm, sr| {
                tm.draw_string(
                    sr,
                    b.font,
                    (
                        f64::from(-b.x_offset + ax + x_inset),
                        f64::from(ay + y_inset),
                    ),
                    Some(&text),
                    [f64::from(r), f64::from(g), f64::from(bl), 1.0],
                )
            })?;
        }
    }
    clear_stencil_rect(s);
    if ui_manager(s).borrow().stencil_level > 0 {
        repaint_stencil_rect(s, u, rect)?;
    }
    Ok(())
}

/// UITextBox2.render's cursor (while the blink shows it) and selection
fn draw_text_entry(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    tb: &UITextBox2Object,
    [x_inset, y_inset, line_height]: [i32; 3],
) -> Result<(), Fail> {
    let b = tb.boxed.borrow().clone();
    let line = |i: i32| -> Option<(i32, Vec<u16>)> {
        let i = usize::try_from(i).ok()?;
        let text = b.lines.get(i)?.encode_utf16().collect();
        Some((*b.text_offset_of_line_start.get(i)?, text))
    };
    // `fontObj.getWidth(text, 0, n - 1, true)`
    let width = |text: &[u16], n: i32| {
        with_tm(s, |tm| {
            let font = tm.get_font_from_enum(b.font).ok_or("no font")?;
            let w = font.borrow().get_width_range(text, 0, n - 1, true);
            w
        })?
        .map_err(box_fail)
    };
    // `new Color(170, 170, 220, 240)` and `new Color(100, 100, 220, 160)`
    let c = |v: i32| f64::from(v as f32 / 255.0);
    if b.blink_state {
        let mut text_offset = 0;
        if let Some((start, text)) = line(b.cursor_line) {
            let n = (b.text_entry_cursor_pos - start).min(text.len() as i32);
            text_offset = width(&text, n)?;
            if text_offset > 0 {
                text_offset -= 1;
            }
        }
        let client = s.state.client.borrow().clone();
        let white = client.and_then(|c| c.textures.borrow_mut().get_white(true));
        let at = [
            f64::from(-b.x_offset + x_inset + text_offset),
            f64::from(y_inset + b.cursor_line * line_height),
            1.0,
            f64::from(line_height),
        ];
        draw_texture_scaled_col(s, u, white, at, [c(170), c(170), c(220), c(240)])?;
    }
    if b.lines.is_empty() || b.to_selection_index == b.text_entry_cursor_pos {
        return Ok(());
    }
    let from = b.text_entry_cursor_pos.min(b.to_selection_index);
    let to = b.text_entry_cursor_pos.max(b.to_selection_index);
    for i in b.to_display_line(from)..=b.to_display_line(to) {
        let Some((start, text)) = line(i) else {
            continue;
        };
        let l = start.max(from);
        let h = (start + text.len() as i32).min(to);
        let lx = width(&text, l - start)?;
        let hx = width(&text, h - start)?;
        let at = [
            f64::from(-b.x_offset + x_inset + lx),
            f64::from(y_inset + i * line_height),
            f64::from(hx - lx),
            f64::from(line_height),
        ];
        draw_texture_scaled_col(s, u, None, at, [c(100), c(100), c(220), c(160)])?;
    }
    Ok(())
}

/// zombie.ui.UIManager.FadeIn and FadeOut
fn fade(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, out: bool) -> Result<i32, Fail> {
    let fps = s.state.performance_settings.borrow().lock_fps;
    let m = &mut ui_manager(s).borrow_mut();
    if n == 1 {
        m.fades.fade(double_arg(cf, 0)?, out, fps);
        return Ok(0);
    }
    static_args(n, 2)?;
    let p = double_arg(cf, 0)? as i32;
    let seconds = double_arg(cf, 1)? as i32;
    let info = m
        .fades
        .player_fade_info
        .get_mut(p as usize)
        .ok_or_else(npe)?;
    info.fade(seconds, out, fps);
    Ok(0)
}

/// zombie.ui.UIManager.render, the frame of a main-menu state: `useUiFbo` is false (so `glBlendFunc`), the wall
/// clock is not read (`uiRenderIntervalMS`, UITransition.UpdateAll: their transitions keep elapsed 0, see
/// zombie::ui::ui_transition), `stencilLevel` starts at 0 again (a window whose Lua `close` calls its own `prerender`
/// leaves a level behind), OnPreUIDraw, the elements of `UI` (TutorialManager.stealControl is false), OnPostUIDraw. The fade
/// overlays and the paused message are the ones of the player's game. NOT PORTED: the tooltip (the world scene draws its
/// own) and `modal` (null: no ported element is set as one).
pub fn ui_manager_render(
    s: &Rc<JavaStatics>,
    env: &TableRef,
    thread: &mut KahluaThread,
) -> Result<(), Fail> {
    if ui_manager(s).borrow().suspend {
        return Ok(());
    }
    {
        // `currentTimeMS = System.currentTimeMillis()`, the interval capped at 1 s
        let now = s.platform.current_time_millis.get();
        let mut m = ui_manager(s).borrow_mut();
        m.ui_render_interval_ms = (now - m.ui_render_time_ms).min(1000);
        m.ui_render_time_ms = now;
        m.stencil_level = 0;
    }
    {
        let mut sr = s.state.sprite_renderer.borrow_mut();
        sr.indie_enable_blend();
        sr.indie_gl_blend_func(770, 771);
        sr.indie_disable_depth_test();
    }
    // UITransition.UpdateAll
    let now = s.platform.current_time_millis.get();
    ui_manager(s).borrow_mut().transition_clock.update_all(now);
    // `if (getBlack() == null) setBlack(Texture.getSharedTexture("black.png"))`
    if ui_manager(s).borrow().get_black().is_none() {
        if let Some(c) = s.state.client.borrow().as_ref() {
            let black = c
                .textures
                .borrow_mut()
                .get_shared_texture(&c.fs, Some("black.png"));
            ui_manager(s).borrow_mut().set_black(black);
        }
    }
    s.events
        .trigger_event("OnPreUIDraw", env, thread, &[])
        .map_err(Fail::Lua)?;
    if ui_manager(s).borrow().fades.fade_before_ui {
        render_fade_overlay(s);
    }
    {
        let f = &mut ui_manager(s).borrow_mut().fades;
        f.last_alpha = f.fade_alpha;
    }
    render_player_fades(s, true);
    let mut i = 0;
    loop {
        let element = ui_manager(s).borrow().ui.get(i).cloned();
        let Some(el) = element else {
            break;
        };
        let draw = ui_element(&el).map(|e| {
            let m = e.0.borrow();
            !m.follow_game_world && m.default_draw
        });
        if draw == Some(true) {
            render(s, thread, &el)?;
        } else if let Some(a) = atom_ui(&el) {
            super::exposed_atom_ui::render(s, thread, a)?;
        }
        i += 1;
    }
    render_paused_message(s)?;
    if !ui_manager(s).borrow().fades.fade_before_ui {
        render_fade_overlay(s);
    }
    render_player_fades(s, false);
    s.events
        .trigger_event("OnPostUIDraw", env, thread, &[])
        .map_err(Fail::Lua)?;
    Ok(())
}

/// `IsoCamera.getCameraCharacter() != null`, which is also `IsoPlayer.players[0] != null`: the player's game
fn has_camera_character(s: &Rc<JavaStatics>) -> bool {
    s.state.camera.borrow().is_some()
}

/// zombie.ui.UIManager.DrawTexture(getBlack(), ...) over the screen of the one player
fn draw_black(s: &Rc<JavaStatics>, alpha: f32) {
    let (w, h) = super::exposed_methods::core_size(s);
    let black = ui_manager(s).borrow().get_black();
    let at = black.as_ref().map_or((0, 0), |t| {
        let t = t.borrow();
        (t.offset_x, t.offset_y)
    });
    s.state.sprite_renderer.borrow_mut().renderi(
        black.as_ref(),
        at.0,
        at.1,
        w,
        h,
        1.0,
        1.0,
        1.0,
        alpha,
    );
}

/// zombie.ui.UIManager.renderFadeOverlay
fn render_fade_overlay(s: &Rc<JavaStatics>) {
    let camera = has_camera_character(s);
    let alpha = ui_manager(s).borrow_mut().fades.render_fade_overlay(camera);
    if let Some(alpha) = alpha {
        draw_black(s, alpha);
    }
}

/// The players' fades of zombie.ui.UIManager.render that are drawn before (`before`) or after the UI
fn render_player_fades(s: &Rc<JavaStatics>, before: bool) {
    if !has_camera_character(s) {
        return;
    }
    let alpha = {
        let p = &mut ui_manager(s).borrow_mut().fades.player_fade_info[0];
        if p.fade_before_ui == before {
            p.render()
        } else {
            None
        }
    };
    if let Some(alpha) = alpha {
        draw_black(s, alpha);
    }
}

/// The paused message of zombie.ui.UIManager.render
fn render_paused_message(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    {
        let m = ui_manager(s).borrow();
        if !(m.show_paused_message && m.speed.is_game_paused() && m.visible_all_ui) {
            return Ok(());
        }
    }
    let text = super::exposed_methods::translator_get_text(s, "IGUI_GamePaused", &[])?;
    let text: Vec<u16> = text.encode_utf16().collect();
    let (width, height) = super::exposed_methods::core_size(s);
    with_tm(s, |tm| -> Result<(), String> {
        let box_width =
            tm.measure_string_x(Some(crate::zombie::ui::ui_font::UIFont::Small), Some(&text))? + 32;
        let font = tm.font.as_ref().ok_or("java.lang.NullPointerException")?;
        let font_height = font.borrow().get_line_height();
        let box_height = (f64::from(font_height) * 1.5).ceil() as i32;
        let sr = &mut s.state.sprite_renderer.borrow_mut();
        sr.renderi(
            None,
            width / 2 - box_width / 2,
            height / 6 - box_height / 2,
            box_width,
            box_height,
            0.0,
            0.0,
            0.0,
            0.75,
        );
        // DrawStringCentre without a font: TextManager.font
        let f = font.borrow();
        let x = f64::from(width / 2) - f64::from(f.get_width(&text) / 2);
        let y = height / 6 - font_height / 2;
        f.draw_string(sr, x as f32, y as f32, &text, 1.0, 1.0, 1.0, 1.0);
        Ok(())
    })?
    .map_err(box_fail)
}

/// Runs `f` with TextManager.instance (the startup's, which the Lua state's TextManager object holds).
pub fn with_tm<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&crate::zombie::ui::text_manager::TextManager) -> T,
) -> Result<T, Fail> {
    let o = super::exposed_methods::singleton(s, class_named("zombie.ui.TextManager"));
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    let tm = u
        .as_any()
        .downcast_ref::<super::exposed_client::TextManagerObject>()
        .ok_or_else(npe)?;
    let r = f(&tm.0.borrow());
    Ok(r)
}

/// A UITextBox2 step's failure: a Java exception the original throws, or a path not ported.
pub(super) fn box_fail(m: String) -> Fail {
    if m == "java.lang.NullPointerException" {
        npe()
    } else if let Some(msg) = m.strip_prefix("java.lang.ArithmeticException: ") {
        Fail::Java(Throwable::Java {
            class: "java.lang.ArithmeticException",
            message: Some(msg.to_string()),
        })
    } else {
        Fail::Lua(Throwable::runtime(m))
    }
}

/// Runs `f` on a UITextBox2 receiver's element and own fields.
fn with_box<T>(
    cf: &FrameRef,
    f: impl FnOnce(&mut UIElement, &mut UITextBox2) -> T,
) -> Result<T, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => {
            let b = u
                .as_any()
                .downcast_ref::<UITextBox2Object>()
                .ok_or_else(npe)?;
            let r = f(&mut b.element.0.borrow_mut(), &mut b.boxed.borrow_mut());
            Ok(r)
        }
        o => Err(type_error("zombie.ui.UITextBox2", &o)),
    }
}

/// zombie.ui.UITextBox2.update on an element (from SetText, clearInput or a UI frame): the box's update, then
/// onScrollPosChanged when its setYScroll changed the scroll.
pub fn text_box_update(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    text: Option<Option<String>>,
) -> Result<(), Fail> {
    let b = u
        .as_any()
        .downcast_ref::<UITextBox2Object>()
        .ok_or_else(npe)?;
    let changed = with_tm(s, |tm| {
        let mut e = b.element.0.borrow_mut();
        let mut x = b.boxed.borrow_mut();
        match &text {
            Some(t) => x.set_text(&mut e, tm, t.as_deref()),
            None => x.update(&mut e, tm),
        }
    })?
    .map_err(box_fail)?;
    let mut seconds = 0.0;
    super::exposed_game_time::with_game_time(s, |g| {
        seconds = g.get_realworld_seconds_since_last_update();
    });
    b.boxed.borrow_mut().update_blink(seconds);
    if changed {
        invoke_on_scroll_pos_changed(thread, u)?;
    }
    Ok(())
}

/// UITextBox2's own methods (zombie::ui::ui_text_box2); the UIElement ones are below.
fn text_box_method(name: &str) -> Option<Imp> {
    macro_rules! set_bool {
        ($field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 1)?;
                let v = boolean_arg(cf, 1)?;
                with_box(cf, |_, b| b.$field = v)?;
                Ok(0)
            }
        };
    }
    macro_rules! get_bool {
        ($field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_box(cf, |_, b| b.$field)?;
                ret_bool(cf, v)
            }
        };
    }
    macro_rules! set_int {
        ($field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 1)?;
                let v = int_arg(cf, 1)?;
                with_box(cf, |_, b| b.$field = v)?;
                Ok(0)
            }
        };
    }
    macro_rules! get_int {
        ($field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_box(cf, |_, b| b.$field)?;
                ret_int(cf, v)
            }
        };
    }
    Some(match name {
        "SetText" => |s, thread, cf, n| {
            want_args(n, true, 1)?;
            let t = string_arg(cf, 1)?;
            text_box_update(s, thread, &me(cf)?, Some(t))?;
            Ok(0)
        },
        "getText" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_box(cf, |_, b| b.text.clone())?;
            ret_str(cf, Some(&v))
        },
        "getInternalText" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_box(cf, |_, b| b.internal_text.clone())?;
            ret_str(cf, Some(&v))
        },
        "setEditable" => set_bool!(is_editable),
        "isEditable" => get_bool!(is_editable),
        "setSelectable" => set_bool!(is_selectable),
        "isSelectable" => get_bool!(is_selectable),
        "setMultipleLine" => set_bool!(multiple_line),
        "isMultipleLine" => get_bool!(multiple_line),
        "setForceUpperCase" => set_bool!(force_upper_case),
        "getForceUpperCase" => get_bool!(force_upper_case),
        "setOnlyNumbers" => set_bool!(only_numbers),
        "isOnlyNumbers" => get_bool!(only_numbers),
        "setOnlyText" => set_bool!(only_text),
        "isOnlyText" => get_bool!(only_text),
        "setWrapLines" => set_bool!(wrap_lines),
        "setCentreVertically" => set_bool!(center_vertically),
        "isFocused" => get_bool!(doing_text_entry),
        "isMasked" => get_bool!(mask),
        "hasClearButton" => get_bool!(clear_button),
        "getHasFrame" => get_bool!(has_frame),
        "setMaxTextLength" => set_int!(max_text_length),
        "getMaxTextLength" => get_int!(max_text_length),
        "setMaxLines" => set_int!(max_lines),
        "getMaxLines" => get_int!(max_lines),
        "setCursorLine" => set_int!(cursor_line),
        "getCursorLine" => get_int!(cursor_line),
        "getCursorPos" => get_int!(text_entry_cursor_pos),
        "setMasked" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_box(cf, |_, b| b.set_masked(v))?;
            Ok(0)
        },
        "setClearButton" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            with_box(cf, |_, b| b.set_clear_button(v))?;
            Ok(0)
        },
        "setCursorPos" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_box(cf, |_, b| b.set_cursor_pos(v))?;
            Ok(0)
        },
        "selectAll" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_box(cf, |_, b| b.select_all())?;
            Ok(0)
        },
        "ignoreFirstInput" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_box(cf, |_, b| b.ignore_first = true)?;
            Ok(0)
        },
        // setPlaceholderText: StringUtils.discardNullOrWhitespace
        "setPlaceholderText" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v =
                crate::zombie::util::string_utils::discard_null_or_whitespace(string_arg(cf, 1)?);
            with_box(cf, |_, b| b.placeholder_text = v)?;
            Ok(0)
        },
        "getPlaceholderText" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_box(cf, |_, b| b.placeholder_text.clone())?;
            ret_str(cf, v.as_deref())
        },
        "setPlaceholderTextRGBA" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let c = [
                float_arg(cf, 1)?,
                float_arg(cf, 2)?,
                float_arg(cf, 3)?,
                float_arg(cf, 4)?,
            ];
            with_box(cf, |_, b| b.placeholder_text_color = c)?;
            Ok(0)
        },
        // setTextColor(ColorInfo): the box keeps the object itself, which no script changes afterwards
        "setTextColor" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let c = super::exposed_boot::color_info_arg(cf, 1)?.ok_or_else(npe)?;
            let c = c
                .as_any()
                .downcast_ref::<crate::zombie::core::textures::color_info::ColorInfo>()
                .ok_or_else(npe)?;
            let c = [c.r.get(), c.g.get(), c.b.get(), c.a.get()];
            with_box(cf, |_, b| b.text_color = c)?;
            Ok(0)
        },
        "setTextRGBA" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let c = [
                float_arg(cf, 1)?,
                float_arg(cf, 2)?,
                float_arg(cf, 3)?,
                float_arg(cf, 4)?,
            ];
            with_box(cf, |_, b| b.text_color = c)?;
            Ok(0)
        },
        // setFont: Objects.requireNonNull, then the clear button's size from the font's height
        "setFont" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let font = super::exposed_game::font_arg(cf, 1)?.ok_or_else(npe)?;
            let h = with_tm(s, |tm| tm.get_font_height(Some(font)))?.map_err(box_fail)?;
            with_box(cf, |_, b| {
                b.font = Some(font);
                b.clear_button_size = h.wrapping_sub(4);
            })?;
            Ok(0)
        },
        // setHasFrame: the same value changes nothing; a frame (UINineGrid) is not ported
        "setHasFrame" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = boolean_arg(cf, 1)?;
            if with_box(cf, |_, b| b.has_frame)? != v {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: UITextBox2.setHasFrame (UINineGrid)",
                )));
            }
            Ok(0)
        },
        // getFrameAlpha / setFrameAlpha: `frame` is null without a frame (NullPointerException)
        "getFrameAlpha" | "setFrameAlpha" => |_, _, cf, _| {
            if with_box(cf, |_, b| b.has_frame)? {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: UITextBox2 frame alpha (UINineGrid)",
                )));
            }
            Err(npe())
        },
        "focus" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            super::text_entry::focus(s, &me(cf)?)?;
            Ok(0)
        },
        "unfocus" => |s, thread, cf, n| {
            want_args(n, true, 0)?;
            super::text_entry::unfocus(s, thread, &me(cf)?)?;
            Ok(0)
        },
        "clearInput" => |s, thread, cf, n| {
            want_args(n, true, 0)?;
            super::text_entry::clear_input(s, thread, &me(cf)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// Runs `f` on a UI3DModel receiver's animation.
fn with_avatar<T>(
    cf: &FrameRef,
    f: impl FnOnce(&mut super::animals::avatar::AvatarModel) -> T,
) -> Result<T, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<UI3DModelObject>() => {
            let model = u.as_any().downcast_ref::<UI3DModelObject>();
            Ok(f(&mut model.ok_or_else(npe)?.avatar.borrow_mut()))
        }
        Object::Nil => Err(npe()),
        o => Err(type_error("zombie.ui.UI3DModel", &o)),
    }
}

/// Runs `f` on a UI3DModel receiver's own fields.
fn with_model<T>(cf: &FrameRef, f: impl FnOnce(&mut UI3DModel) -> T) -> Result<T, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => {
            let m = u
                .as_any()
                .downcast_ref::<UI3DModelObject>()
                .ok_or_else(npe)?;
            let r = f(&mut m.model.borrow_mut());
            Ok(r)
        }
        o => Err(type_error("zombie.ui.UI3DModel", &o)),
    }
}

/// zombie.ui.UIElement.setStencilRect: the rectangle drawn into the stencil buffer only (colour writes off), at
/// the next stencil level.
fn set_stencil_rect(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    [x, y, w, h]: [f64; 4],
) -> Result<(), Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let x = x + ue::get_absolute_x(e);
    let y = y + ue::get_absolute_y(e);
    let mut um = ui_manager(s).borrow_mut();
    let mut sr = s.state.sprite_renderer.borrow_mut();
    sr.indie_gl_stencil_mask(255);
    sr.indie_stencil_test(true);
    sr.indie_alpha_test(true);
    sr.indie_gl_stencil_func(514, um.stencil_level, 255);
    um.stencil_level += 1;
    sr.indie_gl_stencil_op(7680, 7680, 7682);
    sr.indie_gl_color_mask(false, false, false, false);
    sr.renderi(
        None, x as i32, y as i32, w as i32, h as i32, 1.0, 0.0, 0.0, 1.0,
    );
    sr.indie_gl_color_mask(true, true, true, true);
    sr.indie_gl_stencil_op(7680, 7680, 7680);
    sr.indie_gl_stencil_func(514, um.stencil_level, 255);
    Ok(())
}

/// zombie.ui.UIElement.clearStencilRect: one level down; at level 0 the stencil and alpha tests off and the
/// stencil buffer cleared.
fn clear_stencil_rect(s: &Rc<JavaStatics>) {
    let mut um = ui_manager(s).borrow_mut();
    let mut sr = s.state.sprite_renderer.borrow_mut();
    if um.stencil_level > 0 {
        um.stencil_level -= 1;
    }
    if um.stencil_level > 0 {
        sr.indie_gl_stencil_func(514, um.stencil_level, 255);
    } else {
        sr.indie_gl_alpha_func(519, 0.0);
        sr.indie_stencil_test(false);
        sr.indie_alpha_test(false);
        sr.indie_gl_stencil_func(519, 255, 255);
        sr.indie_gl_stencil_op(7680, 7680, 7680);
        sr.indie_gl_clear(1280);
    }
}

/// zombie.ui.UIElement.repaintStencilRect: with a stencil set, the rectangle rewritten at the current level.
fn repaint_stencil_rect(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    [x, y, w, h]: [f64; 4],
) -> Result<(), Fail> {
    let um = ui_manager(s).borrow();
    if um.stencil_level > 0 {
        let e = ui_element(u).ok_or_else(npe)?;
        let x = x + ue::get_absolute_x(e);
        let y = y + ue::get_absolute_y(e);
        let mut sr = s.state.sprite_renderer.borrow_mut();
        sr.indie_gl_stencil_func(519, um.stencil_level, 255);
        sr.indie_gl_stencil_op(7680, 7680, 7681);
        sr.indie_gl_color_mask(false, false, false, false);
        sr.renderi(
            None, x as i32, y as i32, w as i32, h as i32, 1.0, 0.0, 0.0, 1.0,
        );
        sr.indie_gl_color_mask(true, true, true, true);
        sr.indie_gl_stencil_op(7680, 7680, 7680);
        sr.indie_gl_stencil_func(514, um.stencil_level, 255);
    }
    Ok(())
}
