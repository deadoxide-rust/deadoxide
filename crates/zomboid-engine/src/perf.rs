//! Named timings of the port, on every thread (nothing of the original's). Off, and free of clock reads, until `enable`:
//! the desktop client's stutter detector (`zomboid-client/src/hitch.rs`) turns it on and reads it once a frame.
//! To have any new piece of code measured, in any crate: `let _t = zomboid_engine::perf::span("what it does");` at its
//! start. The detector lists it by itself, both when it was slow and when the game froze inside it.
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::ThreadId;
use std::time::Instant;

use crate::se::krka::kahlua::vm::lua_closure::Proto;
use crate::se::krka::kahlua::vm::object::Object;

type Name = Cow<'static, str>;

/// What ended since the last `take`, one for each name.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub name: Name,
    /// ran on a thread other than the window's
    pub worker: bool,
    pub ms: f64,
    pub count: u32,
    pub longest: f64,
}

struct Open {
    id: u64,
    name: Name,
    worker: bool,
    start: Instant,
}

struct State {
    done: Vec<Timing>,
    open: Vec<Open>,
    /// what still waits, by name
    waiting: Vec<(&'static str, usize)>,
}

static ON: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(0);
static MAIN: OnceLock<ThreadId> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State {
    done: Vec::new(),
    open: Vec::new(),
    waiting: Vec::new(),
});

thread_local! {
    static IN_LUA: Cell<bool> = const { Cell::new(false) };
    static LUA_NAMES: RefCell<HashMap<*const Proto, (Rc<Proto>, &'static str)>> = RefCell::default();
}

/// A Lua call shorter than this is only in the total
const LUA_MS: f64 = 0.3;

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn worker() -> bool {
    MAIN.get()
        .is_some_and(|m| *m != std::thread::current().id())
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn add(done: &mut Vec<Timing>, name: Name, worker: bool, ms: f64) {
    match done
        .iter_mut()
        .find(|t| t.worker == worker && t.name == name)
    {
        Some(t) => {
            t.ms += ms;
            t.count += 1;
            t.longest = t.longest.max(ms);
        }
        None => done.push(Timing {
            name,
            worker,
            ms,
            count: 1,
            longest: ms,
        }),
    }
}

/// Timings are kept from here on; the caller's thread is the window's.
pub fn enable() {
    let _ = MAIN.set(std::thread::current().id());
    ON.store(true, Ordering::Relaxed);
}

/// A time measured elsewhere.
pub fn note(name: impl Into<Name>, ms: f64) {
    if ON.load(Ordering::Relaxed) {
        add(&mut state().done, name.into(), worker(), ms);
    }
}

/// How many things wait now to be loaded or drawn; it stands until the next call with the name.
pub fn waiting(name: &'static str, count: usize) {
    if ON.load(Ordering::Relaxed) {
        let waiting = &mut state().waiting;
        match waiting.iter_mut().find(|(n, _)| *n == name) {
            Some(w) => w.1 = count,
            None => waiting.push((name, count)),
        }
    }
}

/// What waits now, without what waits for nothing.
pub fn all_waiting() -> Vec<(&'static str, usize)> {
    let s = state();
    s.waiting.iter().filter(|(_, n)| *n > 0).copied().collect()
}

/// Times until it is dropped.
#[must_use]
pub struct Span(Option<u64>);

pub fn span(name: impl Into<Name>) -> Span {
    if !ON.load(Ordering::Relaxed) {
        return Span(None);
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let open = Open {
        id,
        name: name.into(),
        worker: worker(),
        start: Instant::now(),
    };
    state().open.push(open);
    Span(Some(id))
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(id) = self.0 else { return };
        let mut s = state();
        if let Some(i) = s.open.iter().rposition(|o| o.id == id) {
            let o = s.open.remove(i);
            add(&mut s.done, o.name, o.worker, ms(o.start));
        }
    }
}

/// A call from the host into Lua (the calls inside it are part of it).
#[must_use]
pub struct LuaCall(Option<u64>);

pub fn lua_call(function: &Object) -> LuaCall {
    if !ON.load(Ordering::Relaxed) || IN_LUA.replace(true) {
        return LuaCall(None);
    }
    let mut call = span(lua_name(function));
    LuaCall(call.0.take())
}

impl Drop for LuaCall {
    fn drop(&mut self) {
        let Some(id) = self.0 else { return };
        IN_LUA.set(false);
        let mut s = state();
        if let Some(i) = s.open.iter().rposition(|o| o.id == id) {
            let o = s.open.remove(i);
            let ms = ms(o.start);
            add(&mut s.done, "all Lua calls".into(), o.worker, ms);
            if ms >= LUA_MS {
                add(&mut s.done, o.name, o.worker, ms);
            }
        }
    }
}

/// The file, line and name of a Lua function. Each is made and kept once: the host calls hundreds of them a frame.
fn lua_name(function: &Object) -> &'static str {
    let Object::Closure(c) = function else {
        return "Lua: a Java function";
    };
    LUA_NAMES.with_borrow_mut(|names| {
        let known = names.entry(Rc::as_ptr(&c.prototype));
        // with the prototype, so that its address is never another's
        let (_, name) = known.or_insert_with(|| (c.prototype.clone(), new_lua_name(&c.prototype)));
        *name
    })
}

fn new_lua_name(p: &Proto) -> &'static str {
    let file = p.filename.as_deref().or(p.file.as_deref()).unwrap_or("?");
    let file = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let line = p.lines.first().copied().unwrap_or(0);
    let name = p.name.as_deref().unwrap_or("");
    Box::leak(format!("Lua {file}:{line} {name}").into_boxed_str())
}

/// What ended since the last call, longest first.
pub fn take() -> Vec<Timing> {
    let mut done = std::mem::take(&mut state().done);
    done.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    done
}

/// What is running now, outermost first: the name, whether on a worker thread, and for how many milliseconds.
pub fn running() -> Vec<(Name, bool, f64)> {
    let s = state();
    let open = s.open.iter();
    open.map(|o| (o.name.clone(), o.worker, ms(o.start)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_of_every_thread_are_added_up_and_the_open_ones_are_seen() {
        drop(span("before enable"));
        enable();
        let outer = span("outer");
        for _ in 0..2 {
            drop(span("twice"));
        }
        let other = std::thread::spawn(|| drop(span("twice")));
        assert!(other.join().is_ok());
        assert!(running()
            .iter()
            .any(|(n, worker, _)| n == "outer" && !worker));
        drop(outer);
        waiting("things", 2);
        assert_eq!(all_waiting(), [("things", 2)]);
        waiting("things", 0);
        assert!(all_waiting().is_empty());
        let done = take();
        let count = |name: &str, worker| {
            let mut found = done.iter().filter(|t| t.name == name && t.worker == worker);
            found.next().map(|t| t.count)
        };
        assert_eq!(count("before enable", false), None);
        assert_eq!(count("outer", false), Some(1));
        assert_eq!(count("twice", false), Some(2));
        assert_eq!(count("twice", true), Some(1));
        assert!(!running().iter().any(|(n, ..)| n == "outer"));
    }
}
