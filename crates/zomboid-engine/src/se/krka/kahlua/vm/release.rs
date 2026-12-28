//! What the JVM's garbage collector does for a Lua state nobody uses any more. The state is full of reference cycles
//! (a function's environment is the table that holds the function), which `Rc` never frees.
use super::object::Object;

/// Empties every table, closure upvalue and coroutine reachable from `roots`, so that their cycles end and the memory
/// goes back. Only for a Lua state that is over: whoever still holds one of its tables finds it empty.
pub fn release(roots: Vec<Object>) {
    // what was emptied adds nothing when it is met again, so the walk ends without a set of visited objects
    let mut pending = roots;
    while let Some(o) = pending.pop() {
        match o {
            Object::Table(t) => {
                if let Ok(mut t) = t.try_borrow_mut() {
                    t.take_references(&mut pending);
                }
            }
            Object::Closure(c) => {
                for u in &c.upvalues {
                    if let Ok(mut u) = u.try_borrow_mut() {
                        pending.push(u.take());
                    }
                }
            }
            Object::Coroutine(c) => {
                if let Ok(mut c) = c.try_borrow_mut() {
                    c.take_references(&mut pending);
                }
            }
            Object::Nil
            | Object::Boolean(_)
            | Object::Number(_)
            | Object::String(_)
            | Object::Function(_)
            | Object::Userdata(_) => {}
        }
    }
}
