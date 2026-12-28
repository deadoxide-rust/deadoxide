//! se.krka.kahlua.luaj.compiler.LuaCompiler: Lua source to a closure, and the global `loadstring`/`loadstream`.
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::{Rc, Weak};

use crate::org::luaj::kahluafork::compiler::lex_state::compile;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::kahlua_util::lua_assert;
use crate::se::krka::kahlua::vm::lua_closure::{LuaClosure, Proto};
use crate::se::krka::kahlua::vm::object::{
    cast_string, classes, rstr, JavaClass, JavaFunction, Object, TableRef, Throwable, R,
};

pub static CLASS: JavaClass = JavaClass {
    name: "se.krka.kahlua.luaj.compiler.LuaCompiler",
    superclass: Some(&classes::OBJECT),
    interfaces: &[&classes::JAVA_FUNCTION],
};

const NAMES: [&str; 2] = ["loadstring", "loadstream"];

/// The file statics of `org.luaj.kahluafork.compiler.FuncState` the compiler stamps on prototypes
/// (`currentFile`, `currentfullFile`); `LuaManager` sets them before it loads a file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CompileFiles {
    pub current_file: Option<String>,
    pub currentfull_file: Option<String>,
}

pub struct LuaCompiler {
    index: usize,
}

/// se.krka.kahlua.luaj.compiler.LuaCompiler.register
pub fn register(env: &TableRef) {
    for (i, name) in NAMES.iter().enumerate() {
        KahluaTableImpl::rawset(
            env,
            Object::str(name),
            Object::Function(Rc::new(LuaCompiler { index: i })),
        );
    }
}

/// A chunk's name, its two stamped files and its text (length and hash).
type ChunkKey = (Option<String>, CompileFiles, usize, u64);

thread_local! {
    /// The chunks some state of this thread still runs: the menu's and the inventory's load the same files.
    static COMPILED: RefCell<HashMap<ChunkKey, Weak<Proto>>> = RefCell::default();
}

/// The compiler's error string as the exception it stands for.
fn compile_error(e: String) -> Throwable {
    if let Some(m) = e.strip_prefix("java.lang.ArrayIndexOutOfBoundsException: ") {
        return Throwable::Java {
            class: "java.lang.ArrayIndexOutOfBoundsException",
            message: Some(m.to_string()),
        };
    }
    if let Some(m) = e.strip_prefix("java.lang.NullPointerException: ") {
        return Throwable::npe(m.to_string());
    }
    Throwable::Kahlua(Object::str(&e))
}

/// se.krka.kahlua.luaj.compiler.LuaCompiler.loadis(Reader, String, String, KahluaTable): `chars` is what the
/// reader yields. A chunk that is still loaded in another state of this thread is not compiled again: a prototype never
/// changes.
pub fn loadis(
    chars: Vec<u16>,
    name: Option<&str>,
    source: Option<&str>,
    environment: TableRef,
    files: &CompileFiles,
) -> R<Rc<LuaClosure>> {
    let key = source.is_none().then(|| {
        let mut h = DefaultHasher::new();
        chars.hash(&mut h);
        let name = name.map(str::to_string);
        (name, files.clone(), chars.len(), h.finish())
    });
    let loaded = key
        .as_ref()
        .and_then(|k| COMPILED.with_borrow(|c| c.get(k).and_then(Weak::upgrade)));
    if let Some(p) = loaded {
        return Ok(LuaClosure::new(p, environment, Vec::new()));
    }
    let p = compile(
        chars,
        name,
        source,
        files.current_file.as_deref(),
        files.currentfull_file.as_deref(),
    )
    .map_err(compile_error)?;
    let p = Proto::from_prototype(p);
    if let Some(k) = key {
        COMPILED.with_borrow_mut(|c| c.insert(k, Rc::downgrade(&p)));
    }
    Ok(LuaClosure::new(p, environment, Vec::new()))
}

/// se.krka.kahlua.luaj.compiler.LuaCompiler.loadstring(String, String, KahluaTable): the source goes through
/// UTF-8 bytes and the default (UTF-8) reader.
pub fn loadstring(
    source: &[u16],
    name: Option<&str>,
    environment: TableRef,
    files: &CompileFiles,
) -> R<Rc<LuaClosure>> {
    let text = rstr(source);
    loadis(
        text.encode_utf16().collect(),
        name,
        Some(&text),
        environment,
        files,
    )
}

impl JavaFunction for LuaCompiler {
    /// se.krka.kahlua.luaj.compiler.LuaCompiler.call: a failure answers nil and the message.
    fn call(&self, thread: &mut KahluaThread, cf: &FrameRef, n: i32) -> R<i32> {
        let attempt = (|| -> R<i32> {
            if self.index == 1 {
                lua_assert(n >= 2, "not enough arguments")?;
                let input = cf.get(0);
                lua_assert(!input.is_nil(), "No input given")?;
                let _name = cast_string(&cf.get(1))?;
                return Err(Throwable::runtime(format!(
                    "Invalid type to loadstream: class {}",
                    input.class().map_or("null", |c| c.name)
                )));
            }
            lua_assert(n >= 1, "not enough arguments")?;
            let source = cast_string(&cf.get(0))?;
            lua_assert(source.is_some(), "No source given")?;
            let name = if n >= 2 {
                cast_string(&cf.get(1))?
            } else {
                None
            };
            let env = cf
                .get_environment()
                .unwrap_or_else(KahluaTableImpl::new_ref);
            let name = name.map(|s| rstr(&s));
            let files = thread.platform.compile_files.borrow().clone();
            let closure = loadstring(
                &source.unwrap_or_else(|| Rc::from([])),
                name.as_deref(),
                env,
                &files,
            )?;
            cf.push(Object::Closure(closure))
        })();
        match attempt {
            Ok(n) => Ok(n),
            Err(e @ Throwable::Java { class, .. }) if class.ends_with("Error") => Err(e),
            Err(e) => cf.push2(
                Object::Nil,
                e.get_message().map_or(Object::Nil, |m| Object::str(&m)),
            ),
        }
    }
    /// Object.toString (LuaCompiler has none of its own).
    fn java_to_string(&self) -> String {
        format!("se.krka.kahlua.luaj.compiler.LuaCompiler@{:x}", self.index)
    }
    fn class(&self) -> &'static JavaClass {
        &CLASS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_chunk_is_compiled_once_and_let_go_with_its_last_closure() -> R<()> {
        let load = |text: &str, file: &str| {
            let files = CompileFiles {
                current_file: Some(file.into()),
                currentfull_file: None,
            };
            let chars = text.encode_utf16().collect();
            loadis(chars, Some(file), None, KahluaTableImpl::new_ref(), &files)
        };
        let a = load("return 1", "a.lua")?;
        let again = load("return 1", "a.lua")?;
        assert!(Rc::ptr_eq(&a.prototype, &again.prototype));
        assert!(!Rc::ptr_eq(&*a.env.borrow(), &*again.env.borrow()));
        for (text, file) in [("return 2", "a.lua"), ("return 1", "b.lua")] {
            assert!(!Rc::ptr_eq(&a.prototype, &load(text, file)?.prototype));
        }
        let alive = Rc::downgrade(&a.prototype);
        drop((a, again));
        assert!(alive.upgrade().is_none());
        Ok(())
    }
}
