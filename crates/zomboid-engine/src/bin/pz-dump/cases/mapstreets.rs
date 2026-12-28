//! pz-dump mapstreets (pairs with MapStreetsProbe.java): the streets of Muldraugh's streets.xml, the combined ones
//! after checkForEdits, and for several map views the streets picked over a grid and StreetRenderData.init's glyphs,
//! outline lines and highlight triangles.
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::zombie::core::core::get_option_font_size_real;
use zomboid_engine::zombie::ui::text_manager::TextManager;
use zomboid_engine::zombie::world_map::streets::street_render_data::StreetRenderData;
use zomboid_engine::zombie::world_map::streets::world_map_street::{StreetEnv, StreetRef};
use zomboid_engine::zombie::world_map::streets::world_map_streets::{StreetData, WorldMapStreets};
use zomboid_engine::zombie::world_map::styles::WorldMapStyle;
use zomboid_engine::zombie::world_map::ui_world_map::{UIWorldMap, UiRect};
use zomboid_engine::zombie::world_map::world_map_images::WorldMapImagesCache;
use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}

fn index(streets: &[StreetRef], street: Option<StreetRef>) -> i64 {
    street
        .and_then(|s| streets.iter().position(|o| Rc::ptr_eq(o, &s)))
        .map_or(-1, |i| i as i64)
}

fn records(out: &mut String, name: &str, values: &[f32], size: usize, sorted: bool) {
    let mut rows: Vec<String> = values
        .chunks_exact(size)
        .map(|r| r.iter().map(|&v| format!(" {}", f(v))).collect())
        .collect();
    if sorted {
        rows.sort();
    }
    let _ = writeln!(out, "{name} {}", rows.len());
    for row in rows {
        let _ = writeln!(out, "{row}");
    }
}

/// `pz-dump mapstreets <root>`
pub fn mapstreets(root: &Path) -> Result<String, String> {
    let fs = ZomboidFileSystem::init(root)?;
    let mut tm = TextManager::new();
    tm.init(&fs, "EN", false, get_option_font_size_real(1, 720))?;
    let same = |key: &str| key.to_owned();
    let rel = "media/maps/Muldraugh, KY/streets.xml";
    let abs = root.join(rel).to_string_lossy().into_owned();
    let file =
        WorldMapStreets::get_or_create_data(rel, &abs, &fs, &[]).map_err(|e| format!("{e:?}"))?;
    let mut out = String::new();
    let _ = writeln!(out, "STREETS {}", file.borrow().get_street_count());
    for (i, s) in file.borrow().get_streets().iter().enumerate() {
        let p = s.points.borrow();
        let _ = writeln!(
            out,
            "S {i} {} w={} n={} len={} b={},{},{},{}",
            s.get_untranslated_text(),
            s.get_width(),
            p.num_points(),
            f(p.calculate_length()),
            f(p.get_min_x()),
            f(p.get_min_y()),
            f(p.get_max_x()),
            f(p.get_max_y())
        );
    }

    let zip_path = root.join("media/maps/Muldraugh, KY/spawnSelectImagePyramid.zip");
    let zip = zip_path.to_string_lossy().into_owned();
    let mut cache = WorldMapImagesCache::default();
    let (w, h) = cache
        .get_or_create_with_file_name(&zip, zip_path.is_file())
        .map(|i| (i.get_width_in_squares(), i.get_height_in_squares()))
        .ok_or_else(|| format!("no {zip}"))?;
    let (_, mut ui) = UIWorldMap::new(None);
    let rect = UiRect {
        abs_x: 0.0,
        abs_y: 0.0,
        width: 1280.0,
        height: 800.0,
    };
    ui.renderer.set_boolean("ImagePyramid", true);
    ui.renderer.set_boolean("Isometric", false);
    ui.api_add_image_pyramid(&zip, &mut cache, true, rect);
    ui.api_set_bounds_in_squares(0, 0, w, h, rect);
    ui.api_reset_view();

    let mut data = StreetData::default();
    data.add_data(file, &same);
    let combined = data.combined_streets.clone();
    combined.borrow_mut().check_for_edits(&same);
    let streets: Vec<StreetRef> = combined.borrow().get_streets().to_vec();
    let _ = writeln!(out, "COMBINED {}", streets.len());
    for (i, s) in streets.iter().enumerate() {
        let _ = write!(
            out,
            "C {i} {} n={} splits={} ends={},{} x=",
            s.get_untranslated_text(),
            s.get_num_points(),
            s.split_streets.borrow().len(),
            index(&streets, s.connected_to_start.borrow().upgrade()),
            index(&streets, s.connected_to_end.borrow().upgrade())
        );
        for x in s.intersections.borrow().iter() {
            let _ = write!(
                out,
                "{}:{}:{}:{}:{} ",
                index(&streets, x.street.upgrade()),
                x.segment,
                f(x.world_x),
                f(x.world_y),
                f(x.distance_from_start)
            );
        }
        out.push('\n');
    }

    let style = WorldMapStyle::default();
    let views: [[f32; 5]; 5] = [
        [10600.0, 9800.0, 14.0, 0.0, 0.0],
        [10600.0, 9800.0, 16.0, 0.0, 0.0],
        [8100.0, 11500.0, 17.5, 1.0, 0.0],
        [10600.0, 9800.0, 15.0, 0.0, 1.0],
        [12000.0, 6900.0, 13.5, 1.0, 1.0],
    ];
    for view in views {
        ui.renderer.set_boolean("Isometric", view[3] != 0.0);
        ui.renderer.set_boolean("OutlineStreets", view[4] != 0.0);
        ui.api_center_on(view[0], view[1]);
        ui.api_set_zoom(view[2]);
        let bounds = ui.bounds;
        for _ in 0..4 {
            ui.renderer.update_view(&bounds, 1000.0, 1_800_000_000_000);
            ui.renderer.view.view_change_time = 0; // the slerp to the new view is over, as in the probe
        }
        let _ = writeln!(
            out,
            "VIEW {} {} ws={}",
            view[0] as i32,
            f(view[2]),
            f(ui.api_get_world_scale())
        );
        let mut picked = None;
        let mut sb = String::from("PICK");
        for y in (40..800).step_by(60) {
            for x in (40..1280).step_by(60) {
                let street = combined
                    .borrow_mut()
                    .pick_street(&ui, x as f32, y as f32, 20.0, None);
                let _ = write!(sb, " {}", index(&streets, street.clone()));
                picked = picked.or(street);
            }
        }
        let _ = writeln!(out, "{sb}");
        data.mouse_over_street = picked;
        let env = StreetEnv {
            ui: &ui,
            style: &style,
            text_manager: &tm,
            translate: &same,
        };
        let mut rd = StreetRenderData::default();
        rd.init(&env, &mut data, &[]);
        let _ = writeln!(out, "CHARS {}", rd.characters.len());
        for c in &rd.characters {
            let p = |v: [f64; 2]| format!("{},{}", f(v[0] as f32), f(v[1] as f32));
            let _ = writeln!(
                out,
                "G {} {} {} {} {} t={} a={} o={},{}",
                c.id,
                p(c.left_top),
                p(c.right_top),
                p(c.right_bottom),
                p(c.left_bottom),
                f(c.sdf_threshold),
                f(c.rgba[3]),
                f(c.outline_thickness),
                f(c.outline[3])
            );
        }
        records(&mut out, "LINES", &rd.lines, 9, false);
        records(&mut out, "TRIS", &rd.triangles, 6, true);
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("mapstreets") if a.len() >= 3 => mapstreets(Path::new(&a[2])),
        _ => return None,
    })
}
