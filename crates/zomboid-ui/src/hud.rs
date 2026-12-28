//! Project Zomboid-style 2D HUD layout builder producing instanced screen-space quads, glyphs,
//! and real PZ UI texture sprites.
//!
//! Pure CPU layout (no GPU dependency) so it can be unit-tested headlessly and consumed by
//! [`crate::renderer::UiRenderer`].
use crate::assets::UiAssets;
use crate::font::{glyph_uv, measure_text, CELL_H, CELL_W, GLYPH_ADVANCE};
use crate::UiState;
use zomboid_game::{ContainerSnapshot, GameSnapshot, MoodleSnapshot};

/// Screen-space axis-aligned rectangle shared between HUD layout and click hit-testing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl UiRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Returns `true` if `(px, py)` lies inside this rectangle.
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    /// Center `(cx, cy)` of this rectangle (useful for tests & click simulation).
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// Shared layout constants used by both `hud` and `input` (matching `ISEquippedItem.lua`).
pub const LEFT_RAIL_X: f32 = 12.0;
pub const LEFT_RAIL_Y: f32 = 76.0;
pub const LEFT_RAIL_BTN_SIZE: f32 = 38.0;
pub const LEFT_RAIL_GAP: f32 = 6.0;

pub const WATCH_W: f32 = 168.0;
pub const WATCH_H: f32 = 68.0;
pub const WATCH_MARGIN: f32 = 14.0;

pub const PANEL_X: f32 = 68.0;
pub const PANEL_TOP_Y: f32 = 14.0;
pub const INV_PANEL_W: f32 = 316.0;
pub const PANEL_HEADER_H: f32 = 22.0;
pub const INV_ROW_H: f32 = 22.0;
pub const INV_MAX_ROWS: usize = 10;

/// Left-rail Health toggle button rectangle (`ISEquippedItem` Heart).
pub fn health_button_rect() -> UiRect {
    UiRect::new(
        LEFT_RAIL_X,
        LEFT_RAIL_Y,
        LEFT_RAIL_BTN_SIZE,
        LEFT_RAIL_BTN_SIZE,
    )
}

/// Left-rail Inventory toggle button rectangle (`ISEquippedItem` Inventory).
pub fn inventory_button_rect() -> UiRect {
    UiRect::new(
        LEFT_RAIL_X,
        LEFT_RAIL_Y + (LEFT_RAIL_BTN_SIZE + LEFT_RAIL_GAP),
        LEFT_RAIL_BTN_SIZE,
        LEFT_RAIL_BTN_SIZE,
    )
}

/// Left-rail Crafting button rectangle (`ISEquippedItem` Carpentry/Craft).
pub fn craft_button_rect() -> UiRect {
    UiRect::new(
        LEFT_RAIL_X,
        LEFT_RAIL_Y + 2.0 * (LEFT_RAIL_BTN_SIZE + LEFT_RAIL_GAP),
        LEFT_RAIL_BTN_SIZE,
        LEFT_RAIL_BTN_SIZE,
    )
}

/// Left-rail World Map toggle button rectangle (`ISEquippedItem` Map).
pub fn map_button_rect() -> UiRect {
    UiRect::new(
        LEFT_RAIL_X,
        LEFT_RAIL_Y + 6.0 * (LEFT_RAIL_BTN_SIZE + LEFT_RAIL_GAP),
        LEFT_RAIL_BTN_SIZE,
        LEFT_RAIL_BTN_SIZE,
    )
}

/// Top-right digital watch speed control strip rectangle.
pub fn watch_speed_rect(vw: f32) -> UiRect {
    let x = vw - WATCH_W - WATCH_MARGIN;
    let y = WATCH_MARGIN;
    UiRect::new(x + 6.0, y + 45.0, WATCH_W - 12.0, 17.0)
}

/// Clickable rectangle for inventory item row `row` (`0..INV_MAX_ROWS`).
pub fn inventory_item_rect(row: usize) -> UiRect {
    let ry = PANEL_TOP_Y + PANEL_HEADER_H + 6.0 + row as f32 * INV_ROW_H;
    UiRect::new(PANEL_X + 4.0, ry - 1.0, INV_PANEL_W - 8.0, INV_ROW_H)
}

/// X coordinate of the nearby Loot container panel (positioned beside the Inventory panel).
pub fn loot_panel_x() -> f32 {
    PANEL_X + INV_PANEL_W + 10.0
}

/// Clickable rectangle for loot container item row `row` (`0..INV_MAX_ROWS`).
pub fn loot_item_rect(row: usize) -> UiRect {
    let ry = PANEL_TOP_Y + PANEL_HEADER_H + 6.0 + row as f32 * INV_ROW_H;
    UiRect::new(loot_panel_x() + 4.0, ry - 1.0, INV_PANEL_W - 8.0, INV_ROW_H)
}

/// One instanced 2D UI primitive (solid/rounded rect, border ring, font glyph, or RGBA sprite).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiQuad {
    /// Screen-space rectangle in pixels: `[x, y, w, h]` (top-left origin).
    pub rect: [f32; 4],
    /// Normalized atlas UV rectangle: `[u0, v0, u1, v1]` (used when `params[0] > 0.5`).
    pub uv: [f32; 4],
    /// Straight RGBA color / tint in `0.0..=1.0`.
    pub color: [f32; 4],
    /// `[mode (0=rect, 1=5x7 glyph, 2=RGBA sprite, 3=BMFont glyph), corner_radius_px, border_width_px, 0.0]`.
    pub params: [f32; 4],
}

/// CPU-generated draw list for one HUD frame.
#[derive(Clone, Debug, Default)]
pub struct HudDrawList {
    /// Instanced quads in back-to-front painter's order.
    pub quads: Vec<UiQuad>,
    /// Logical text strings emitted during layout (useful for diagnostics & unit tests).
    pub texts: Vec<String>,
}

impl HudDrawList {
    /// Push a solid or rounded rectangle.
    pub fn push_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4], radius: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.quads.push(UiQuad {
            rect: [x, y, w, h],
            uv: [0.0; 4],
            color,
            params: [0.0, radius, 0.0, 0.0],
        });
    }

    /// Push a hollow border ring (rounded rectangle or circle outline).
    #[allow(clippy::too_many_arguments)]
    pub fn push_border(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: [f32; 4],
        radius: f32,
        thickness: f32,
    ) {
        if w <= 0.0 || h <= 0.0 || thickness <= 0.0 {
            return;
        }
        self.quads.push(UiQuad {
            rect: [x, y, w, h],
            uv: [0.0; 4],
            color,
            params: [0.0, radius, thickness, 0.0],
        });
    }

    /// Push an RGBA texture sprite from the packed UI atlas (mode `2.0`).
    pub fn push_sprite(&mut self, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], tint: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.quads.push(UiQuad {
            rect: [x, y, w, h],
            uv,
            color: tint,
            params: [2.0, 0.0, 0.0, 0.0],
        });
    }

    /// Push a single-line bitmap text string at `(x, y)` using the embedded 5x7 font.
    pub fn push_text(&mut self, x: f32, y: f32, text: &str, scale: f32, color: [f32; 4]) {
        if text.is_empty() || scale <= 0.0 {
            return;
        }
        self.texts.push(text.to_string());
        let mut cursor_x = x;
        let gw = CELL_W as f32 * scale;
        let gh = CELL_H as f32 * scale;
        let step = GLYPH_ADVANCE * scale;
        for ch in text.chars() {
            if ch != ' ' {
                self.quads.push(UiQuad {
                    rect: [cursor_x, y, gw, gh],
                    uv: glyph_uv(ch),
                    color,
                    params: [1.0, 0.0, 0.0, 0.0],
                });
            }
            cursor_x += step;
        }
    }

    /// Push a single-line text string using BMFont when loaded in `assets`, falling back cleanly
    /// to the embedded 5x7 bitmap font.
    pub fn push_text_styled(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        scale: f32,
        color: [f32; 4],
        assets: Option<&UiAssets>,
    ) {
        if text.is_empty() || scale <= 0.0 {
            return;
        }
        if let Some(a) = assets {
            if let Some(font) = a.bmfont.as_ref() {
                self.texts.push(text.to_string());
                let s = font.scale_for_hud(scale);
                let mut cursor_x = x;
                // Offset upward slightly so BMFont ascenders align with legacy 5x7 top-left y.
                let baseline_y = y - (font.line_height as f32 * 0.18 * s);
                for ch in text.chars() {
                    if let Some(g) = font.glyph(ch) {
                        if g.width > 0 && g.height > 0 && ch != ' ' {
                            if let Some(uv) = a.bmfont_glyph_uv(g) {
                                self.quads.push(UiQuad {
                                    rect: [
                                        cursor_x + g.xoffset as f32 * s,
                                        baseline_y + g.yoffset as f32 * s,
                                        g.width as f32 * s,
                                        g.height as f32 * s,
                                    ],
                                    uv,
                                    color,
                                    params: [3.0, 0.0, 0.0, 0.0],
                                });
                            }
                        }
                        cursor_x += g.xadvance as f32 * s;
                    } else {
                        cursor_x += (font.line_height as f32 * 0.35) * s;
                    }
                }
                return;
            }
        }
        self.push_text(x, y, text, scale, color);
    }

    /// Push a centered single-line text string inside `[x..x+w]` (embedded 5x7 font).
    pub fn push_text_centered(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        text: &str,
        scale: f32,
        color: [f32; 4],
    ) {
        let tw = measure_text(text, scale);
        self.push_text(x + ((w - tw) * 0.5).max(0.0), y, text, scale, color);
    }

    /// Push a centered single-line text string using BMFont if available.
    #[allow(clippy::too_many_arguments)]
    pub fn push_text_centered_styled(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        text: &str,
        scale: f32,
        color: [f32; 4],
        assets: Option<&UiAssets>,
    ) {
        let tw = measure_text_styled(text, scale, assets);
        self.push_text_styled(x + ((w - tw) * 0.5).max(0.0), y, text, scale, color, assets);
    }

    /// Push a right-aligned single-line text string ending at `right_x` (embedded 5x7 font).
    pub fn push_text_right(
        &mut self,
        right_x: f32,
        y: f32,
        text: &str,
        scale: f32,
        color: [f32; 4],
    ) {
        let tw = measure_text(text, scale);
        self.push_text(right_x - tw, y, text, scale, color);
    }

    /// Push a right-aligned single-line text string using BMFont if available.
    pub fn push_text_right_styled(
        &mut self,
        right_x: f32,
        y: f32,
        text: &str,
        scale: f32,
        color: [f32; 4],
        assets: Option<&UiAssets>,
    ) {
        let tw = measure_text_styled(text, scale, assets);
        self.push_text_styled(right_x - tw, y, text, scale, color, assets);
    }

    /// Count of glyph quads (embedded 5x7 mode `1.0` or BMFont mode `3.0`).
    pub fn glyph_quad_count(&self) -> usize {
        self.quads
            .iter()
            .filter(|q| (q.params[0] >= 0.5 && q.params[0] < 1.5) || q.params[0] >= 2.5)
            .count()
    }

    /// Count of BMFont glyph quads (`params[0] >= 2.5`).
    pub fn bmfont_glyph_quad_count(&self) -> usize {
        self.quads.iter().filter(|q| q.params[0] >= 2.5).count()
    }

    /// Count of RGBA texture sprite quads (`1.5 <= params[0] < 2.5`).
    pub fn sprite_quad_count(&self) -> usize {
        self.quads
            .iter()
            .filter(|q| q.params[0] >= 1.5 && q.params[0] < 2.5)
            .count()
    }

    /// Count of solid/border rectangle quads (`params[0] < 0.5`).
    pub fn rect_quad_count(&self) -> usize {
        self.quads.iter().filter(|q| q.params[0] < 0.5).count()
    }
}

fn measure_text_styled(text: &str, scale: f32, assets: Option<&UiAssets>) -> f32 {
    if let Some(a) = assets {
        if let Some(font) = a.bmfont.as_ref() {
            return font.measure_text(text, scale);
        }
    }
    measure_text(text, scale)
}

// Project Zomboid HUD palette (muted survival charcoal, brushed steel bezel, LED amber/green)
const PANEL_BG: [f32; 4] = [0.07, 0.08, 0.09, 0.86];
const PANEL_HEADER_BG: [f32; 4] = [0.13, 0.14, 0.16, 0.94];
const PANEL_BORDER: [f32; 4] = [0.36, 0.38, 0.40, 0.90];
const TEXT_PRIMARY: [f32; 4] = [0.92, 0.93, 0.90, 1.0];
const TEXT_MUTED: [f32; 4] = [0.64, 0.67, 0.66, 1.0];
const WATCH_LED: [f32; 4] = [0.58, 0.92, 0.54, 1.0];
const WATCH_AMBER: [f32; 4] = [0.95, 0.78, 0.34, 1.0];
const BAR_TRACK: [f32; 4] = [0.14, 0.15, 0.17, 0.95];

/// Build the complete Project Zomboid-style HUD draw list using the embedded fallback font.
pub fn build_hud(viewport: (u32, u32), snap: &GameSnapshot, state: &UiState) -> HudDrawList {
    build_hud_with_assets(viewport, snap, state, None)
}

/// Build the complete Project Zomboid-style HUD draw list, using real PZ PNG sprites and BMFont
/// when `assets` is `Some(...)`.
pub fn build_hud_with_assets(
    viewport: (u32, u32),
    snap: &GameSnapshot,
    state: &UiState,
    assets: Option<&UiAssets>,
) -> HudDrawList {
    let mut dl = HudDrawList::default();
    let vw = viewport.0.max(320) as f32;
    let vh = viewport.1.max(240) as f32;

    if state.show_char_creation {
        draw_char_creation_screen(&mut dl, vw, vh, state, assets);
        return dl;
    }

    if state.show_sandbox_screen {
        draw_sandbox_screen(&mut dl, vw, vh, state, assets);
        return dl;
    }

    if state.show_newgame_screen {
        draw_newgame_screen(&mut dl, vw, vh, state, assets);
        return dl;
    }

    if state.show_load_screen {
        draw_load_screen(&mut dl, vw, vh, state, assets);
        return dl;
    }

    if state.show_title_screen {
        draw_title_screen(&mut dl, vw, vh, assets);
        return dl;
    }

    if state.show_options {
        draw_options_screen(&mut dl, vw, vh, state, assets);
        return dl;
    }

    if state.show_worldmap {
        draw_worldmap_fullscreen(&mut dl, vw, vh, snap, state, assets);
        return dl;
    }

    draw_speed_strip(&mut dl, vw, snap, assets);
    draw_moodle_badges(&mut dl, vw, &snap.player.moodles, assets);
    draw_bottom_hotbar(&mut dl, vw, vh, snap, assets);
    draw_left_rail(&mut dl, state, assets);

    let mut panel_y = PANEL_TOP_Y;
    if state.show_inventory {
        let inv_h = draw_container_panel(
            &mut dl,
            PANEL_X,
            panel_y,
            "INVENTORY",
            &snap.player.inventory,
            assets,
        );
        if let Some(loot) = snap.containers.first() {
            let title = if loot.label.is_empty() {
                "LOOT".to_string()
            } else {
                loot.label.to_ascii_uppercase()
            };
            draw_container_panel(&mut dl, loot_panel_x(), panel_y, &title, loot, assets);
        }
        panel_y += inv_h + 10.0;
    }
    if state.show_health {
        let health_y = if state.show_inventory {
            panel_y
        } else {
            panel_y.max(256.0)
        };
        draw_health_panel(&mut dl, PANEL_X, health_y, snap, state, assets);
    }

    if state.show_crafting {
        let craft_x = if state.show_health {
            PANEL_X + 398.0
        } else {
            PANEL_X
        };
        let craft_y = 256.0;
        draw_crafting_panel(&mut dl, craft_x, craft_y, state, assets);
    }

    if state.show_minimap {
        draw_minimap(&mut dl, vw, vh, snap, state, assets);
    }

    if snap.player.dead {
        draw_dead_banner(&mut dl, vw, vh, assets);
    }

    if let Some(msg) = state.toast_message.as_deref() {
        let tw = (msg.len() as f32 * 9.0 + 32.0).max(150.0);
        let tx = (vw - tw) * 0.5;
        let ty = 14.0;
        dl.push_rect(tx, ty, tw, 26.0, [0.05, 0.12, 0.05, 0.92], 0.0);
        dl.push_border(tx, ty, tw, 26.0, [0.42, 0.72, 0.42, 1.0], 0.0, 1.0);
        dl.push_text_centered_styled(tx, ty + 6.0, tw, msg, 1.2, WATCH_LED, assets);
    }

    dl
}

/// Format speed indicator string (`||`, `>`, `>>`, `>>>`).
pub fn speed_indicator(paused: bool, speed: u8) -> &'static str {
    if paused || speed == 0 {
        "||"
    } else if speed == 1 {
        ">"
    } else if speed == 2 {
        ">>"
    } else {
        ">>>"
    }
}

fn draw_speed_strip(dl: &mut HudDrawList, vw: f32, snap: &GameSnapshot, assets: Option<&UiAssets>) {
    let w = WATCH_W;
    let x = vw - w - WATCH_MARGIN;

    // The clock itself is zombie.ui.Clock (the ported class, drawn by the client); only the speed strip below
    // (SpeedControls, not ported yet: PLACEHOLDER) stays here.
    let spd_str = speed_indicator(snap.paused, snap.speed);

    // Bottom speed control strip
    let strip = watch_speed_rect(vw);
    dl.push_rect(strip.x, strip.y, strip.w, strip.h, PANEL_HEADER_BG, 3.0);
    let spd_color = if snap.paused {
        [0.95, 0.38, 0.34, 1.0]
    } else if snap.speed >= 2 {
        WATCH_AMBER
    } else {
        WATCH_LED
    };
    dl.push_text_styled(x + 12.0, strip.y + 3.0, "SPD", 1.5, TEXT_MUTED, assets);

    // Optional real speed control icon next to speed text
    if let Some(a) = assets {
        let icon_key = if snap.paused || snap.speed == 0 {
            "speed_pause"
        } else if snap.speed == 1 {
            "speed_play"
        } else if snap.speed == 2 {
            "speed_ff1"
        } else {
            "speed_ff2"
        };
        if let Some(sp) = a.sprite(icon_key) {
            dl.push_sprite(x + 52.0, strip.y + 2.0, 13.0, 13.0, sp.uv, [1.0; 4]);
        }
    }

    dl.push_text_right_styled(x + w - 12.0, strip.y + 3.0, spd_str, 1.5, spd_color, assets);
}

fn moodle_level_color(level: i32) -> [f32; 4] {
    match level.clamp(1, 4) {
        1 => [0.85, 0.78, 0.34, 1.0], // Mild yellow-tan
        2 => [0.92, 0.56, 0.22, 1.0], // Moderate orange
        3 => [0.90, 0.32, 0.18, 1.0], // Severe orange-red
        _ => [0.92, 0.14, 0.16, 1.0], // Critical crimson
    }
}

fn moodle_code_and_fill(id: &str) -> (&'static str, [f32; 4]) {
    match id {
        "Hungry" => ("HNG", [0.46, 0.32, 0.14, 0.92]),
        "Thirst" => ("THR", [0.16, 0.34, 0.52, 0.92]),
        "Endurance" => ("END", [0.24, 0.36, 0.44, 0.92]),
        "Panic" => ("PNC", [0.44, 0.16, 0.24, 0.92]),
        "Bleeding" => ("BLD", [0.55, 0.12, 0.12, 0.92]),
        "Tired" | "Fatigue" => ("TRD", [0.28, 0.26, 0.42, 0.92]),
        "Pain" => ("PAN", [0.50, 0.20, 0.16, 0.92]),
        _ => ("MDL", [0.24, 0.26, 0.28, 0.92]),
    }
}

fn draw_moodle_badges(
    dl: &mut HudDrawList,
    vw: f32,
    moodles: &[MoodleSnapshot],
    assets: Option<&UiAssets>,
) {
    let badge_size = 44.0;
    let x = vw - badge_size - 16.0;
    let mut y = 94.0;

    for m in moodles {
        let lvl = m.level.clamp(1, 4);
        let border_col = moodle_level_color(lvl);
        let (code, fill_col) = moodle_code_and_fill(&m.id);

        let drew_real_moodle = if let Some(a) = assets {
            if let Some(icon) = a.moodle_icon(&m.id) {
                // Background frame: prefer Mood_Bkg_Bad_{1..4}, else _Moodles_BGsolid + outline
                if let Some(bg_bad) = a.moodle_bg_bad(lvl) {
                    dl.push_sprite(x, y, badge_size, badge_size, bg_bad.uv, [1.0; 4]);
                } else if let Some(bg_solid) = a.moodle_bg_solid() {
                    dl.push_sprite(x, y, badge_size, badge_size, bg_solid.uv, border_col);
                    if let Some(outline) = a.moodle_bg_outline() {
                        dl.push_sprite(x, y, badge_size, badge_size, outline.uv, [1.0; 4]);
                    }
                } else {
                    let radius = badge_size * 0.5;
                    dl.push_rect(x, y, badge_size, badge_size, fill_col, radius);
                    dl.push_border(x, y, badge_size, badge_size, border_col, radius, 3.0);
                }
                // Original 64x64 PZ moodle icon centered inside badge
                let pad = 4.0;
                dl.push_sprite(
                    x + pad,
                    y + pad,
                    badge_size - pad * 2.0,
                    badge_size - pad * 2.0,
                    icon.uv,
                    [1.0; 4],
                );
                true
            } else {
                false
            }
        } else {
            false
        };

        if !drew_real_moodle {
            // Circular badge fill + level-coded thick ring
            let radius = badge_size * 0.5;
            dl.push_rect(x, y, badge_size, badge_size, fill_col, radius);
            dl.push_border(x, y, badge_size, badge_size, border_col, radius, 3.0);

            // Short icon code centered in badge
            dl.push_text_centered_styled(x, y + 11.0, badge_size, code, 1.5, TEXT_PRIMARY, assets);

            // Severity level pips (1..=4) at bottom of badge
            let pip_w = 5.0;
            let pip_gap = 2.0;
            let total_pips_w = 4.0 * pip_w + 3.0 * pip_gap;
            let pip_x0 = x + (badge_size - total_pips_w) * 0.5;
            let pip_y = y + 29.0;
            for i in 0..4 {
                let col = if i < lvl {
                    border_col
                } else {
                    [0.12, 0.13, 0.14, 0.8]
                };
                dl.push_rect(
                    pip_x0 + i as f32 * (pip_w + pip_gap),
                    pip_y,
                    pip_w,
                    4.0,
                    col,
                    1.0,
                );
            }
        }

        // Compact tag to the left of the badge: e.g. "Hungry L2"
        let tag = format!("{} L{}", m.id, lvl);
        let tag_w = measure_text_styled(&tag, 1.25, assets) + 10.0;
        let tag_x = x - tag_w - 6.0;
        let tag_y = y + 13.0;
        dl.push_rect(tag_x, tag_y, tag_w, 18.0, PANEL_BG, 3.0);
        dl.push_border(tag_x, tag_y, tag_w, 18.0, border_col, 3.0, 1.0);
        dl.push_text_styled(tag_x + 5.0, tag_y + 4.0, &tag, 1.25, TEXT_PRIMARY, assets);

        y += badge_size + 8.0;
    }
}

fn health_bar_color(hp_frac: f32) -> [f32; 4] {
    if hp_frac > 0.6 {
        [0.30, 0.78, 0.34, 1.0]
    } else if hp_frac > 0.3 {
        [0.92, 0.72, 0.22, 1.0]
    } else {
        [0.88, 0.22, 0.20, 1.0]
    }
}

/// 1:1 Project Zomboid `ISHotbar.lua` bottom-center quick-attach belt slots.
fn draw_bottom_hotbar(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    snap: &GameSnapshot,
    assets: Option<&UiAssets>,
) {
    let slot_size = 52.0;
    let slot_gap = 6.0;
    let slots: [(&str, &str); 5] = [
        ("1", "Back"),
        ("2", "Holster"),
        ("3", "Belt L"),
        ("4", "Belt R"),
        ("5", "Tool"),
    ];
    let total_w = slots.len() as f32 * slot_size + (slots.len() as f32 - 1.0) * slot_gap;
    let x0 = (vw - total_w) * 0.5;
    let y = vh - slot_size - 14.0;

    for (i, (num, slot_label)) in slots.iter().enumerate() {
        let sx = x0 + i as f32 * (slot_size + slot_gap);
        dl.push_rect(sx, y, slot_size, slot_size, [0.0, 0.0, 0.0, 0.48], 0.0);
        dl.push_border(
            sx,
            y,
            slot_size,
            slot_size,
            [0.42, 0.42, 0.42, 0.95],
            0.0,
            1.0,
        );
        dl.push_text_styled(
            sx + 4.0,
            y + 3.0,
            num,
            1.2,
            [0.78, 0.78, 0.78, 0.95],
            assets,
        );
        let sub = if i == 0 {
            snap.player
                .equipped_primary
                .as_deref()
                .unwrap_or(slot_label)
        } else {
            slot_label
        };
        let trimmed = truncate_label(sub, 7);
        dl.push_text_centered_styled(
            sx + 2.0,
            y + slot_size - 16.0,
            slot_size - 4.0,
            &trimmed,
            1.1,
            if i == 0 && snap.player.equipped_primary.is_some() {
                WATCH_AMBER
            } else {
                [0.62, 0.62, 0.62, 0.85]
            },
            assets,
        );
    }
}

/// 1:1 Project Zomboid `ISEquippedItem.lua`: primary/secondary hand slots + full `Sidebar/48/` rail.
fn draw_left_rail(dl: &mut HudDrawList, state: &UiState, assets: Option<&UiAssets>) {
    // Primary & Secondary hand slots (top-left, matching ISEquippedItem.lua)
    let main_x = LEFT_RAIL_X;
    let main_y = 12.0;
    let main_sz = 46.0;
    if let Some(sp) = assets.and_then(|a| a.sprite("rail_hand_main")) {
        dl.push_sprite(main_x, main_y, main_sz, main_sz, sp.uv, [1.0; 4]);
    } else {
        dl.push_rect(main_x, main_y, main_sz, main_sz, [0.0, 0.0, 0.0, 0.55], 0.0);
        dl.push_border(
            main_x,
            main_y,
            main_sz,
            main_sz,
            [0.42, 0.42, 0.42, 0.9],
            0.0,
            1.0,
        );
    }
    let sec_x = main_x + 36.0;
    let sec_y = main_y + 22.0;
    let sec_sz = 34.0;
    if let Some(sp) = assets.and_then(|a| a.sprite("rail_hand_sec")) {
        dl.push_sprite(sec_x, sec_y, sec_sz, sec_sz, sp.uv, [1.0; 4]);
    }

    // Authentic 7-button Sidebar/48 column
    let buttons: [(&str, &str, bool, &str); 7] = [
        ("rail_heart_on", "rail_heart_off", state.show_health, "HP"),
        ("rail_inv_on", "rail_inv_off", state.show_inventory, "INV"),
        (
            "rail_craft_on",
            "rail_craft_off",
            state.show_crafting,
            "CRF",
        ),
        ("rail_build_on", "rail_build_off", false, "BLD"),
        ("rail_furn_on", "rail_furn_off", false, "MOV"),
        ("rail_search_on", "rail_search_off", false, "SRC"),
        ("rail_map_on", "rail_map_off", state.show_minimap, "MAP"),
    ];

    for (idx, (on_key, off_key, active, fallback)) in buttons.iter().enumerate() {
        let bx = LEFT_RAIL_X;
        let by = LEFT_RAIL_Y + idx as f32 * (LEFT_RAIL_BTN_SIZE + LEFT_RAIL_GAP);
        let key = if *active { on_key } else { off_key };
        if let Some(sp) = assets.and_then(|a| a.sprite(key)) {
            dl.push_sprite(
                bx,
                by,
                LEFT_RAIL_BTN_SIZE,
                LEFT_RAIL_BTN_SIZE,
                sp.uv,
                [1.0; 4],
            );
        } else {
            let bg = if *active {
                [0.24, 0.24, 0.24, 0.90]
            } else {
                [0.0, 0.0, 0.0, 0.55]
            };
            dl.push_rect(bx, by, LEFT_RAIL_BTN_SIZE, LEFT_RAIL_BTN_SIZE, bg, 0.0);
            dl.push_border(
                bx,
                by,
                LEFT_RAIL_BTN_SIZE,
                LEFT_RAIL_BTN_SIZE,
                [0.42, 0.42, 0.42, 0.9],
                0.0,
                1.0,
            );
            dl.push_text_centered_styled(
                bx,
                by + 13.0,
                LEFT_RAIL_BTN_SIZE,
                fallback,
                1.15,
                TEXT_PRIMARY,
                assets,
            );
        }
    }
}

fn draw_container_panel(
    dl: &mut HudDrawList,
    x: f32,
    y: f32,
    title: &str,
    container: &ContainerSnapshot,
    assets: Option<&UiAssets>,
) -> f32 {
    let w = INV_PANEL_W;
    let header_h = PANEL_HEADER_H;
    let row_h = INV_ROW_H;
    let visible_items = container.items.len().clamp(1, INV_MAX_ROWS);
    let h = header_h + 10.0 + visible_items as f32 * row_h;

    dl.push_rect(x, y, w, h, PANEL_BG, 5.0);
    dl.push_border(x, y, w, h, PANEL_BORDER, 5.0, 1.5);
    dl.push_rect(x + 1.0, y + 1.0, w - 2.0, header_h, PANEL_HEADER_BG, 4.0);

    dl.push_text_styled(x + 10.0, y + 7.0, title, 1.5, TEXT_PRIMARY, assets);
    let weight_str = format!("{:.1}/{:.1}", container.weight, container.capacity);
    let weight_col = if container.weight > container.capacity {
        [0.92, 0.30, 0.26, 1.0]
    } else {
        TEXT_MUTED
    };
    dl.push_text_right_styled(x + w - 10.0, y + 7.0, &weight_str, 1.5, weight_col, assets);

    let mut ry = y + header_h + 6.0;
    if container.items.is_empty() {
        dl.push_text_styled(x + 10.0, ry + 3.0, "(Empty)", 1.5, TEXT_MUTED, assets);
        return h;
    }

    for (idx, item) in container.items.iter().take(INV_MAX_ROWS).enumerate() {
        if idx % 2 == 1 {
            dl.push_rect(
                x + 4.0,
                ry - 1.0,
                w - 8.0,
                row_h - 1.0,
                [0.11, 0.12, 0.14, 0.6],
                2.0,
            );
        }
        let mut label = if item.equipped {
            format!("[E] {}", item.name)
        } else {
            item.name.clone()
        };
        if item.count > 1 {
            label.push_str(&format!(" x{}", item.count));
        }
        let label = truncate_label(&label, 22);
        let name_col = if item.equipped {
            WATCH_AMBER
        } else {
            TEXT_PRIMARY
        };
        dl.push_text_styled(x + 10.0, ry + 4.0, &label, 1.25, name_col, assets);

        // Weight column
        let wt = format!("{:.1}", item.weight);
        dl.push_text_right_styled(x + w - 64.0, ry + 4.0, &wt, 1.25, TEXT_MUTED, assets);

        // Condition column / mini bar
        let cond_frac = if item.condition_max > 0 {
            (item.condition as f32 / item.condition_max as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let cond_x = x + w - 54.0;
        dl.push_rect(cond_x, ry + 5.0, 44.0, 8.0, BAR_TRACK, 2.0);
        dl.push_rect(
            cond_x + 1.0,
            ry + 6.0,
            42.0 * cond_frac,
            6.0,
            health_bar_color(cond_frac),
            1.0,
        );

        ry += row_h;
    }

    h
}

/// Rectangle for tab `idx` (`0..4`: Info, Health, Skills, Protection) in `ISCharacterInfoWindow`.
pub fn char_tab_rect(panel_x: f32, panel_y: f32, idx: usize) -> UiRect {
    let w = 386.0;
    let title_h = 18.0;
    let tab_h = 20.0;
    let tab_w = (w - 2.0) / 4.0;
    UiRect::new(
        panel_x + 1.0 + idx as f32 * tab_w,
        panel_y + title_h + 1.0,
        tab_w,
        tab_h,
    )
}

/// Rectangle for the `CRAFT (B)` button in `ISHandCraftWindow`.
pub fn craft_action_button_rect(state: &UiState) -> UiRect {
    let x = if state.show_health {
        PANEL_X + 398.0
    } else {
        PANEL_X
    };
    let y = 256.0;
    let w = 340.0;
    let h = 236.0;
    let btn_w = 104.0;
    let btn_h = 24.0;
    UiRect::new(x + w - btn_w - 8.0, y + h - btn_h - 8.0, btn_w, btn_h)
}

/// Rectangle for `CONTINUE` on the 1:1 `Title Screen`.
pub fn title_continue_rect() -> UiRect {
    UiRect::new(72.0, 184.0, 220.0, 32.0)
}

/// Rectangle for `LOAD` on the 1:1 `Title Screen`.
pub fn title_load_rect() -> UiRect {
    UiRect::new(72.0, 184.0 + 36.0, 220.0, 32.0)
}

/// Rectangle for `SOLO` on the 1:1 `Title Screen`.
pub fn title_solo_rect() -> UiRect {
    UiRect::new(72.0, 184.0 + 72.0, 220.0, 32.0)
}

/// Rectangle for `BACK` on `NewGameScreen.lua`.
pub fn newgame_back_rect(vw: f32, vh: f32) -> UiRect {
    load_back_rect(vw, vh)
}

/// Rectangle for `NEXT` on `NewGameScreen.lua`.
pub fn newgame_next_rect(vw: f32, vh: f32) -> UiRect {
    load_play_rect(vw, vh)
}

/// Rectangle for `BACK` on `CharacterCreationMain.lua`.
pub fn charcreate_back_rect(vw: f32, vh: f32) -> UiRect {
    load_back_rect(vw, vh)
}

/// Rectangle for `PLAY` on `CharacterCreationMain.lua`.
pub fn charcreate_play_rect(vw: f32, vh: f32) -> UiRect {
    load_play_rect(vw, vh)
}

/// Rectangle for `RANDOM` on `CharacterCreationMain.lua`.
pub fn charcreate_random_rect(vw: f32, vh: f32) -> UiRect {
    let play = load_play_rect(vw, vh);
    UiRect::new(play.x - 106.0, play.y, 96.0, play.h)
}

/// Rectangle for playstyle row `idx` (`0..4`) on `NewGameScreen.lua`.
pub fn newgame_playstyle_rect(vw: f32, vh: f32, idx: usize) -> UiRect {
    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    UiRect::new(px + 20.0, py + 52.0 + idx as f32 * 56.0, 280.0, 46.0)
}

/// Rectangle for category row `idx` (`0..8`) on `SandboxOptionsScreen.lua`.
pub fn sandbox_category_rect(vw: f32, vh: f32, idx: usize) -> UiRect {
    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    UiRect::new(px + 20.0, py + 54.0 + idx as f32 * 34.0, 220.0, 30.0)
}

/// Rectangle for occupation row `idx` (`0..10`) on `CharacterCreationMain.lua`.
pub fn charcreate_occupation_rect(vw: f32, vh: f32, idx: usize) -> UiRect {
    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    UiRect::new(px + 20.0, py + 76.0 + idx as f32 * 26.0, 242.0, 22.0)
}

/// Rectangle for `OPTIONS` on the 1:1 `Title Screen`.
pub fn title_options_rect() -> UiRect {
    UiRect::new(72.0, 184.0 + 4.0 * 36.0 + 46.0, 220.0, 32.0)
}

/// Rectangle for `CLOSE (M)` button on the fullscreen 1:1 `ISWorldMap.lua`.
pub fn worldmap_close_rect(vw: f32, vh: f32) -> UiRect {
    UiRect::new(vw - 122.0, vh - 42.0, 104.0, 26.0)
}

/// Rectangle for `BACK` button on 1:1 `LoadGameScreen.lua`.
pub fn load_back_rect(vw: f32, vh: f32) -> UiRect {
    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    UiRect::new(px + 16.0, py + ph - 38.0, 96.0, 26.0)
}

/// Rectangle for `PLAY` button on 1:1 `LoadGameScreen.lua`.
pub fn load_play_rect(vw: f32, vh: f32) -> UiRect {
    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    UiRect::new(px + pw - 112.0, py + ph - 38.0, 96.0, 26.0)
}

/// Rectangle for tab `idx` (`0..6`) of `MainOptions.lua`.
pub fn options_tab_rect(vw: f32, vh: f32, idx: usize) -> UiRect {
    let pw = (vw - 120.0).min(860.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    let tab_w = (pw - 32.0) / 6.0;
    UiRect::new(px + 16.0 + idx as f32 * tab_w, py + 44.0, tab_w, 24.0)
}

fn draw_body_silhouette(
    dl: &mut HudDrawList,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    assets: Option<&UiAssets>,
) {
    dl.push_rect(x, y, w, h, [0.04, 0.05, 0.04, 0.72], 0.0);
    dl.push_border(x, y, w, h, [0.28, 0.28, 0.28, 0.85], 0.0, 1.0);
    if let Some(sp) = assets.and_then(|a| a.sprite("health_body_male")) {
        let pad = 4.0;
        let max_w = w - pad * 2.0;
        let max_h = h - pad * 2.0;
        let scale = (max_w / sp.width.max(1) as f32).min(max_h / sp.height.max(1) as f32);
        let dw = sp.width as f32 * scale;
        let dh = sp.height as f32 * scale;
        let dx = x + (w - dw) * 0.5;
        let dy = y + (h - dh) * 0.5;
        dl.push_sprite(dx, dy, dw, dh, sp.uv, [0.85, 0.95, 0.85, 0.95]);
    }
}

/// 1:1 Project Zomboid `ISCharacterInfoWindow.lua` (`Info | Health | Skills | Protection`).
fn draw_health_panel(
    dl: &mut HudDrawList,
    x: f32,
    y: f32,
    snap: &GameSnapshot,
    state: &UiState,
    assets: Option<&UiAssets>,
) -> f32 {
    let p = &snap.player;
    let w = 386.0;
    let h = 236.0;
    let title_h = 18.0;
    let tab_h = 20.0;
    let active_tab = state.char_tab.min(3);
    let titles = ["CHARACTER INFO", "HEALTH", "SKILLS", "PROTECTION"];

    // Authentic ISCollapsableWindow frame (sharp 1px border, dark translucent fill)
    dl.push_rect(x, y, w, h, [0.0, 0.0, 0.0, 0.84], 0.0);
    dl.push_border(x, y, w, h, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    // Title bar
    dl.push_rect(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        title_h,
        [0.08, 0.08, 0.08, 0.96],
        0.0,
    );
    dl.push_rect(
        x + 1.0,
        y + title_h,
        w - 2.0,
        1.0,
        [0.35, 0.35, 0.35, 0.9],
        0.0,
    );
    dl.push_text_styled(x + 6.0, y + 3.0, "x", 1.2, TEXT_MUTED, assets);
    dl.push_text_centered_styled(
        x,
        y + 3.0,
        w,
        titles[active_tab],
        1.25,
        TEXT_PRIMARY,
        assets,
    );

    // Authentic ISCharacterInfoWindow tabs: Info | Health | Skills | Protection
    let tab_y = y + title_h + 1.0;
    let tabs = ["Info", "Health", "Skills", "Protection"];
    for (i, tab) in tabs.iter().enumerate() {
        let tr = char_tab_rect(x, y, i);
        let active = i == active_tab;
        let bg = if active {
            [0.18, 0.18, 0.18, 0.96]
        } else {
            [0.04, 0.04, 0.04, 0.92]
        };
        dl.push_rect(tr.x, tr.y, tr.w, tr.h, bg, 0.0);
        dl.push_border(tr.x, tr.y, tr.w, tr.h, [0.36, 0.36, 0.36, 0.95], 0.0, 1.0);
        dl.push_text_centered_styled(
            tr.x,
            tr.y + 4.0,
            tr.w,
            tab,
            1.15,
            if active { TEXT_PRIMARY } else { TEXT_MUTED },
            assets,
        );
    }

    let content_y = tab_y + tab_h + 8.0;
    let body_box_x = x + 8.0;
    let body_box_w = 104.0;
    let body_box_h = h - (content_y - y) - 10.0;
    let rx = body_box_x + body_box_w + 10.0;
    let rw = w - (rx - x) - 10.0;

    match active_tab {
        0 => {
            // ISCharacterScreen.lua (Info tab)
            draw_body_silhouette(dl, body_box_x, content_y, body_box_w, body_box_h, assets);
            let ci = &state.char_info;
            dl.push_text_styled(rx, content_y + 2.0, &ci.name, 1.35, WATCH_AMBER, assets);
            dl.push_text_styled(
                rx,
                content_y + 24.0,
                &format!("Profession: {}", ci.profession),
                1.15,
                TEXT_PRIMARY,
                assets,
            );
            dl.push_text_styled(
                rx,
                content_y + 44.0,
                &format!("Weight: {:.1} kg", ci.weight_kg),
                1.15,
                TEXT_PRIMARY,
                assets,
            );
            dl.push_text_styled(
                rx,
                content_y + 64.0,
                &format!("Survived: {:.1} hrs", ci.hours_survived),
                1.15,
                TEXT_MUTED,
                assets,
            );
            dl.push_text_styled(
                rx,
                content_y + 84.0,
                &format!("Zombies Killed: {}", ci.zombie_kills),
                1.15,
                TEXT_MUTED,
                assets,
            );
            dl.push_text_styled(
                rx,
                content_y + 108.0,
                "Traits: Survivor",
                1.15,
                [0.65, 0.85, 0.65, 0.95],
                assets,
            );
        }
        2 => {
            // ISCharacterInfo.lua (Skills tab with authentic 10-square perk level bars)
            let sx = x + 12.0;
            let bar_x = x + 132.0;
            let sq = 16.0;
            let gap = 3.0;
            for (i, (perk, lvl)) in state.char_info.skills.iter().take(8).enumerate() {
                let ry = content_y + i as f32 * 22.0;
                dl.push_text_styled(sx, ry + 2.0, perk, 1.15, TEXT_PRIMARY, assets);
                for s in 0..10u8 {
                    let qx = bar_x + s as f32 * (sq + gap);
                    let filled = s < *lvl;
                    let fill = if filled {
                        [0.48, 0.76, 0.36, 0.95]
                    } else {
                        [0.10, 0.10, 0.10, 0.90]
                    };
                    dl.push_rect(qx, ry + 2.0, sq, 13.0, fill, 0.0);
                    dl.push_border(qx, ry + 2.0, sq, 13.0, [0.32, 0.32, 0.32, 0.9], 0.0, 1.0);
                }
                dl.push_text_right_styled(
                    x + w - 12.0,
                    ry + 2.0,
                    &format!("{lvl}/10"),
                    1.1,
                    TEXT_MUTED,
                    assets,
                );
            }
        }
        3 => {
            // ISCharacterProtection.lua (Protection tab: male_base + Bite/Scratch %)
            draw_body_silhouette(dl, body_box_x, content_y, body_box_w, body_box_h, assets);
            dl.push_text_styled(rx, content_y + 2.0, "Body Part", 1.15, WATCH_AMBER, assets);
            dl.push_text_styled(
                rx + 110.0,
                content_y + 2.0,
                "Bite",
                1.15,
                WATCH_AMBER,
                assets,
            );
            dl.push_text_right_styled(
                rx + rw,
                content_y + 2.0,
                "Scratch",
                1.15,
                WATCH_AMBER,
                assets,
            );
            dl.push_rect(rx, content_y + 18.0, rw, 1.0, [0.35, 0.35, 0.35, 0.9], 0.0);
            for (i, (part, bite, scratch)) in state.char_info.protection.iter().take(6).enumerate()
            {
                let ry = content_y + 24.0 + i as f32 * 24.0;
                dl.push_text_styled(rx, ry, part, 1.15, TEXT_PRIMARY, assets);
                let bcol = if *bite > 0 { WATCH_LED } else { TEXT_MUTED };
                let scol = if *scratch > 0 { WATCH_LED } else { TEXT_MUTED };
                dl.push_text_styled(rx + 110.0, ry, &format!("{bite}%"), 1.15, bcol, assets);
                dl.push_text_right_styled(rx + rw, ry, &format!("{scratch}%"), 1.15, scol, assets);
            }
        }
        _ => {
            // ISHealthPanel.lua (Health tab: male_base + Overall Body Status + HP + vitals)
            draw_body_silhouette(dl, body_box_x, content_y, body_box_w, body_box_h, assets);

            let status = if p.dead || p.health <= 0.0 {
                "Deceased"
            } else if p.health < 35.0 {
                "Critical"
            } else if p.health < 75.0 {
                "Injured"
            } else {
                "Healthy"
            };
            let hp_frac = (p.health / 100.0).clamp(0.0, 1.0);

            dl.push_text_styled(
                rx,
                content_y + 2.0,
                "Overall Body Status:",
                1.2,
                TEXT_PRIMARY,
                assets,
            );
            dl.push_text_right_styled(
                rx + rw,
                content_y + 2.0,
                status,
                1.2,
                health_bar_color(hp_frac),
                assets,
            );

            let bar_y = content_y + 20.0;
            let hp_str = format!("HP: {:.0}/100", p.health.clamp(0.0, 100.0));
            dl.push_rect(rx, bar_y, rw, 14.0, [0.06, 0.06, 0.06, 0.95], 0.0);
            dl.push_border(rx, bar_y, rw, 14.0, [0.38, 0.38, 0.38, 0.95], 0.0, 1.0);
            dl.push_rect(
                rx + 1.0,
                bar_y + 1.0,
                (rw - 2.0) * hp_frac,
                12.0,
                health_bar_color(hp_frac),
                0.0,
            );
            dl.push_text_centered_styled(
                rx,
                bar_y + 1.0,
                rw,
                &hp_str,
                1.15,
                [0.98, 0.98, 0.98, 1.0],
                assets,
            );

            let row2_y = bar_y + 24.0;
            let temp_str = format!("Body Temp: {:.1}°C", p.body_temp_c);
            dl.push_text_styled(rx, row2_y, &temp_str, 1.2, TEXT_PRIMARY, assets);

            let row3_y = row2_y + 20.0;
            let needs1 = format!(
                "Hunger {:2.0}%   Thirst {:2.0}%",
                p.hunger.clamp(0.0, 1.0) * 100.0,
                p.thirst.clamp(0.0, 1.0) * 100.0
            );
            dl.push_text_styled(rx, row3_y, &needs1, 1.15, TEXT_MUTED, assets);

            let row4_y = row3_y + 18.0;
            let needs2 = format!(
                "Panic  {:2.0}%   Fatigue {:2.0}%",
                p.panic.clamp(0.0, 1.0) * 100.0,
                p.fatigue.clamp(0.0, 1.0) * 100.0
            );
            dl.push_text_styled(rx, row4_y, &needs2, 1.15, TEXT_MUTED, assets);

            let row5_y = row4_y + 18.0;
            let end_str = format!("Endurance {:3.0}%", p.endurance.clamp(0.0, 1.0) * 100.0);
            dl.push_text_styled(rx, row5_y, &end_str, 1.15, [0.55, 0.78, 0.95, 0.95], assets);

            let inj_y = row5_y + 22.0;
            let inj_h = (y + h - 10.0 - inj_y).max(28.0);
            dl.push_rect(rx, inj_y, rw, inj_h, [0.05, 0.05, 0.05, 0.85], 0.0);
            dl.push_border(rx, inj_y, rw, inj_h, [0.30, 0.30, 0.30, 0.9], 0.0, 1.0);
            let inj_label = if p.dead {
                "Deceased"
            } else if p.health < 99.0 {
                "Wounded"
            } else {
                "No injuries"
            };
            dl.push_text_styled(
                rx + 8.0,
                inj_y + 8.0,
                inj_label,
                1.15,
                health_bar_color(hp_frac),
                assets,
            );
        }
    }

    h
}

/// 1:1 Project Zomboid B42 `ISHandCraftWindow` showing real craftable recipes from `ScriptManager`.
fn draw_crafting_panel(
    dl: &mut HudDrawList,
    x: f32,
    y: f32,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    let w = 340.0;
    let h = 236.0;
    let title_h = 18.0;

    dl.push_rect(x, y, w, h, [0.0, 0.0, 0.0, 0.86], 0.0);
    dl.push_border(x, y, w, h, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_rect(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        title_h,
        [0.08, 0.08, 0.08, 0.96],
        0.0,
    );
    dl.push_rect(
        x + 1.0,
        y + title_h,
        w - 2.0,
        1.0,
        [0.35, 0.35, 0.35, 0.9],
        0.0,
    );
    dl.push_text_styled(x + 6.0, y + 3.0, "x", 1.2, TEXT_MUTED, assets);
    dl.push_text_centered_styled(x, y + 3.0, w, "CRAFTING", 1.25, TEXT_PRIMARY, assets);

    let body_y = y + title_h + 8.0;
    let header = format!("Available B42 Recipes ({})", state.craft_recipes.len());
    dl.push_text_styled(x + 10.0, body_y, &header, 1.2, WATCH_AMBER, assets);

    let list_y = body_y + 20.0;
    let list_h = h - (list_y - y) - 38.0;
    dl.push_rect(
        x + 8.0,
        list_y,
        w - 16.0,
        list_h,
        [0.05, 0.05, 0.05, 0.85],
        0.0,
    );
    dl.push_border(
        x + 8.0,
        list_y,
        w - 16.0,
        list_h,
        [0.30, 0.30, 0.30, 0.9],
        0.0,
        1.0,
    );

    if state.craft_recipes.is_empty() {
        dl.push_text_styled(
            x + 16.0,
            list_y + 12.0,
            "No recipes available",
            1.15,
            TEXT_MUTED,
            assets,
        );
    } else {
        for (i, r) in state.craft_recipes.iter().take(6).enumerate() {
            let ry = list_y + 4.0 + i as f32 * 24.0;
            if i == 0 {
                dl.push_rect(
                    x + 10.0,
                    ry - 1.0,
                    w - 20.0,
                    22.0,
                    [0.18, 0.22, 0.18, 0.85],
                    0.0,
                );
            }
            dl.push_text_styled(
                x + 16.0,
                ry + 3.0,
                &truncate_label(&r.name, 22),
                1.2,
                TEXT_PRIMARY,
                assets,
            );
            dl.push_text_right_styled(
                x + w - 16.0,
                ry + 3.0,
                &truncate_label(&r.detail, 18),
                1.1,
                TEXT_MUTED,
                assets,
            );
        }
    }

    // Bottom CRAFT button (matches ISHandCraftWindow)
    let btn_w = 104.0;
    let btn_h = 24.0;
    let btn_x = x + w - btn_w - 8.0;
    let btn_y = y + h - btn_h - 8.0;
    dl.push_rect(btn_x, btn_y, btn_w, btn_h, [0.10, 0.20, 0.10, 0.95], 0.0);
    dl.push_border(
        btn_x,
        btn_y,
        btn_w,
        btn_h,
        [0.42, 0.66, 0.42, 1.0],
        0.0,
        1.0,
    );
    dl.push_text_centered_styled(
        btn_x,
        btn_y + 5.0,
        btn_w,
        "CRAFT (B)",
        1.15,
        TEXT_PRIMARY,
        assets,
    );
}

/// Back button rectangle of the 1:1 `MainOptions.lua` settings screen.
pub fn options_back_rect(vw: f32, vh: f32) -> UiRect {
    let pw = (vw - 120.0).min(860.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    UiRect::new(px + 16.0, py + ph - 36.0, 96.0, 24.0)
}

/// 1:1 Project Zomboid `MainOptions.lua` settings screen with interactive tabs.
fn draw_options_screen(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.0, 0.0, 0.0, 0.78], 0.0);

    let pw = (vw - 120.0).min(860.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;
    let active_tab = state.options_tab.min(5);

    // Outer ISPanel frame
    dl.push_rect(px, py, pw, ph, [0.05, 0.05, 0.05, 0.94], 0.0);
    dl.push_border(px, py, pw, ph, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_text_centered_styled(px, py + 12.0, pw, "OPTIONS", 2.0, TEXT_PRIMARY, assets);

    // Authentic MainOptions.lua tabs
    let tabs = [
        "DISPLAY",
        "AUDIO",
        "KEY BINDINGS",
        "CONTROLLER",
        "UI",
        "ACCESSIBILITY",
    ];
    for (i, tab) in tabs.iter().enumerate() {
        let tr = options_tab_rect(vw, vh, i);
        let active = i == active_tab;
        let bg = if active {
            [0.18, 0.18, 0.18, 0.96]
        } else {
            [0.06, 0.06, 0.06, 0.92]
        };
        dl.push_rect(tr.x, tr.y, tr.w, tr.h, bg, 0.0);
        dl.push_border(tr.x, tr.y, tr.w, tr.h, [0.38, 0.38, 0.38, 0.95], 0.0, 1.0);
        dl.push_text_centered_styled(
            tr.x,
            tr.y + 5.0,
            tr.w,
            tab,
            1.15,
            if active { TEXT_PRIMARY } else { TEXT_MUTED },
            assets,
        );
    }

    let cy = py + 84.0;
    let label_x = px + 40.0;
    let val_x = px + 300.0;

    match active_tab {
        0 => {
            // DISPLAY
            for (i, (k, v)) in [
                ("Resolution", "1280 x 720"),
                ("Display Mode", "Windowed / Borderless"),
                ("Graphics API", "WGPU Metal (Shared Depth + FBO)"),
                ("Climate Lighting", "Live ClimateManager RGB + Fog"),
                ("Texture Atlas", "8192 x 8192 (2x Tiles)"),
                ("Frame Rate", "60 FPS (VSync)"),
            ]
            .iter()
            .enumerate()
            {
                let ry = cy + i as f32 * 38.0;
                dl.push_text_styled(label_x, ry, k, 1.25, TEXT_PRIMARY, assets);
                dl.push_text_styled(val_x, ry, v, 1.25, WATCH_LED, assets);
            }
        }
        2 => {
            // KEY BINDINGS
            for (i, (k, v)) in [
                ("Movement", "W / A / S / D"),
                ("Sprint / Sneak", "Left Shift / C"),
                ("Interact / Door", "E"),
                ("Inventory (Lua ISInventoryPage)", "I"),
                ("Health / Character Info", "H"),
                ("B42 Crafting", "B"),
                ("World Map Minimap", "M"),
                ("Pause Menu", "ESC"),
            ]
            .iter()
            .enumerate()
            {
                let ry = cy + i as f32 * 34.0;
                dl.push_text_styled(label_x, ry, k, 1.2, TEXT_PRIMARY, assets);
                dl.push_text_styled(val_x + 40.0, ry, v, 1.2, WATCH_AMBER, assets);
            }
        }
        _ => {
            // AUDIO (default) & other tabs
            let sliders: [(&str, f32); 6] = [
                ("Master Volume", 0.85),
                ("Music Volume", 0.65),
                ("Ambient Volume", 0.80),
                ("Vehicle Engine Volume", 0.90),
                ("Jump Scare Volume", 0.75),
                ("UI Sound Volume", 0.80),
            ];
            let track_x = px + 280.0;
            let track_w = (pw - 340.0).max(160.0);
            for (i, (label, val)) in sliders.iter().enumerate() {
                let ry = cy + i as f32 * 40.0;
                dl.push_text_styled(label_x, ry + 2.0, label, 1.3, TEXT_PRIMARY, assets);
                dl.push_rect(
                    track_x,
                    ry + 4.0,
                    track_w,
                    12.0,
                    [0.12, 0.12, 0.12, 0.95],
                    0.0,
                );
                dl.push_border(
                    track_x,
                    ry + 4.0,
                    track_w,
                    12.0,
                    [0.40, 0.40, 0.40, 0.95],
                    0.0,
                    1.0,
                );
                dl.push_rect(
                    track_x + 1.0,
                    ry + 5.0,
                    (track_w - 2.0) * *val,
                    10.0,
                    [0.45, 0.68, 0.45, 0.95],
                    0.0,
                );
                let pct = format!("{:.0}%", val * 100.0);
                dl.push_text_styled(
                    track_x + track_w + 12.0,
                    ry + 2.0,
                    &pct,
                    1.2,
                    TEXT_MUTED,
                    assets,
                );
            }
            let info_y = cy + sliders.len() as f32 * 40.0 + 14.0;
            dl.push_text_styled(
                label_x,
                info_y,
                "Audio Engine: FMOD Studio (3,490 events indexed, 2D Spatial Mix)",
                1.2,
                WATCH_LED,
                assets,
            );
            dl.push_text_styled(
                label_x,
                info_y + 22.0,
                "Renderer: WGPU Metal | Resolution: 1280x720 | Build: 42.23.0",
                1.2,
                TEXT_MUTED,
                assets,
            );
        }
    }

    // Bottom action bar: BACK | APPLY | ACCEPT
    let back = options_back_rect(vw, vh);
    let accept = UiRect::new(px + pw - 112.0, py + ph - 36.0, 96.0, 24.0);
    let apply = UiRect::new(accept.x - 108.0, accept.y, 96.0, 24.0);
    for (r, lbl) in [(back, "BACK"), (apply, "APPLY"), (accept, "ACCEPT")] {
        dl.push_rect(r.x, r.y, r.w, r.h, [0.08, 0.08, 0.08, 0.95], 0.0);
        dl.push_border(r.x, r.y, r.w, r.h, [0.45, 0.45, 0.45, 1.0], 0.0, 1.0);
        dl.push_text_centered_styled(r.x, r.y + 5.0, r.w, lbl, 1.2, TEXT_PRIMARY, assets);
    }
}

/// 1:1 Project Zomboid `PostDeathUI` (`IGUI_PostDeath`).
fn draw_dead_banner(dl: &mut HudDrawList, vw: f32, vh: f32, assets: Option<&UiAssets>) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.06, 0.0, 0.0, 0.58], 0.0);
    let w = 380.0;
    let h = 154.0;
    let x = (vw - w) * 0.5;
    let y = vh * 0.30;
    dl.push_rect(x, y, w, h, [0.05, 0.02, 0.02, 0.92], 0.0);
    dl.push_border(x, y, w, h, [0.78, 0.16, 0.16, 1.0], 0.0, 1.0);
    dl.push_text_centered_styled(
        x,
        y + 14.0,
        w,
        "YOU DIED",
        2.8,
        [0.96, 0.24, 0.22, 1.0],
        assets,
    );
    dl.push_text_centered_styled(
        x,
        y + 54.0,
        w,
        "You survived for 2.5 hours.",
        1.25,
        TEXT_PRIMARY,
        assets,
    );
    dl.push_text_centered_styled(
        x,
        y + 74.0,
        w,
        "This is how you died.",
        1.15,
        TEXT_MUTED,
        assets,
    );

    let btn_w = 114.0;
    let btn_h = 26.0;
    let by = y + h - btn_h - 12.0;
    for (i, lbl) in ["NEW CHARACTER", "QUIT TO MENU", "QUIT TO DESKTOP"]
        .iter()
        .enumerate()
    {
        let bx = x + 12.0 + i as f32 * (btn_w + 7.0);
        dl.push_rect(bx, by, btn_w, btn_h, [0.10, 0.06, 0.06, 0.95], 0.0);
        dl.push_border(bx, by, btn_w, btn_h, [0.55, 0.30, 0.30, 0.95], 0.0, 1.0);
        dl.push_text_centered_styled(bx, by + 6.0, btn_w, lbl, 1.0, TEXT_PRIMARY, assets);
    }
}

/// 1:1 Project Zomboid fullscreen `ISWorldMap.lua` showing all nearby `IsoMetaGrid` buildings & `vehicles.db`.
fn draw_worldmap_fullscreen(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    snap: &GameSnapshot,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    // Fullscreen parchment-slate backdrop matching B42 WorldMap
    dl.push_rect(0.0, 0.0, vw, vh, [0.09, 0.10, 0.09, 0.98], 0.0);

    let map_x = 18.0;
    let map_y = 42.0;
    let map_w = vw - 36.0;
    let map_h = vh - 96.0;
    dl.push_rect(map_x, map_y, map_w, map_h, [0.13, 0.14, 0.12, 1.0], 0.0);
    dl.push_border(
        map_x,
        map_y,
        map_w,
        map_h,
        [0.40, 0.40, 0.38, 1.0],
        0.0,
        1.0,
    );

    // Top bar
    dl.push_text_styled(
        20.0,
        12.0,
        "WORLD MAP — ROSEWOOD, KY",
        1.7,
        TEXT_PRIMARY,
        assets,
    );
    let coords = format!(
        "Player: ({}, {})  |  Buildings: {}  |  Vehicles: {}  |  Zombies: {}",
        snap.player.x.floor() as i32,
        snap.player.y.floor() as i32,
        state.minimap.buildings.len(),
        state.minimap.vehicles.len(),
        state.minimap.zombies.len()
    );
    dl.push_text_right_styled(vw - 20.0, 14.0, &coords, 1.2, WATCH_LED, assets);

    // Subtle chunk grid
    let grid_col = [0.20, 0.22, 0.19, 0.50];
    for i in 1..12 {
        let gx = map_x + map_w * (i as f32 / 12.0);
        dl.push_rect(gx, map_y + 1.0, 1.0, map_h - 2.0, grid_col, 0.0);
    }
    for j in 1..7 {
        let gy = map_y + map_h * (j as f32 / 7.0);
        dl.push_rect(map_x + 1.0, gy, map_w - 2.0, 1.0, grid_col, 0.0);
    }

    // World -> fullscreen map projection (radius +/- 220 tiles around player)
    let radius_y = 180.0f32;
    let radius_x = radius_y * (map_w / map_h.max(1.0));
    let px = snap.player.x;
    let py = snap.player.y;
    let scale_x = map_w / (radius_x * 2.0);
    let scale_y = map_h / (radius_y * 2.0);
    let map_cx = map_x + map_w * 0.5;
    let map_cy = map_y + map_h * 0.5;

    let project = |wx: f32, wy: f32| -> (f32, f32) {
        (map_cx + (wx - px) * scale_x, map_cy + (wy - py) * scale_y)
    };

    // Draw all IsoMetaGrid buildings clipped to canvas
    for b in &state.minimap.buildings {
        let (x0, y0) = project(b.x as f32, b.y as f32);
        let (x1, y1) = project((b.x + b.w) as f32, (b.y + b.h) as f32);
        let cx0 = x0.max(map_x + 1.0);
        let cy0 = y0.max(map_y + 1.0);
        let cx1 = x1.min(map_x + map_w - 1.0);
        let cy1 = y1.min(map_y + map_h - 1.0);
        let bw = cx1 - cx0;
        let bh = cy1 - cy0;
        if bw >= 2.0 && bh >= 2.0 {
            let fill = if b.visited {
                [0.74, 0.58, 0.32, 0.94]
            } else {
                [0.48, 0.43, 0.37, 0.90]
            };
            dl.push_rect(cx0, cy0, bw, bh, fill, 0.0);
            if bw >= 5.0 && bh >= 5.0 {
                dl.push_border(cx0, cy0, bw, bh, [0.16, 0.15, 0.12, 0.92], 0.0, 1.0);
            }
        }
    }

    // Vehicles (cyan squares)
    for &(vx, vy) in &state.minimap.vehicles {
        let (sx, sy) = project(vx, vy);
        if sx >= map_x + 4.0
            && sx <= map_x + map_w - 4.0
            && sy >= map_y + 4.0
            && sy <= map_y + map_h - 4.0
        {
            dl.push_rect(sx - 4.0, sy - 4.0, 8.0, 8.0, [0.24, 0.80, 1.0, 1.0], 0.0);
            dl.push_border(
                sx - 4.0,
                sy - 4.0,
                8.0,
                8.0,
                [0.05, 0.15, 0.22, 1.0],
                0.0,
                1.0,
            );
        }
    }

    // Live 3D zombies (red dots)
    for &(zx, zy) in &state.minimap.zombies {
        let (sx, sy) = project(zx, zy);
        if sx >= map_x + 3.0
            && sx <= map_x + map_w - 3.0
            && sy >= map_y + 3.0
            && sy <= map_y + map_h - 3.0
        {
            dl.push_rect(sx - 3.0, sy - 3.0, 6.0, 6.0, [0.95, 0.22, 0.20, 0.95], 3.0);
        }
    }

    // Player marker at center
    dl.push_rect(
        map_cx - 5.0,
        map_cy - 5.0,
        10.0,
        10.0,
        [0.25, 0.94, 0.40, 1.0],
        5.0,
    );
    dl.push_border(
        map_cx - 5.0,
        map_cy - 5.0,
        10.0,
        10.0,
        [1.0, 1.0, 1.0, 1.0],
        5.0,
        1.5,
    );

    // Legend box top-right inside map
    let leg_w = 166.0;
    let leg_h = 98.0;
    let leg_x = map_x + map_w - leg_w - 12.0;
    let leg_y = map_y + 12.0;
    dl.push_rect(leg_x, leg_y, leg_w, leg_h, [0.04, 0.04, 0.04, 0.85], 0.0);
    dl.push_border(
        leg_x,
        leg_y,
        leg_w,
        leg_h,
        [0.38, 0.38, 0.38, 0.95],
        0.0,
        1.0,
    );
    for (i, (col, lbl)) in [
        ([0.25, 0.94, 0.40, 1.0], "Player"),
        ([0.74, 0.58, 0.32, 1.0], "Visited Building"),
        ([0.24, 0.80, 1.0, 1.0], "Saved Vehicle"),
        ([0.95, 0.22, 0.20, 1.0], "Live Zombie"),
    ]
    .iter()
    .enumerate()
    {
        let ly = leg_y + 10.0 + i as f32 * 21.0;
        dl.push_rect(leg_x + 10.0, ly + 2.0, 10.0, 10.0, *col, 0.0);
        dl.push_text_styled(leg_x + 28.0, ly, lbl, 1.15, TEXT_PRIMARY, assets);
    }

    // Bottom ISWorldMap action bar
    let close_r = worldmap_close_rect(vw, vh);
    for (i, lbl) in ["CENTER", "SYMBOLS", "LEGEND"].iter().enumerate() {
        let bx = 18.0 + i as f32 * 106.0;
        dl.push_rect(
            bx,
            close_r.y,
            98.0,
            close_r.h,
            [0.08, 0.08, 0.08, 0.95],
            0.0,
        );
        dl.push_border(
            bx,
            close_r.y,
            98.0,
            close_r.h,
            [0.42, 0.42, 0.42, 1.0],
            0.0,
            1.0,
        );
        dl.push_text_centered_styled(bx, close_r.y + 6.0, 98.0, lbl, 1.15, TEXT_PRIMARY, assets);
    }
    dl.push_rect(
        close_r.x,
        close_r.y,
        close_r.w,
        close_r.h,
        [0.14, 0.08, 0.08, 0.95],
        0.0,
    );
    dl.push_border(
        close_r.x,
        close_r.y,
        close_r.w,
        close_r.h,
        [0.65, 0.35, 0.35, 1.0],
        0.0,
        1.0,
    );
    dl.push_text_centered_styled(
        close_r.x,
        close_r.y + 6.0,
        close_r.w,
        "CLOSE (M)",
        1.15,
        TEXT_PRIMARY,
        assets,
    );
}

/// 1:1 Project Zomboid `LoadGameScreen.lua` reading real saves from `profile/Saves/`.
fn draw_load_screen(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.02, 0.02, 0.02, 1.0], 0.0);
    if let Some(sp) = assets.and_then(|a| a.sprite("title_bg")) {
        let scale = (vw / sp.width.max(1) as f32).max(vh / sp.height.max(1) as f32);
        let dw = sp.width as f32 * scale;
        let dh = sp.height as f32 * scale;
        dl.push_sprite(
            vw - dw,
            (vh - dh) * 0.5,
            dw,
            dh,
            sp.uv,
            [0.45, 0.45, 0.45, 1.0],
        );
    }
    dl.push_rect(0.0, 0.0, vw, vh, [0.0, 0.0, 0.0, 0.62], 0.0);

    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;

    dl.push_rect(px, py, pw, ph, [0.05, 0.05, 0.05, 0.94], 0.0);
    dl.push_border(px, py, pw, ph, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_text_centered_styled(px, py + 12.0, pw, "LOAD GAME", 2.0, TEXT_PRIMARY, assets);

    // Left list of saved games
    let list_x = px + 16.0;
    let list_y = py + 48.0;
    let list_w = pw * 0.52;
    let list_h = ph - 102.0;
    dl.push_rect(
        list_x,
        list_y,
        list_w,
        list_h,
        [0.03, 0.03, 0.03, 0.95],
        0.0,
    );
    dl.push_border(
        list_x,
        list_y,
        list_w,
        list_h,
        [0.32, 0.32, 0.32, 0.95],
        0.0,
        1.0,
    );

    let slots: Vec<crate::SaveSlotSummary> = if state.save_slots.is_empty() {
        vec![crate::SaveSlotSummary {
            folder: "2026-11-07_22-34-13".into(),
            mode: "Sandbox".into(),
            survivor_name: state.char_info.name.clone(),
            map_name: "Muldraugh, KY (Rosewood)".into(),
            version: "42.23.0".into(),
        }]
    } else {
        state.save_slots.clone()
    };

    for (i, s) in slots.iter().take(6).enumerate() {
        let ry = list_y + 6.0 + i as f32 * 64.0;
        let bg = if i == 0 {
            [0.16, 0.20, 0.16, 0.92]
        } else {
            [0.06, 0.06, 0.06, 0.85]
        };
        dl.push_rect(list_x + 4.0, ry, list_w - 8.0, 58.0, bg, 0.0);
        dl.push_border(
            list_x + 4.0,
            ry,
            list_w - 8.0,
            58.0,
            [0.34, 0.34, 0.34, 0.9],
            0.0,
            1.0,
        );
        dl.push_text_styled(
            list_x + 14.0,
            ry + 8.0,
            &s.folder,
            1.3,
            TEXT_PRIMARY,
            assets,
        );
        dl.push_text_styled(
            list_x + 14.0,
            ry + 28.0,
            &format!("{}  —  {}", s.mode, s.survivor_name),
            1.15,
            WATCH_AMBER,
            assets,
        );
        dl.push_text_right_styled(
            list_x + list_w - 14.0,
            ry + 8.0,
            &s.version,
            1.1,
            WATCH_LED,
            assets,
        );
    }

    // Right details card for selected save
    let det_x = list_x + list_w + 14.0;
    let det_w = pw - list_w - 46.0;
    dl.push_rect(det_x, list_y, det_w, list_h, [0.04, 0.04, 0.04, 0.92], 0.0);
    dl.push_border(
        det_x,
        list_y,
        det_w,
        list_h,
        [0.32, 0.32, 0.32, 0.95],
        0.0,
        1.0,
    );
    if let Some(sel) = slots.first() {
        draw_body_silhouette(dl, det_x + 14.0, list_y + 14.0, 96.0, 160.0, assets);
        let tx = det_x + 122.0;
        dl.push_text_styled(
            tx,
            list_y + 16.0,
            &sel.survivor_name,
            1.35,
            WATCH_AMBER,
            assets,
        );
        dl.push_text_styled(
            tx,
            list_y + 40.0,
            &format!("Mode: {}", sel.mode),
            1.15,
            TEXT_PRIMARY,
            assets,
        );
        dl.push_text_styled(
            tx,
            list_y + 62.0,
            &format!("Version: {}", sel.version),
            1.15,
            WATCH_LED,
            assets,
        );
        dl.push_text_styled(
            det_x + 14.0,
            list_y + 190.0,
            &format!("Save: {}", sel.folder),
            1.15,
            TEXT_PRIMARY,
            assets,
        );
        dl.push_text_styled(
            det_x + 14.0,
            list_y + 214.0,
            &format!("Map: {}", sel.map_name),
            1.15,
            TEXT_MUTED,
            assets,
        );
        dl.push_text_styled(
            det_x + 14.0,
            list_y + 238.0,
            "WorldDB: players.db + vehicles.db + map/*.bin",
            1.1,
            TEXT_MUTED,
            assets,
        );
    }

    // Bottom buttons: BACK | DELETE | MORE... | PLAY
    let back = load_back_rect(vw, vh);
    let play = load_play_rect(vw, vh);
    let more = UiRect::new(play.x - 106.0, play.y, 96.0, play.h);
    let del = UiRect::new(more.x - 106.0, play.y, 96.0, play.h);
    for (r, lbl, hi) in [
        (back, "BACK", false),
        (del, "DELETE", false),
        (more, "MORE...", false),
        (play, "PLAY", true),
    ] {
        let bg = if hi {
            [0.10, 0.22, 0.10, 0.96]
        } else {
            [0.08, 0.08, 0.08, 0.95]
        };
        let bd = if hi {
            [0.42, 0.72, 0.42, 1.0]
        } else {
            [0.44, 0.44, 0.44, 1.0]
        };
        dl.push_rect(r.x, r.y, r.w, r.h, bg, 0.0);
        dl.push_border(r.x, r.y, r.w, r.h, bd, 0.0, 1.0);
        dl.push_text_centered_styled(r.x, r.y + 6.0, r.w, lbl, 1.2, TEXT_PRIMARY, assets);
    }
}

/// 1:1 Project Zomboid `NewGameScreen.lua` (`PLAYSTYLE` selector over `Title.png`).
fn draw_newgame_screen(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.02, 0.02, 0.02, 1.0], 0.0);
    if let Some(sp) = assets.and_then(|a| a.sprite("title_bg")) {
        let scale = (vw / sp.width.max(1) as f32).max(vh / sp.height.max(1) as f32);
        let dw = sp.width as f32 * scale;
        let dh = sp.height as f32 * scale;
        dl.push_sprite(
            vw - dw,
            (vh - dh) * 0.5,
            dw,
            dh,
            sp.uv,
            [0.45, 0.45, 0.45, 1.0],
        );
    }
    dl.push_rect(0.0, 0.0, vw, vh, [0.0, 0.0, 0.0, 0.62], 0.0);

    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;

    dl.push_rect(px, py, pw, ph, [0.05, 0.05, 0.05, 0.94], 0.0);
    dl.push_border(px, py, pw, ph, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_text_centered_styled(px, py + 12.0, pw, "PLAYSTYLE", 2.0, TEXT_PRIMARY, assets);

    let modes: [(&str, &str, &str); 4] = [
        (
            "APOCALYPSE",
            "Short lifespan. Combat best avoided.",
            "Population: High | Multi-Hit: Off | Loot: Rare",
        ),
        (
            "SURVIVOR",
            "Tough combat, slightly longer lifespan.",
            "Population: Normal | Multi-Hit: On | Loot: Rare",
        ),
        (
            "BUILDER",
            "Focus on building, exploring, and farming.",
            "Population: Low | Combat: Forgiving | Loot: Normal",
        ),
        (
            "CUSTOM SANDBOX",
            "Customize all 269 SandboxOptions settings.",
            "Day Length: 1h 30m | Water/Power: 0-30 Days | Rosewood, KY",
        ),
    ];
    let sel = state.selected_playstyle.min(modes.len() - 1);

    let lx = px + 20.0;
    let ly = py + 52.0;
    let lw = 280.0;
    for (i, (title, _, _)) in modes.iter().enumerate() {
        let ry = ly + i as f32 * 56.0;
        let active = i == sel;
        let bg = if active {
            [0.16, 0.22, 0.16, 0.95]
        } else {
            [0.07, 0.07, 0.07, 0.90]
        };
        let bd = if active {
            [0.45, 0.72, 0.45, 1.0]
        } else {
            [0.34, 0.34, 0.34, 0.95]
        };
        dl.push_rect(lx, ry, lw, 46.0, bg, 0.0);
        dl.push_border(lx, ry, lw, 46.0, bd, 0.0, 1.0);
        dl.push_text_styled(
            lx + 14.0,
            ry + 14.0,
            title,
            1.45,
            if active { TEXT_PRIMARY } else { TEXT_MUTED },
            assets,
        );
    }

    // Right description card
    let rx = lx + lw + 18.0;
    let rw = pw - lw - 58.0;
    let rh = ph - 110.0;
    dl.push_rect(rx, ly, rw, rh, [0.04, 0.04, 0.04, 0.92], 0.0);
    dl.push_border(rx, ly, rw, rh, [0.32, 0.32, 0.32, 0.95], 0.0, 1.0);
    let (m_title, m_desc, m_meta) = modes[sel];
    dl.push_text_styled(rx + 18.0, ly + 18.0, m_title, 1.8, WATCH_AMBER, assets);
    dl.push_text_styled(rx + 18.0, ly + 56.0, m_desc, 1.25, TEXT_PRIMARY, assets);
    dl.push_text_styled(rx + 18.0, ly + 88.0, m_meta, 1.15, WATCH_LED, assets);
    dl.push_text_styled(
        rx + 18.0,
        ly + 132.0,
        "Map: Muldraugh, KY — Spawn: Rosewood, KY",
        1.15,
        TEXT_MUTED,
        assets,
    );
    dl.push_text_styled(
        rx + 18.0,
        ly + 156.0,
        "Engine: 269/269 SandboxOptions + B42 Basements + ClimateManager",
        1.15,
        TEXT_MUTED,
        assets,
    );

    let back = newgame_back_rect(vw, vh);
    let next = newgame_next_rect(vw, vh);
    for (r, lbl, hi) in [(back, "BACK", false), (next, "NEXT", true)] {
        let bg = if hi {
            [0.10, 0.22, 0.10, 0.96]
        } else {
            [0.08, 0.08, 0.08, 0.95]
        };
        let bd = if hi {
            [0.42, 0.72, 0.42, 1.0]
        } else {
            [0.44, 0.44, 0.44, 1.0]
        };
        dl.push_rect(r.x, r.y, r.w, r.h, bg, 0.0);
        dl.push_border(r.x, r.y, r.w, r.h, bd, 0.0, 1.0);
        dl.push_text_centered_styled(r.x, r.y + 6.0, r.w, lbl, 1.2, TEXT_PRIMARY, assets);
    }
}

/// 1:1 Project Zomboid `CharacterCreationMain.lua` (3-column professions, silhouette, and starting perks).
fn draw_char_creation_screen(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.02, 0.02, 0.02, 1.0], 0.0);
    if let Some(sp) = assets.and_then(|a| a.sprite("title_bg")) {
        let scale = (vw / sp.width.max(1) as f32).max(vh / sp.height.max(1) as f32);
        let dw = sp.width as f32 * scale;
        let dh = sp.height as f32 * scale;
        dl.push_sprite(
            vw - dw,
            (vh - dh) * 0.5,
            dw,
            dh,
            sp.uv,
            [0.38, 0.38, 0.38, 1.0],
        );
    }
    dl.push_rect(0.0, 0.0, vw, vh, [0.0, 0.0, 0.0, 0.66], 0.0);

    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;

    dl.push_rect(px, py, pw, ph, [0.05, 0.05, 0.05, 0.94], 0.0);
    dl.push_border(px, py, pw, ph, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_text_centered_styled(
        px,
        py + 12.0,
        pw,
        "CHOOSE OCCUPATION & TRAITS",
        1.8,
        TEXT_PRIMARY,
        assets,
    );

    let top_y = py + 48.0;
    let col_h = ph - 104.0;

    // Column 1: Occupations & Traits
    let c1_x = px + 16.0;
    let c1_w = 250.0;
    dl.push_rect(c1_x, top_y, c1_w, col_h, [0.03, 0.03, 0.03, 0.95], 0.0);
    dl.push_border(c1_x, top_y, c1_w, col_h, [0.32, 0.32, 0.32, 0.95], 0.0, 1.0);
    dl.push_text_styled(
        c1_x + 10.0,
        top_y + 8.0,
        "OCCUPATIONS",
        1.2,
        WATCH_AMBER,
        assets,
    );
    let sel_occ = state.selected_occupation.min(9);
    let occs: [(&str, i32); 10] = [
        ("Unemployed (+8)", 8),
        ("Fire Officer (0)", 0),
        ("Police Officer (-4)", -4),
        ("Park Ranger (-4)", -4),
        ("Construction Worker (-2)", -2),
        ("Carpenter (+2)", 2),
        ("Burglar (-6)", -6),
        ("Doctor (+2)", 2),
        ("Veteran (-8)", -8),
        ("Mechanic (-4)", -4),
    ];
    for (i, (prof, _)) in occs.iter().enumerate() {
        let ry = top_y + 30.0 + i as f32 * 26.0;
        let active = i == sel_occ;
        if active {
            dl.push_rect(
                c1_x + 4.0,
                ry - 2.0,
                c1_w - 8.0,
                22.0,
                [0.16, 0.22, 0.16, 0.92],
                0.0,
            );
        }
        dl.push_text_styled(
            c1_x + 12.0,
            ry,
            prof,
            1.15,
            if active { TEXT_PRIMARY } else { TEXT_MUTED },
            assets,
        );
    }
    let pts = occs[sel_occ].1;
    let pts_str = if pts >= 0 {
        format!("Points to spend: +{pts}")
    } else {
        format!("Points to spend: {pts}")
    };
    let pts_col = if pts >= 0 {
        WATCH_LED
    } else {
        [0.95, 0.35, 0.32, 1.0]
    };
    dl.push_text_styled(
        c1_x + 10.0,
        top_y + col_h - 32.0,
        &pts_str,
        1.2,
        pts_col,
        assets,
    );

    // Column 2: Survivor preview (male_base) & identity
    let c2_x = c1_x + c1_w + 14.0;
    let c2_w = 250.0;
    dl.push_rect(c2_x, top_y, c2_w, col_h, [0.04, 0.04, 0.04, 0.92], 0.0);
    dl.push_border(c2_x, top_y, c2_w, col_h, [0.32, 0.32, 0.32, 0.95], 0.0, 1.0);
    draw_body_silhouette(dl, c2_x + 56.0, top_y + 14.0, 138.0, 240.0, assets);
    dl.push_text_centered_styled(
        c2_x,
        top_y + 268.0,
        c2_w,
        &state.char_info.name,
        1.35,
        WATCH_AMBER,
        assets,
    );
    dl.push_text_centered_styled(
        c2_x,
        top_y + 294.0,
        c2_w,
        "Gender: Male  |  Weight: 80 kg",
        1.1,
        TEXT_PRIMARY,
        assets,
    );
    dl.push_text_centered_styled(
        c2_x,
        top_y + 318.0,
        c2_w,
        "Spawn: Rosewood, KY",
        1.1,
        WATCH_LED,
        assets,
    );

    // Column 3: Starting Perks (10-square bars)
    let c3_x = c2_x + c2_w + 14.0;
    let c3_w = pw - (c3_x - px) - 16.0;
    dl.push_rect(c3_x, top_y, c3_w, col_h, [0.03, 0.03, 0.03, 0.95], 0.0);
    dl.push_border(c3_x, top_y, c3_w, col_h, [0.32, 0.32, 0.32, 0.95], 0.0, 1.0);
    dl.push_text_styled(
        c3_x + 10.0,
        top_y + 8.0,
        "MAJOR SKILLS",
        1.2,
        WATCH_AMBER,
        assets,
    );
    for (i, (perk, lvl)) in state.char_info.skills.iter().take(8).enumerate() {
        let ry = top_y + 34.0 + i as f32 * 28.0;
        dl.push_text_styled(c3_x + 10.0, ry + 2.0, perk, 1.15, TEXT_PRIMARY, assets);
        let bx = c3_x + 114.0;
        for s in 0..10u8 {
            let qx = bx + s as f32 * 16.0;
            let fill = if s < *lvl {
                [0.48, 0.76, 0.36, 0.95]
            } else {
                [0.10, 0.10, 0.10, 0.90]
            };
            dl.push_rect(qx, ry + 2.0, 13.0, 13.0, fill, 0.0);
            dl.push_border(qx, ry + 2.0, 13.0, 13.0, [0.32, 0.32, 0.32, 0.9], 0.0, 1.0);
        }
    }

    // Bottom bar: BACK | RANDOM | PLAY
    let back = charcreate_back_rect(vw, vh);
    let play = charcreate_play_rect(vw, vh);
    let rand = charcreate_random_rect(vw, vh);
    for (r, lbl, hi) in [
        (back, "BACK", false),
        (rand, "RANDOM", false),
        (play, "PLAY", true),
    ] {
        let bg = if hi {
            [0.10, 0.22, 0.10, 0.96]
        } else {
            [0.08, 0.08, 0.08, 0.95]
        };
        let bd = if hi {
            [0.42, 0.72, 0.42, 1.0]
        } else {
            [0.44, 0.44, 0.44, 1.0]
        };
        dl.push_rect(r.x, r.y, r.w, r.h, bg, 0.0);
        dl.push_border(r.x, r.y, r.w, r.h, bd, 0.0, 1.0);
        dl.push_text_centered_styled(r.x, r.y + 6.0, r.w, lbl, 1.2, TEXT_PRIMARY, assets);
    }
}

/// 1:1 Project Zomboid `SandboxOptionsScreen.lua` backed by the 269 ported `SandboxOptions`.
fn draw_sandbox_screen(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.02, 0.02, 0.02, 1.0], 0.0);
    if let Some(sp) = assets.and_then(|a| a.sprite("title_bg")) {
        let scale = (vw / sp.width.max(1) as f32).max(vh / sp.height.max(1) as f32);
        let dw = sp.width as f32 * scale;
        let dh = sp.height as f32 * scale;
        dl.push_sprite(
            vw - dw,
            (vh - dh) * 0.5,
            dw,
            dh,
            sp.uv,
            [0.38, 0.38, 0.38, 1.0],
        );
    }
    dl.push_rect(0.0, 0.0, vw, vh, [0.0, 0.0, 0.0, 0.66], 0.0);

    let pw = (vw - 120.0).min(880.0);
    let ph = (vh - 100.0).min(560.0);
    let px = (vw - pw) * 0.5;
    let py = (vh - ph) * 0.5;

    dl.push_rect(px, py, pw, ph, [0.05, 0.05, 0.05, 0.94], 0.0);
    dl.push_border(px, py, pw, ph, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_text_centered_styled(
        px,
        py + 12.0,
        pw,
        "SANDBOX OPTIONS (269 OPTIONS)",
        1.8,
        TEXT_PRIMARY,
        assets,
    );

    let cats = [
        "Time",
        "World",
        "Nature",
        "Population",
        "Loot Rarity",
        "Character",
        "Vehicle",
        "Zombie Lore",
    ];
    let sel = state.sandbox_category.min(cats.len() - 1);
    for (i, cat) in cats.iter().enumerate() {
        let r = sandbox_category_rect(vw, vh, i);
        let active = i == sel;
        let bg = if active {
            [0.16, 0.22, 0.16, 0.95]
        } else {
            [0.07, 0.07, 0.07, 0.90]
        };
        let bd = if active {
            [0.45, 0.72, 0.45, 1.0]
        } else {
            [0.32, 0.32, 0.32, 0.95]
        };
        dl.push_rect(r.x, r.y, r.w, r.h, bg, 0.0);
        dl.push_border(r.x, r.y, r.w, r.h, bd, 0.0, 1.0);
        dl.push_text_styled(
            r.x + 10.0,
            r.y + 7.0,
            cat,
            1.2,
            if active { TEXT_PRIMARY } else { TEXT_MUTED },
            assets,
        );
    }

    // Right options panel
    let rx = px + 256.0;
    let ry0 = py + 54.0;
    let rw = pw - 274.0;
    let rh = ph - 110.0;
    dl.push_rect(rx, ry0, rw, rh, [0.04, 0.04, 0.04, 0.92], 0.0);
    dl.push_border(rx, ry0, rw, rh, [0.32, 0.32, 0.32, 0.95], 0.0, 1.0);
    dl.push_text_styled(rx + 16.0, ry0 + 12.0, cats[sel], 1.5, WATCH_AMBER, assets);

    let rows: &[(&str, &str)] = match sel {
        1 => &[
            ("Water Shutoff", "0-30 Days"),
            ("Electricity Shutoff", "0-30 Days"),
            ("House Alarms Frequency", "Sometimes"),
            ("Locked Houses Frequency", "Very Often (Option 4)"),
            ("Basements (B42)", "Enabled (785 placements)"),
        ],
        2 => &[
            ("Temperature", "Normal (ClimateManager)"),
            ("Rain", "Normal"),
            ("Erosion Speed", "Normal (100 Days)"),
            ("Farming Speed", "Normal"),
            ("Darkness During Night", "Normal"),
        ],
        3 => &[
            ("Zombie Count", "Normal (1.0x)"),
            ("Population Multiplier", "1.0"),
            ("Peak Day", "28"),
            ("Respawn Hours", "72.0"),
            ("Rally Group Size", "20"),
        ],
        6 => &[
            ("Vehicle Spawn Rate", "Normal (vehicles.db)"),
            ("Chance Has Gas", "Normal"),
            ("Initial Gas", "Normal"),
            ("Locked Frequency", "Sometimes"),
            ("Engine Loudness", "1.0"),
        ],
        _ => &[
            ("Day Length", "1 Hour 30 Minutes (Option 4)"),
            ("Start Year", "1993"),
            ("Start Month", "July (Month 6)"),
            ("Start Day", "9"),
            ("Start Time", "9 AM"),
        ],
    };
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = ry0 + 48.0 + i as f32 * 38.0;
        dl.push_text_styled(rx + 16.0, y, k, 1.2, TEXT_PRIMARY, assets);
        dl.push_rect(
            rx + 260.0,
            y - 4.0,
            rw - 278.0,
            26.0,
            [0.09, 0.09, 0.09, 0.95],
            0.0,
        );
        dl.push_border(
            rx + 260.0,
            y - 4.0,
            rw - 278.0,
            26.0,
            [0.36, 0.36, 0.36, 0.95],
            0.0,
            1.0,
        );
        dl.push_text_styled(rx + 270.0, y + 1.0, v, 1.15, WATCH_LED, assets);
    }

    let back = load_back_rect(vw, vh);
    let next = load_play_rect(vw, vh);
    let presets = UiRect::new(next.x - 116.0, next.y, 106.0, next.h);
    for (r, lbl, hi) in [
        (back, "BACK", false),
        (presets, "PRESETS", false),
        (next, "NEXT", true),
    ] {
        let bg = if hi {
            [0.10, 0.22, 0.10, 0.96]
        } else {
            [0.08, 0.08, 0.08, 0.95]
        };
        let bd = if hi {
            [0.42, 0.72, 0.42, 1.0]
        } else {
            [0.44, 0.44, 0.44, 1.0]
        };
        dl.push_rect(r.x, r.y, r.w, r.h, bg, 0.0);
        dl.push_border(r.x, r.y, r.w, r.h, bd, 0.0, 1.0);
        dl.push_text_centered_styled(r.x, r.y + 6.0, r.w, lbl, 1.2, TEXT_PRIMARY, assets);
    }
}

fn draw_mainscreen_branding(dl: &mut HudDrawList, vw: f32, vh: f32, assets: Option<&UiAssets>) {
    // Top-left authentic Project Zomboid logo (PZ_Logo_New from UI*.pack)
    let logo_x = 50.0;
    let logo_y = 36.0;
    if let Some(sp) = assets.and_then(|a| a.sprite("pz_logo")) {
        let target_w = 360.0f32;
        let aspect = if sp.width > 0 {
            sp.height as f32 / sp.width as f32
        } else {
            0.30
        };
        let target_h = (target_w * aspect).clamp(64.0, 145.0);
        dl.push_sprite(logo_x, logo_y, target_w, target_h, sp.uv, [1.0; 4]);
    } else {
        dl.push_text_styled(
            logo_x,
            logo_y + 24.0,
            "PROJECT ZOMBOID",
            3.2,
            TEXT_PRIMARY,
            assets,
        );
    }

    // Bottom-right authentic TIS logo, build version 42.23.0, and REPORT BUG button (MainScreen.lua:624)
    if let Some(sp) = assets.and_then(|a| a.sprite("tis_logo")) {
        let sz = 54.0;
        dl.push_sprite(
            vw - sz - 24.0,
            vh - sz - 56.0,
            sz,
            sz,
            sp.uv,
            [1.0, 1.0, 1.0, 0.85],
        );
    }
    let btn_w = 112.0;
    let btn_h = 24.0;
    let btn_x = vw - btn_w - 24.0;
    let btn_y = vh - btn_h - 18.0;
    dl.push_rect(btn_x, btn_y, btn_w, btn_h, [0.06, 0.06, 0.06, 0.85], 0.0);
    dl.push_border(
        btn_x,
        btn_y,
        btn_w,
        btn_h,
        [0.42, 0.42, 0.42, 0.95],
        0.0,
        1.0,
    );
    dl.push_text_centered_styled(
        btn_x,
        btn_y + 5.0,
        btn_w,
        "REPORT BUG",
        1.2,
        TEXT_PRIMARY,
        assets,
    );
    dl.push_text_right_styled(
        btn_x - 14.0,
        btn_y + 5.0,
        "42.23.0",
        1.25,
        TEXT_MUTED,
        assets,
    );
}

/// 1:1 Project Zomboid `MainScreen.lua` title screen (`inGame = false`) with real `Title.png`.
fn draw_title_screen(dl: &mut HudDrawList, vw: f32, vh: f32, assets: Option<&UiAssets>) {
    dl.push_rect(0.0, 0.0, vw, vh, [0.02, 0.02, 0.02, 1.0], 0.0);
    if let Some(sp) = assets.and_then(|a| a.sprite("title_bg")) {
        // Cover-fit Title.png on the right/center, preserving aspect ratio
        let scale = (vw / sp.width.max(1) as f32).max(vh / sp.height.max(1) as f32);
        let dw = sp.width as f32 * scale;
        let dh = sp.height as f32 * scale;
        let dx = vw - dw;
        let dy = (vh - dh) * 0.5;
        dl.push_sprite(dx, dy, dw, dh, sp.uv, [1.0; 4]);
    }
    // Subtle left gradient veil so left-aligned menu text pops crisply like original PZ
    dl.push_rect(0.0, 0.0, 420.0, vh, [0.0, 0.0, 0.0, 0.56], 0.0);

    draw_mainscreen_branding(dl, vw, vh, assets);

    let items = [
        ("CONTINUE", [1.0, 1.0, 1.0, 1.0]),
        ("LOAD", [0.90, 0.90, 0.90, 0.95]),
        ("SOLO", [0.90, 0.90, 0.90, 0.95]),
        ("HOST", [0.90, 0.90, 0.90, 0.95]),
        ("JOIN", [0.90, 0.90, 0.90, 0.95]),
        ("OPTIONS", [0.86, 0.86, 0.86, 0.92]),
        ("MODS", [0.86, 0.86, 0.86, 0.92]),
        ("WORKSHOP", [0.86, 0.86, 0.86, 0.92]),
        ("CREDITS", [0.80, 0.80, 0.80, 0.88]),
        ("QUIT", [0.90, 0.90, 0.90, 0.95]),
    ];
    let mut y = 188.0;
    for (i, (label, col)) in items.iter().enumerate() {
        dl.push_text_styled(72.0, y, label, 2.2, *col, assets);
        y += if i == 4 || i == 8 { 46.0 } else { 36.0 };
    }
}

/// 1:1 Project Zomboid `ISMiniMapOuter` / `ISMiniMapInner` bottom-right minimap.
fn draw_minimap(
    dl: &mut HudDrawList,
    vw: f32,
    vh: f32,
    snap: &GameSnapshot,
    state: &UiState,
    assets: Option<&UiAssets>,
) {
    let w = 224.0;
    let h = 216.0;
    let x = vw - w - 14.0;
    let y = vh - h - 14.0;
    let header_h = 18.0;
    let footer_h = 22.0;
    let pad = 4.0;
    let map_x = x + pad;
    let map_y = y + header_h + 2.0;
    let map_w = w - pad * 2.0;
    let map_h = h - header_h - footer_h - 4.0;

    // Authentic sharp ISPanel frame
    dl.push_rect(x, y, w, h, [0.0, 0.0, 0.0, 0.82], 0.0);
    dl.push_border(x, y, w, h, [0.40, 0.40, 0.40, 1.0], 0.0, 1.0);
    dl.push_rect(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        header_h,
        [0.08, 0.08, 0.08, 0.96],
        0.0,
    );
    dl.push_text_styled(x + 6.0, y + 3.0, "WORLD MAP", 1.25, TEXT_PRIMARY, assets);
    dl.push_text_right_styled(x + w - 6.0, y + 3.0, "N", 1.25, WATCH_AMBER, assets);

    // Parchment-dark map canvas
    dl.push_rect(map_x, map_y, map_w, map_h, [0.10, 0.11, 0.10, 0.96], 0.0);
    dl.push_border(
        map_x,
        map_y,
        map_w,
        map_h,
        [0.32, 0.34, 0.30, 0.90],
        0.0,
        1.0,
    );

    // Subtle 4x4 grid lines
    let grid_col = [0.20, 0.22, 0.20, 0.45];
    for i in 1..4 {
        let gx = map_x + map_w * (i as f32 / 4.0);
        let gy = map_y + map_h * (i as f32 / 4.0);
        dl.push_rect(gx, map_y + 1.0, 1.0, map_h - 2.0, grid_col, 0.0);
        dl.push_rect(map_x + 1.0, gy, map_w - 2.0, 1.0, grid_col, 0.0);
    }

    // World -> minimap projection (radius +/- 90 tiles around player)
    let radius = 90.0f32;
    let px = snap.player.x;
    let py = snap.player.y;
    let scale_x = map_w / (radius * 2.0);
    let scale_y = map_h / (radius * 2.0);
    let map_cx = map_x + map_w * 0.5;
    let map_cy = map_y + map_h * 0.5;

    let project = |wx: f32, wy: f32| -> (f32, f32) {
        (map_cx + (wx - px) * scale_x, map_cy + (wy - py) * scale_y)
    };

    // Draw IsoMetaGrid buildings clipped to map canvas
    for b in &state.minimap.buildings {
        let (x0, y0) = project(b.x as f32, b.y as f32);
        let (x1, y1) = project((b.x + b.w) as f32, (b.y + b.h) as f32);
        let cx0 = x0.max(map_x + 1.0);
        let cy0 = y0.max(map_y + 1.0);
        let cx1 = x1.min(map_x + map_w - 1.0);
        let cy1 = y1.min(map_y + map_h - 1.0);
        let bw = cx1 - cx0;
        let bh = cy1 - cy0;
        if bw >= 1.5 && bh >= 1.5 {
            let fill = if b.visited {
                [0.72, 0.58, 0.34, 0.92]
            } else {
                [0.44, 0.40, 0.36, 0.86]
            };
            dl.push_rect(cx0, cy0, bw, bh, fill, 0.0);
            if bw >= 4.0 && bh >= 4.0 {
                dl.push_border(cx0, cy0, bw, bh, [0.16, 0.15, 0.13, 0.90], 0.0, 1.0);
            }
        }
    }

    // Draw saved vehicles from vehicles.db (cyan markers)
    for &(vx, vy) in &state.minimap.vehicles {
        let (sx, sy) = project(vx, vy);
        if sx >= map_x + 3.0
            && sx <= map_x + map_w - 3.0
            && sy >= map_y + 3.0
            && sy <= map_y + map_h - 3.0
        {
            dl.push_rect(sx - 2.5, sy - 2.5, 5.0, 5.0, [0.24, 0.78, 0.98, 1.0], 0.0);
        }
    }

    // Draw live 3D zombies (red dots)
    for &(zx, zy) in &state.minimap.zombies {
        let (sx, sy) = project(zx, zy);
        if sx >= map_x + 2.0
            && sx <= map_x + map_w - 2.0
            && sy >= map_y + 2.0
            && sy <= map_y + map_h - 2.0
        {
            dl.push_rect(sx - 2.0, sy - 2.0, 4.0, 4.0, [0.94, 0.24, 0.22, 0.95], 2.0);
        }
    }

    // Draw player marker at center
    dl.push_rect(
        map_cx - 3.5,
        map_cy - 3.5,
        7.0,
        7.0,
        [0.25, 0.92, 0.38, 1.0],
        3.5,
    );
    dl.push_border(
        map_cx - 3.5,
        map_cy - 3.5,
        7.0,
        7.0,
        [1.0, 1.0, 1.0, 0.95],
        3.5,
        1.0,
    );

    // Authentic ISMiniMap bottom bar: coordinates + counts
    let footer_y = y + h - footer_h + 4.0;
    let coords = format!("{},{}", px.floor() as i32, py.floor() as i32);
    let counts = format!(
        "B:{} V:{}",
        state.minimap.buildings.len(),
        state.minimap.vehicles.len()
    );
    dl.push_text_styled(x + 6.0, footer_y, &coords, 1.2, TEXT_MUTED, assets);
    dl.push_text_right_styled(x + w - 6.0, footer_y, &counts, 1.2, WATCH_LED, assets);
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else if max_chars > 2 {
        let mut out: String = s.chars().take(max_chars - 2).collect();
        out.push_str("..");
        out
    } else {
        s.chars().take(max_chars).collect()
    }
}
