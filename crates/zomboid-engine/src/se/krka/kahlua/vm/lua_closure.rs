//! se.krka.kahlua.vm.LuaClosure: a prototype with its environment and upvalues.
use std::cell::RefCell;
use std::rc::Rc;

use super::coroutine::UpValueRef;
use super::object::{identity_hash_code, intern, Object, TableRef};
use super::prototype::{Constant, Prototype};
use crate::java::integer_to_string_radix;

/// se.krka.kahlua.vm.Prototype as the VM runs it: the compiler's prototype with its constants as Lua values,
/// made once, so every closure of it shares the same constant objects (as the original's constant array).
pub struct Proto {
    pub code: Box<[i32]>,
    pub constants: Box<[Object]>,
    pub prototypes: Box<[Rc<Proto>]>,
    pub num_params: i32,
    pub is_vararg: bool,
    pub name: Option<String>,
    pub lines: Box<[i32]>,
    pub num_upvalues: i32,
    pub max_stacksize: i32,
    /// `file` and `filename` are one text for every function of a file.
    pub file: Option<Rc<str>>,
    pub filename: Option<Rc<str>>,
}

impl Proto {
    pub fn from_prototype(p: Prototype) -> Rc<Proto> {
        Self::nested(p, &None, &None)
    }

    /// `from_prototype` inside a function with these `file` and `filename`.
    fn nested(p: Prototype, file: &Option<Rc<str>>, filename: &Option<Rc<str>>) -> Rc<Proto> {
        let share = |own: Option<String>, outer: &Option<Rc<str>>| match (own, outer) {
            (Some(own), Some(outer)) if *own == **outer => Some(outer.clone()),
            (own, _) => own.map(Rc::from),
        };
        let file = share(p.file, file);
        let filename = share(p.filename, filename);
        Rc::new(Proto {
            constants: p
                .constants
                .into_iter()
                .map(|k| match k {
                    Constant::Nil => Object::Nil,
                    Constant::Boolean(b) => Object::Boolean(b),
                    Constant::Number(d) => Object::Number(d),
                    // LexState.newstring, Prototype.toString: every string constant is `intern()`ed
                    Constant::String(s) => Object::String(intern(&s)),
                })
                .collect(),
            prototypes: p
                .prototypes
                .into_iter()
                .map(|p| Self::nested(p, &file, &filename))
                .collect(),
            code: p.code.into(),
            num_params: p.num_params,
            is_vararg: p.is_vararg,
            name: p.name,
            lines: p.lines.into(),
            num_upvalues: p.num_upvalues,
            max_stacksize: p.max_stacksize,
            file,
            filename,
        })
    }
}

/// se.krka.kahlua.vm.LuaClosure (`LuaCompiler.rewriteEvents` rerouting, a reload feature, is not ported).
pub struct LuaClosure {
    pub prototype: Rc<Proto>,
    pub env: RefCell<TableRef>,
    pub upvalues: Vec<UpValueRef>,
    pub debug_name: RefCell<Option<String>>,
}

impl LuaClosure {
    /// se.krka.kahlua.vm.LuaClosure.<init> with its upvalues filled.
    pub fn new(prototype: Rc<Proto>, env: TableRef, upvalues: Vec<UpValueRef>) -> Rc<LuaClosure> {
        Rc::new(LuaClosure {
            prototype,
            env: RefCell::new(env),
            upvalues,
            debug_name: RefCell::new(None),
        })
    }

    /// se.krka.kahlua.vm.LuaClosure.toString
    pub fn java_to_string(c: &Rc<LuaClosure>) -> String {
        let p = &c.prototype;
        match p.lines.first() {
            Some(l) => format!("function {}:{l}", p.name.as_deref().unwrap_or("null")),
            None => format!(
                "function[{}]",
                integer_to_string_radix(identity_hash_code(c), 36)
            ),
        }
    }
}
