//! pz-dump mapsymbols (pairs with MapSymbolsProbe.java): the world map's text and texture symbols: text layouts, the
//! layout pass with its collisions, display scales and sizes, hit tests at several zooms, with and without Isometric
//! and MiniMapSymbols, and the save bytes.

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java_nio::ByteBufferWriter;
use zomboid_engine::zombie::core::core::get_option_font_size_real;
use zomboid_engine::zombie::ui::text_manager::TextManager;
use zomboid_engine::zombie::world_map::styles::WorldMapStyle;
use zomboid_engine::zombie::world_map::symbols::symbols_layout_data::SymbolsLayoutData;
use zomboid_engine::zombie::world_map::symbols::world_map_base_symbol::{
    is_visible, ui_display_scale, SymbolContext,
};
use zomboid_engine::zombie::world_map::symbols::world_map_symbols::{
    NewSymbol, SymbolTexture, WorldMapSymbol, WorldMapSymbols,
};
use zomboid_engine::zombie::world_map::ui_world_map::{UIWorldMap, UiRect};
use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;

const NOW_MS: i64 = 1_800_000_000_000;

const TEXTS: [&str; 10] = [
    "",
    "a",
    "Muldraugh",
    "two words",
    "line one\nline two is longer",
    "\n\nx",
    "trailing\n",
    "[img=media/ui/x.png] bold <b>text</b>",
    "  spaced  out  ",
    "Ação à côté",
];

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("mapsymbols") if a.len() == 4 => mapsymbols(Path::new(&a[2])),
        _ => return None,
    })
}

fn mapsymbols(root: &Path) -> Result<String, String> {
    let fs = ZomboidFileSystem::init(root)?;
    let mut tm = TextManager::new();
    tm.init(&fs, "EN", false, get_option_font_size_real(1, 720))?;
    let style = WorldMapStyle::default();
    let translate = |key: &str| key.to_string();
    let texture = |_: &str| SymbolTexture {
        texture: None,
        width: 18.0,
        height: 18.0,
    };
    let cx = SymbolContext {
        tm: &tm,
        style: &style,
        translate: &translate,
        illiterate: false,
        symbol_texture: &texture,
    };

    let (_, mut ui) = UIWorldMap::new(None);
    let rect = UiRect {
        abs_x: 0.0,
        abs_y: 0.0,
        width: 1000.0,
        height: 700.0,
    };
    ui.renderer.set_boolean("InfiniteZoom", true);
    ui.api_set_bounds_in_squares(0, 0, 19800, 16200, rect);
    ui.api_reset_view();
    let b = ui.bounds;
    ui.renderer.update_view(&b, 16.0, NOW_MS);

    let mut symbols = WorldMapSymbols::default();
    for (i, text) in TEXTS.iter().enumerate() {
        let layer = if i % 2 == 0 { "text-note" } else { "nowhere" };
        symbols.add_text(
            text,
            false,
            Some(layer),
            NewSymbol::at(
                10000.0 + i as f32 * 40.0,
                9000.0 + (i % 3) as f32 * 15.0,
                [0.5, 0.25, 1.0, 1.0],
            ),
        );
    }
    let none = || SymbolTexture {
        texture: None,
        width: 18.0,
        height: 18.0,
    };
    symbols.add_texture("nothing", NewSymbol::at(10005.0, 9003.0, [1.0; 4]), none());
    symbols.add_texture(
        "nothing",
        NewSymbol::at(10900.0, 9500.0, [0.0, 0.0, 0.0, 1.0]),
        none(),
    );
    let s = &mut symbols.symbols;
    s[2].base_mut().set_rotation(37.5);
    s[2].base_mut().set_anchor(0.5, 0.5);
    s[4].base_mut().match_perspective = true;
    s[4].base_mut().set_rotation(-20.0);
    s[7].base_mut().apply_zoom = false;
    s[7].base_mut().scale = 1.5;

    let mut data = SymbolsLayoutData::default();
    let mut out = String::new();
    for iso in 0..2 {
        for mini in 0..2 {
            for zoom in [12.0f32, 14.0, 15.5, 17.0, 18.5] {
                ui.renderer.set_boolean("Isometric", iso == 1);
                ui.renderer.set_boolean("MiniMapSymbols", mini == 1);
                ui.api_center_on(10200.0, 9100.0);
                ui.api_set_zoom(zoom);
                // the slerp to the isometric view is over, as in the probe
                ui.renderer.view.is_isometric = iso == 1;
                ui.renderer.update_view(&b, 16.0, NOW_MS);
                data.check_layout(&ui, &mut symbols, &cx);
                let _ = writeln!(
                    out,
                    "VIEW {iso} {mini} {} ws={}",
                    f(zoom),
                    f(data.world_scale)
                );
                for (i, symbol) in symbols.symbols.iter_mut().enumerate() {
                    let layout = data.get_layout(symbol.id()).clone();
                    let scale = ui_display_scale(symbol, data.scale_args(), &cx);
                    let [w, h] = data.size_scaled(symbol, &cx);
                    let _ = write!(
                        out,
                        "S {i} {} {} {} scale={} w={} h={} visible={}",
                        f(layout.x),
                        f(layout.y),
                        layout.collided,
                        f(scale),
                        f(w),
                        f(h),
                        is_visible(symbol, &ui, data.mini_map_symbols)
                    );
                    if matches!(symbol, WorldMapSymbol::Text { .. }) {
                        let text = &data.get_layout(symbol.id()).text_layout;
                        let _ = write!(
                            out,
                            " lines={} max={}",
                            text.num_lines(),
                            text.max_line_length
                        );
                    }
                    out.push('\n');
                }
                out.push_str("HIT");
                for y in (200..=500).step_by(20) {
                    for x in (250..=750).step_by(25) {
                        let hit = data.hit_test(&ui, &mut symbols, x as f32, y as f32, &cx);
                        let _ = write!(out, " {hit}");
                    }
                }
                out.push('\n');
            }
        }
    }
    let mut w = ByteBufferWriter::new();
    symbols.save(&mut w);
    out.push_str("SAVE ");
    for byte in &w.bytes()[..w.position()] {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    Ok(out)
}
