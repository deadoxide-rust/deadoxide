//! zombie.iso.IsoGridSquare, the wall cutaway mask: WHICH rectangle of which cutaway texture masks a wall, as a pure
//! decision. `DoCutawayShader` and `DoCutawayShaderSprite` of the original draw it with GL (`SpriteRenderer.setCutawayTexture`,
//! `renderWallTileOnly`, the shader binds); this module returns, in the original's order, what they would have set
//! (`CutawayPass`), and the caller draws. The five per-square cutaway flags (self, N, S, W, E) are plain inputs: whoever
//! decides them (`FBORenderCell`, `IsoGridSquare.getPlayerCutawayFlag`) is another slice.
//!
//! Proof: `sh tools/oracle.sh cutawaymask` runs the ORIGINAL `DoCutawayShader` / `DoCutawayShaderSprite` /
//! `hasCutawayCapableWallNorth/West` / `calculateCutawayOutlineAlpha` (the GL calls rewritten in the bytecode to a logging
//! probe) over the real tile definitions and compares with this module. NOT covered by that case (ported from the Java text
//! only): the gates `is_cutaway_*` and `circle_stencil_*` at the end of this file.
//!
//! Not ported here: the GL drawing, the vertex lighting colours, the blacked-out building fade, `DoCutawayShaderAttached`
//! (only its call arguments, `CutawayAttached`), the debug-options gates.

// The branches below keep the original's order and duplicated arms (`x = 956` twice in a row, ...) literally.
#![allow(clippy::if_same_then_else)]

use super::iso_directions::IsoDirections;
use super::iso_grid_square::IsoGridSquare;
use super::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use super::sprite_details::iso_flag_type::IsoFlagType;
use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;

/// The four textures `Texture.getSharedTexture` is asked for, in the original's order (tex_1 .. tex_4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CutawayTexture {
    /// media/wallcutaways.png
    WallCutaways,
    /// media/windowframe_cutaways.png
    WindowFrame1,
    /// media/windowframe_cutaways_2.png
    WindowFrame2,
    /// media/windowframe_cutaways_3.png
    WindowFrame3,
}

impl CutawayTexture {
    pub fn path(self) -> &'static str {
        match self {
            CutawayTexture::WallCutaways => "media/wallcutaways.png",
            CutawayTexture::WindowFrame1 => "media/windowframe_cutaways.png",
            CutawayTexture::WindowFrame2 => "media/windowframe_cutaways_2.png",
            CutawayTexture::WindowFrame3 => "media/windowframe_cutaways_3.png",
        }
    }
}

/// zombie.tileDepth.TileDepthMapManager.TileDepthPreset (the four the cutaway uses).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TileDepthPreset {
    NWall,
    NWWall,
    WWall,
    SEWall,
}

impl TileDepthPreset {
    pub fn name(self) -> &'static str {
        match self {
            TileDepthPreset::NWall => "NWall",
            TileDepthPreset::NWWall => "NWWall",
            TileDepthPreset::WWall => "WWall",
            TileDepthPreset::SEWall => "SEWall",
        }
    }
}

/// zombie.core.SpriteRenderer.WallShaderTexRender
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WallShaderTexRender {
    All,
    LeftOnly,
    RightOnly,
}

impl WallShaderTexRender {
    pub fn name(self) -> &'static str {
        match self {
            WallShaderTexRender::All => "All",
            WallShaderTexRender::LeftOnly => "LeftOnly",
            WallShaderTexRender::RightOnly => "RightOnly",
        }
    }
}

/// Which block of the original a pass comes from: the north wall (`dir` N or NW), the west wall (W or NW) or the SE corner.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CutawayEdge {
    N,
    W,
    SE,
}

/// The five per-square cutaway flags the original takes: bit 1 = the north wall of the square is cut away, bit 2 = the west
/// wall (`IsoGridSquare.getPlayerCutawayFlag` of the square itself and of its N, S, W, E neighbours).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CutawayFlags {
    pub self_: i32,
    pub n: i32,
    pub s: i32,
    pub w: i32,
    pub e: i32,
}

/// What `hasCutawayCapableWallNorth/West` answered for the neighbours the decision asks about. The original asks lazily; a
/// caller that builds this with `CutawayNeighbours::from_squares` asks all five (the only difference is a malformed
/// `GarageDoor` property, which throws in the original only when that branch is reached; none exists in the vanilla tile
/// definitions).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CutawayNeighbours {
    /// hasCutawayCapableWallNorth(squareE)
    pub north_of_e: bool,
    /// hasCutawayCapableWallNorth(squareW)
    pub north_of_w: bool,
    /// hasCutawayCapableWallWest(squareN)
    pub west_of_n: bool,
    /// hasCutawayCapableWallWest(squareS)
    pub west_of_s: bool,
    /// hasCutawayCapableWallNorth(this)
    pub north_of_self: bool,
}

impl CutawayNeighbours {
    /// `IsoGridSquare.getAdjacentSquare` N, S, W, E of the square and the square itself, through the two capability tests.
    pub fn from_squares(
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        this: &IsoGridSquare,
        n: Option<&IsoGridSquare>,
        s: Option<&IsoGridSquare>,
        w: Option<&IsoGridSquare>,
        e: Option<&IsoGridSquare>,
    ) -> Result<Self, String> {
        Ok(CutawayNeighbours {
            north_of_e: has_cutaway_capable_wall_north(sm, alias, e)?,
            north_of_w: has_cutaway_capable_wall_north(sm, alias, w)?,
            west_of_n: has_cutaway_capable_wall_west(sm, alias, n)?,
            west_of_s: has_cutaway_capable_wall_west(sm, alias, s)?,
            north_of_self: has_cutaway_capable_wall_north(sm, alias, Some(this))?,
        })
    }
}

/// zombie.iso.IsoGridSquare.hasCutawayCapableWallNorth: `Err` is the NumberFormatException of a malformed `GarageDoor`.
pub fn has_cutaway_capable_wall_north(
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    square: Option<&IsoGridSquare>,
) -> Result<bool, String> {
    let Some(square) = square else {
        return Ok(false);
    };
    if square.has(IsoFlagType::WallSE) {
        return Ok(false);
    }
    let mut wall_like = (square.get_wall(sm, true).is_some() || square.has(IsoFlagType::WindowN))
        && (square.has(IsoFlagType::WallN)
            || square.has(IsoFlagType::WallNW)
            || square.has(IsoFlagType::DoorWallN)
            || square.has(IsoFlagType::WindowN));
    if !wall_like {
        wall_like = square.get_garage_door(sm, alias, true)?.is_some();
    }
    Ok(wall_like)
}

/// zombie.iso.IsoGridSquare.hasCutawayCapableWallWest: `Err` is the NumberFormatException of a malformed `GarageDoor`.
pub fn has_cutaway_capable_wall_west(
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    square: Option<&IsoGridSquare>,
) -> Result<bool, String> {
    let Some(square) = square else {
        return Ok(false);
    };
    if square.has(IsoFlagType::WallSE) {
        return Ok(false);
    }
    let mut wall_like = (square.get_wall(sm, false).is_some() || square.has(IsoFlagType::WindowW))
        && (square.has(IsoFlagType::WallW)
            || square.has(IsoFlagType::WallNW)
            || square.has(IsoFlagType::DoorWallW)
            || square.has(IsoFlagType::WindowW));
    if !wall_like {
        wall_like = square.get_garage_door(sm, alias, false)?.is_some();
    }
    Ok(wall_like)
}

/// zombie.iso.IsoGridSquare.calculateCutawayOutlineAlpha: `window_target_alpha` is the `targetAlpha` of the player's render
/// info of the window on that edge of the square (`None` when the square has no window there).
pub fn calculate_cutaway_outline_alpha(window_target_alpha: Option<f32>) -> f32 {
    let mut outline_alpha = 0.35f32;
    if let Some(target) = window_target_alpha {
        let window_alpha = pz_math::clamp_01(target * 2.0);
        outline_alpha = pz_math::clamp(1.0 - window_alpha, 0.0, 0.35);
    }
    outline_alpha
}

/// The properties of the wall object that `DoCutawayShader` reads (`obj.getProperties()`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CutawayWallObject<'a> {
    /// has the `GarageDoor` property: the door is drawn once with its own direction before the passes
    pub garage_door: bool,
    /// the `CutawayHint` property
    pub cutaway_hint: Option<&'a str>,
    /// the `WindowShape` property
    pub window_shape: Option<&'a str>,
}

impl<'a> CutawayWallObject<'a> {
    pub fn from_sprite(
        sm: &'a IsoSpriteManager,
        alias: &'a TilePropertyAliasMap,
        sprite: SpriteRef,
    ) -> Self {
        let props = &sm.sprite(sprite).properties;
        CutawayWallObject {
            garage_door: props.has_str(alias, pt::GARAGE_DOOR),
            cutaway_hint: props.get(alias, "CutawayHint"),
            window_shape: props.get(alias, "WindowShape"),
        }
    }
}

/// The door and window booleans the callers pass (`DoWallLightingNW/N/W`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CutawayDoorWindow {
    pub door_n: bool,
    pub door_w: bool,
    pub window_n: bool,
    pub window_w: bool,
}

/// The state `DoCutawayShader` reads besides its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CutawayGates {
    /// FBORenderCell.lowestCutawayObjectN == obj
    pub lowest_cutaway_object_n_is_obj: bool,
    /// FBORenderCell.lowestCutawayObjectW == obj
    pub lowest_cutaway_object_w_is_obj: bool,
    /// FBORenderCell.instance.renderWindowFrameOutline
    pub render_window_frame_outline: bool,
}

/// Which of the four shared textures loaded (`Texture.getSharedTexture` not null and `getID() != -1`), in the order of
/// `CutawayTexture`.
pub type CutawayTexturesLoaded = [bool; 4];

/// The call `DoCutawayShaderAttached` gets (the attached sprites are drawn through the same mask).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CutawayAttached {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub tex_render: WallShaderTexRender,
}

/// One drawn pass of `DoCutawayShader`: `setCutawayTexture(texture, x, y, w, h)`, the depth preset of `setCutawayTexture2`,
/// `setExtraWallShaderParams(tex_render)`, then `renderWallTileOnly(null, ...)` and the attached draw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CutawayPass {
    pub edge: CutawayEdge,
    pub texture: CutawayTexture,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub depth_preset: TileDepthPreset,
    pub tex_render: WallShaderTexRender,
    /// `obj.getRenderInfo(playerIndex).cutawayOutline = true` was executed in this pass (a door or window, gated).
    pub outline: bool,
    /// renderWindowFrameOutline: `obj.setAlpha(calculateCutawayOutlineAlpha(...))` before the draw, with
    /// the window on this edge: true = NORTH_SOUTH (the N pass), false = EAST_WEST (the W pass).
    pub outline_alpha_north_south: Option<bool>,
    /// !renderWindowFrameOutline (the SE pass: always).
    pub attached: Option<CutawayAttached>,
}

/// What `DoCutawayShader` did.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CutawayShaderResult {
    /// the four textures loaded: `obj.getRenderInfo(playerIndex).cutaway = true` was set (false: nothing ran)
    pub cutaway: bool,
    /// a garage door is first drawn with `renderWallTileOnly(dir, ...)`
    pub garage_door_prerender: bool,
    /// the passes in the original's order (empty for a `dir` other than N, NW, W, SE)
    pub passes: Vec<CutawayPass>,
}

const WIN_ROW: i32 = 226;

/// The `windowShape` branch both the N and the W pass share: (texture, y) for a shape 1..21, else `None` (tex2 and y stay).
fn window_shape_row(window_shape: &str) -> Option<(CutawayTexture, i32)> {
    let n = pz_math::try_parse_int(Some(window_shape), -1);
    if (1..=9).contains(&n) {
        Some((CutawayTexture::WindowFrame1, WIN_ROW * (n - 1)))
    } else if (10..=18).contains(&n) {
        Some((CutawayTexture::WindowFrame2, WIN_ROW * (n - 10)))
    } else if (19..=21).contains(&n) {
        Some((CutawayTexture::WindowFrame3, WIN_ROW * (n - 19)))
    } else {
        None
    }
}

/// zombie.iso.IsoGridSquare.DoCutawayShader: the choice of texture and source rectangle for each pass of a wall that is cut
/// away. `dir` N draws the north pass, W the west pass, NW both (north first), SE the corner pass; anything else draws
/// nothing (but still marks `cutaway`). One `tex2` is shared by the N and W passes of an NW call: a W pass that finds no
/// window frame of its own keeps the N pass's.
pub fn do_cutaway_shader(
    obj: CutawayWallObject<'_>,
    dir: IsoDirections,
    f: CutawayFlags,
    nb: CutawayNeighbours,
    dw: CutawayDoorWindow,
    gates: CutawayGates,
    textures: CutawayTexturesLoaded,
) -> CutawayShaderResult {
    let mut res = CutawayShaderResult::default();
    if !textures.iter().all(|t| *t) {
        return res;
    }
    res.cutaway = true;
    res.garage_door_prerender = obj.garage_door;
    let mut tex2 = CutawayTexture::WallCutaways;

    if dir == IsoDirections::N || dir == IsoDirections::NW {
        let mut x = 700;
        if f.self_ & 1 != 0 {
            if f.e & 1 == 0 && nb.north_of_e {
                x = 444;
            }
            if f.w & 1 == 0 && nb.north_of_w {
                x = 956;
            } else if f.n & 2 == 0 && nb.west_of_n {
                x = 956;
            }
        } else if f.e & 1 == 0 {
            x = 828;
        } else {
            x = 956;
        }
        let mut y = 0;
        let mut outline = false;
        if gates.lowest_cutaway_object_n_is_obj {
            if dw.door_n {
                outline = true;
                y = 904;
                match obj.cutaway_hint {
                    Some("DoubleDoorLeft") => y = 1130,
                    Some("DoubleDoorRight") => y = 1356,
                    Some("GarageDoorLeft") => {
                        x = 444;
                        y = 1808;
                    }
                    Some("GarageDoorMiddle") => {
                        x = 572;
                        y = 1808;
                    }
                    Some("GarageDoorRight") => {
                        x = 700;
                        y = 1808;
                    }
                    _ => {}
                }
            } else if dw.window_n {
                outline = true;
                y = WIN_ROW;
                match (obj.cutaway_hint, obj.window_shape) {
                    (Some("DoubleWindowLeft"), _) => y = 678,
                    (Some("DoubleWindowRight"), _) => y = 452,
                    (Some(_), _) => {}
                    (None, Some(shape)) => {
                        if let Some((t, row_y)) = window_shape_row(shape) {
                            tex2 = t;
                            y = row_y;
                        }
                    }
                    (None, None) => {}
                }
            }
        }
        let tex_render = if dir == IsoDirections::N {
            WallShaderTexRender::All
        } else {
            WallShaderTexRender::RightOnly
        };
        res.passes.push(CutawayPass {
            edge: CutawayEdge::N,
            texture: tex2,
            x,
            y,
            w: 66,
            h: 226,
            depth_preset: if dir == IsoDirections::N {
                TileDepthPreset::NWall
            } else {
                TileDepthPreset::NWWall
            },
            tex_render,
            outline,
            outline_alpha_north_south: (gates.render_window_frame_outline).then_some(true),
            attached: (!gates.render_window_frame_outline).then_some(CutawayAttached {
                x,
                y,
                w: 66,
                h: 226,
                tex_render,
            }),
        });
    }

    if dir == IsoDirections::W || dir == IsoDirections::NW {
        let mut x = 512;
        if f.s & 2 != 0 {
            if f.n & 2 == 0 && nb.west_of_n {
                x = 768;
            } else if f.w & 1 == 0 && nb.north_of_w {
                x = 768;
            } else if f.self_ & 1 == 0 && nb.north_of_self {
                x = 768;
            }
        } else if f.self_ & 2 == 0 {
            x = 896;
        } else if f.n & 2 == 0 && nb.west_of_n {
            x = 768;
        } else if nb.west_of_s {
            x = 256;
        } else if f.w & 1 == 0 && nb.north_of_w {
            x = 768;
        }
        let mut y = 0;
        let mut outline = false;
        if gates.lowest_cutaway_object_w_is_obj {
            if dw.door_w {
                outline = true;
                y = 904;
                match obj.cutaway_hint {
                    Some("GarageDoorLeft") => {
                        x = 0;
                        y = 1808;
                    }
                    Some("GarageDoorMiddle") => {
                        x = 128;
                        y = 1808;
                    }
                    Some("GarageDoorRight") => {
                        x = 256;
                        y = 1808;
                    }
                    Some("DoubleDoorLeft") => y = 1356,
                    Some("DoubleDoorRight") => y = 1130,
                    _ => {}
                }
            } else if dw.window_w {
                outline = true;
                y = WIN_ROW;
                match (obj.cutaway_hint, obj.window_shape) {
                    (Some("DoubleWindowLeft"), _) => y = 452,
                    (Some("DoubleWindowRight"), _) => y = 678,
                    (Some(_), _) => {}
                    (None, Some(shape)) => {
                        if let Some((t, row_y)) = window_shape_row(shape) {
                            tex2 = t;
                            y = row_y;
                        }
                    }
                    (None, None) => {}
                }
            }
        }
        let tex_render = if dir == IsoDirections::W {
            WallShaderTexRender::All
        } else {
            WallShaderTexRender::LeftOnly
        };
        res.passes.push(CutawayPass {
            edge: CutawayEdge::W,
            texture: tex2,
            x,
            y,
            w: 66,
            h: 226,
            depth_preset: if dir == IsoDirections::W {
                TileDepthPreset::WWall
            } else {
                TileDepthPreset::NWWall
            },
            tex_render,
            outline,
            outline_alpha_north_south: (gates.render_window_frame_outline).then_some(false),
            attached: (!gates.render_window_frame_outline).then_some(CutawayAttached {
                x,
                y,
                w: 66,
                h: 226,
                tex_render,
            }),
        });
    }

    if dir == IsoDirections::SE {
        let mut x = 1084;
        if f.w & 1 == 0 && nb.north_of_w {
            x = 1212;
        } else if f.n & 2 == 0 && nb.west_of_n {
            x = 1212;
        }
        res.passes.push(CutawayPass {
            edge: CutawayEdge::SE,
            texture: tex2,
            x,
            y: 0,
            w: 6,
            h: 196,
            depth_preset: TileDepthPreset::SEWall,
            tex_render: WallShaderTexRender::All,
            outline: false,
            outline_alpha_north_south: None,
            // the original passes 66x226 here (the 6x196 of the mask is not the attached call's size)
            attached: Some(CutawayAttached {
                x,
                y: 0,
                w: 66,
                h: 226,
                tex_render: WallShaderTexRender::All,
            }),
        });
    }
    res
}

/// What `DoCutawayShaderSprite` reads of the sprite.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CutawaySprite<'a> {
    /// IsoSprite.name
    pub name: &'a str,
    /// IsoSprite.isWallSE
    pub is_wall_se: bool,
    /// `sprite.getTextureForCurrentFrame(dir)`: width, height, offsetY; `None` = null (nothing is drawn)
    pub texture: Option<(i32, i32, f32)>,
}

/// One drawn pass of `DoCutawayShaderSprite`: always `wallcutaways.png`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CutawaySpritePass {
    pub edge: CutawayEdge,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// the `setCutawayTexture2` presets in the order set (the W pass of a WallSE sprite sets two)
    pub depth_presets: Vec<TileDepthPreset>,
    pub tex_render: WallShaderTexRender,
}

/// `sprite.name.replaceAll("(.*)_", "")`: every match of `(.*)_` (greedy within a line: `.` does not match a line
/// terminator) removed.
fn replace_all_prefix_underscore(name: &str) -> String {
    let is_term = |c: char| matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut p = 0;
    while p < chars.len() {
        // the greedy `.*` run from p, then the last `_` inside it
        let mut end = p;
        while end < chars.len() && !is_term(chars[end]) {
            end += 1;
        }
        match chars[p..end].iter().rposition(|c| *c == '_') {
            Some(i) => p += i + 1,
            None => {
                out.push(chars[p]);
                p += 1;
            }
        }
    }
    out
}

fn parse_sprite_id(name: &str) -> Result<i32, String> {
    let tail = replace_all_prefix_underscore(name);
    java::parse_int(&tail)
        .ok_or_else(|| format!("java.lang.NumberFormatException: For input string: \"{tail}\""))
}

/// zombie.iso.IsoGridSquare.DoCutawayShaderSprite. `wall_cutaways_loaded` is
/// `getSharedTexture("media/wallcutaways.png")` not null with `getID() != -1`. `Err` is what the original throws: the
/// unguarded `Integer.parseInt` of the sprite number of `location_community_medical*` and `walls_exterior_roofs*` names
/// (NumberFormatException, e.g. a name ending in a non-number).
/// The original's `finally` still clears the cutaway state, which here is nothing to undo.
pub fn do_cutaway_shader_sprite(
    sprite: CutawaySprite<'_>,
    dir: IsoDirections,
    f: CutawayFlags,
    nb: CutawayNeighbours,
    wall_cutaways_loaded: bool,
) -> Result<Vec<CutawaySpritePass>, String> {
    let mut passes = Vec::new();
    if !wall_cutaways_loaded {
        return Ok(passes);
    }
    let Some((tex_w, tex_h, tex_offset_y)) = sprite.texture else {
        return Ok(passes);
    };
    let mut x_offset = 0.0f32;
    let offset_y = tex_offset_y;
    let mut w_offset = 0i32;
    let mut h_offset = 226i32.wrapping_sub(tex_h);
    if dir != IsoDirections::NW {
        w_offset = 66i32.wrapping_sub(tex_w);
    }
    if sprite.is_wall_se {
        w_offset = 6i32.wrapping_sub(tex_w);
        h_offset = 196i32.wrapping_sub(tex_h);
    }
    let name = sprite.name;
    if name.contains("fencing_01_11") || name.contains("carpentry_02_80") {
        x_offset = 1.0;
    } else if name.contains("spiffos_01_71") {
        x_offset = -24.0;
    } else if name.contains("location_community_medical") {
        let id = parse_sprite_id(name)?;
        if matches!(id, 45 | 46 | 47 | 147 | 148 | 149) {
            x_offset = -3.0;
        }
    } else if name.contains("walls_exterior_roofs") {
        let id = parse_sprite_id(name)?;
        if id == 4 {
            x_offset = -60.0;
        } else if id == 17 {
            x_offset = -46.0;
        } else if id == 28 && !name.contains("03") {
            x_offset = -60.0;
        } else if id == 41 {
            x_offset = -46.0;
        }
    }
    let xo = x_offset as i32;
    let oy = offset_y as i32;

    if dir == IsoDirections::N || dir == IsoDirections::NW {
        let mut nx = 700;
        // `cutawaySEX` starts at 1084 and both live branches set it to 1212; the original's `else if ((cutawaySelf & 1) != 0)`
        // after `if ((cutawaySelf & 1) == 0)` is always taken, so its trailing `else` (E & 1 -> 828 / 956) is dead
        let sex = 1212;
        if f.self_ & 1 == 0 {
            nx = 828;
        } else {
            if f.e & 1 == 0 && nb.north_of_e {
                nx = 444;
            }
            if f.w & 1 == 0 && nb.north_of_w {
                nx = 956;
            } else if f.n & 2 == 0 && nb.west_of_n {
                nx = 956;
            }
        }
        let (x, w, h) = if sprite.is_wall_se {
            (sex + xo, 6 - w_offset, 196 - h_offset)
        } else {
            (nx + xo, 66 - w_offset, 226 - h_offset)
        };
        passes.push(CutawaySpritePass {
            edge: CutawayEdge::N,
            x,
            y: oy,
            w,
            h,
            depth_presets: Vec::new(),
            tex_render: if dir == IsoDirections::N {
                WallShaderTexRender::All
            } else {
                WallShaderTexRender::RightOnly
            },
        });
    }

    if dir == IsoDirections::W || dir == IsoDirections::NW {
        let mut wx = 512;
        let mut sex = 1084;
        // the original's second `else if ((cutawaySelf & 2) == 0)` repeats the first test: dead
        if f.self_ & 2 == 0 {
            wx = 896;
            sex = 1212;
        } else if f.s & 2 != 0 {
            if f.n & 2 == 0 && nb.west_of_n {
                wx = 768;
                sex = 1212;
            } else if f.w & 1 == 0 && nb.north_of_w {
                wx = 768;
                sex = 1212;
            }
        } else if f.n & 2 == 0 && nb.west_of_n {
            wx = 768;
        } else if nb.west_of_s {
            wx = 256;
        }
        let (x, w, h) = if sprite.is_wall_se {
            (sex + xo, 6 - w_offset, 196 - h_offset)
        } else {
            (wx + xo, 66 - w_offset, 226 - h_offset)
        };
        let mut depth = Vec::new();
        if dir == IsoDirections::W {
            depth.push(TileDepthPreset::WWall);
        }
        if dir == IsoDirections::NW {
            depth.push(TileDepthPreset::NWWall);
        }
        if sprite.is_wall_se {
            depth.push(TileDepthPreset::SEWall);
        }
        passes.push(CutawaySpritePass {
            edge: CutawayEdge::W,
            x,
            y: oy,
            w,
            h,
            depth_presets: depth,
            tex_render: if dir == IsoDirections::W {
                WallShaderTexRender::All
            } else {
                WallShaderTexRender::LeftOnly
            },
        });
    }

    if dir != IsoDirections::SE {
        return Ok(passes);
    }
    let mut sex = 1084;
    if f.w & 1 == 0 && nb.north_of_w {
        sex = 1212;
    } else if f.n & 2 == 0 && nb.west_of_n {
        sex = 1212;
    }
    passes.push(CutawaySpritePass {
        edge: CutawayEdge::SE,
        x: sex + xo,
        y: oy,
        w: 6 - w_offset,
        h: 196 - h_offset,
        depth_presets: vec![TileDepthPreset::SEWall],
        tex_render: WallShaderTexRender::All,
    });
    Ok(passes)
}

// ---- the gates upstream of DoCutawayShader (NOT covered by the `cutawaymask` oracle case) ----

/// zombie.iso.IsoGridSquare.DoWallLightingNW: `isCutaway = cutawaySelf != 0 && DebugOptions...cutaway`.
pub fn is_cutaway_nw(cutaway_self: i32, debug_cutaway: bool) -> bool {
    cutaway_self != 0 && debug_cutaway
}

/// zombie.iso.IsoGridSquare.DoWallLightingN: `isCutaway = (cutawaySelf & 1) != 0 && DebugOptions...cutaway`.
pub fn is_cutaway_n(cutaway_self: i32, debug_cutaway: bool) -> bool {
    cutaway_self & 1 != 0 && debug_cutaway
}

/// zombie.iso.IsoGridSquare.DoWallLightingW: `(isCutaway, direction)`; a WallSE object is cut away also when the west
/// neighbour's north wall or the north neighbour's west wall is, and is drawn with direction SE.
pub fn is_cutaway_w(
    is_wall_se: bool,
    cutaway_self: i32,
    cutaway_n: i32,
    cutaway_w: i32,
    debug_cutaway: bool,
) -> (bool, IsoDirections) {
    let mut is_cutaway_se = false;
    if is_wall_se {
        if cutaway_w & 1 != 0 {
            is_cutaway_se = true;
        }
        if cutaway_n & 2 != 0 {
            is_cutaway_se = true;
        }
    }
    let is_cutaway = (cutaway_self & 2 != 0 || is_cutaway_se) && debug_cutaway;
    (
        is_cutaway,
        if is_wall_se {
            IsoDirections::SE
        } else {
            IsoDirections::W
        },
    )
}

/// zombie.iso.IsoGridSquare.performDrawWallSegmentSingle / DoWallLightingNW: the static `circleStencil` is dropped when the
/// square is not on the camera character's floor.
pub fn circle_stencil_on_floor(circle_stencil: bool, z_is_camera_floor: bool) -> bool {
    circle_stencil && z_is_camera_floor
}

/// What `calculateWallAlphaAndCircleStencilEdge` reads of the object (the alpha side effect is not ported).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CircleStencilEdgeInput {
    pub is_door: bool,
    pub is_window: bool,
    /// obj.sprite.getProperties().has(GARAGE_DOOR)
    pub garage_door: bool,
    /// obj.sprite.getTileType() == IsoObjectType.wall
    pub tile_is_wall: bool,
    /// the sprite's properties have the edge's `transparentN/W` flag (obj.getProperties() is the sprite's)
    pub transparent: bool,
    /// "walls_burnt_01".equals(obj.sprite.tilesetName)
    pub tileset_walls_burnt_01: bool,
    /// the sprite has IsoFlagType.exterior
    pub exterior: bool,
    /// the sprite has the edge's window flag (WindowN / WindowW)
    pub transparent_window: bool,
}

/// zombie.iso.IsoGridSquare.calculateWallAlphaAndCircleStencilEdge: the value of `circleStencil` it returns.
pub fn circle_stencil_edge(circle_stencil: bool, i: CircleStencilEdgeInput) -> bool {
    let mut circle_stencil = circle_stencil;
    if (i.is_door || i.is_window) && !i.garage_door {
        circle_stencil = false;
    }
    if circle_stencil
        && (!i.tile_is_wall || !i.transparent || !i.tileset_walls_burnt_01)
        && i.tile_is_wall
        && i.transparent
        && !i.exterior
        && !i.transparent_window
    {
        circle_stencil = false;
    }
    circle_stencil
}

/// What `calculateWallAlphaAndCircleStencilCorner` reads of the object.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CircleStencilCornerInput {
    pub is_door_n: bool,
    pub is_window_n: bool,
    pub tile_is_wall: bool,
    pub transparent_n: bool,
    pub transparent_w: bool,
    pub exterior: bool,
    pub window_n: bool,
    pub window_w: bool,
}

/// zombie.iso.IsoGridSquare.calculateWallAlphaAndCircleStencilCorner: the value of `circleStencil` it returns.
pub fn circle_stencil_corner(circle_stencil: bool, i: CircleStencilCornerInput) -> bool {
    let mut circle_stencil = circle_stencil && !i.is_door_n && !i.is_window_n;
    if circle_stencil
        && i.tile_is_wall
        && (i.transparent_n || i.transparent_w)
        && !i.exterior
        && !i.window_n
        && !i.window_w
    {
        circle_stencil = false;
    }
    circle_stencil
}

/// zombie.iso.IsoGridSquare.performDrawWallSegmentSingle / DoWallLightingNW: whether `DoCutawayShader` runs
/// (`circleStencil && isCutaway`) instead of the plain wall draw.
pub fn runs_cutaway_shader(circle_stencil: bool, is_cutaway: bool) -> bool {
    circle_stencil && is_cutaway
}
