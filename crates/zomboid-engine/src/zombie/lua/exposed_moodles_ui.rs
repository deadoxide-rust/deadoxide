//! zombie.ui.MoodlesUI in the UI list of the player's game: made by UIManager.init, updated, drawn and moved over like
//! every element, and its Lua methods (MoodlesUI.getInstance, MoodlesUI.wiggle, UIManager.getMoodleUI).
use std::rc::Rc;

use super::exposed_methods::{core, core_size, npe, ret, want_args};
use super::exposed_ui::{ui_manager, with_tm};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::core::core::get_option_font_size_real;
use crate::zombie::core::core_options::Opt;
use crate::zombie::scripting::objects::moodle_type::{MoodleType, ALL_MOODLE_TYPES};
use crate::zombie::ui::moodles_ui::{
    texture_size_for_option, MoodleTextureSet, MoodlesFrame, MoodlesUi, MoodlesUiObject,
};

const CLASS: &str = "zombie.ui.MoodlesUI";

/// Core.getOption* of an integer option
pub(super) fn option_int(s: &Rc<JavaStatics>, field: &str) -> i32 {
    match core(s).options.borrow().get(field) {
        Opt::Int(x) => x.value,
        _ => 0,
    }
}

/// zombie.ui.MoodlesUI.getTextureSizeForOption with `option` as `optionMoodleSize`
pub fn texture_size_with(s: &Rc<JavaStatics>, option: i32) -> i32 {
    let font = get_option_font_size_real(option_int(s, "optionFontSize"), core_size(s).1);
    texture_size_for_option(option, font)
}

/// zombie.ui.MoodlesUI.getTextureSizeForOption
fn texture_size(s: &Rc<JavaStatics>) -> i32 {
    texture_size_with(s, option_int(s, "optionMoodleSize"))
}

/// `new MoodlesUI()` for the one player, with UIManager.resize's place, and the character that
/// IsoCamera.SetCharacterToFollow gives it.
pub(super) fn make(s: &Rc<JavaStatics>) -> Rc<MoodlesUiObject> {
    let (w, h) = core_size(s);
    let mut ui = MoodlesUi::new(w, h, texture_size(s));
    ui.resize(w, true);
    // setCharacter: setMoodlesStateChanged(true)
    ui.refresh = true;
    Rc::new(MoodlesUiObject::new(ui))
}

fn moodles_ui(u: &Rc<dyn Userdata>) -> Result<&MoodlesUiObject, Fail> {
    u.as_any().downcast_ref::<MoodlesUiObject>().ok_or_else(npe)
}

/// The player's levels in registry order; what changed since the last look sets Moodles' `moodlesStateChanged`
/// (Moodle.Update returns true when a level changes) and shakes the moodles that MoodlesUI.wiggle was called for.
fn levels(s: &Rc<JavaStatics>, ui: &mut MoodlesUi) -> Vec<i32> {
    let players = s.state.iso_players.borrow();
    let moodles = match &players[0] {
        Some(Object::Userdata(u)) => u
            .as_any()
            .downcast_ref::<super::exposed_player::IsoPlayerObject>()
            .map(|p| p.moodles.borrow()),
        _ => None,
    };
    let Some(Some(m)) = moodles.as_deref() else {
        return vec![0; ALL_MOODLE_TYPES.len()];
    };
    let levels: Vec<i32> = m.moodles.iter().map(|m| m.level).collect();
    if levels != ui.seen_levels {
        ui.seen_levels.clone_from(&levels);
        ui.refresh = true;
    }
    for t in ALL_MOODLE_TYPES {
        let n = m.wiggles[t as usize].get();
        if std::mem::replace(&mut ui.seen_wiggles[t as usize], n) != n {
            ui.wiggle(t);
        }
    }
    levels
}

/// zombie.ui.MoodlesUI.update
pub(super) fn update(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    do_tick: bool,
) -> Result<(), Fail> {
    super::ui_input::update_element(s, thread, u, do_tick)?;
    let lock_fps = s.state.performance_settings.borrow().lock_fps;
    moodles_ui(u)?.with(|ui| {
        let levels = levels(s, ui);
        let refresh = std::mem::take(&mut ui.refresh);
        ui.update(&levels, refresh, lock_fps);
    });
    Ok(())
}

/// The textures of one size, each with its size
pub fn load_set(s: &Rc<JavaStatics>, size: i32) -> Option<MoodleTextureSet> {
    let client = s.state.client.borrow().clone()?;
    let mut textures = client.textures.borrow_mut();
    let root = textures.root().to_path_buf();
    MoodleTextureSet::new(size, &mut |name| {
        let t = textures.get_shared_texture(&client.fs, Some(name))?;
        let (w, h) = {
            let mut tb = t.borrow_mut();
            (
                tb.get_width(&root, &mut textures.png_size),
                tb.get_height(&root, &mut textures.png_size),
            )
        };
        Some((t, w, h))
    })
}

/// zombie.ui.MoodlesUI.render
pub(super) fn render(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let o = moodles_ui(u)?;
    let size = texture_size(s);
    if o.set.borrow().as_ref().is_none_or(|t| t.size != size) {
        let set = load_set(s, size);
        *o.set.borrow_mut() = set;
    }
    let set = o.set.borrow();
    if let Some(set) = &*set {
        let c = core(s);
        let rgba = |c: &crate::zombie::core::textures::color_info::ColorInfo| {
            [c.r.get(), c.g.get(), c.b.get(), c.a.get()]
        };
        let lock_fps = s.state.performance_settings.borrow().lock_fps;
        let millis = ui_manager(s).borrow().ui_render_interval_ms as f64;
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let drawn = o.with(|ui| {
            let levels = levels(s, ui);
            let mut text = |key: &str| {
                client
                    .translator
                    .borrow_mut()
                    .get_text(key, &[])
                    .unwrap_or_default()
            };
            with_tm(s, |tm| {
                ui.render(
                    &mut MoodlesFrame {
                        levels: &levels,
                        text: &mut text,
                        millis,
                        lock_fps,
                        // read only while a moodle blinks, which only the tutorial asks for (setBlinkingMoodle, not
                        // ported)
                        ui_render_fps: lock_fps,
                        good: rgba(&c.good_highlited_color),
                        bad: rgba(&c.bad_highlited_color),
                        blinking: None,
                    },
                    set,
                    tm,
                    &mut s.state.sprite_renderer.borrow_mut(),
                )
            })
        })?;
        drawn.map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
    }
    super::exposed_ui::render_element(s, thread, u)
}

/// zombie.ui.MoodlesUI.onMouseMove
pub(super) fn on_mouse_move(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<bool, Fail> {
    let o = moodles_ui(u)?;
    if !o.element.0.borrow().visible {
        return Ok(false);
    }
    super::ui_input::on_mouse_move_element(s, thread, u, dx, dy)?;
    let my = s.state.mouse.borrow().y;
    Ok(o.with(|ui| ui.on_mouse_move(my)))
}

/// zombie.ui.MoodlesUI.onMouseMoveOutside
pub(super) fn on_mouse_move_outside(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<(), Fail> {
    super::ui_input::on_mouse_move_outside_element(s, thread, u, dx, dy)?;
    moodles_ui(u)?.with(MoodlesUi::on_mouse_move_outside);
    Ok(())
}

/// zombie.ui.MoodlesUI's Lua methods
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // MoodlesUI.getInstance: the last one made
        (CLASS, "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let m = ui_manager(s).borrow().moodle_ui.clone();
            ret(cf, m.map_or(Object::Nil, |m| Object::Userdata(m)))
        },
        // MoodlesUI.wiggle(IsoGameCharacter, MoodleType)
        (CLASS, "wiggle") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let id = super::exposed_inventory_item::registry_arg(
                cf,
                1,
                "zombie.scripting.objects.MoodleType",
            )?;
            let of: MoodleType = ALL_MOODLE_TYPES
                .into_iter()
                .find(|t| format!("{t:?}") == id)
                .ok_or_else(npe)?;
            // `owner instanceof IsoPlayer && isLocalPlayer()`: the one player
            let is_player = matches!(cf.get(0), Object::Userdata(u)
                if u.as_any().is::<super::exposed_player::IsoPlayerObject>());
            let m = ui_manager(s).borrow().moodle_ui.clone();
            if let (true, Some(m)) = (is_player, m) {
                m.with(|ui| ui.wiggle(of));
            }
            Ok(0)
        },
        _ => return None,
    })
}
