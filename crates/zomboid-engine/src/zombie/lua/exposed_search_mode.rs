//! zombie.iso.SearchMode, SearchMode.PlayerSearchMode and SearchMode.SearchModeFloat as Lua values. The three share one
//! [`SearchMode`]; each Java object has one Lua object, so the Lua compares them by identity as in the original.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, this, ud, want_args,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Throwable, Userdata};
use crate::zombie::iso::search_mode::{SearchMode, SearchModeFloat};

const SEARCH_MODE: &str = "zombie.iso.SearchMode";
const PLAYER_SEARCH_MODE: &str = "zombie.iso.SearchMode$PlayerSearchMode";
const SEARCH_MODE_FLOAT: &str = "zombie.iso.SearchMode$SearchModeFloat";

/// SearchMode.instance and the Lua objects of its players and their floats.
pub struct SearchModeObject {
    pub sm: Rc<RefCell<SearchMode>>,
    players: [Rc<PlayerSearchModeObject>; 4],
}

/// One `plrModes[i]`.
pub struct PlayerSearchModeObject {
    sm: Rc<RefCell<SearchMode>>,
    idx: usize,
    /// radius, gradientWidth, blur, desat, darkness
    floats: [Rc<SearchModeFloatObject>; 5],
}

/// One SearchModeFloat field of `plrModes[idx]` (`which`: radius, gradientWidth, blur, desat, darkness).
pub struct SearchModeFloatObject {
    sm: Rc<RefCell<SearchMode>>,
    idx: usize,
    which: usize,
}

impl SearchModeFloatObject {
    fn with<R>(&self, f: impl FnOnce(&mut SearchModeFloat) -> R) -> R {
        let mut sm = self.sm.borrow_mut();
        let p = &mut sm.plr_modes[self.idx];
        f(match self.which {
            0 => &mut p.radius,
            1 => &mut p.gradient_width,
            2 => &mut p.blur,
            3 => &mut p.desat,
            _ => &mut p.darkness,
        })
    }
}

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(SearchModeObject, SEARCH_MODE);
userdata!(PlayerSearchModeObject, PLAYER_SEARCH_MODE);
userdata!(SearchModeFloatObject, SEARCH_MODE_FLOAT);

/// zombie.iso.SearchMode.getInstance: made on first use.
pub fn instance(s: &Rc<JavaStatics>) -> Rc<SearchModeObject> {
    let mut slot = s.state.search_mode.borrow_mut();
    slot.get_or_insert_with(|| {
        let sm = Rc::new(RefCell::new(SearchMode::new()));
        let players = std::array::from_fn(|idx| {
            let floats = std::array::from_fn(|which| {
                Rc::new(SearchModeFloatObject {
                    sm: sm.clone(),
                    idx,
                    which,
                })
            });
            Rc::new(PlayerSearchModeObject {
                sm: sm.clone(),
                idx,
                floats,
            })
        });
        Rc::new(SearchModeObject { sm, players })
    })
    .clone()
}

fn me<T: 'static>(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<T>(cf)
}

/// `plrModes[plrIdx]` of a Java array of 4: ArrayIndexOutOfBoundsException outside.
fn plr_idx(cf: &FrameRef, i: i32) -> Result<usize, Fail> {
    let i = int_arg(cf, i)?;
    if (0..4).contains(&i) {
        Ok(i as usize)
    } else {
        Err(Fail::Lua(Throwable::Java {
            class: "java.lang.ArrayIndexOutOfBoundsException",
            message: Some(format!("Index {i} out of bounds for length 4")),
        }))
    }
}

macro_rules! search_mode {
    ($cf:expr, $o:ident, $body:expr) => {{
        let u = me::<SearchModeObject>($cf)?;
        let $o = u
            .as_any()
            .downcast_ref::<SearchModeObject>()
            .ok_or_else(npe)?;
        #[allow(clippy::let_and_return)]
        let r = $body;
        r
    }};
}
macro_rules! player_mode {
    ($cf:expr, $o:ident, $body:expr) => {{
        let u = me::<PlayerSearchModeObject>($cf)?;
        let $o = u
            .as_any()
            .downcast_ref::<PlayerSearchModeObject>()
            .ok_or_else(npe)?;
        #[allow(clippy::let_and_return)]
        let r = $body;
        r
    }};
}
macro_rules! mode_float {
    ($cf:expr, $o:ident, $body:expr) => {{
        let u = me::<SearchModeFloatObject>($cf)?;
        let $o = u
            .as_any()
            .downcast_ref::<SearchModeFloatObject>()
            .ok_or_else(npe)?;
        #[allow(clippy::let_and_return)]
        let r = $body;
        r
    }};
}

/// LuaManager.GlobalObject.getSearchMode: SearchMode.getInstance()
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getSearchMode" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            ret(cf, ud(instance(s)))
        },
        _ => return None,
    })
}

/// SearchMode's static methods.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // SearchMode.getInstance
        (SEARCH_MODE, "getInstance") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(instance(s)))
        },
        // SearchMode.reset: `instance = null`
        (SEARCH_MODE, "reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            *s.state.search_mode.borrow_mut() = None;
            Ok(0)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        SEARCH_MODE => search_mode_method(name),
        PLAYER_SEARCH_MODE => player_method(name),
        SEARCH_MODE_FLOAT => float_method(name),
        _ => None,
    }
}

/// The SearchModeFloat of player `plrIdx` named by `which` (see [`SearchModeFloatObject`]).
fn ret_player_float(cf: &FrameRef, o: &SearchModeObject, which: usize) -> super::exposer::Ret {
    let i = plr_idx(cf, 1)?;
    ret(cf, ud(o.players[i].floats[which].clone()))
}

fn search_mode_method(name: &str) -> Option<Imp> {
    Some(match name {
        // SearchMode.getSearchModeForPlayer: `plrModes[index]`
        "getSearchModeForPlayer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                ret(cf, ud(o.players[i].clone()))
            })
        },
        "getFadeTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            search_mode!(cf, o, ret_float(cf, o.sm.borrow().fade_time))
        },
        "setFadeTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, {
                o.sm.borrow_mut().fade_time = float_arg(cf, 1)?;
                Ok(0)
            })
        },
        "isOverride" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                ret_bool(cf, o.sm.borrow().plr_modes[i].r#override)
            })
        },
        "setOverride" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                o.sm.borrow_mut().plr_modes[i].r#override = bool_arg(cf, 2)?;
                Ok(0)
            })
        },
        "isOverrideSearchManager" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                ret_bool(cf, o.sm.borrow().plr_modes[i].override_search_manager)
            })
        },
        "setOverrideSearchManager" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                o.sm.borrow_mut().plr_modes[i].override_search_manager = bool_arg(cf, 2)?;
                Ok(0)
            })
        },
        "isEnabled" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                ret_bool(cf, o.sm.borrow().plr_modes[i].enabled)
            })
        },
        "setEnabled" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            search_mode!(cf, o, {
                let i = plr_idx(cf, 1)?;
                let b = bool_arg(cf, 2)?;
                o.sm.borrow_mut().set_enabled(i, b);
                Ok(0)
            })
        },
        "getRadius" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, ret_player_float(cf, o, 0))
        },
        "getGradientWidth" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, ret_player_float(cf, o, 1))
        },
        "getBlur" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, ret_player_float(cf, o, 2))
        },
        "getDesat" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, ret_player_float(cf, o, 3))
        },
        "getDarkness" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            search_mode!(cf, o, ret_player_float(cf, o, 4))
        },
        _ => return None,
    })
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getRadius" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_mode!(cf, o, ret(cf, ud(o.floats[0].clone())))
        },
        "getGradientWidth" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_mode!(cf, o, ret(cf, ud(o.floats[1].clone())))
        },
        "getBlur" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_mode!(cf, o, ret(cf, ud(o.floats[2].clone())))
        },
        "getDesat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_mode!(cf, o, ret(cf, ud(o.floats[3].clone())))
        },
        "getDarkness" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_mode!(cf, o, ret(cf, ud(o.floats[4].clone())))
        },
        "isShaderEnabled" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_mode!(
                cf,
                o,
                ret_bool(cf, o.sm.borrow().plr_modes[o.idx].is_shader_enabled())
            )
        },
        // getShaderBlur/Desat/Radius/GradientWidth/Darkness need isPlayerExterior (the square's isInARoom): NOT
        // PORTED, so they stay unanswered
        _ => return None,
    })
}

fn float_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getExterior" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.exterior)))
        },
        "getTargetExterior" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.target_exterior)))
        },
        "getInterior" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.interior)))
        },
        "getTargetInterior" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.target_interior)))
        },
        "getMin" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.min)))
        },
        "getMax" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.max)))
        },
        "getStepsize" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, ret_float(cf, o.with(|f| f.stepsize)))
        },
        "setExterior" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            mode_float!(cf, o, {
                let v = float_arg(cf, 1)?;
                o.with(|f| f.exterior = v);
                Ok(0)
            })
        },
        "setTargetExterior" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            mode_float!(cf, o, {
                let v = float_arg(cf, 1)?;
                o.with(|f| f.target_exterior = v);
                Ok(0)
            })
        },
        "setInterior" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            mode_float!(cf, o, {
                let v = float_arg(cf, 1)?;
                o.with(|f| f.interior = v);
                Ok(0)
            })
        },
        "setTargetInterior" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            mode_float!(cf, o, {
                let v = float_arg(cf, 1)?;
                o.with(|f| f.target_interior = v);
                Ok(0)
            })
        },
        "set" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            mode_float!(cf, o, {
                let a = [
                    float_arg(cf, 1)?,
                    float_arg(cf, 2)?,
                    float_arg(cf, 3)?,
                    float_arg(cf, 4)?,
                ];
                o.with(|f| f.set(a[0], a[1], a[2], a[3]));
                Ok(0)
            })
        },
        "setAll" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            mode_float!(cf, o, {
                let v = float_arg(cf, 1)?;
                o.with(|f| f.set_all(v));
                Ok(0)
            })
        },
        "setTargets" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            mode_float!(cf, o, {
                let (e, i) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
                o.with(|f| f.set_targets(e, i));
                Ok(0)
            })
        },
        "update" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            mode_float!(cf, o, {
                let d = float_arg(cf, 1)?;
                o.with(|f| f.update(d));
                Ok(0)
            })
        },
        "equalise" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, {
                o.with(SearchModeFloat::equalise);
                Ok(0)
            })
        },
        "reset" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, {
                o.with(SearchModeFloat::reset);
                Ok(0)
            })
        },
        "resetAll" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            mode_float!(cf, o, {
                o.with(SearchModeFloat::reset_all);
                Ok(0)
            })
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::se::krka::kahlua::luaj::compiler::lua_compiler::{loadstring, CompileFiles};
    use crate::se::krka::kahlua::vm::object::Object;
    use crate::zombie::lua::lua_manager::LuaManager;
    use std::path::{Path, PathBuf};

    /// The Lua side of SearchMode as ISSearchManager and ISSearchMode use it: one instance until SearchMode.reset,
    /// one PlayerSearchMode and SearchModeFloat object per Java object, setEnabled starting the fade, and Java's
    /// array bounds. Needs the game's stdlib.lua (PZ_ROOT, else the parent of the repo).
    #[test]
    fn lua_sees_one_search_mode() {
        let root = std::env::var_os("PZ_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        if !root.join("stdlib.lua").is_file() {
            return;
        }
        let mut lua = LuaManager::init(&root).expect("LuaManager.init");
        let code = r#"
local sm = getSearchMode()
assert(sm == SearchMode.getInstance())
local p0 = sm:getSearchModeForPlayer(0)
assert(p0 == sm:getSearchModeForPlayer(0) and p0 ~= sm:getSearchModeForPlayer(1))
assert(p0:getRadius() == sm:getRadius(0) and p0:getBlur() ~= p0:getDesat())
assert(p0:getRadius():getTargetExterior() == 4 and p0:getRadius():getMax() == 50)
assert(not sm:isEnabled(0) and not p0:isShaderEnabled())
sm:setEnabled(0, true)
assert(sm:isEnabled(0) and p0:isShaderEnabled() and not sm:isEnabled(1))
p0:getDarkness():setAll(0.5)
assert(sm:getDarkness(0):getInterior() == 0.5)
local ok, err = pcall(function() sm:getSearchModeForPlayer(4) end)
assert(not ok and string.find(tostring(err), 'Index 4 out of bounds for length 4', 1, true), tostring(err))
SearchMode.reset()
assert(getSearchMode() ~= sm and not getSearchMode():isEnabled(0))
"#;
        let closure = loadstring(
            &code.encode_utf16().collect::<Vec<_>>(),
            Some("search_mode_fixture"),
            lua.env.clone(),
            &CompileFiles::default(),
        )
        .expect("compile");
        let result = lua
            .thread
            .pcall_args(&Object::Closure(closure), &[])
            .expect("run");
        assert!(
            matches!(result.first(), Some(Object::Boolean(true))),
            "{result:?}"
        );
    }
}
