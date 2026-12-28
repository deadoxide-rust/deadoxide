//! Live desktop UI services from LuaManager.GlobalObject. Only active UI
//! sessions reach these functions; the pre-game Invoker contract is unchanged.
use super::*;
use crate::se::krka::kahlua::vm::{
    kahlua_util::get_class_metatables,
    object::{classes, JavaClass, JavaFunction, R},
};
use std::cmp::Ordering;

// GameWindow.init selects DummySoundManager when Core.soundDisabled. The
// Rust desktop client has no audio backend; it uses this exact no-sound slice,
// not SoundManager's FMOD event implementation or a fabricated event ID.
static BASE_SOUND: JavaClass = JavaClass {
    name: "zombie.BaseSoundManager",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static DUMMY_SOUND: JavaClass = JavaClass {
    name: "zombie.DummySoundManager",
    superclass: Some(&BASE_SOUND),
    interfaces: &[],
};
struct DummySoundManager;
impl Userdata for DummySoundManager {
    fn class(&self) -> &'static JavaClass {
        &DUMMY_SOUND
    }
    fn java_to_string(&self) -> String {
        DUMMY_SOUND.name.into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct SoundMethod(&'static str);
impl JavaFunction for SoundMethod {
    fn class(&self) -> &'static JavaClass {
        &classes::OBJECT
    }
    fn java_to_string(&self) -> String {
        self.0.into()
    }
    fn call(&self, _: &mut KahluaThread, cf: &FrameRef, n: i32) -> R<i32> {
        let valid_receiver =
            matches!(cf.get(0),Object::Userdata(u) if u.as_any().is::<DummySoundManager>());
        if n != 2 || !valid_receiver {
            return Err(Throwable::runtime(format!(
                "{}: expected DummySoundManager method and one argument",
                self.0
            )));
        }
        let value = cf.get(1);
        match self.0 {
            // DummySoundManager.java:209: even a null name returns 0L.
            "playUISound" if matches!(value, Object::Nil | Object::String(_)) => {
                cf.push(Object::Number(0.0))
            }
            // Both overloads always return false, regardless of name/handle.
            "isPlayingUISound"
                if matches!(value, Object::Nil | Object::String(_) | Object::Number(_)) =>
            {
                cf.push(Object::Boolean(false))
            }
            "stopUISound" if matches!(value, Object::Number(_)) => Ok(0),
            _ => Err(Throwable::runtime(format!(
                "{}: unsupported argument",
                self.0
            ))),
        }
    }
}

pub(super) fn get_sound_manager(
    s: &Rc<JavaStatics>,
    _: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Ret {
    super::super::exposed_client::static_args(n, 0)?;
    if let Some(value) = s.state.ui_runtime.borrow().dummy_sound_manager.clone() {
        return super::super::exposed_methods::ret(cf, value);
    }
    let env = s.env().map_err(Fail::Lua)?;
    let metas = get_class_metatables(&env).map_err(Fail::Lua)?;
    let index = s.platform.new_table();
    for name in ["playUISound", "isPlayingUISound", "stopUISound"] {
        KahluaTableImpl::rawset(
            &index,
            Object::str(name),
            Object::Function(Rc::new(SoundMethod(name))),
        );
    }
    let meta = s.platform.new_table();
    KahluaTableImpl::rawset(&meta, Object::str("__index"), Object::Table(index));
    KahluaTableImpl::rawset(
        &metas,
        s.platform.class_object(&DUMMY_SOUND),
        Object::Table(meta),
    );
    let value = Object::Userdata(Rc::new(DummySoundManager));
    s.state.ui_runtime.borrow_mut().dummy_sound_manager = Some(value.clone());
    super::super::exposed_methods::ret(cf, value)
}

// java.util.Objects.equals: String/Double compare by value, table/closure and
// the scoped item proxies by identity. Java Double.equals canonicalizes NaN.
fn equal(a: &Object, b: &Object) -> bool {
    match (a, b) {
        (Object::String(a), Object::String(b)) => a == b,
        (Object::Number(a), Object::Number(b)) if a.is_nan() && b.is_nan() => true,
        _ => a.same(b),
    }
}

// LuaManager.GlobalObject.TimSortComparator.compare: only Boolean.TRUE
// means less. pcallBoolean returns null on protected errors or non-booleans.
fn compare(thread: &mut KahluaThread, fun: &Object, a: &Object, b: &Object) -> R<Ordering> {
    if equal(a, b) {
        return Ok(Ordering::Equal);
    }
    let result = thread.pcall_args(fun, &[a.clone(), b.clone()])?;
    Ok(
        if matches!(
            result.as_slice(),
            [Object::Boolean(true), Object::Boolean(true), ..]
        ) {
            Ordering::Less
        } else {
            Ordering::Greater
        },
    )
}

// JDK TimSort's MIN_MERGE=32, minRunLength, countRunAndMakeAscending and
// binarySort. Stable insertion moves the pivot *after* any equal key.
fn min_run(mut n: usize) -> usize {
    let mut r = 0;
    while n >= 32 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}
fn ascending_run<T>(
    a: &mut [T],
    start: usize,
    cmp: &mut impl FnMut(&T, &T) -> R<Ordering>,
) -> R<usize> {
    let mut end = start + 1;
    if end == a.len() {
        return Ok(end);
    }
    let descending = cmp(&a[end], &a[start])? == Ordering::Less;
    end += 1;
    while end < a.len() {
        if (cmp(&a[end], &a[end - 1])? == Ordering::Less) != descending {
            break;
        }
        end += 1;
    }
    if descending {
        a[start..end].reverse();
    }
    Ok(end)
}
fn binary_sort<T: Clone>(
    a: &mut [T],
    lo: usize,
    hi: usize,
    start: usize,
    cmp: &mut impl FnMut(&T, &T) -> R<Ordering>,
) -> R<()> {
    for i in start..hi {
        let pivot = a[i].clone();
        let (mut left, mut right) = (lo, i);
        while left < right {
            let mid = left + (right - left) / 2;
            if cmp(&pivot, &a[mid])? == Ordering::Less {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        a[left..=i].rotate_right(1);
    }
    Ok(())
}

// Stable natural-run merge, using TimSort's run stack collapse invariants.
// The original JDK mergeLo/mergeHi galloping optimizations are not needed
// for the pure, deterministic inventory comparators; callback call counts
// for large arrays and invalid/side-effecting comparators are not parity.
fn merge_at<T: Clone>(
    a: &mut [T],
    runs: &mut Vec<(usize, usize)>,
    i: usize,
    cmp: &mut impl FnMut(&T, &T) -> R<Ordering>,
) -> R<()> {
    let (lo, l) = runs[i];
    let (mid, r) = runs[i + 1];
    debug_assert_eq!(lo + l, mid);
    let left = a[lo..mid].to_vec();
    let (mut p, mut q, mut dest) = (0, mid, lo);
    while p < l && q < mid + r {
        if cmp(&a[q], &left[p])? == Ordering::Less {
            a[dest] = a[q].clone();
            q += 1;
        } else {
            a[dest] = left[p].clone();
            p += 1;
        }
        dest += 1;
    }
    if p < l {
        a[dest..dest + l - p].clone_from_slice(&left[p..]);
    }
    runs[i] = (lo, l + r);
    runs.remove(i + 1);
    Ok(())
}
fn tim_sort_values<T: Clone>(a: &mut [T], mut cmp: impl FnMut(&T, &T) -> R<Ordering>) -> R<()> {
    if a.len() < 2 {
        return Ok(());
    }
    if a.len() < 32 {
        let end = ascending_run(a, 0, &mut cmp)?;
        let len = a.len();
        return binary_sort(a, 0, len, end, &mut cmp);
    }
    let min = min_run(a.len());
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut lo = 0;
    while lo < a.len() {
        let natural = ascending_run(a, lo, &mut cmp)?;
        let end = natural.max((lo + min).min(a.len()));
        binary_sort(a, lo, end, natural, &mut cmp)?;
        runs.push((lo, end - lo));
        lo = end;
        while runs.len() > 1 {
            let mut n = runs.len() - 2;
            if (n > 0 && runs[n - 1].1 <= runs[n].1 + runs[n + 1].1)
                || (n > 1 && runs[n - 2].1 <= runs[n - 1].1 + runs[n].1)
            {
                if runs[n - 1].1 < runs[n + 1].1 {
                    n -= 1;
                }
            } else if runs[n].1 > runs[n + 1].1 {
                break;
            }
            merge_at(a, &mut runs, n, &mut cmp)?;
        }
    }
    while runs.len() > 1 {
        let mut n = runs.len() - 2;
        if n > 0 && runs[n - 1].1 < runs[n + 1].1 {
            n -= 1;
        }
        merge_at(a, &mut runs, n, &mut cmp)?;
    }
    Ok(())
}

pub(in crate::zombie::lua) fn tim_sort(
    _: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Ret {
    super::super::exposed_client::static_args(n, 2)?;
    let table = cf.get(0);
    let fun = cf.get(1);
    if table.is_nil() {
        return Ok(0);
    }
    let Object::Table(table) = table else {
        return Err(type_error("KahluaTable", &table));
    };
    if KahluaTableImpl::len(&table).map_err(Fail::Lua)? < 2 || fun.is_nil() {
        return Ok(0);
    }
    // Do not use 1..len: Java copies the insertion-ordered delegate values,
    // including non-array keys, and writes all values back at numeric keys.
    let mut values = KahluaTableImpl::iterate_snapshot(&table)
        .into_iter()
        .map(|(_, v)| v)
        .collect::<Vec<_>>();
    tim_sort_values(&mut values, |a, b| compare(thread, &fun, a, b)).map_err(Fail::Lua)?;
    for (i, value) in values.into_iter().enumerate() {
        KahluaTableImpl::rawset_int(&table, (i + 1) as i32, value);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_runs_stable_across_sizes() {
        for n in [0, 1, 2, 15, 31, 32, 33, 63, 64, 127, 300, 1000] {
            let mut data = (0..n)
                .map(|i| ((i * 17 + i / 13) % 11, i))
                .collect::<Vec<_>>();
            let mut expected = data.clone();
            expected.sort_by_key(|v| v.0);
            tim_sort_values(&mut data, |a, b| {
                Ok(if a.0 < b.0 {
                    Ordering::Less
                } else {
                    Ordering::Greater
                })
            })
            .unwrap();
            assert_eq!(data, expected, "n={n}");
        }
    }
}
