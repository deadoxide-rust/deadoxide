//! zombie.worldMap.WorldMapVisited as a Lua value: the static `instance`, what the game's Lua calls on it, and the
//! frame's update.
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_methods::{hash, int_arg, npe, ret, this, want_args};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::world_map::world_map_visited::{GridBounds, WorldMapVisited};

const CLASS: &str = "zombie.worldMap.WorldMapVisited";

/// One WorldMapVisited
pub struct WorldMapVisitedObject(pub RefCell<WorldMapVisited>);

impl Userdata for WorldMapVisitedObject {
    fn class(&self) -> &'static JavaClass {
        class_named(CLASS)
    }
    fn java_to_string(&self) -> String {
        format!("{CLASS}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// WorldMapVisited.instance, with what getInstance reads to make it: the meta grid's bounds and the save's file
#[derive(Default)]
pub struct MapVisitedState {
    pub instance: Option<Rc<WorldMapVisitedObject>>,
    pub world: Option<(GridBounds, PathBuf)>,
}

/// zombie.worldMap.WorldMapVisited.getInstance: made by the first call, from map_visited.bin
pub fn instance(
    s: &Rc<JavaStatics>,
    map_all_known: &mut dyn FnMut() -> Result<bool, Fail>,
) -> Result<Rc<WorldMapVisitedObject>, Fail> {
    if let Some(v) = &s.state.map_visited.borrow().instance {
        return Ok(v.clone());
    }
    // `IsoWorld.instance.MetaGrid is null`
    let (grid, file) = s.state.map_visited.borrow().world.clone().ok_or_else(npe)?;
    let mut v = WorldMapVisited::new(grid);
    let all_known = map_all_known()?;
    v.map_all_known = all_known;
    if !v.main_menu {
        let loaded = match std::fs::read(&file) {
            Ok(data) => v.load(Some(&data)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => v.load(None),
            Err(e) => Err(e.to_string()),
        };
        let saved = match loaded {
            Ok(()) => {
                if all_known {
                    v.set_known_in_cells(grid.min_x, grid.min_y, grid.max_x, grid.max_y);
                }
                std::fs::write(&file, v.save()).map_err(|e| e.to_string())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = saved {
            eprintln!("{}: {e}", file.display());
        }
    }
    let v = Rc::new(WorldMapVisitedObject(RefCell::new(v)));
    s.state.map_visited.borrow_mut().instance = Some(v.clone());
    Ok(v)
}

/// zombie.worldMap.WorldMapVisited.Reset
pub fn reset(s: &JavaStatics) {
    if let Some(v) = s.state.map_visited.borrow_mut().instance.take() {
        v.0.borrow_mut().destroy();
    }
}

/// The class's static methods
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (CLASS, "getInstance") => |s, t, cf, n| {
            want_args(n, false, 0)?;
            let v = get_instance(s, t)?;
            ret(cf, Object::Userdata(v))
        },
        (CLASS, "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            reset(s);
            Ok(0)
        },
        _ => return None,
    })
}

/// `WorldMapVisited.getInstance()` as Lua's calls reach it
pub(super) fn get_instance(
    s: &Rc<JavaStatics>,
    t: &mut crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread,
) -> Result<Rc<WorldMapVisitedObject>, Fail> {
    instance(s, &mut || map_all_known(s, t))
}

/// SandboxOptions.map.mapAllKnown
fn map_all_known(
    s: &Rc<JavaStatics>,
    t: &mut crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread,
) -> Result<bool, Fail> {
    let o = super::exposed_methods::sandbox_options_instance(s, t)?;
    let known = o.0.borrow().get("Map.MapAllKnown").cloned();
    Ok(matches!(
        known,
        Some(crate::zombie::sandbox_options::Value::Boolean(true))
    ))
}

fn me(cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<WorldMapVisitedObject>(cf)
}

fn visited(v: &Rc<dyn Userdata>) -> Result<&RefCell<WorldMapVisited>, Fail> {
    let v = v.as_any().downcast_ref::<WorldMapVisitedObject>();
    v.map(|v| &v.0).ok_or_else(npe)
}

/// The instance methods the game's Lua calls
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    macro_rules! region {
        ($method:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 4)?;
                let v = me(cf)?;
                let r = [
                    int_arg(cf, 1)?,
                    int_arg(cf, 2)?,
                    int_arg(cf, 3)?,
                    int_arg(cf, 4)?,
                ];
                visited(&v)?.borrow_mut().$method(r[0], r[1], r[2], r[3]);
                Ok(0)
            }
        };
    }
    Some(match name {
        "setKnownInSquares" => region!(set_known_in_squares),
        "clearKnownInSquares" => region!(clear_known_in_squares),
        "setVisitedInSquares" => region!(set_visited_in_squares),
        "clearVisitedInSquares" => region!(clear_visited_in_squares),
        "setKnownInCells" => region!(set_known_in_cells),
        "clearKnownInCells" => region!(clear_known_in_cells),
        "setVisitedInCells" => region!(set_visited_in_cells),
        "clearVisitedInCells" => region!(clear_visited_in_cells),
        "forget" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            visited(&me(cf)?)?.borrow_mut().forget();
            Ok(0)
        },
        _ => return None,
    })
}

impl MenuSession {
    /// zombie.worldMap.WorldMapVisited.update
    pub(super) fn update_map_visited(&mut self) -> Result<(), String> {
        let s = self.lm.statics.clone();
        let thread = &mut self.lm.thread;
        let visited =
            instance(&s, &mut || map_all_known(&s, thread)).map_err(|e| format!("{e:?}"))?;
        if let Some(p) = &self.world_load.player0 {
            if !super::ingame_time::is_dead(p) {
                let p = p.player.borrow();
                let m = &p.character.moving;
                visited.0.borrow_mut().update_player(0, m.x, m.y);
            }
        }
        Ok(())
    }
}
