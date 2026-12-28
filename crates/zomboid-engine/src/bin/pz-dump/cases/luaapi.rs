//! pz-dump luaapi: the exposed Java methods and global functions the port has written, for tools/measure_lua_api.mjs
//! (no Java side: the original's list is target/oracle/luaexpose.txt). `G <name>`, `S <class> <name>` (static or
//! `new`), `M <class> <name>` (instance). Written means it has an implementation, which may still refuse some arguments.

use std::fmt::Write as _;

pub fn luaapi() -> String {
    use zomboid_engine::zombie::lua::exposed_methods::{global, method};
    use zomboid_engine::zombie::lua::exposed_table::{CLASSES, GLOBALS, JAVA_CLASSES};
    use zomboid_engine::zombie::lua::exposer::Static;
    let mut out = String::new();
    for (name, _) in GLOBALS.iter().filter(|(n, _)| global(n).is_some()) {
        let _ = writeln!(out, "G {name}");
    }
    for c in &CLASSES {
        let class = JAVA_CLASSES[usize::from(c.class)].name;
        for (name, s) in c.statics {
            if matches!(s, Static::Method(_)) && method(class, name, false).is_some() {
                let _ = writeln!(out, "S {class} {name}");
            }
        }
        for (name, _) in c.methods {
            if method(class, name, true).is_some() {
                let _ = writeln!(out, "M {class} {name}");
            }
        }
    }
    out
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1).map(String::as_str) == Some("luaapi")).then(|| Ok(luaapi()))
}
