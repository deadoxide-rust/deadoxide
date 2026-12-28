//! Small functions the scripts call that belong to no window or object of their own: the turning icons of the crafting
//! windows (UIManager.BlinkInfo), perks and directions by index, the text over the head with an arrow, how fluids and
//! temperatures are written.
use std::cell::Cell;
use std::rc::Rc;

use super::exposed_doors::RoomObject;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    this, ud, want_args,
};
use super::exposed_world::direction_or_null;
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use super::new_game_player::{add_text_with_arrow, highlight, Rgb, SEPARATOR};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::iso::iso_directions::IsoDirections;

type Js = Rc<JavaStatics>;

const UI: &str = "zombie.ui.UIManager";
const PERKS: &str = "zombie.characters.skills.PerkFactory$Perks";
const DIRECTIONS: &str = "zombie.iso.IsoDirections";
const HALO: &str = "zombie.characters.HaloTextHelper";
const COLOR: &str = "zombie.characters.HaloTextHelper$ColorRGB";
const FLUID_UTIL: &str = "zombie.entity.components.fluids.FluidUtil";
const ROOM: &str = "zombie.iso.areas.IsoRoom";
const ROOM_DEF: &str = "zombie.iso.RoomDef";
const FABRIC: &str = "zombie.inventory.types.Clothing$ClothingPatchFabricType";

/// PerkFactory.Perks in the order its constants are made: `PerkByIndex`. shortcut: without the perks a mod adds after
/// MAX, until PerkFactory keeps an index of its own.
const PERK_BY_INDEX: [&str; 47] = [
    "None",
    "Agility",
    "Cooking",
    "Melee",
    "Crafting",
    "Fitness",
    "Strength",
    "Blunt",
    "Axe",
    "Lightfoot",
    "Nimble",
    "Sprinting",
    "Sneak",
    "Woodwork",
    "Aiming",
    "Reloading",
    "Farming",
    "Survivalist",
    "Fishing",
    "Trapping",
    "Passiv",
    "Firearm",
    "PlantScavenging",
    "Doctor",
    "Electricity",
    "Blacksmith",
    "MetalWelding",
    "Melting",
    "Mechanics",
    "Spear",
    "Maintenance",
    "SmallBlade",
    "LongBlade",
    "SmallBlunt",
    "Combat",
    "Tailoring",
    "Tracking",
    "Husbandry",
    "FlintKnapping",
    "Masonry",
    "Pottery",
    "Carving",
    "Butchering",
    "Glassmaking",
    "FarmingCategory",
    "PhysicalCategory",
    "MAX",
];

/// zombie.ui.UIManager.BlinkInfo of the first player
pub struct BlinkInfo {
    alpha: Cell<f32>,
    direction: Cell<f32>,
    synced_icon_index: Cell<i32>,
    synced_icon_index_timer: Cell<f32>,
}

impl Default for BlinkInfo {
    fn default() -> Self {
        BlinkInfo {
            alpha: Cell::new(1.0),
            direction: Cell::new(-1.0),
            synced_icon_index: Cell::new(0),
            synced_icon_index_timer: Cell::new(0.0),
        }
    }
}

impl BlinkInfo {
    /// BlinkInfo.update, once per UIManager.update
    pub(super) fn update(&self, lock_fps: i32, real_seconds: f32) {
        if self.alpha.get() >= 1.0 {
            self.alpha.set(1.0);
            self.direction.set(-1.0);
        } else if self.alpha.get() <= 0.0 {
            self.alpha.set(0.0);
            self.direction.set(1.0);
        }
        let step = 0.015 * (lock_fps as f32 / 30.0) * self.direction.get();
        self.alpha.set(self.alpha.get() + step);
        let timer = self.synced_icon_index_timer.get() + real_seconds;
        self.synced_icon_index_timer.set(timer);
        if timer > 1.5 {
            self.synced_icon_index_timer.set(0.0);
            let i = self.synced_icon_index.get() + 1;
            self.synced_icon_index.set(if i > 32767 { 0 } else { i });
        }
    }
}

/// zombie.characters.HaloTextHelper.ColorRGB
struct ColorObject(Rgb);

/// The RoomDef of an IsoRoom: its place among the session's rooms
struct RoomDefObject(usize);

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                let at = (std::ptr::from_ref(self) as usize >> 4) & 0x7fff_ffff;
                format!("{}@{at:x}", $class)
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(ColorObject, COLOR);
userdata!(RoomDefObject, ROOM_DEF);

/// One ColorRGB, or three ints, from argument `i` on; and the next argument
fn color_arg(cf: &FrameRef, i: i32) -> Result<(Rgb, i32), Fail> {
    if let Object::Userdata(u) = cf.get(i) {
        let c = u.as_any().downcast_ref::<ColorObject>().ok_or_else(npe)?;
        return Ok((c.0, i + 1));
    }
    if cf.get(i).is_nil() {
        return Err(npe());
    }
    let rgb = [int_arg(cf, i)?, int_arg(cf, i + 1)?, int_arg(cf, i + 2)?];
    Ok((rgb, i + 3))
}

/// `new DecimalFormat("#.##")` with `digits` places: half to even of the exact value, and "0.5", not ".5" (measured
/// with the JDK)
fn decimal(v: f32, digits: usize) -> String {
    let text = format!("{:.digits$}", f64::from(v));
    if digits == 0 {
        return text;
    }
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_string()
}

/// zombie.entity.components.fluids.FluidUtil.getAmountFormatted
fn amount_formatted(s: &Js, amount: f32) -> Result<String, Fail> {
    let (text, unit) = if amount >= 1000.0 {
        (decimal(amount, 0), "IGUI_Liter")
    } else if amount >= 10.0 {
        (decimal(amount, 1), "IGUI_Liter")
    } else if amount >= 1.0 {
        (decimal(amount, 2), "IGUI_Liter")
    } else {
        let ml = crate::java::math_round_f32(amount * 1000.0);
        (ml.to_string(), "IGUI_Milliliter")
    };
    let unit = super::exposed_methods::translator_get_text(s, unit, &[])?;
    Ok(text + &unit)
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (UI, "getBlinkAlpha") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let first = int_arg(cf, 0)? == 0;
            // the other players' BlinkInfo never moves in single player
            ret_float(
                cf,
                if first {
                    s.state.ui_blink.alpha.get()
                } else {
                    1.0
                },
            )
        },
        (UI, "getSyncedIconIndex") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            int_arg(cf, 0)?;
            let max = int_arg(cf, 1)?;
            if max == 0 {
                return Err(Fail::Java(
                    crate::se::krka::kahlua::vm::object::Throwable::Java {
                        class: "java.lang.ArithmeticException",
                        message: Some("/ by zero".into()),
                    },
                ));
            }
            ret_int(
                cf,
                s.state.ui_blink.synced_icon_index.get().wrapping_rem(max),
            )
        },
        (PERKS, "getMaxIndex") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_int(cf, PERK_BY_INDEX.len() as i32 - 1)
        },
        (PERKS, "fromIndex") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let i = usize::try_from(int_arg(cf, 0)?).ok();
            let perk = i.and_then(|i| PERK_BY_INDEX.get(i));
            ret(cf, perk.map_or(Object::Nil, |id| s.field(PERKS, id)))
        },
        (DIRECTIONS, "fromIndex") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let d = IsoDirections::from_index(int_arg(cf, 0)? & 7);
            ret(cf, s.field(DIRECTIONS, d.name()))
        },
        ("zombie.iso.IsoDirectionSet", "rotate") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let d = direction_or_null(cf, 0)?.ok_or_else(npe)?;
            let d = IsoDirections::from_index((d as i32).wrapping_add(int_arg(cf, 1)?) & 7);
            ret(cf, s.field(DIRECTIONS, d.name()))
        },
        ("zombie.iso.Vector2", "getDirection") => |_, _, cf, n| {
            want_args(n, false, 2)?;
            let (x, y) = (float_arg(cf, 0)?, float_arg(cf, 1)?);
            let angle = crate::java_fdlibm::atan2(f64::from(y), f64::from(x)) as f32;
            let pi = std::f32::consts::PI;
            ret_float(cf, crate::zombie::core::math::pz_math::wrap(angle, -pi, pi))
        },
        ("zombie.iso.IsoUtils", "DistanceTo2D") => |_, _, cf, n| {
            want_args(n, false, 4)?;
            let (x, y) = (float_arg(cf, 0)?, float_arg(cf, 1)?);
            let (dx, dy) = (float_arg(cf, 2)? - x, float_arg(cf, 3)? - y);
            let (dx, dy) = (f64::from(dx), f64::from(dy));
            ret_float(cf, (dx * dx + dy * dy).sqrt() as f32)
        },
        ("zombie.iso.IsoChunkMap", "isGridSquareOutOfRangeZ") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let z = int_arg(cf, 0)?;
            ret_bool(cf, !(-32..=31).contains(&z))
        },
        ("zombie.core.Translator", "getRecipeName") => {
            return super::new_game_player::global("getRecipeDisplayName")
        }
        ("zombie.iso.weather.Temperature", "getRoundedDisplayTemperature") => |s, _, cf, n| {
            use super::exposed_forecaster::{celsius_to_fahrenheit, displays_celsius};
            want_args(n, false, 1)?;
            let celsius = float_arg(cf, 0)?;
            let v = if displays_celsius(s) {
                celsius
            } else {
                celsius_to_fahrenheit(celsius)
            };
            ret_int(cf, crate::zombie::core::math::pz_math::round_to_int(v))
        },
        (HALO, "getGoodColor") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(Rc::new(ColorObject(highlight(s, true)))))
        },
        (HALO, "getBadColor") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(Rc::new(ColorObject(highlight(s, false)))))
        },
        // (player, text[, separator], arrowIsUp, colour[, the arrow's colour]), a colour being a ColorRGB or three ints
        (HALO, "addTextWithArrow") => |s, _, cf, n| {
            let p = super::timed_action::character_arg(cf, 0)?;
            let text = string_arg(cf, 1)?.unwrap_or_else(|| "null".into());
            let (separator, at) = if matches!(cf.get(2), Object::Boolean(_)) {
                (SEPARATOR.to_string(), 2)
            } else {
                (string_arg(cf, 2)?.unwrap_or_else(|| "null".into()), 3)
            };
            let up = bool_arg(cf, at)?;
            let (color, next) = color_arg(cf, at + 1)?;
            let (arrow, next) = if next < n {
                color_arg(cf, next)?
            } else {
                (color, next)
            };
            if next != n {
                return Err(not_ported(
                    "HaloTextHelper.addTextWithArrow with these arguments",
                ));
            }
            add_text_with_arrow(s, &p, &text, &separator, up, color, arrow);
            Ok(0)
        },
        (FLUID_UTIL, "getAmountFormatted") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = amount_formatted(s, float_arg(cf, 0)?)?;
            ret_str(cf, Some(&v))
        },
        (FLUID_UTIL, "roundTransfer") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = crate::java::math_round_f32(float_arg(cf, 0)? * 100.0);
            ret_float(cf, v as f32 / 100.0)
        },
        (FLUID_UTIL, "getTransferActionTimePerLiter") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_float(cf, 40.0)
        },
        (FLUID_UTIL, "getMinTransferActionTime") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_float(cf, 20.0)
        },
        (FABRIC, "fromIndex") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = match int_arg(cf, 0)? {
                1 => "Cotton",
                2 => "Denim",
                3 => "Leather",
                _ => return ret(cf, Object::Nil),
            };
            ret(cf, s.field(FABRIC, name))
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (DIRECTIONS, "dx") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let d = direction_or_null(cf, 0)?.ok_or_else(npe)?;
            ret_int(cf, d.dx())
        },
        (DIRECTIONS, "dy") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let d = direction_or_null(cf, 0)?.ok_or_else(npe)?;
            ret_int(cf, d.dy())
        },
        (FABRIC, "toString") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = cf.get(0).java_to_string();
            ret_str(cf, Some(&v))
        },
        (ROOM, "getRoomDef") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<RoomObject>(cf)?;
            let r = u.as_any().downcast_ref::<RoomObject>().ok_or_else(npe)?;
            ret(cf, ud(Rc::new(RoomDefObject(r.index()))))
        },
        (ROOM, "getBuilding") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<RoomObject>(cf)?;
            let r = u.as_any().downcast_ref::<RoomObject>().ok_or_else(npe)?;
            ret(cf, super::world_object::building_of_room(s, r.index())?)
        },
        // NOT PORTED: the rest of a RoomDef (its rectangles, proceduralSpawnedContainer): only the loot tools of the
        // debug menu read it
        (ROOM_DEF, "getName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<RoomDefObject>(cf)?;
            let r = u
                .as_any()
                .downcast_ref::<RoomDefObject>()
                .ok_or_else(npe)?
                .0;
            let name = super::exposed_doors::with_room(s, r, |r| r.name.clone())?;
            ret_str(cf, Some(&name))
        },
        // ContainerOverlays.updateContainerOverlaySprite
        ("zombie.iso.ContainerOverlays", "updateContainerOverlaySprite") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Object::Userdata(o) = cf.get(1) {
                super::container_follow::update_container_overlay_sprite(s, &o)?;
            }
            Ok(0)
        },
        // SurvivorDesc.addObservation: into `observations`, which nothing of the game reads
        ("zombie.characters.SurvivorDesc", "addObservation") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            Ok(0)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Java output of `new DecimalFormat(pattern, ENGLISH).format(float)` on the JDK
    #[test]
    fn decimals_as_java_writes_them() {
        for (v, digits, java) in [
            (0.5, 2, "0.5"),
            (0.0, 2, "0"),
            (1.005, 2, "1"),
            (1.125, 2, "1.12"),
            (12.25, 1, "12.2"),
            (12.35, 1, "12.4"),
            (1000.5, 0, "1000"),
            (1001.5, 0, "1002"),
        ] {
            assert_eq!(decimal(v, digits), java);
        }
    }

    /// The icon turns after more than 1.5 real seconds
    #[test]
    fn synced_icon_turns() {
        let b = BlinkInfo::default();
        b.update(60, 1.5);
        assert_eq!(b.synced_icon_index.get(), 0);
        b.update(60, 0.1);
        assert_eq!(b.synced_icon_index.get(), 1);
    }
}
