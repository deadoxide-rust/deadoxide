//! pz-dump worldmapview (pairs with WorldMapViewProbe.java): the spawn selection screen's map view over Muldraugh's
//! spawnSelectImagePyramid.zip: the pyramid's info, its valid tiles and levels, then for several map sizes the view
//! after resetView, region zooms, zoomAt animations, centerOn outside the map and a finished transitionTo, each with
//! UI <-> world conversions and the pyramid tiles the Drawer rasterises.

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::world_map::ui_world_map::{UIWorldMap, UiRect};
use zomboid_engine::zombie::world_map::world_map_images::WorldMapImagesCache;
use zomboid_engine::zombie::world_map::world_map_renderer::Drawer;

/// System.currentTimeMillis() for the steps (the probe's wall clock: only `transitionTo`'s start reads it, and the
/// probe sets that start to 0).
const NOW_MS: i64 = 1_800_000_000_000;

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}

fn d(v: f64) -> String {
    format!("{:x}", v.to_bits())
}

fn view(out: &mut String, step: &str, ui: &UIWorldMap, cache: &WorldMapImagesCache, zip: &str) {
    let r = &ui.renderer;
    let v = &r.view;
    let _ = writeln!(
        out,
        "VIEW {step} zoom={} zoomF={} disp={} cx={} cy={} base={} max={} ws={} api={},{},{},{}",
        v.zoom,
        f(v.zoom_f),
        f(v.display_zoom_f),
        f(v.center_world_x),
        f(v.center_world_y),
        f(r.get_base_zoom(&ui.bounds)),
        f(r.get_max_zoom()),
        f(r.get_world_scale(v.display_zoom_f)),
        f(ui.api_get_zoom_f()),
        f(ui.api_get_world_scale()),
        f(v.center_world_x),
        f(v.center_world_y)
    );
    let (w, h) = (v.width as f32, v.height as f32);
    let pts = [
        [0.0, 0.0],
        [w, 0.0],
        [w, h],
        [0.0, h],
        [w / 2.0, h / 2.0],
        [17.5, 301.25],
    ];
    let mut sb = format!("UI2W {step}");
    for p in pts {
        let _ = write!(
            sb,
            " {},{}",
            f(ui.api_ui_to_world_x(p[0], p[1])),
            f(ui.api_ui_to_world_y(p[0], p[1]))
        );
    }
    let _ = writeln!(out, "{sb}");
    let wpts = [
        [0.0, 0.0],
        [11181.0, 9725.0],
        [8446.0, 11556.0],
        [19800.0, 16085.0],
        [v.center_world_x + 33.3, v.center_world_y - 7.7],
    ];
    let mut sb = format!("W2UI {step}");
    for p in wpts {
        let _ = write!(
            sb,
            " {},{}",
            f(ui.api_world_to_ui_x(p[0], p[1])),
            f(ui.api_world_to_ui_y(p[0], p[1]))
        );
    }
    let _ = writeln!(out, "{sb}");
    let Some(images) = cache.get(zip) else {
        return;
    };
    let mut drawer = Drawer::default();
    drawer.init(r, &ui.bounds, [0.0; 4]);
    let adj = drawer.get_zoom_adjusted_for_pyramid_scale(v.display_zoom_f, images);
    let ptz = images.get_zoom(adj as f32);
    drawer.calc_visible_pyramid_tiles(r, &ui.bounds, images, ptz);
    let b = drawer.rasterize_tile_bounds;
    let _ = writeln!(
        out,
        "PTZ {step} adj={} ptz={ptz} mpt={} n={} bounds={},{},{},{} min={},{} max={},{}",
        f(adj as f32),
        d(images.get_pyramid().calculate_meters_per_tile(ptz)),
        drawer.rasterize_pyramid_xy.len() / 2,
        b[0],
        b[1],
        b[2],
        b[3],
        f(drawer.rasterize_min_tile_x),
        f(drawer.rasterize_min_tile_y),
        f(drawer.rasterize_max_tile_x),
        f(drawer.rasterize_max_tile_y)
    );
    let mut sb = format!("TILES {step}");
    let xy = &drawer.rasterize_pyramid_xy;
    let mut i = 0;
    while i + 1 < xy.len() {
        let (x, y) = (xy[i], xy[i + 1]);
        let valid = images.get_pyramid().is_valid_tile(x, y, ptz);
        let _ = write!(sb, " {x},{y}{}", if valid { "" } else { "!" });
        i += 2;
    }
    let _ = writeln!(out, "{sb}");
}

/// `pz-dump worldmapview <root>`
pub fn worldmapview(root: &Path) -> Result<String, String> {
    let zip_path = root.join("media/maps/Muldraugh, KY/spawnSelectImagePyramid.zip");
    let zip = zip_path.to_string_lossy().into_owned();
    let exists = zip_path.is_file();
    let mut cache = WorldMapImagesCache::default();
    let mut out = String::new();
    {
        let images = cache
            .get_or_create_with_file_name(&zip, exists)
            .ok_or_else(|| format!("no {zip}"))?;
        let p = images.get_pyramid();
        let _ = writeln!(
            out,
            "PYR bounds={},{},{},{} z={}..{} res={} clamp={},{} filter={},{} sq={},{}",
            p.get_min_x(),
            p.get_min_y(),
            p.get_max_x(),
            p.get_max_y(),
            p.get_min_z(),
            p.get_max_z(),
            f(p.get_resolution()),
            p.get_clamp_s(),
            p.get_clamp_t(),
            p.get_min_filter(),
            p.get_mag_filter(),
            images.get_width_in_squares(),
            images.get_height_in_squares()
        );
        for z in -1..=6 {
            let mut sb = format!("Z {z} mpt={} valid", d(p.calculate_meters_per_tile(z)));
            for y in (-1..=34).step_by(5) {
                for x in (-1..=41).step_by(6) {
                    sb.push(if p.is_valid_tile(x, y, z) { '1' } else { '0' });
                }
            }
            let _ = writeln!(out, "{sb}");
        }
        let mut zf = 9.0f32;
        while zf <= 19.0 {
            let _ = writeln!(out, "GZ {} {}", f(zf), images.get_zoom(zf));
            zf += 0.25;
        }
    }
    let sizes = [
        [1265, 855],
        [1000, 700],
        [640, 900],
        [2120, 1180],
        [300, 200],
    ];
    let regions: [[f32; 3]; 3] = [
        [11181.0, 9725.0, 13.5],
        [8446.0, 11556.0, 14.5],
        [0.0, 0.0, 0.0],
    ];
    for size in sizes {
        let (_, mut ui) = UIWorldMap::new(None);
        let rect = UiRect {
            abs_x: 37.0,
            abs_y: 112.0,
            width: f64::from(size[0]),
            height: f64::from(size[1]),
        };
        ui.renderer.set_boolean("ClampBaseZoomToPoint5", false);
        ui.renderer.set_boolean("DebugInfo", false);
        ui.renderer.set_boolean("ImagePyramid", true);
        ui.renderer.set_boolean("InfiniteZoom", true);
        ui.renderer.set_boolean("Isometric", false);
        let s = format!("{}x{}", size[0], size[1]);
        ui.api_add_image_pyramid(&zip, &mut cache, exists, rect);
        let _ = writeln!(
            out,
            "ADDED {s} map={} images={}",
            ui.renderer.view.has_map,
            ui.images.len()
        );
        let (w, h) = match ui
            .get_world_map_images_by_file_name(&zip)
            .and_then(|p| cache.get(p))
        {
            Some(i) => (i.get_width_in_squares(), i.get_height_in_squares()),
            None => (-1, -1),
        };
        ui.api_set_bounds_in_squares(0, 0, w, h, rect);
        ui.api_reset_view();
        let b = ui.bounds;
        ui.renderer.update_view(&b, 16.0, NOW_MS);
        view(&mut out, &format!("{s}:reset"), &ui, &cache, &zip);
        for reg in regions {
            if reg[2] != 0.0 {
                ui.api_center_on(reg[0], reg[1]);
                ui.api_set_zoom(reg[2]);
            } else {
                ui.api_reset_view();
            }
            ui.renderer.update_view(&b, 16.0, NOW_MS);
            view(
                &mut out,
                &format!("{s}:region{}", reg[0] as i32),
                &ui,
                &cache,
                &zip,
            );
        }
        ui.api_zoom_at(size[0] as f32 * 0.3, size[1] as f32 * 0.6, -1.0);
        for i in 0..6i64 {
            ui.renderer.update_view(&b, (16 + 7 * i) as f64, NOW_MS);
            view(&mut out, &format!("{s}:zoomin{i}"), &ui, &cache, &zip);
        }
        ui.api_zoom_at(size[0] as f32 * 0.8, size[1] as f32 * 0.1, 3.0);
        for i in 0..80 {
            ui.renderer.update_view(&b, 33.0, NOW_MS);
            if i % 10 == 9 {
                view(&mut out, &format!("{s}:zoomout{i}"), &ui, &cache, &zip);
            }
        }
        ui.api_zoom_at(5.0, 5.0, -40.0);
        for _ in 0..20 {
            ui.renderer.update_view(&b, 1000.0, NOW_MS);
        }
        view(&mut out, &format!("{s}:deep"), &ui, &cache, &zip);
        ui.api_center_on(-500.0, 30000.0);
        ui.renderer.update_view(&b, 1000.0, NOW_MS);
        view(&mut out, &format!("{s}:outside"), &ui, &cache, &zip);
        ui.api_transition_to(9000.5, 7000.25, 15.75, NOW_MS);
        ui.renderer.view.transition_to_start_ms = 0;
        ui.renderer.update_view(&b, 1000.0, NOW_MS);
        view(&mut out, &format!("{s}:transition"), &ui, &cache, &zip);
        for isometric in [true, false] {
            ui.renderer.set_boolean("Isometric", isometric);
            ui.renderer.update_view(&b, 1000.0, NOW_MS);
            for age in [0, 40, 90, 150, 175] {
                ui.renderer.view.view_change_time = NOW_MS - age;
                ui.renderer.update_view(&b, 1000.0, NOW_MS);
                let step = format!("{s}:isometric{}:{age}", i32::from(isometric));
                view(&mut out, &step, &ui, &cache, &zip);
            }
            ui.renderer.view.view_change_time = 0;
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("worldmapview") if a.len() >= 3 => worldmapview(Path::new(&a[2])),
        _ => return None,
    })
}
