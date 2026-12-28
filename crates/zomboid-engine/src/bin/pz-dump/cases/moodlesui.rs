//! pz-dump moodlesui: MoodlesUiProbe on the port (zombie::ui::moodles_ui).
use std::fmt::Write;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::zombie::characters::moodles::moodles::Moodles;
use zomboid_engine::zombie::lua::exposed_methods::core_size;
use zomboid_engine::zombie::lua::exposed_moodles_ui::{load_set, texture_size_with};
use zomboid_engine::zombie::lua::exposed_ui::with_tm;
use zomboid_engine::zombie::lua::exposer::JavaStatics;
use zomboid_engine::zombie::scripting::objects::moodle_type::ALL_MOODLE_TYPES;
use zomboid_engine::zombie::ui::moodles_ui::{MoodlesFrame, MoodlesUi, TEXTURE_SIZES};

use super::overheadtext::draws;
use crate::common::{luaload_after, MenuFrame};

fn state(sb: &mut String, ui: &MoodlesUi) {
    let _ = write!(sb, "STATE {:?} {:?} {:?} {}", ui.x, ui.y, ui.width, ui.visible);
    for d in &ui.state {
        if d.slots_pos == 10000.0 && d.level == 0 {
            continue;
        }
        let _ = write!(
            sb,
            " [{} {} {:x} {:x} {:x}]",
            d.good_bad_neutral,
            d.level,
            d.oscillation_level.to_bits(),
            d.slots_desired_pos.to_bits(),
            d.slots_pos.to_bits()
        );
    }
    sb.push('\n');
}

/// MoodlesUiProbe's output, over the menu's startup
fn dump(s: &Rc<JavaStatics>) -> Result<String, String> {
    let client = s.state.client.borrow().clone().ok_or("no client startup")?;
    let sets = TEXTURE_SIZES
        .iter()
        .map(|size| load_set(s, *size).ok_or("a moodle texture is missing"))
        .collect::<Result<Vec<_>, _>>()?;
    client.textures.borrow_mut().finish_loading();
    let (w, h) = core_size(s);
    let lock_fps = s.state.performance_settings.borrow().lock_fps;
    let mut sb = String::new();
    for size in [1, 2, 4, 7_usize] {
        let mut option = size as i32;
        let mut moodles = Moodles::new();
        let mut ui = MoodlesUi::new(w, h, texture_size_with(s, option));
        ui.resize(w, true);
        let mut changed = true;
        let _ = writeln!(sb, "SIZE {size}");
        for step in 0..60_usize {
            if step % 4 == 0 {
                let t = ALL_MOODLE_TYPES[(step * 7 + size) % 26];
                moodles.moodles[t as usize].level = (step / 4 % 6 % 5) as i32;
                changed = true;
            }
            if step % 9 == 5 {
                ui.wiggle(ALL_MOODLE_TYPES[(step + size) % 26]);
            }
            if step == 25 {
                option = (size % 6 + 1) as i32;
            }
            if step % 10 == 3 {
                let over = ui.on_mouse_move(130 + step as i32 * 9);
                let _ = writeln!(sb, "OVER {over}");
            }
            if step % 10 == 8 {
                ui.on_mouse_move_outside();
            }
            let levels: Vec<i32> = moodles.moodles.iter().map(|m| m.level).collect();
            ui.update(&levels, std::mem::take(&mut changed), lock_fps);
            state(&mut sb, &ui);
            let wanted = texture_size_with(s, option);
            let set = sets.iter().find(|t| t.size == wanted).ok_or("no such size")?;
            let mut sr = s.state.sprite_renderer.borrow_mut();
            let (from_ui, from_main) =
                (sr.populating.state_ui.num_sprites, sr.populating.main.num_sprites);
            with_tm(s, |tm| {
                ui.render(
                    &mut MoodlesFrame {
                        levels: &levels,
                        text: &mut |key| {
                            client.translator.borrow_mut().get_text(key, &[]).unwrap_or_default()
                        },
                        millis: (step % 5 * 13) as f64,
                        lock_fps,
                        ui_render_fps: lock_fps,
                        good: [0.0, 1.0, 0.0, 1.0],
                        bad: [1.0, 0.0, 0.0, 1.0],
                        blinking: None,
                    },
                    set,
                    tm,
                    &mut sr,
                )
            })
            .map_err(|e| format!("{e:?}"))??;
            draws(&mut sb, &sr.populating.state_ui, from_ui);
            draws(&mut sb, &sr.populating.main, from_main);
        }
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("moodlesui") if a.len() >= 4 => {
            use zomboid_engine::zombie::game_window::ClientStartup;
            let root = Path::new(&a[2]);
            match ClientStartup::init(root) {
                Ok(startup) => luaload_after(
                    root,
                    &a[3],
                    &a[4..],
                    true,
                    Some(Rc::new(startup)),
                    Some(MenuFrame::Dump(dump)),
                ),
                Err(e) => Err(format!("startup: {e}")),
            }
        }
        _ => return None,
    })
}
