//! The searches of zombie.inventory.ItemContainer: `<getFirst|getSome|getAll|getCount|contains|getUses|getBest>` over the
//! container's items, or with `Recurse` through the bags in it, by type, tag, category or a Lua function. The original
//! builds each from one Predicate class and one walk; so does this file.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_item_container::items_of;
use super::exposed_methods::{
    int_arg, npe, ret, ret_bool, ret_int, string_arg, type_error, want_args, ArrayListObject,
};
use super::exposed_player::script_of;
use super::exposer::{Fail, Imp, JavaObject, JavaStatics, Ret};
use super::item_place::{is_bag, item_of, not_ported, read_item};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemType};
use crate::zombie::inventory::item_picker_roll::has_tag;

type Item = Rc<dyn Userdata>;

/// zombie.inventory.ItemContainer.compareType(String, String): `/` separates several types in `type1`.
fn compare_types(type1: &str, type2: &str) -> bool {
    if !type1.contains('/') {
        return type1 == type2;
    }
    let Some(p) = type1.find(type2) else {
        return false;
    };
    // charAt: 0 outside the string
    let before = type1[..p].chars().next_back();
    let after = type1[p + type2.len()..].chars().next();
    matches!(
        (before, after),
        (None, Some('/')) | (Some('/'), None) | (Some('/'), Some('/'))
    )
}

/// InventoryItem.getType: the full type without its module.
pub(super) fn short_type(item: &InventoryItem) -> &str {
    item.full_type
        .split_once('.')
        .map_or(item.full_type.as_str(), |(_, t)| t)
}

/// zombie.inventory.ItemContainer.compareType(String, InventoryItem): a type without a module is compared with the
/// item's short type, else with the full one and then the short one.
pub(super) fn compare_type(ty: &str, item: &InventoryItem) -> bool {
    if !ty.contains('.') {
        compare_types(ty, short_type(item))
    } else {
        compare_types(ty, &item.full_type) || compare_types(ty, short_type(item))
    }
}

/// `InventoryItem.hasTag(itemTag)`.
pub(super) fn item_has_tag(s: &Rc<JavaStatics>, u: &Item, tag: &str) -> Result<bool, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    read_item(u, |i| {
        let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
        Ok(has_tag(script, tag))
    })
}

/// zombie.inventory.types.HandWeapon.getBestMagazine: `owner.getInventory().getBestTypeRecurse(magazineType,
/// comparingInt(getCurrentAmmoCount))`, the first with the most rounds; null for a weapon without a magazine
pub(super) fn best_magazine(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    weapon: &Item,
    owner: &super::exposed_player::IsoPlayerObject,
) -> Ret {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let kind = read_item(weapon, |i| {
        let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
        let kind = crate::zombie::inventory::item_picker_roll::script_str(script, "magazineType");
        Ok(kind.map(str::to_string))
    })?;
    let Some(kind) = kind.filter(|k| !k.is_empty()) else {
        return ret(cf, Object::Nil);
    };
    let key = Predicate {
        key: Key::Type(Some(kind)),
        eval: None,
    };
    let mut all = Vec::new();
    let inventory: Item = owner.inventory.clone();
    collect(s, t, &inventory, &key, true, None, &mut all)?;
    let mut best: Option<(i32, Object)> = None;
    for item in all {
        let Object::Userdata(u) = &item else { continue };
        let rounds = read_item(u, |i| Ok(i.current_ammo_count))?;
        if best.as_ref().is_none_or(|b| rounds > b.0) {
            best = Some((rounds, item));
        }
    }
    ret(cf, best.map_or(Object::Nil, |b| b.1))
}

/// What a predicate looks at first.
enum Key {
    Any,
    /// a null type only fails where an item is compared
    Type(Option<String>),
    Tag(&'static str),
    Category(String),
}

/// ItemContainer's TypePredicate, TagPredicate, CategoryPredicate and their Eval and EvalArg kinds: the key, then
/// `protectedCallBoolean(function, item[, arg]) == TRUE`.
struct Predicate {
    key: Key,
    eval: Option<(Object, Option<Object>)>,
}

impl Predicate {
    fn test(&self, s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Item) -> Result<bool, Fail> {
        let key = match &self.key {
            Key::Any => true,
            Key::Type(None) => return Err(npe()),
            Key::Type(Some(ty)) => read_item(u, |i| Ok(compare_type(ty, i)))?,
            Key::Tag(tag) => item_has_tag(s, u, tag)?,
            Key::Category(c) => super::exposed_inventory_item::category(u.class().name) == c,
        };
        let (true, Some((f, arg))) = (key, &self.eval) else {
            return Ok(key);
        };
        let mut args = vec![Object::Userdata(u.clone())];
        args.extend(arg.clone());
        let r = call(t, f, &args)?;
        Ok(matches!(r.get(1), Some(Object::Boolean(true))))
    }
}

/// LuaManager.caller's protected call: an error stays in the results (and in the log).
fn call(t: &mut KahluaThread, f: &Object, args: &[Object]) -> Result<Vec<Object>, Fail> {
    let r = t.pcall_args(f, args).map_err(Fail::Lua)?;
    super::exposed_ui::report_failure(&r);
    Ok(match r.first() {
        Some(Object::Boolean(true)) => r,
        _ => Vec::new(),
    })
}

/// The items of `c` the predicate accepts, up to `limit`, in the original's order: the container's own first, then
/// those of each bag in it. A `limit` is only looked at after an item was added, as getSome does.
fn collect(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    c: &Item,
    p: &Predicate,
    recurse: bool,
    limit: Option<i32>,
    out: &mut Vec<Object>,
) -> Result<(), Fail> {
    let full = |out: &Vec<Object>| limit.is_some_and(|l| out.len() as i64 >= i64::from(l));
    let list = items_of(c)?;
    let mut bags = Vec::new();
    let mut i = 0;
    loop {
        let o = list.0.borrow().get(i).cloned();
        let Some(Object::Userdata(u)) = o else {
            break;
        };
        i += 1;
        if p.test(s, t, &u)? {
            out.push(Object::Userdata(u.clone()));
            if full(out) {
                return Ok(());
            }
        }
        if recurse && is_bag(&u)? {
            bags.push(u);
        }
    }
    for bag in bags {
        let inner: Item = item_of(&bag)?.bag_container(&bag);
        collect(s, t, &inner, p, true, limit, out)?;
        if full(out) {
            break;
        }
    }
    Ok(())
}

pub(super) fn receiver(cf: &FrameRef) -> Result<Item, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

/// A String type parameter, or an ItemKey (`type.toString()`).
pub(super) fn type_arg(cf: &FrameRef, i: i32) -> Result<Option<String>, Fail> {
    if let Object::Userdata(u) = cf.get(i) {
        if let Some(k) = u.as_any().downcast_ref::<JavaObject>() {
            if k.class.name == "zombie.scripting.objects.ItemKey" {
                return Ok(Some(format!("Base.{}", k.id)));
            }
        }
    }
    string_arg(cf, i)
}

pub(super) fn tag_arg(cf: &FrameRef, i: i32) -> Result<&'static str, Fail> {
    super::exposed_inventory_item::registry_arg(cf, i, "zombie.scripting.objects.ItemTag")
}

/// `Objects.requireNonNull(functionObj)` of a LuaClosure parameter.
fn closure_arg(cf: &FrameRef, i: i32) -> Result<Object, Fail> {
    match cf.get(i) {
        f @ Object::Closure(_) => Ok(f),
        Object::Nil => Err(npe()),
        o => Err(type_error("LuaClosure", &o)),
    }
}

pub(super) fn list_result(v: Vec<Object>) -> Object {
    Object::Userdata(Rc::new(ArrayListObject(RefCell::new(v))))
}

const FIRST: u8 = 0;
const SOME: u8 = 1;
const ALL: u8 = 2;
const COUNT: u8 = 3;
const CONTAINS: u8 = 4;
const USES: u8 = 5;

const ANY: u8 = 0;
const TYPE: u8 = 1;
const TAG: u8 = 2;
const CATEGORY: u8 = 3;

/// The key and function parameters from argument `*a` on.
fn predicate(cf: &FrameRef, key: u8, eval: u8, a: &mut i32) -> Result<Predicate, Fail> {
    let mut next = || {
        *a += 1;
        *a - 1
    };
    let key = match key {
        TYPE => {
            let ty = type_arg(cf, next())?;
            if ty.is_none() && eval == 0 {
                return Err(npe());
            }
            Key::Type(ty)
        }
        TAG => Key::Tag(tag_arg(cf, next())?),
        CATEGORY => Key::Category(string_arg(cf, next())?.ok_or_else(npe)?),
        _ => Key::Any,
    };
    let eval = match eval {
        0 => None,
        1 => Some((closure_arg(cf, next())?, None)),
        _ => {
            let f = closure_arg(cf, next())?;
            Some((f, Some(cf.get(next()))))
        }
    };
    Ok(Predicate { key, eval })
}

/// One search method: `EVAL` 0 (none), 1 (`Eval`), 2 (`EvalArg`); `REC` with `Recurse`.
fn search<const OP: u8, const KEY: u8, const EVAL: u8, const REC: bool>(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Ret {
    let c = receiver(cf)?;
    let params = i32::from(KEY != ANY) + i32::from(EVAL) + i32::from(OP == SOME);
    // getSome and getAll also take the list to add to
    let given = matches!(OP, SOME | ALL) && n == params + 2;
    if !given {
        want_args(n, true, params)?;
    }
    let mut a = 1;
    let p = predicate(cf, KEY, EVAL, &mut a)?;
    let limit = match OP {
        SOME => Some(int_arg(cf, a)?),
        FIRST | CONTAINS => Some(1),
        _ => None,
    };
    if given {
        let Object::Userdata(list) = cf.get(n - 1) else {
            return Err(npe());
        };
        let l = list
            .as_any()
            .downcast_ref::<ArrayListObject>()
            .ok_or_else(|| type_error("ArrayList", &Object::Userdata(list.clone())))?;
        // the count is of the whole list, what it held before included
        let mut out = std::mem::take(&mut *l.0.borrow_mut());
        let r = collect(s, t, &c, &p, REC, limit, &mut out);
        *l.0.borrow_mut() = out;
        r?;
        return ret(cf, Object::Userdata(list));
    }
    let mut out = Vec::new();
    collect(s, t, &c, &p, REC, limit, &mut out)?;
    match OP {
        FIRST => ret(cf, out.into_iter().next().unwrap_or(Object::Nil)),
        CONTAINS => ret_bool(cf, !out.is_empty()),
        COUNT => ret_int(cf, out.len() as i32),
        USES => {
            let mut count = 0i32;
            for o in &out {
                if let Object::Userdata(u) = o {
                    count += read_item(u, |i| Ok(uses_of(i)))?;
                }
            }
            ret_int(cf, count)
        }
        _ => ret(cf, list_result(out)),
    }
}

/// ItemContainer.getUses of one item: a DrainableComboItem's `getCurrentUses()`, else 1.
fn uses_of(i: &InventoryItem) -> i32 {
    if i.item_type == ItemType::Drainable {
        i.uses
    } else {
        1
    }
}

/// The getBest methods: `getAll[Recurse]`, then the first item no later one beats. `KEY` TYPE takes the type, ANY a
/// predicate function (with `ARG`, called with the argument too); then the comparator function (`COMPARE`), called with
/// (item, best[, arg]) and better when it returns more than 0, else the condition.
fn best<const KEY: u8, const COMPARE: bool, const ARG: bool, const REC: bool>(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Ret {
    want_args(n, true, 1 + i32::from(COMPARE) + i32::from(ARG))?;
    let c = receiver(cf)?;
    let arg = ARG.then(|| cf.get(n - 1));
    let key = match KEY {
        TYPE => Predicate {
            key: Key::Type(Some(string_arg(cf, 1)?.ok_or_else(npe)?)),
            eval: None,
        },
        _ => Predicate {
            key: Key::Any,
            eval: Some((closure_arg(cf, 1)?, arg.clone())),
        },
    };
    let compare = COMPARE.then(|| closure_arg(cf, 2)).transpose()?;
    let mut all = Vec::new();
    collect(s, t, &c, &key, REC, None, &mut all)?;
    let mut all = all.into_iter();
    let Some(mut best) = all.next() else {
        return ret(cf, Object::Nil);
    };
    let condition = |o: &Object| match o {
        Object::Userdata(u) => read_item(u, |i| Ok(i.condition)),
        _ => Err(npe()),
    };
    for item in all {
        let better = match &compare {
            None => condition(&item)?.wrapping_sub(condition(&best)?) > 0,
            Some(f) => {
                let mut args = vec![item.clone(), best.clone()];
                args.extend(arg.clone());
                // Double.compare(v, 0.0) > 0: a NaN is greater
                match call(t, f, &args)?.get(1) {
                    Some(Object::Number(v)) => *v > 0.0 || v.is_nan(),
                    _ => false,
                }
            }
        };
        if better {
            best = item;
        }
    }
    ret(cf, best)
}

pub(super) fn method(name: &str) -> Option<Imp> {
    macro_rules! table {
        ($($name:literal $op:ident $key:ident $eval:literal $rec:literal)*) => {
            match name {
                $($name => Some(search::<$op, $key, $eval, $rec>),)*
                _ => None,
            }
        };
    }
    let found: Option<Imp> = table! {
        "FindAll" ALL TYPE 0 false
        "containsEval" CONTAINS ANY 1 false
        "containsEvalArg" CONTAINS ANY 2 false
        "containsEvalArgRecurse" CONTAINS ANY 2 true
        "containsEvalRecurse" CONTAINS ANY 1 true
        "containsTag" CONTAINS TAG 0 false
        "containsTagEval" CONTAINS TAG 1 false
        "containsTagEvalArgRecurse" CONTAINS TAG 2 true
        "containsTagEvalRecurse" CONTAINS TAG 1 true
        "containsTagRecurse" CONTAINS TAG 0 true
        "containsTypeEvalArgRecurse" CONTAINS TYPE 2 true
        "containsTypeEvalRecurse" CONTAINS TYPE 1 true
        "getAllCategory" ALL CATEGORY 0 false
        "getAllCategoryRecurse" ALL CATEGORY 0 true
        "getAllEval" ALL ANY 1 false
        "getAllEvalArg" ALL ANY 2 false
        "getAllEvalArgRecurse" ALL ANY 2 true
        "getAllEvalRecurse" ALL ANY 1 true
        "getAllTag" ALL TAG 0 false
        "getAllTagEval" ALL TAG 1 false
        "getAllTagEvalArg" ALL TAG 2 false
        "getAllTagEvalArgRecurse" ALL TAG 2 true
        "getAllTagEvalRecurse" ALL TAG 1 true
        "getAllTagRecurse" ALL TAG 0 true
        "getAllType" ALL TYPE 0 false
        "getAllTypeEval" ALL TYPE 1 false
        "getAllTypeEvalArg" ALL TYPE 2 false
        "getAllTypeEvalArgRecurse" ALL TYPE 2 true
        "getAllTypeEvalRecurse" ALL TYPE 1 true
        "getAllTypeRecurse" ALL TYPE 0 true
        "getCountEval" COUNT ANY 1 false
        "getCountEvalArg" COUNT ANY 2 false
        "getCountEvalArgRecurse" COUNT ANY 2 true
        "getCountEvalRecurse" COUNT ANY 1 true
        "getCountTag" COUNT TAG 0 false
        "getCountTagEval" COUNT TAG 1 false
        "getCountTagEvalArg" COUNT TAG 2 false
        "getCountTagEvalArgRecurse" COUNT TAG 2 true
        "getCountTagEvalRecurse" COUNT TAG 1 true
        "getCountTagRecurse" COUNT TAG 0 true
        "getCountType" COUNT TYPE 0 false
        "getCountTypeEval" COUNT TYPE 1 false
        "getCountTypeEvalArg" COUNT TYPE 2 false
        "getCountTypeEvalArgRecurse" COUNT TYPE 2 true
        "getCountTypeEvalRecurse" COUNT TYPE 1 true
        "getCountTypeRecurse" COUNT TYPE 0 true
        "getFirstCategory" FIRST CATEGORY 0 false
        "getFirstCategoryRecurse" FIRST CATEGORY 0 true
        "getFirstEval" FIRST ANY 1 false
        "getFirstEvalArg" FIRST ANY 2 false
        "getFirstEvalArgRecurse" FIRST ANY 2 true
        "getFirstEvalRecurse" FIRST ANY 1 true
        "getFirstTag" FIRST TAG 0 false
        "getFirstTagEval" FIRST TAG 1 false
        "getFirstTagEvalArgRecurse" FIRST TAG 2 true
        "getFirstTagEvalRecurse" FIRST TAG 1 true
        "getFirstTagRecurse" FIRST TAG 0 true
        "getFirstType" FIRST TYPE 0 false
        "getFirstTypeEval" FIRST TYPE 1 false
        "getFirstTypeEvalArgRecurse" FIRST TYPE 2 true
        "getFirstTypeEvalRecurse" FIRST TYPE 1 true
        "getFirstTypeRecurse" FIRST TYPE 0 true
        "getItemCountRecurse" COUNT TYPE 0 true
        "getItemFromTypeRecurse" FIRST TYPE 0 true
        "getItemsFromCategory" ALL CATEGORY 0 false
        "getSomeCategory" SOME CATEGORY 0 false
        "getSomeCategoryRecurse" SOME CATEGORY 0 true
        "getSomeEval" SOME ANY 1 false
        "getSomeEvalArg" SOME ANY 2 false
        "getSomeEvalArgRecurse" SOME ANY 2 true
        "getSomeEvalRecurse" SOME ANY 1 true
        "getSomeTag" SOME TAG 0 false
        "getSomeTagEval" SOME TAG 1 false
        "getSomeTagEvalArg" SOME TAG 2 false
        "getSomeTagEvalArgRecurse" SOME TAG 2 true
        "getSomeTagEvalRecurse" SOME TAG 1 true
        "getSomeTagRecurse" SOME TAG 0 true
        "getSomeType" SOME TYPE 0 false
        "getSomeTypeEval" SOME TYPE 1 false
        "getSomeTypeEvalArg" SOME TYPE 2 false
        "getSomeTypeEvalArgRecurse" SOME TYPE 2 true
        "getSomeTypeEvalRecurse" SOME TYPE 1 true
        "getSomeTypeRecurse" SOME TYPE 0 true
        "getUsesType" USES TYPE 0 false
        "getUsesTypeRecurse" USES TYPE 0 true
    };
    found.or_else(|| {
        Some(match name {
            "getBestEval" => best::<ANY, true, false, false>,
            "getBestEvalRecurse" => best::<ANY, true, false, true>,
            "getBestEvalArg" => best::<ANY, true, true, false>,
            "getBestEvalArgRecurse" => best::<ANY, true, true, true>,
            "getBestTypeEval" => best::<TYPE, true, false, false>,
            "getBestTypeEvalRecurse" => best::<TYPE, true, false, true>,
            "getBestTypeEvalArg" => best::<TYPE, true, true, false>,
            "getBestTypeEvalArgRecurse" => best::<TYPE, true, true, true>,
            "getBestCondition" => best::<TYPE, false, false, false>,
            "getBestConditionRecurse" => best::<TYPE, false, false, true>,
            "getBestConditionEval" => best::<ANY, false, false, false>,
            "getBestConditionEvalRecurse" => best::<ANY, false, false, true>,
            "getBestConditionEvalArg" => best::<ANY, false, true, false>,
            "getBestConditionEvalArgRecurse" => best::<ANY, false, true, true>,
            _ => return None,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slash_separates_types() {
        // ItemContainer.compareType: a whole name between slashes, never a part of one, and only its first occurrence
        assert!(compare_types("Hammer/Axe", "Axe"));
        assert!(compare_types("Hammer/Axe", "Hammer"));
        assert!(!compare_types("HammerStone/Axe", "Hammer"));
        assert!(!compare_types("HammerStone/Hammer", "Hammer"));
        assert!(!compare_types("Axe", "Ax"));
    }
}
