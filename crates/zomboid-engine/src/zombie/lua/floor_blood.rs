//! The blood and the dirt of a square for Lua: LuaManager.GlobalObject.addBloodSplat and IsoGridSquare's haveBlood*,
//! haveGrime*, haveStains, removeBlood, removeGrime, removeGraffiti. The splats go to the scene, which has the chunks
//! that are drawn and saved (`WorldRequest::Blood`); the session's own copy takes them too, for `haveBlood`.
use std::rc::Rc;

use super::building::change;
use super::client_boot::MenuSession;
use super::exposed_doors::{map_object, request, At, WorldRequest};
use super::exposed_methods::{bool_arg, float_arg, int_arg, npe, ret_bool, want_args};
use super::exposed_player::{square_arg, square_object, square_xyz, with_tables, xyz};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::moveables::remove_attached;
use crate::java::JavaRandom;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::floor_blood::{Giblet, Spill};
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::IsoObject;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;

type Js = Rc<JavaStatics>;

const SQUARE: &str = "zombie.iso.IsoGridSquare";
const GRIME: [&str; 1] = ["overlay_grime"];
const GRAFFITI: [&str; 3] = [
    "overlay_graffiti",
    "overlay_messages",
    "constructedobjects_signs_01_4",
];

/// `chunk.addBloodSplat(x, y, z, type)`
pub(super) fn spill(s: &Rc<JavaStatics>, at: [f32; 3], kind: i32) {
    let world_age = super::appliances::world_age_hours(s) as f32;
    let spill = Spill { at, kind };
    if let Some(grid) = s.state.world_grid.borrow().as_ref() {
        if let Ok(mut grid) = grid.try_borrow_mut() {
            let (cx, cy) = spill.chunk();
            if let Some(chunk) = grid.chunk_mut(cx * 8, cy * 8) {
                chunk.add_blood_splat(&spill, world_age);
            }
        }
    }
    let mut asked = s.state.world_requests.borrow_mut();
    if let Some(WorldRequest::Blood { spills, .. }) = asked.last_mut() {
        spills.push(spill);
    } else {
        let spills = vec![spill];
        asked.push(WorldRequest::Blood { spills, world_age });
    }
}

/// `new IsoZombieGiblets(..)`, let fall at once
pub(super) fn throw<R: JavaRandom>(
    s: &Rc<JavaStatics>,
    rand: &mut RandAbstract<R>,
    at: [f32; 3],
    velocity: [f32; 2],
) {
    let mut spills = Vec::new();
    Giblet::new(rand, at, velocity).fall(rand, &mut spills);
    for v in spills {
        spill(s, v.at, v.kind);
    }
}

impl MenuSession {
    /// The blood the scene's own fights spilled, for `haveBlood`; the scene has it already
    pub fn follow_blood(&self, spills: &[Spill]) {
        let grid = self.lm.statics.state.world_grid.borrow().clone();
        let Some(mut grid) = grid.as_ref().and_then(|g| g.try_borrow_mut().ok()) else {
            return;
        };
        for spill in spills {
            let (cx, cy) = spill.chunk();
            if let Some(chunk) = grid.chunk_mut(cx * 8, cy * 8) {
                chunk.add_blood_splat(spill, 0.0);
            }
        }
    }
}

/// zombie.iso.IsoGridSquare.removeBlood(false, onlyWall)
pub(super) fn remove_blood(s: &JavaStatics, at: At, only_wall: bool) {
    if let Some(grid) = s.state.world_grid.borrow().as_ref() {
        if let Ok(mut grid) = grid.try_borrow_mut() {
            if let Some(chunk) = grid.chunk_mut(at.0, at.1) {
                chunk.remove_blood(at, only_wall);
            }
        }
    }
    request(s, WorldRequest::RemoveBlood { at, only_wall });
}

fn draw<R>(
    s: &JavaStatics,
    f: impl FnOnce(&mut RandAbstract<CellularAutomatonRng>) -> R,
) -> Result<R, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let mut rand = client.rand_standard.borrow_mut();
    Ok(f(&mut rand))
}

fn have_wall_blood(q: &IsoGridSquare) -> bool {
    let blood = |o: &IsoObject| {
        let save = o.save.as_ref();
        save.is_some_and(|v| !v.wall_blood_splats.is_empty())
    };
    q.objects.iter().any(blood)
}

fn have_blood(s: &Js, at: At, wall: bool, floor: bool) -> Result<bool, Fail> {
    if super::exposed_moodles_ui::option_int(s, "optionBloodDecals") == 0 {
        return Ok(false);
    }
    let on_wall = with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        Ok(wall && have_wall_blood(q))
    })?;
    if on_wall || !floor {
        return Ok(on_wall);
    }
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let mut grid = grid.borrow_mut();
    let chunk = grid.chunk_mut(at.0, at.1).ok_or_else(npe)?;
    Ok(chunk.have_floor_blood((at.0, at.1)))
}

/// Whether an object of the square has an attached sprite with one of the names; `floor`: only the floor, or only the rest
fn attached(s: &Js, at: At, names: &[&str], floor: Option<bool>) -> Result<bool, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let is_floor = |o: &IsoObject| o.has_property(&t.sprites, IsoFlagType::solidfloor);
        let of = |o: &&IsoObject| floor.is_none_or(|f| is_floor(o) == f);
        let all = q.objects.iter().filter(of);
        let mut all = all.flat_map(|o| o.attached_anim_sprite.iter().flatten());
        Ok(all.any(|r| {
            let name = t.sprites.sprite(*r).name.as_deref();
            name.is_some_and(|v| names.iter().any(|n| v.contains(n)))
        }))
    })
}

/// zombie.iso.IsoGridSquare.removeGrime, removeGraffiti: every attached sprite with one of the names
fn clean(s: &Js, at: At, names: &[&str]) -> Result<(), Fail> {
    let list = square_object(&s.state, at.0, at.1, at.2).objects(s)?;
    let objects: Vec<Object> = list.0.borrow().iter().cloned().collect();
    for u in &objects {
        let Object::Userdata(u) = u else { continue };
        let o = map_object(u)?;
        let index = o.index.get();
        let dirty: Vec<usize> = with_tables(s, |g, t| {
            let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
            let all = q
                .objects
                .get(index)
                .and_then(|o| o.attached_anim_sprite.as_ref());
            let named = |r| {
                let name = t.sprites.sprite(r).name.as_deref();
                name.is_some_and(|v: &str| names.iter().any(|n| v.contains(n)))
            };
            let all = all.into_iter().flatten().enumerate();
            Ok(all.filter(|(_, r)| named(**r)).map(|(i, _)| i).collect())
        })?;
        if dirty.is_empty() {
            continue;
        }
        change(s, o, |o| {
            for i in dirty.into_iter().rev() {
                remove_attached(o, i);
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn answer(cf: &FrameRef, n: i32, f: impl FnOnce(At) -> Result<bool, Fail>) -> Ret {
    want_args(n, true, 0)?;
    let b = f(square_xyz(cf)?)?;
    ret_bool(cf, b)
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != SQUARE {
        return None;
    }
    Some(match name {
        "haveBlood" => |s, _, cf, n| answer(cf, n, |at| have_blood(s, at, true, true)),
        "haveBloodWall" => |s, _, cf, n| answer(cf, n, |at| have_blood(s, at, true, false)),
        "haveBloodFloor" => |s, _, cf, n| answer(cf, n, |at| have_blood(s, at, false, true)),
        "haveGrime" => |s, _, cf, n| answer(cf, n, |at| attached(s, at, &GRIME, None)),
        "haveGrimeWall" => |s, _, cf, n| answer(cf, n, |at| attached(s, at, &GRIME, Some(false))),
        "haveGrimeFloor" => |s, _, cf, n| answer(cf, n, |at| attached(s, at, &GRIME, Some(true))),
        "haveStains" => |s, _, cf, n| {
            answer(cf, n, |at| {
                Ok(have_blood(s, at, true, true)? || attached(s, at, &GRIME, None)?)
            })
        },
        // (remote, onlyWall)
        "removeBlood" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            bool_arg(cf, 1)?;
            remove_blood(s, square_xyz(cf)?, bool_arg(cf, 2)?);
            Ok(0)
        },
        "removeGrime" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            clean(s, square_xyz(cf)?, &GRIME)?;
            Ok(0)
        },
        "removeGraffiti" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            clean(s, square_xyz(cf)?, &GRAFFITI)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // (square, nbr[, xoffset, yoffset])
        "addBloodSplat" => |s, _, cf, n| {
            if n != 4 {
                want_args(n, false, 2)?;
            }
            let (x, y, z) = xyz(&square_arg(cf, 0)?)?;
            let (x, y, z) = (x as f32, y as f32, z as f32);
            let offset = if n == 4 {
                Some((float_arg(cf, 2)?, float_arg(cf, 3)?))
            } else {
                None
            };
            for _ in 0..int_arg(cf, 1)? {
                let (dx, dy, kind) = draw(s, |r| match offset {
                    Some((dx, dy)) => (dx, dy, r.next(20)),
                    None => {
                        let dx = r.next_float(-0.5, 0.5);
                        let dy = r.next_float(-0.5, 0.5);
                        (dx, dy, r.next(8))
                    }
                })?;
                spill(s, [x + dx, y + dy, z], kind);
            }
            Ok(0)
        },
        _ => return None,
    })
}
