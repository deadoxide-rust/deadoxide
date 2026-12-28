//! zombie.iso.FishSchoolManager for Lua, and what else the fishing Lua (media/lua/client/Fishing, shared/Fishing)
//! asks of Java: the water's edge, the aim, the distances, the rod's stage and the tension needle. The state the player
//! fishes in is the simulated player's (`characters::player_controller`, FishingState).
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_game_time::with_game_time;
use super::exposed_map_zones::with_grid;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, singleton, string_arg,
    string_arg_nn, type_error, ud, want_args, Vector2Object,
};
use super::exposed_player::{player_receiver, square_xyz, with_tables, IsoPlayerObject};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::sound_host::AudioHost;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::inventory::item_picker_roll::script_str;
use crate::zombie::iso::fish_school_manager::{FishSchoolManager, FishingWorld};
use crate::zombie::iso::fish_splash::Water;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::IsoObject;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::ui::ui_element as ue;

type At = (i32, i32, i32);
type Js = Rc<JavaStatics>;

const FISH: &str = "zombie.iso.FishSchoolManager";
const UTILS: &str = "zombie.iso.IsoUtils";
const WATER: &str = "zombie.iso.IsoWaterGeometry";
const PLAYER: &str = "zombie.characters.IsoPlayer";

fn lua(e: String) -> Fail {
    Fail::Lua(Throwable::runtime(e))
}

/// zombie.iso.FishSchoolManager.getCurrentGameTimeInMinutes
fn minutes(s: &Js) -> i32 {
    (super::exercise::calendar_millis(s) / 60000) as i32
}

/// The table `Fishing.NoFishZones`, its entries 0 to size - 1 (None: no table)
fn no_fish_zones(thread: &KahluaThread) -> Option<Vec<[i32; 4]>> {
    let get = |t: &Object, k: &Object| match t {
        Object::Table(t) => KahluaTableImpl::rawget(t, k).ok(),
        _ => None,
    };
    let env = Object::Table(thread.get_environment());
    let zones = get(
        &get(&env, &Object::str("Fishing"))?,
        &Object::str("NoFishZones"),
    )?;
    let Object::Table(t) = &zones else {
        return None;
    };
    let size = t.borrow().size();
    let zone = |i| {
        let z = get(&zones, &Object::Number(f64::from(i)))?;
        let n = |k| match get(&z, &Object::str(k)) {
            Some(Object::Number(d)) => Some(d as i32),
            _ => None,
        };
        Some([n("x1")?, n("y1")?, n("x2")?, n("y2")?])
    };
    Some((0..size).filter_map(zone).collect())
}

fn with_fish<T>(
    s: &Js,
    thread: &KahluaThread,
    f: impl FnOnce(&mut FishSchoolManager, &mut FishingWorld) -> Result<T, String>,
) -> Result<T, Fail> {
    let options = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let fish_abundance = options.0.borrow().get_int("FishAbundance");
    let (minutes, zones) = (minutes(s), no_fish_zones(thread));
    let r = with_grid(s, |meta_grid, _| {
        let mut w = FishingWorld {
            meta_grid,
            minutes,
            fish_abundance: fish_abundance.unwrap_or(3),
            no_fish_zones: zones.as_deref(),
        };
        Ok(f(&mut s.state.fish.borrow_mut(), &mut w))
    })?;
    r.map_err(lua)
}

/// zombie.WorldSoundManager.WorldSound.init: the event, and the fish the noise chases away.
/// NOT PORTED: the rest of the sound (the zombies and animals it draws)
pub(super) fn world_sound(
    s: &Js,
    thread: &mut KahluaThread,
    (x, y, z): (i32, i32, i32),
    (radius, volume): (i32, i32),
    source: Object,
) -> Result<(), Fail> {
    if radius <= 0 {
        return Ok(());
    }
    let mut args = [x, y, z, radius, volume, 0].map(|v| Object::Number(f64::from(v)));
    args[5] = source;
    s.events
        .trigger_event("OnWorldSound", &s.env()?, thread, &args)?;
    with_fish(s, thread, |fish, w| {
        fish.add_sound_noise(x, y, radius / 6, w);
        Ok(())
    })
}

/// zombie.iso.FishSchoolManager.update, then zombie.iso.FishSplashSoundManager.update
pub(super) fn update(s: &Js, thread: &KahluaThread) -> Result<(), Fail> {
    with_fish(s, thread, |fish, w| {
        fish.update_fishing_data(w);
        Ok(())
    })?;
    // the splashes are only heard yet: none without sound
    let Some(host) = s.state.audio.borrow().clone() else {
        return Ok(());
    };
    let mut multiplier = 0.0;
    with_game_time(s, |g| multiplier = g.get_multiplier());
    host.ambience.borrow_mut().splashes.advance(multiplier);
    generate_splashes(s, thread, &host)?;
    let now = s.platform.current_time_millis.get();
    let heard = {
        let a = host.system.borrow();
        let splashes = &mut host.ambience.borrow_mut().splashes;
        splashes.sounds(now, |at| a.closest_listener_distance_sq(at))
    };
    for at in heard {
        host.play_square("FishBreath", at);
    }
    Ok(())
}

/// zombie.iso.FishSchoolManager.generateSplashes. PLACEHOLDER: `isOnScreen`: the chunks within four of the player's
fn generate_splashes(s: &Js, thread: &KahluaThread, host: &AudioHost) -> Result<(), Fail> {
    let Some(p) = host.system.borrow().core.players[0] else {
        return Ok(());
    };
    let (cx, cy) = ((p.x / 8.0).floor() as i32, (p.y / 8.0).floor() as i32);
    let seed = s.state.fish.borrow().seed;
    let chunks = s.state.vehicles.chunks.borrow().clone();
    host.ambience.borrow_mut().splashes.keep(&chunks, seed);
    let near = (cy - 4..=cy + 4).flat_map(|y| (cx - 4..=cx + 4).map(move |x| (x, y)));
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    for chunk in near.filter(|c| chunks.contains(c)) {
        let known = host.ambience.borrow().splashes.water.get(&chunk).cloned();
        let water = match known {
            Some(water) => water,
            None => {
                let squares: Vec<(i32, i32)> = with_tables(s, |g, _| {
                    let all = (0..64).map(|i| (chunk.0 * 8 + i % 8, chunk.1 * 8 + i / 8));
                    let water = |q: &(i32, i32)| {
                        let square = g.get_grid_square(q.0, q.1, 0);
                        square.is_some_and(|q| q.has(F::water))
                    };
                    Ok(all.filter(water).collect())
                })?;
                let fish = s.state.fish.borrow();
                let shoals = squares.iter().filter(|q| fish.is_shoal(q.0, q.1));
                let water = Water {
                    shoals: shoals.copied().collect(),
                    squares,
                };
                let known = &mut host.ambience.borrow_mut().splashes.water;
                known.insert(chunk, water.clone());
                water
            }
        };
        if water.squares.is_empty() {
            continue;
        }
        let at = with_fish(s, thread, |fish, w| {
            let mut rand = |n| client.rand_standard.borrow_mut().next(n);
            Ok(fish.generate_splashes(&water, w, &mut rand))
        })?;
        for ((x, y), coefficient) in at {
            // generateSplashInRadius
            let radius = 0.5f32 * coefficient + 1.0f32;
            let (fx, fy) = (x as f32, y as f32);
            let (sx, sy) = {
                let mut r = client.rand_standard.borrow_mut();
                let sx = r.next_float(fx - radius, fx + radius);
                (sx, r.next_float(fy - radius, fy + radius))
            };
            let (dx, dy) = (sx - fx, sy - fy);
            if f64::from(dx * dx + dy * dy).sqrt() > f64::from(radius) {
                continue;
            }
            let at = (sx.floor() as i32, sy.floor() as i32, 0);
            let wet = with_tables(s, |g, _| {
                let q = g.get_grid_square(at.0, at.1, at.2);
                Ok(q.is_some_and(|q| q.has(F::water)))
            })?;
            if wet {
                let d = splash_place(s)?;
                start_water_splash(s, at, false, d)?;
            }
        }
    }
    Ok(())
}

/// The draws of zombie.iso.IsoGridSquare.startWaterSplash(boolean)
fn splash_place(s: &Js) -> Result<(f32, f32), Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let mut r = client.rand_standard.borrow_mut();
    let dx = r.next_float(0.0, 0.5) - 0.25f32;
    Ok((dx, r.next_float(0.0, 0.5) - 0.25f32))
}

/// zombie.iso.IsoGridSquare.startWaterSplash(boolean, float, float)
fn start_water_splash(s: &Js, at: At, big: bool, d: (f32, f32)) -> Result<(), Fail> {
    let Some(host) = s.state.audio.borrow().clone() else {
        return Ok(());
    };
    let splashes = &mut host.ambience.borrow_mut().splashes;
    if !s.state.pick.borrow().seen.contains(&at) || splashes.squares.contains_key(&at) {
        return Ok(());
    }
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let mut r = client.rand_standard.borrow_mut();
    if big {
        let index = r.next(2);
        splashes.start(at, d, 0.5, Some(index));
    } else {
        let size = r.next_float(0.25, 0.75);
        splashes.start(at, d, size, None);
    }
    Ok(())
}

fn fish_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getFishAbundance" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let v = with_fish(s, t, |fish, w| Ok(fish.get_fish_abundance(x, y, w)))?;
            ret(cf, Object::Number(v))
        },
        "getTrashAbundance" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let v = s.state.fish.borrow().get_trash_abundance(x, y);
            ret(cf, Object::Number(v))
        },
        "catchFish" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            with_fish(s, t, |fish, w| fish.catch_fish(x, y, w))?;
            Ok(0)
        },
        "addChum" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, force) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let now = minutes(s);
            s.state.fish.borrow_mut().add_chum(x, y, force, now);
            Ok(0)
        },
        "updateSeed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let _ = cf;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let mut rand = client.rand_standard.borrow_mut();
            let mut next = |n| rand.next(n);
            s.state.fish.borrow_mut().update_seed(&mut next);
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoWaterGeometry as a Lua value: what `init` gives for the square.
struct WaterGeometry {
    at: At,
    has_water: bool,
    /// `shore`: a bank with water beside it
    shore: bool,
}

impl Userdata for WaterGeometry {
    fn class(&self) -> &'static JavaClass {
        class_named(WATER)
    }
    fn java_to_string(&self) -> String {
        format!("{WATER}@{:?}", self.at)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.iso.IsoGridSquare.getWater, with IsoWaterGeometry.init: None (null) for a bank whose neighbours are not all
/// loaded. shortcut: made anew at each call, where the original keeps it until a neighbouring chunk is loaded.
fn water(s: &Js, at: At) -> Result<Option<WaterGeometry>, Fail> {
    let shore = s.state.map_zones.borrow().water_flow.get_shore(at.0, at.1);
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let geometry = |has_water, shore| WaterGeometry {
            at,
            has_water,
            shore,
        };
        if q.has(F::water) {
            return Ok(Some(geometry(true, false)));
        }
        let natural = |o: &IsoObject| {
            let sprite = o.sprite.map(|r| t.sprites.sprite(r));
            sprite.is_some_and(|sp| {
                sp.name
                    .as_deref()
                    .is_some_and(|n| n.starts_with("blends_natural"))
            })
        };
        let floor = q.get_floor(&t.sprites).and_then(|i| q.objects.get(i));
        if shore != 1 || !floor.is_some_and(natural) {
            return Ok(Some(geometry(false, false)));
        }
        let mut wet = false;
        for (dx, dy) in [
            (-1, 0),
            (-1, -1),
            (0, -1),
            (-1, 1),
            (0, 1),
            (1, 1),
            (1, 0),
            (1, -1),
        ] {
            let Some(n) = g.get_grid_square(at.0 + dx, at.1 + dy, at.2) else {
                return Ok(None);
            };
            wet |= n.has(F::water);
        }
        Ok(Some(geometry(false, wet)))
    })
}

/// NOT PORTED: `getFlow` and `getSpeed` (only the fishing debug window reads them)
fn water_method(name: &str) -> Option<Imp> {
    fn this(cf: &FrameRef) -> Result<(At, bool, bool), Fail> {
        match cf.get(0) {
            Object::Userdata(u) => match u.as_any().downcast_ref::<WaterGeometry>() {
                Some(w) => Ok((w.at, w.has_water, w.shore)),
                None => Err(type_error("IsoWaterGeometry", &cf.get(0))),
            },
            o => Err(type_error("IsoWaterGeometry", &o)),
        }
    }
    Some(match name {
        "isShore" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let ((x, y, _), ..) = this(cf)?;
            let shore = s.state.map_zones.borrow().water_flow.get_shore(x, y);
            ret_bool(cf, shore == 0)
        },
        "isActualShore" | "isbShore" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, _, shore) = this(cf)?;
            ret_bool(cf, shore)
        },
        "hasWater" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, water, _) = this(cf)?;
            ret_bool(cf, water)
        },
        "isValid" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, water, shore) = this(cf)?;
            ret_bool(cf, water || shore)
        },
        _ => return None,
    })
}

/// zombie.input.Mouse.getX, getY (AimingReticle's too): the mouse on the zoomed picture.
fn mouse_on_picture(s: &Js) -> (i32, i32) {
    let zoom = s.state.offscreen_buffer.borrow().zoom();
    let m = s.state.mouse.borrow();
    ((m.x as f32 * zoom) as i32, (m.y as f32 * zoom) as i32)
}

/// zombie.iso.IsoCamera.getOffX, getOffY of the player's camera.
/// PLACEHOLDER: centred on the player until the scene has drawn a frame
fn camera_offset(s: &Js) -> Result<(f32, f32), Fail> {
    if let Some(c) = s.state.camera.borrow().as_ref() {
        return Ok((c.get_off_x(), c.get_off_y()));
    }
    let player = s.state.iso_players.borrow().first().cloned().flatten();
    let Some(Object::Userdata(u)) = player else {
        return Err(npe());
    };
    let p = u
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .ok_or_else(npe)?;
    let (x, y, z) = {
        let m = &p.player.borrow().character.moving;
        (m.x, m.y, m.z)
    };
    let (w, h) = super::exposed_methods::core_size(s);
    Ok((
        (x - y) * 64.0 - (w / 2) as f32,
        (x + y) * 32.0 - z * 192.0 - (h / 2) as f32,
    ))
}

/// zombie.iso.IsoUtils.XToIso, YToIso(int playerIndex, float screenX, float screenY, float floor)
fn to_iso(s: &Js, x: f32, y: f32, floor: f32) -> Result<(f32, f32), Fail> {
    let (ox, oy) = camera_offset(s)?;
    let (px, py) = (x + ox, y + oy);
    Ok((
        (px + 2.0f32 * py) / 128.0f32 + 3.0f32 * floor,
        (px - 2.0f32 * py) / -128.0f32 + 3.0f32 * floor,
    ))
}

fn to_iso_args(s: &Js, cf: &FrameRef, n: i32) -> Result<(f32, f32), Fail> {
    if n != 3 {
        want_args(n, false, 4)?;
    }
    let i = n - 3;
    to_iso(
        s,
        float_arg(cf, i)?,
        float_arg(cf, i + 1)?,
        float_arg(cf, i + 2)?,
    )
}

/// zombie.characters.IsoPlayer.calculateAimVector: from the player's chest to the mouse, one long.
/// NOT PORTED: a gamepad's aim
fn aim_vector(s: &Js, (x, y, z): (f32, f32, f32)) -> Result<(f32, f32), Fail> {
    let (mx, my) = mouse_on_picture(s);
    // getAimOriginPosZ: `getZ() + getChestHeight()`
    let (ix, iy) = to_iso(s, mx as f32, my as f32, z + 0.495f32)?;
    let mut v = crate::zombie::iso::vector2::Vector2::new(ix - x, iy - y);
    v.normalize();
    Ok((v.x, v.y))
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoPlayer.setFishingStage
        "setFishingStage" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, stage) = (player_receiver(cf)?, string_arg_nn(cf, 1)?);
            // isVariable: the values compare without case
            let same = super::timed_action::variable(&p, "FishingStage", |v| {
                let old = v.get_value_string();
                old.is_some_and(|t| crate::java::equals_ignore_case(&t, &stage))
            });
            if !same.unwrap_or(false) {
                p.actions.set_string("FishingStage", &stage);
            }
            Ok(0)
        },
        // IsoGameCharacter.isFishingCheat: a debug or server role's cheat
        "isFishingCheat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.setIsAiming
        "setIsAiming" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let aiming = bool_arg(cf, 1)?;
            player_receiver(cf)?.is_aiming.set(aiming);
            super::exposed_doors::request(
                s,
                super::exposed_doors::WorldRequest::SetAiming { aiming },
            );
            Ok(0)
        },
        // IsoPlayer.getAimVector: (0, 0) without an aim key.
        "getAimVector" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, out) = (player_receiver(cf)?, cf.get(1));
            let Object::Userdata(u) = &out else {
                return Err(npe());
            };
            let vector = u.as_any().downcast_ref::<Vector2Object>();
            let vector = vector.ok_or_else(|| type_error("Vector2", &out))?;
            let at = {
                let m = &p.player.borrow().character.moving;
                (m.x, m.y, m.z)
            };
            let aim = if p.aim_key.get() {
                aim_vector(s, at)?
            } else {
                (0.0, 0.0)
            };
            {
                let mut v = vector.0.borrow_mut();
                (v.x, v.y) = aim;
            }
            ret(cf, out.clone())
        },
        _ => return None,
    })
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getWater" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = water(s, square_xyz(cf)?)?;
            ret(cf, v.map_or(Object::Nil, |w| ud(Rc::new(w))))
        },
        // IsoGridSquare.startWaterSplash(boolean) and (boolean, float, float). NOT PORTED: the splash drawn on the
        // water
        "startWaterSplash" => |s, _, cf, n| {
            super::appliances::told(s, "IsoGridSquare.startWaterSplash: the drawn splash");
            let at = square_xyz(cf)?;
            let big = bool_arg(cf, 1)?;
            let d = if n == 2 {
                splash_place(s)?
            } else {
                want_args(n, true, 3)?;
                (float_arg(cf, 2)?, float_arg(cf, 3)?)
            };
            start_water_splash(s, at, big, d)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.ui.UIElement.DrawTextureAngle(Texture, double centerX, double centerY, double angle[, r, g, b, a])
fn draw_texture_angle(s: &Js, cf: &FrameRef, n: i32) -> Result<i32, Fail> {
    if n != 5 {
        want_args(n, true, 8)?;
    }
    let u = super::exposed_ui::me(cf)?;
    let e = ue::ui_element(&u).ok_or_else(npe)?;
    if !e.0.borrow().visible {
        return Ok(0);
    }
    let tex = super::exposed_ui::texture_arg(cf, 1)?.ok_or_else(npe)?;
    let number = |i| match cf.get(i) {
        Object::Number(d) => Ok(d),
        o => Err(type_error("double", &o)),
    };
    let (cx, cy, angle) = (number(2)?, number(3)?, number(4)?);
    let mut color = [1.0f32; 4];
    if n == 9 {
        for (k, c) in color.iter_mut().enumerate() {
            *c = number(5 + k as i32)? as f32;
        }
    }
    let (dx, dy) = {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut t = tex.borrow_mut();
        // `tex.getWidth() / 2`, an int division
        (
            f64::from((t.get_width(&root, &mut textures.png_size) / 2) as f32),
            f64::from((t.get_height(&root, &mut textures.png_size) / 2) as f32),
        )
    };
    let radian = (180.0 + angle).to_radians();
    let (cos, sin) = (
        crate::java_fdlibm::cos(radian),
        crate::java_fdlibm::sin(radian),
    );
    let (x_cos, x_sin, y_cos, y_sin) = (cos * dx, sin * dx, cos * dy, sin * dy);
    let (ox, oy) = (ue::get_absolute_x(e) + cx, ue::get_absolute_y(e) + cy);
    let corners = [
        (x_cos - y_sin, y_cos + x_sin),
        (-x_cos - y_sin, y_cos - x_sin),
        (-x_cos + y_sin, -y_cos - x_sin),
        (x_cos + y_sin, -y_cos + x_sin),
    ];
    let mut xy = [0.0f32; 8];
    for (k, (x, y)) in corners.into_iter().enumerate() {
        xy[2 * k] = (x + ox) as f32;
        xy[2 * k + 1] = (y + oy) as f32;
    }
    s.state
        .sprite_renderer
        .borrow_mut()
        .populating
        .get_active_state()
        .render_texture_quad(&tex, xy, color);
    Ok(0)
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if (class, name) == ("zombie.iso.Vector2", "getDirection") {
        return Some(|_, _, cf, n| {
            want_args(n, true, 0)?;
            super::exposed_methods::with_this!(
                cf,
                super::exposed_methods::Vector2Object,
                v,
                super::exposed_methods::ret_float(cf, v.0.borrow().get_direction())
            )
        });
    }
    match class {
        FISH => fish_method(name),
        WATER => water_method(name),
        PLAYER => player_method(name),
        "zombie.iso.IsoGridSquare" => square_method(name),
        // zombie.iso.weather.ClimateManager.getAirTemperatureForCharacter(IsoGameCharacter[, boolean])
        // NOT PORTED: the inside of a vehicle
        "zombie.iso.weather.ClimateManager" if name == "getAirTemperatureForCharacter" => {
            Some(|s, _, cf, n| {
                if n != 2 {
                    want_args(n, true, 2)?;
                }
                let wind_chill = n == 3 && bool_arg(cf, 2)?;
                let Object::Userdata(u) = cf.get(1) else {
                    return Err(npe());
                };
                let p = u.as_any().downcast_ref::<IsoPlayerObject>();
                let p = p.ok_or_else(|| type_error("IsoGameCharacter", &cf.get(1)))?;
                let (x, y, z) = {
                    let m = &p.player.borrow().character.moving;
                    (m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32)
                };
                let in_room = with_tables(s, |g, _| {
                    let q = g.get_grid_square(x, y, z);
                    Ok(q.map(|q| super::exposed_doors::room_index(q).is_some()))
                })?;
                // shortcut: no grid power in the room, as the session's other readers
                let v = super::exposed_game_time::with_climate(s, |c| match in_room {
                    Some(room) => {
                        c.get_air_temperature_for_square(room, z, false, None, wind_chill)
                    }
                    None => c.get_temperature(),
                });
                ret_float(cf, v.map_err(lua)?)
            })
        }
        _ if name == "DrawTextureAngle" => Some(|s, _, cf, n| draw_texture_angle(s, cf, n)),
        _ => None,
    }
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (FISH, "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, singleton(s, class_named(FISH)))
        },
        // zombie.iso.IsoUtils.DistanceTo: (x, y, x, y) and (x, y, z, x, y, z)
        (UTILS, "DistanceTo") => |_, _, cf, n| {
            if n != 6 {
                want_args(n, false, 4)?;
            }
            let mut sum = 0.0f64;
            for i in 0..n / 2 {
                let d = float_arg(cf, i + n / 2)? - float_arg(cf, i)?;
                sum += f64::from(d) * f64::from(d);
            }
            ret_float(cf, sum.sqrt() as f32)
        },
        // zombie.iso.IsoUtils.DistanceManhatten: (x, y, x, y) and (x, y, x, y, z, z)
        (UTILS, "DistanceManhatten") => |_, _, cf, n| {
            if n != 6 {
                want_args(n, false, 4)?;
            }
            let (dx, dy) = (
                float_arg(cf, 2)? - float_arg(cf, 0)?,
                float_arg(cf, 3)? - float_arg(cf, 1)?,
            );
            let dz = if n == 6 {
                float_arg(cf, 5)? - float_arg(cf, 4)?
            } else {
                0.0
            };
            ret_float(cf, dx.abs() + dy.abs() + dz.abs() * 2.0f32)
        },
        // zombie.iso.IsoUtils.XToIso, YToIso: ([playerIndex,] screenX, screenY, floor)
        (UTILS, "XToIso") => |s, _, cf, n| {
            let v = to_iso_args(s, cf, n)?;
            ret_float(cf, v.0)
        },
        (UTILS, "YToIso") => |s, _, cf, n| {
            let v = to_iso_args(s, cf, n)?;
            ret_float(cf, v.1)
        },
        // zombie.input.GameKeyboard.eatKeyPress
        ("zombie.input.GameKeyboard", "eatKeyPress") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let key = int_arg(cf, 0)?;
            let mut k = s.state.keyboard.borrow_mut();
            if let Some(e) = usize::try_from(key).ok().and_then(|i| k.eat_key.get_mut(i)) {
                *e = true;
            }
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.addSound(IsoObject, int x, y, z, radius, volume)
        "addSound" => |s, t, cf, n| {
            want_args(n, false, 6)?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let sound = (int_arg(cf, 4)?, int_arg(cf, 5)?);
            world_sound(s, t, at, sound, cf.get(0))?;
            Ok(0)
        },
        // LuaManager.GlobalObject.getItemStaticModel
        "getItemStaticModel" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?.ok_or_else(npe)?;
            let client = s.state.client.borrow().clone();
            let shared = client.as_ref().and_then(|c| c.shared.get());
            let shared = shared.ok_or_else(npe)?;
            let full = shared.scripts.find_item(&shared.item_index, &name);
            let item = full.and_then(|f| shared.scripts.item(&f));
            super::exposed_methods::ret_str(cf, item.and_then(|i| script_str(i, "staticModel")))
        },
        // LuaManager.GlobalObject.getMouseXScaled, getMouseYScaled: Mouse.getX, getY
        "getMouseXScaled" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("getMouseXScaled") {
                    return f(s, t, cf, n);
                }
            }
            want_args(n, false, 0)?;
            ret_int(cf, mouse_on_picture(s).0)
        },
        "getMouseYScaled" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("getMouseYScaled") {
                    return f(s, t, cf, n);
                }
            }
            want_args(n, false, 0)?;
            ret_int(cf, mouse_on_picture(s).1)
        },
        _ => return None,
    })
}

impl MenuSession {
    /// The shoals of the world being left: their zones are the old grid's.
    pub(super) fn drop_fish_zones(&self) {
        self.lm.statics.state.fish.borrow_mut().forget_zones();
    }
}
