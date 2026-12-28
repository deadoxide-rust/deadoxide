//! The hand-crafting window's Java side over the session's items: the recipes and their lines as Lua sees them
//! (`script_objects`), what an item satisfies and what a craft does to it (`manager`, `item_ops`), the state of one
//! craft (`data`), the window's logic and its lists (`logic`, `nodes`).
//!
//! The workbenches are map objects with components (`entity`); the drying racks work on their own (`drying`, with
//! their slots in `resources` and their looks in `sprite_overlay`).
//!
//! NOT PORTED: the other CraftLogics (the furnace, the masher), CraftRecipeMonitor (a debug aid), the server.
use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;

use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::lua::exposed_methods::{npe, type_error, ArrayListObject};
use crate::zombie::lua::exposer::{Fail, Imp, JavaEnum, JavaStatics};
use crate::zombie::lua::item_place::read_item;
use crate::zombie::scripting::script_manager::ScriptManager;

mod build;
mod character;
mod craft_logic_ui;
mod data;
pub(super) mod drying;
pub(super) mod entity;
pub(super) mod item_ops;
mod logic;
pub(in crate::zombie::lua) mod manager;
mod nodes;
mod recipe_code;
mod resources;
mod script_objects;
pub(super) mod skin;
mod sprite_overlay;

pub use character::player_method;
pub use entity::EntityComponent;
pub use item_ops::item_method;
pub use script_objects::CraftingState;

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;

/// A Rust type as the Java class `$class`, printed as `Object.toString` does.
macro_rules! java_class {
    ($t:ty, $class:expr) => {
        impl crate::se::krka::kahlua::vm::object::Userdata for $t {
            fn class(&self) -> &'static crate::se::krka::kahlua::vm::object::JavaClass {
                crate::zombie::lua::exposer::class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!(
                    "{}@{:x}",
                    $class,
                    crate::zombie::lua::exposed_methods::hash(self)
                )
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn as_any_rc(self: std::rc::Rc<Self>) -> Option<std::rc::Rc<dyn std::any::Any>> {
                Some(self)
            }
        }
    };
}
pub(super) use java_class;

/// The Rust value behind a Lua value of one of this module's classes.
fn own<T: 'static>(o: &Object) -> Result<Rc<T>, Fail> {
    match o {
        Object::Userdata(u) => u
            .clone()
            .as_any_rc()
            .and_then(|a| a.downcast::<T>().ok())
            .ok_or_else(|| type_error(std::any::type_name::<T>(), o)),
        Object::Nil => Err(npe()),
        o => Err(type_error(std::any::type_name::<T>(), o)),
    }
}

fn as_list(v: Vec<Object>) -> Object {
    super::container_search::list_result(v)
}

/// The items of an ArrayList argument.
fn list_arg(o: &Object) -> Result<Rc<ArrayListObject>, Fail> {
    match o {
        Object::Nil => Err(npe()),
        o => own::<ArrayListObject>(o),
    }
}

fn values(l: &ArrayListObject) -> Vec<Value> {
    let of = |o: &Object| match o {
        Object::Userdata(u) => Some(u.clone()),
        _ => None,
    };
    l.0.borrow().iter().filter_map(of).collect()
}

fn objects(v: &[Value]) -> Vec<Object> {
    v.iter().cloned().map(Object::Userdata).collect()
}

/// An enum constant the exposer published.
fn enum_field(s: &Js, class: &str, name: &str) -> Object {
    s.field(class, name)
}

/// The constant's name of an enum argument; None for null.
fn enum_name(o: &Object, class: &str) -> Result<Option<&'static str>, Fail> {
    match o {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.class().name == class => {
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            Ok(Some(e.name))
        }
        o => Err(type_error("Enum", o)),
    }
}

/// Translator.getText
pub(super) fn text(s: &Js, key: &str, args: &[&str]) -> Result<String, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let of = args.iter().map(|a| FormatArg::Str(a.to_string()));
    let of: Vec<FormatArg> = of.collect();
    let v = client.translator.borrow_mut().get_text(key, &of);
    v.map_err(|e| super::item_place::not_ported(&e))
}

/// ScriptManager.instance
pub(super) fn scripts(s: &Js) -> Result<Arc<ScriptManager>, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    Ok(shared.scripts.clone())
}

/// InventoryItem.getScriptItem, as the script's index.
fn script_index(s: &Js, u: &Value) -> Result<usize, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    read_item(u, |i| {
        shared
            .item_by_full_type
            .get(&i.full_type)
            .copied()
            .ok_or_else(npe)
    })
}

/// String.compareTo
fn compare_to(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Whether two Lua values are the same Java object.
fn same(a: &Value, b: &Value) -> bool {
    Rc::ptr_eq(a, b)
}

fn position(list: &[Value], item: &Value) -> Option<usize> {
    list.iter().position(|i| same(i, item))
}

/// IsoGameCharacter.isRecipeKnown and isRecipeActuallyKnown (ignoring the sandbox) of the CraftRecipe of argument 1
pub(super) fn knows_recipe(
    s: &Js,
    p: &Rc<super::exposed_player::IsoPlayerObject>,
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    ignore_sandbox: bool,
) -> Result<bool, Fail> {
    let r = script_objects::recipe_arg(cf, 1)?.ok_or_else(npe)?;
    let r = script_objects::recipe_info(s, r)?;
    manager::is_recipe_known(s, p, &r, ignore_sandbox)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.scripting.ScriptManager" {
        return character::script_manager_method(name);
    }
    script_objects::method(class, name)
        .or_else(|| nodes::method(class, name))
        .or_else(|| resources::method(class, name))
        .or_else(|| data::method(class, name))
        .or_else(|| logic::method(class, name))
        .or_else(|| craft_logic_ui::method(class, name))
        .or_else(|| build::method(class, name))
        .or_else(|| entity::method(class, name))
        .or_else(|| skin::method(class, name))
}

pub(super) use build::{entity_components, game_entity_script};
pub(super) use entity::{
    create_iso_entity_from_cell_loading, map_object_method, transfer_components,
};
pub(super) use logic::call_lua_bool;
pub(super) use logic::favourite_mod_data_string;
pub(super) use script_objects::recipe_object;

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.scripting.logic.RecipeCodeOnTest" => return recipe_code::on_test_method(name),
        "zombie.scripting.logic.RecipeCodeOnCreate" => return recipe_code::on_create_method(name),
        _ => {}
    }
    manager::static_method(class, name)
        .or_else(|| logic::static_method(class, name))
        .or_else(|| craft_logic_ui::static_method(class, name))
        .or_else(|| build::static_method(class, name))
        .or_else(|| entity::static_method(class, name))
        .or_else(|| skin::static_method(class, name))
}
