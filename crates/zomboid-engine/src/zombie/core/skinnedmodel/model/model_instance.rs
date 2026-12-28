//! zombie.core.skinnedmodel.model.ModelInstance: the per-player light state of a character's model
//! (`ModelInstance.PlayerData`, `EffectLight`, `FrameLightInfo`). `PlayerData::update_lights` is
//! `ModelInstance.PlayerData.updateLights`: the ambient colour (interpolated from the square's lower vertex colours,
//! stepped towards its target every frame) and the five effect lights `ModelSlotRenderData.init` copies into the model
//! shader (`AmbientColour`, `LightDirection`/`LightColour`). Proven by the `modellights` oracle
//! (tests/original_probe/ModelLightsProbe.java, the original class over squares of the save's window).
//!
//! The character and its squares come in as plain values (`LightsCharacter`, `SquareLights`) instead of
//! `IsoGameCharacter`/`IsoGridSquare` references.

use crate::zombie::core::color::Color;
use crate::zombie::core::math::pz_math::fastfloor;

/// zombie.iso.IsoGridSquare.ResultLight: one light that reaches a square (`ILighting.getResultLight`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResultLight {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub radius: i32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    /// `RLF_ROOMLIGHT` 1, `RLF_TORCH` 2
    pub flags: i32,
}

/// What `updateLights` reads of a square: `getVertLight(0..3, playerIndex)` (ABGR), the result lights of
/// `lighting[playerIndex]`, `isOutside()` and its room's light ids (`getRoom()` / `IsoRoom.findRoomLightByID`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SquareLights {
    pub verts: [i32; 4],
    pub lights: Vec<ResultLight>,
    pub outside: bool,
    /// `None`: no room; `Some(ids)`: the ids of the room's `roomLights`
    pub room: Option<Vec<i32>>,
}

/// What `updateLights` reads of the character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightsCharacter<'a> {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `getForwardDirectionX/Y`
    pub forward_x: f32,
    pub forward_y: f32,
    /// `getTorchStrength()`
    pub torch_strength: f32,
    /// `Some(playerIndex)` for an `IsoPlayer`, `None` for another character
    pub player_index: Option<i32>,
    /// `getCurrentSquare()`
    pub square: Option<&'a SquareLights>,
    /// `getGridSquare(x, y, floor(z) + 1)`, read only when `z - floor(z) > 0.2`
    pub above: Option<&'a SquareLights>,
}

/// zombie.core.skinnedmodel.model.ModelInstance.EffectLight
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectLight {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub radius: i32,
}

impl EffectLight {
    /// ModelInstance.EffectLight.set(float, float, float, float, float, float, int)
    #[allow(clippy::too_many_arguments)]
    pub fn set(&mut self, x: f32, y: f32, z: f32, r: f32, g: f32, b: f32, radius: i32) {
        *self = EffectLight {
            x,
            y,
            z,
            r,
            g,
            b,
            radius,
        };
    }

    /// ModelInstance.EffectLight.clear
    pub fn clear(&mut self) {
        self.set(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0);
    }
}

/// zombie.core.skinnedmodel.model.ModelInstance.FrameLightBlendStatus
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum FrameLightBlendStatus {
    #[default]
    In,
    During,
    Out,
}

/// zombie.core.skinnedmodel.model.ModelInstance.FrameLightInfo
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameLightInfo {
    pub stage: FrameLightBlendStatus,
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub dist_sq: f32,
    pub radius: i32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub flags: i32,
    pub current_color: [f32; 3],
    pub target_color: [f32; 3],
    pub active: bool,
    pub found_this_frame: bool,
}

/// zombie.core.skinnedmodel.model.ModelInstance.PlayerData (the arrays exist from the first update on:
/// `initFrameLightsForFrame` allocates them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerData {
    frame_lights: [Option<FrameLightInfo>; 5],
    chosen_lights: Vec<ResultLight>,
    target_ambient: [f32; 3],
    pub current_ambient: [f32; 3],
    pub effect_lights_main: [EffectLight; 5],
}

/// zombie.iso.IsoGridSquare.interpolateLight: the four lower vertex colours, bilinear at (x, y) clamped to [0, 1].
pub fn interpolate_light(verts: &[i32; 4], x: f32, y: f32) -> Color {
    let x = x.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    let tl = Color::abgr_to_color(verts[0]);
    let tr = Color::abgr_to_color(verts[1]);
    let br = Color::abgr_to_color(verts[2]);
    let bl = Color::abgr_to_color(verts[3]);
    let interp1 = tl.interp(&tr, x);
    let interp2 = bl.interp(&br, x);
    interp1.interp(&interp2, y)
}

/// zombie.iso.IsoUtils.DistanceToSquared(float x6): `Math.pow(d, 2.0)` of each float difference, summed in double.
fn distance_to_squared(from: [f32; 3], to: [f32; 3]) -> f32 {
    let d = |i: usize| f64::from(to[i] - from[i]);
    (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)) as f32
}

/// zombie.iso.weather.ClimateManager.clamp(min, max, val)
fn climate_clamp(min: f32, max: f32, val: f32) -> f32 {
    min.max(max.min(val))
}

/// Java's `Math.signum(float)`
fn signum(f: f32) -> f32 {
    if f > 0.0 {
        1.0
    } else if f < 0.0 {
        -1.0
    } else {
        f
    }
}

impl PlayerData {
    /// ModelInstance.PlayerData.registerFrameLight
    fn register_frame_light(&mut self, light: ResultLight) {
        self.chosen_lights.push(light);
    }

    /// ModelInstance.PlayerData.initFrameLightsForFrame: every effect light gets radius -1 (its other fields stay).
    fn init_frame_lights_for_frame(&mut self) {
        for effect_light in &mut self.effect_lights_main {
            effect_light.radius = -1;
        }
        self.chosen_lights.clear();
    }

    /// ModelInstance.PlayerData.completeFrameLightsForFrame
    fn complete_frame_lights_for_frame(&mut self, multiplier: f32) {
        for fl in self.frame_lights.iter_mut().flatten() {
            fl.found_this_frame = false;
        }
        for chosen in self.chosen_lights.clone() {
            let found = self.frame_lights.iter().position(|fl| {
                fl.is_some_and(|fl| {
                    fl.active
                        && if chosen.id != -1 {
                            chosen.id == fl.id
                        } else {
                            fl.x == chosen.x && fl.y == chosen.y && fl.z == chosen.z
                        }
                })
            });
            if let Some(i) = found {
                let Some(fl) = self.frame_lights[i].as_mut() else {
                    continue;
                };
                fl.found_this_frame = true;
                fl.x = chosen.x;
                fl.y = chosen.y;
                fl.z = chosen.z;
                fl.flags = chosen.flags;
                fl.radius = chosen.radius;
                fl.target_color = [chosen.r, chosen.g, chosen.b];
                fl.stage = FrameLightBlendStatus::In;
            } else {
                for slot in &mut self.frame_lights {
                    if slot.is_none_or(|fl| !fl.active) {
                        let fl = slot.get_or_insert_with(FrameLightInfo::default);
                        fl.x = chosen.x;
                        fl.y = chosen.y;
                        fl.z = chosen.z;
                        fl.r = chosen.r;
                        fl.g = chosen.g;
                        fl.b = chosen.b;
                        fl.flags = chosen.flags;
                        fl.radius = chosen.radius;
                        fl.id = chosen.id;
                        fl.current_color = [0.0; 3];
                        fl.target_color = [chosen.r, chosen.g, chosen.b];
                        fl.stage = FrameLightBlendStatus::In;
                        fl.active = true;
                        fl.found_this_frame = true;
                        break;
                    }
                }
            }
        }
        for fl in self.frame_lights.iter_mut().flatten() {
            if !fl.active {
                continue;
            }
            if !fl.found_this_frame {
                fl.target_color = [0.0; 3];
                fl.stage = FrameLightBlendStatus::Out;
            }
            for c in 0..3 {
                let add = signum(fl.target_color[c] - fl.current_color[c]) / (60.0 * multiplier);
                fl.current_color[c] = step(fl.current_color[c], fl.target_color[c], add);
            }
            if fl.stage == FrameLightBlendStatus::Out
                && fl.current_color[0] < 0.01
                && fl.current_color[1] < 0.01
                && fl.current_color[2] < 0.01
            {
                fl.active = false;
            }
        }
    }

    /// ModelInstance.PlayerData.sortLights: by stage, then by squared distance to the character; empty, radius -1 and
    /// inactive entries last (`Arrays.sort` is stable, as `sort_by` is).
    fn sort_lights(&mut self, character: &LightsCharacter) {
        for fl in self.frame_lights.iter_mut().flatten() {
            fl.dist_sq = if !fl.active {
                f32::MAX
            } else {
                distance_to_squared(
                    [character.x, character.y, character.z],
                    [fl.x as f32 + 0.5, fl.y as f32 + 0.5, fl.z as f32],
                )
            };
        }
        let empty = |o: &Option<FrameLightInfo>| o.is_none_or(|fl| fl.radius == -1 || !fl.active);
        self.frame_lights.sort_by(|o1, o2| {
            use std::cmp::Ordering;
            match (empty(o1), empty(o2)) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    let (Some(a), Some(b)) = (o1, o2) else {
                        return Ordering::Equal;
                    };
                    if a.stage < b.stage {
                        Ordering::Less
                    } else if a.stage > b.stage {
                        Ordering::Greater
                    } else {
                        // (int) Math.signum(o1.distSq - o2.distSq)
                        let s = signum(a.dist_sq - b.dist_sq);
                        if s > 0.0 {
                            Ordering::Greater
                        } else if s < 0.0 {
                            Ordering::Less
                        } else {
                            Ordering::Equal
                        }
                    }
                }
            }
        });
    }

    /// ModelInstance.PlayerData.setCurrentToTarget
    fn set_current_to_target(&mut self) {
        for fl in self.frame_lights.iter_mut().flatten() {
            fl.current_color = fl.target_color;
        }
        self.current_ambient = self.target_ambient;
    }

    /// ModelInstance.PlayerData.updateLights. `never_done`: the first update of this player's data
    /// (`ModelInstance.updateLights` allocates it); `multiplier`: `GameTime.getMultiplier()`.
    pub fn update_lights(
        &mut self,
        character: &LightsCharacter,
        never_done: bool,
        multiplier: f32,
    ) {
        self.init_frame_lights_for_frame();
        let Some(square) = character.square else {
            return;
        };
        let light_count = square.lights.len().min(4);
        for light in &square.lights[..light_count] {
            self.register_frame_light(*light);
        }
        if never_done {
            for fl in self.frame_lights.iter_mut().flatten() {
                fl.active = false;
            }
        }
        self.complete_frame_lights_for_frame(multiplier);
        let mut col = interpolate_light(&square.verts, character.x % 1.0, character.y % 1.0);
        self.target_ambient = [col.r, col.g, col.b];
        if character.z - fastfloor(character.z) as f32 > 0.2 {
            if let Some(above) = character.above {
                let color_above =
                    interpolate_light(&above.verts, character.x % 1.0, character.y % 1.0);
                let t = (character.z - (fastfloor(character.z) as f32 + 0.2)) / 0.8;
                // ColorInfo.interp(colorAbove, t, tempColorInfo)
                col = col.interp(&color_above, t);
                self.target_ambient = [col.r, col.g, col.b];
            }
        }
        for c in 0..3 {
            let add = (self.target_ambient[c] - self.current_ambient[c]) / (10.0 * multiplier);
            self.current_ambient[c] = step(self.current_ambient[c], self.target_ambient[c], add);
        }
        if never_done {
            self.set_current_to_target();
        }
        self.sort_lights(character);
        let light_mul = 0.7f32;
        for ix in 0..5 {
            let Some(light) = self.frame_lights[ix] else {
                continue;
            };
            if !light.active {
                continue;
            }
            let effect_light = &mut self.effect_lights_main[ix];
            let mut light_flags = light.flags;
            if light_flags & 1 != 0
                && square
                    .room
                    .as_ref()
                    .is_none_or(|ids| !ids.contains(&light.id))
            {
                light_flags &= -2;
            }
            let [cr, cg, cb] = light.current_color;
            if light_flags & 1 != 0 {
                effect_light.set(
                    character.x,
                    character.y,
                    (fastfloor(character.z) + 1) as f32,
                    cr * light_mul,
                    cg * light_mul,
                    cb * light_mul,
                    light.radius,
                );
            } else if light.flags & 2 != 0 {
                if let Some(player_index) = character.player_index {
                    let min_id = player_index * 4 + 1;
                    let max_id = player_index * 4 + 4 - 1 + 1;
                    if light.id < min_id || light.id > max_id {
                        effect_light.set(
                            light.x as f32,
                            light.y as f32,
                            light.z as f32,
                            cr,
                            cg,
                            cb,
                            light.radius,
                        );
                    }
                } else {
                    effect_light.set(
                        light.x as f32,
                        light.y as f32,
                        light.z as f32,
                        cr * 2.0,
                        cg,
                        cb,
                        light.radius,
                    );
                }
            } else {
                effect_light.set(
                    light.x as f32 + 0.5,
                    light.y as f32 + 0.5,
                    light.z as f32 + 0.5,
                    cr * light_mul,
                    cg * light_mul,
                    cb * light_mul,
                    light.radius,
                );
            }
        }
        if light_count <= 3 && character.player_index.is_some() && character.torch_strength > 0.0 {
            self.effect_lights_main[2].set(
                character.x + character.forward_x * 0.5,
                character.y + character.forward_y * 0.5,
                character.z + 0.25,
                1.0,
                1.0,
                1.0,
                2,
            );
        }
        let lerp = |f: f32, t: f32, d: f32| f + (t - f) * d;
        let mut ambr = lerp(0.0, 1.0, self.current_ambient[0]);
        let mut ambg = lerp(0.0, 1.0, self.current_ambient[1]);
        let mut ambb = lerp(0.0, 1.0, self.current_ambient[2]);
        if square.outside || square.room.is_some() {
            ambr *= 1.7;
            ambg *= 1.7;
            ambb *= 1.7;
            self.effect_lights_main[3].set(
                character.x - 2.0,
                character.y - 2.0,
                character.z + 1.0,
                ambr / 4.0,
                ambg / 4.0,
                ambb / 4.0,
                5000,
            );
            self.effect_lights_main[4].set(
                character.x + 2.0,
                character.y + 2.0,
                character.z + 1.0,
                ambr / 4.0,
                ambg / 4.0,
                ambb / 4.0,
                5000,
            );
        }
    }
}

/// ModelInstance.PlayerData.step: towards the target by `add`, clamped so it never passes it (nor leaves [0, 1]).
fn step(current: f32, target: f32, add: f32) -> f32 {
    if current < target {
        climate_clamp(0.0, target, current + add)
    } else if current > target {
        climate_clamp(target, 1.0, current + add)
    } else {
        current
    }
}
