//! zombie.core.CreditsRoleGroup, CreditsRole and CreditsName as Lua values (the enum constants the exposer made,
//! `JavaStatics.field`), the `List.of` / `Stream.toList` lists their getters return (java.util.ImmutableCollections,
//! whose methods Kahlua finds in java.util.List's metatable) and CreditsRole.getTranslatorCredits.
//! Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    int_arg, ret, ret_int, ret_str, ud, want_args, with_this, ArrayListObject,
};
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{
    classes::OBJECT, JavaClass, Object, Throwable, Userdata,
};
use crate::zombie::core::{credits_name, credits_role, credits_role_group};

const GROUP: &str = "zombie.core.CreditsRoleGroup";
const ROLE: &str = "zombie.core.CreditsRole";
const NAME: &str = "zombie.core.CreditsName";

// java.util.ImmutableCollections' list classes up to the interface Kahlua's getClassMetatable reaches first (breadth
// first: the class, its superclass and interfaces, ...): ListN/List12 -> AbstractImmutableList -> List. Only the
// name of java.util.List matters (the platform keys class objects by name).
static LIST: JavaClass = JavaClass {
    name: "java.util.List",
    superclass: None,
    interfaces: &[],
};
static RANDOM_ACCESS: JavaClass = JavaClass {
    name: "java.util.RandomAccess",
    superclass: None,
    interfaces: &[],
};
static ABSTRACT_COLLECTION: JavaClass = JavaClass {
    name: "java.util.AbstractCollection",
    superclass: Some(&OBJECT),
    interfaces: &[],
};
static ABSTRACT_IMMUTABLE_COLLECTION: JavaClass = JavaClass {
    name: "java.util.ImmutableCollections$AbstractImmutableCollection",
    superclass: Some(&ABSTRACT_COLLECTION),
    interfaces: &[],
};
static ABSTRACT_IMMUTABLE_LIST: JavaClass = JavaClass {
    name: "java.util.ImmutableCollections$AbstractImmutableList",
    superclass: Some(&ABSTRACT_IMMUTABLE_COLLECTION),
    interfaces: &[&LIST, &RANDOM_ACCESS],
};
static LIST_N: JavaClass = JavaClass {
    name: "java.util.ImmutableCollections$ListN",
    superclass: Some(&ABSTRACT_IMMUTABLE_LIST),
    interfaces: &[],
};
static LIST_12: JavaClass = JavaClass {
    name: "java.util.ImmutableCollections$List12",
    superclass: Some(&ABSTRACT_IMMUTABLE_LIST),
    interfaces: &[],
};

/// An unmodifiable list of java.util.ImmutableCollections: `List12` (what `List.of` makes for one or two elements)
/// or `ListN` (`List.of` of none or three and more, and every `Stream.toList`).
pub struct ImmutableListObject {
    pub list12: bool,
    pub items: Vec<Object>,
}

impl ImmutableListObject {
    /// java.util.List.of(E...): List12 for one or two elements, else ListN.
    fn of(items: Vec<Object>) -> ImmutableListObject {
        ImmutableListObject {
            list12: matches!(items.len(), 1 | 2),
            items,
        }
    }

    /// Stream.toList (ImmutableCollections.listFromTrustedArrayNullsAllowed): always ListN.
    fn to_list(items: Vec<Object>) -> ImmutableListObject {
        ImmutableListObject {
            list12: false,
            items,
        }
    }
}

impl Userdata for ImmutableListObject {
    fn class(&self) -> &'static JavaClass {
        if self.list12 {
            &LIST_12
        } else {
            &LIST_N
        }
    }
    /// AbstractCollection.toString: "[a, b]".
    fn java_to_string(&self) -> String {
        let items: Vec<String> = self.items.iter().map(Object::java_to_string).collect();
        format!("[{}]", items.join(", "))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The receiver's ordinal when it is a constant of `class`.
fn this_ordinal(cf: &FrameRef, class: &str) -> Result<usize, Fail> {
    with_this!(cf, JavaEnum, e, {
        if e.class.name != class {
            return Err(Fail::Lua(Throwable::runtime(format!(
                "not a {class}: {}",
                e.class.name
            ))));
        }
        Ok(e.ordinal as usize)
    })
}

/// The enum constants by constant name, the same objects as the class table's fields.
fn constants(
    s: &Rc<JavaStatics>,
    class: &str,
    names: impl Iterator<Item = &'static str>,
) -> Vec<Object> {
    names.map(|n| s.field(class, n)).collect()
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // CreditsRoleGroup.getAll: `List.of(values())`
        (GROUP, "getAll") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let v = constants(
                s,
                GROUP,
                credits_role_group::CREDITS_ROLE_GROUPS.iter().map(|g| g.0),
            );
            ret(cf, ud(Rc::new(ImmutableListObject::of(v))))
        },
        // CreditsRole.getTranslatorCreditsList(Language): a new ArrayList of the translators in
        // `<TRANSLATION_FOLDER>/<language.name()>/Credits_Translator.json` (credits_role::get_translator_credits_list)
        (ROLE, "getTranslatorCreditsList") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = match cf.get(0) {
                Object::Userdata(u) => match u.as_any().downcast_ref::<super::exposed_game::LanguageObject>() {
                    Some(l) => l.0.name.clone(),
                    None => {
                        return Err(Fail::Lua(Throwable::runtime(
                            "not ported: CreditsRole.getTranslatorCreditsList of a non-Language argument",
                        )))
                    }
                },
                // `language.name()` of null
                _ => return Err(Fail::Lua(Throwable::runtime("java.lang.NullPointerException"))),
            };
            let root = s.loader.borrow().game_root().to_path_buf();
            let list = credits_role::get_translator_credits_list(&root, &name)
                .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            let names = list.iter().map(|n| Object::str(n)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(names)))))
        },
        // CreditsRole.getTranslatorCredits: a new table, `language.text()` -> the ArrayList of translators, rawset in
        // the walk's order (credits_role::get_translator_credits). The DebugLog lines are not routed anywhere.
        (ROLE, "getTranslatorCredits") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.core.CreditsRole.getTranslatorCredits without the client's startup",
                ))
            })?;
            let root = s.loader.borrow().game_root().to_path_buf();
            let credits =
                credits_role::get_translator_credits(&root, &client.translator.borrow().languages);
            let t = s.platform.new_table();
            for (text, list) in credits.entries {
                let Some(text) = text else {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: a translator-credits language without text (a null table key)",
                    )));
                };
                let names = list.iter().map(|n| Object::str(n)).collect();
                KahluaTableImpl::rawset(
                    &t,
                    Object::str(&text),
                    ud(Rc::new(ArrayListObject(RefCell::new(names)))),
                );
            }
            ret(cf, Object::Table(t))
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (GROUP, "getTitle") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, GROUP)?;
            ret_str(cf, Some(&credits_role_group::get_title(o)))
        },
        (GROUP, "getLogo") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, GROUP)?;
            ret_str(cf, credits_role_group::get_logo(o))
        },
        // CreditsRoleGroup.getRoles: `List.of(roles)`
        (GROUP, "getRoles") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, GROUP)?;
            let roles = credits_role_group::get_roles(o)
                .iter()
                .map(|r| credits_role::CREDITS_ROLES[*r].0);
            let v = constants(s, ROLE, roles);
            ret(cf, ud(Rc::new(ImmutableListObject::of(v))))
        },
        (ROLE, "getTitle") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, ROLE)?;
            ret_str(cf, Some(&credits_role::get_title(o)))
        },
        // CreditsRole.getNames: `Stream.sorted(...).toList()` for a sorted role, `List.of(names)` otherwise
        (ROLE, "getNames") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, ROLE)?;
            let names = credits_role::get_names(o)
                .into_iter()
                .map(|i| credits_name::CREDITS_NAMES[i].0);
            let v = constants(s, NAME, names);
            let list = if credits_role::CREDITS_ROLES[o].1 {
                ImmutableListObject::to_list(v)
            } else {
                ImmutableListObject::of(v)
            };
            ret(cf, ud(Rc::new(list)))
        },
        (NAME, "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, NAME)?;
            ret_str(cf, Some(credits_name::get_name(o)))
        },
        (NAME, "getSort") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = this_ordinal(cf, NAME)?;
            ret_str(cf, Some(&credits_name::get_sort(o)))
        },
        // java.util.List.size on an ImmutableCollections list
        ("java.util.List", "size") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                ImmutableListObject,
                l,
                ret_int(cf, l.items.len() as i32)
            )
        },
        // ListN.get: `elements[index]` (ArrayIndexOutOfBoundsException); List12.get: element 0 or 1, else
        // `outOfBounds(index)` (IndexOutOfBoundsException "Index: i Size: n")
        ("java.util.List", "get") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            with_this!(cf, ImmutableListObject, l, {
                let len = l.items.len();
                match usize::try_from(i) {
                    Ok(u) if u < len => ret(cf, l.items[u].clone()),
                    _ if l.list12 => Err(Throwable::Java {
                        class: "java.lang.IndexOutOfBoundsException",
                        message: Some(format!("Index: {i} Size: {len}")),
                    }
                    .into()),
                    _ => Err(Throwable::Java {
                        class: "java.lang.ArrayIndexOutOfBoundsException",
                        message: Some(format!("Index {i} out of bounds for length {len}")),
                    }
                    .into()),
                }
            })
        },
        _ => return None,
    })
}
