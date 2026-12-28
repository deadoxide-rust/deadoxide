//! zombie.iso.ISWorldObjectContextMenuLogic, the right-click menu of the world. The original only handles Lua tables, Lua
//! callbacks and exposed methods, so its port is Lua too: `zombie/iso/is_world_object_context_menu_logic.lua` over
//! `zombie/ui/isui_wrapper.lua` (zombie.ui.ISUIWrapper), loaded at the first call. Here: the exposed static methods, and
//! what those two files need that Lua has no function for.
use super::exposed_methods::{npe, ret, string_arg};
use super::exposer::{Fail, Imp, Invoker, JavaStatics};
use crate::java_formatter::{self, FormatArg};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::luaj::compiler::lua_compiler::{loadstring, CompileFiles};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{
    classes::OBJECT, rstr, JavaClass, Object, TableRef, Throwable,
};
use std::rc::Rc;

const LOGIC: &str = "zombie.iso.ISWorldObjectContextMenuLogic";
const WRAPPER_SOURCE: &str = include_str!("../ui/isui_wrapper.lua");
const LOGIC_SOURCE: &str = include_str!("../iso/is_world_object_context_menu_logic.lua");

/// zombie.ui.ISUIWrapper.LuaHelpers: the `J` of the two files.
static HELPERS: JavaClass = JavaClass {
    name: "zombie.ui.ISUIWrapper.LuaHelpers",
    superclass: Some(&OBJECT),
    interfaces: &[],
};
/// `canClimbThroughWindow` is ClimbThroughWindowPositioningParams.canClimb, for a dragged corpse thrown through a window.
const HELPER_NAMES: [&str; 5] = ["log", "pcall", "format", "float", "canClimbThroughWindow"];

fn run(
    thread: &mut KahluaThread,
    source: &str,
    name: &str,
    args: &[Object],
) -> Result<Object, Fail> {
    let env = thread.get_environment();
    let code: Vec<u16> = source.encode_utf16().collect();
    let chunk = loadstring(&code, Some(name), env, &CompileFiles::default()).map_err(Fail::Lua)?;
    thread
        .call_args(&Object::Closure(chunk), args)
        .map_err(Fail::Lua)
}

/// The class's table of static methods.
fn logic(s: &Rc<JavaStatics>, thread: &mut KahluaThread) -> Result<TableRef, Fail> {
    if let Some(t) = s.state.context_menu_logic.borrow().clone() {
        return Ok(t);
    }
    let helpers = KahluaTableImpl::new_ref();
    for name in HELPER_NAMES {
        let f = Invoker::new(&HELPERS, name, 1, false, s);
        KahluaTableImpl::rawset(&helpers, Object::str(name), Object::Function(Rc::new(f)));
    }
    let helpers = Object::Table(helpers);
    let wrapper = run(
        thread,
        WRAPPER_SOURCE,
        "ISUIWrapper",
        std::slice::from_ref(&helpers),
    )?;
    let table = run(
        thread,
        LOGIC_SOURCE,
        "ISWorldObjectContextMenuLogic",
        &[helpers, wrapper],
    )?;
    let Object::Table(t) = table else {
        return Err(npe());
    };
    *s.state.context_menu_logic.borrow_mut() = Some(t.clone());
    Ok(t)
}

fn call(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    name: &str,
) -> Result<Object, Fail> {
    let f = KahluaTableImpl::rawget(&logic(s, thread)?, &Object::str(name)).map_err(Fail::Lua)?;
    let args: Vec<Object> = (0..n).map(|i| cf.get(i)).collect();
    thread.call_args(&f, &args).map_err(Fail::Lua)
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class == HELPERS.name {
        return helper(name);
    }
    if class != LOGIC {
        return None;
    }
    Some(match name {
        "fetch" => |s, t, cf, n| call(s, t, cf, n, "fetch").map(|_| 0),
        "createMenuEntries" => |s, t, cf, n| {
            let found = call(s, t, cf, n, "createMenuEntries")?;
            ret(cf, found)
        },
        "callCustomFunction" => |s, t, cf, n| call(s, t, cf, n, "callCustomFunction").map(|_| 0),
        "checkBlowTorchForBarricade" => |s, t, cf, n| {
            let has = call(s, t, cf, n, "checkBlowTorchForBarricade")?;
            ret(cf, has)
        },
        _ => return None,
    })
}

fn helper(name: &str) -> Option<Imp> {
    Some(match name {
        "log" => |s, _, cf, _| {
            let text = string_arg(cf, 0)?.unwrap_or_default();
            s.loader.borrow_mut().log.push(text);
            Ok(0)
        },
        // LuaCaller.protectedCall: the results of the call; an error is logged and gives none
        "pcall" => |s, t, cf, n| {
            let args: Vec<Object> = (1..n).map(|i| cf.get(i)).collect();
            let results = t.pcall_args(&cf.get(0), &args).map_err(Fail::Lua)?;
            if !matches!(results.first(), Some(Object::Boolean(true))) {
                let message = results.get(1).map_or(String::new(), Object::java_to_string);
                s.loader.borrow_mut().log.push(format!("ERROR: {message}"));
                return Ok(0);
            }
            for r in &results[1..] {
                cf.push(r.clone()).map_err(Fail::Lua)?;
            }
            Ok(results.len() as i32 - 1)
        },
        "format" => |_, _, cf, n| {
            let pattern = string_arg(cf, 0)?.ok_or_else(npe)?;
            let args: Vec<Object> = (1..n).map(|i| cf.get(i)).collect();
            let text = format(&pattern, &args).map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            ret(cf, Object::str(&text))
        },
        "canClimbThroughWindow" => |s, t, cf, _| {
            let Object::Userdata(w) = cf.get(1) else {
                return Err(npe());
            };
            let can = super::corpse_drag::can_climb(s, t, &cf.get(0), &w)?;
            ret(cf, Object::Boolean(can))
        },
        // a double kept as the original's float
        "float" => |_, _, cf, _| match cf.get(0) {
            Object::Number(v) => ret(cf, Object::Number(f64::from(v as f32))),
            _ => Err(npe()),
        },
        _ => return None,
    })
}

/// String.format(Locale.ENGLISH, pattern, args) with the conversions the two files use (`%s %d %.Nf`). The arguments of
/// `%d` are Integers in the original and Lua numbers here.
fn format(pattern: &str, args: &[Object]) -> Result<String, String> {
    let kinds = pattern.split('%').skip(1).map(|p| {
        p.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit())
            .chars()
            .next()
    });
    let args: Vec<FormatArg> = args
        .iter()
        .zip(kinds)
        .map(|(a, kind)| match a {
            Object::Nil => FormatArg::Null,
            Object::String(s) => FormatArg::Str(rstr(s)),
            Object::Number(v) if kind == Some('d') => FormatArg::Str((*v as i64).to_string()),
            Object::Number(v) => FormatArg::Double(*v),
            o => FormatArg::Str(o.java_to_string()),
        })
        .collect();
    java_formatter::format(&pattern.replace("%d", "%s"), &args).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_as_java() {
        let n = Object::Number;
        assert_eq!(
            format("%s (%d)", &[Object::str("Nails"), n(3.0)]).unwrap(),
            "Nails (3)"
        );
        assert_eq!(
            format("%s: %.0f / 100", &[Object::str("Blood"), n(12.5)]).unwrap(),
            "Blood: 13 / 100"
        );
        assert_eq!(format("%.2fL", &[n(0.125)]).unwrap(), "0.13L");
    }
}
