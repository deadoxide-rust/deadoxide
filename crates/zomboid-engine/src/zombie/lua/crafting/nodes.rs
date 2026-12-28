//! The lists the crafting window draws: zombie.entity.components.crafting.recipe.CraftRecipeListNode,
//! CraftRecipeListNodeCollection, InputItemNode and InputItemNodeCollection.
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::lua::exposed_game::item_object;
use crate::zombie::lua::exposed_methods::{
    bool_arg, ret, ret_bool, ret_str, ud, want_args, ArrayListObject,
};
use crate::zombie::lua::exposed_player::IsoPlayerObject;
use crate::zombie::lua::exposer::{Fail, Imp};

use super::script_objects::{
    in_flag, io_object, recipe_arg, recipe_icon, recipe_info, recipe_object, Io,
};
use super::{as_list, enum_field, java_class, own, Js, Value};

pub(super) const NODE: &str = "zombie.entity.components.crafting.recipe.CraftRecipeListNode";
pub(super) const COLLECTION: &str =
    "zombie.entity.components.crafting.recipe.CraftRecipeListNodeCollection";
pub(super) const INPUT_NODE: &str = "zombie.entity.components.crafting.recipe.InputItemNode";
const TYPE: &str =
    "zombie.entity.components.crafting.recipe.CraftRecipeListNode$CraftRecipeListNodeType";
const STATE: &str =
    "zombie.entity.components.crafting.recipe.CraftRecipeListNode$CraftRecipeListNodeExpandedState";

/// CraftRecipeListNode.CraftRecipeListNodeExpandedState
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Expanded {
    Closed,
    Partial,
    Open,
}

impl Expanded {
    fn name(self) -> &'static str {
        match self {
            Expanded::Closed => "CLOSED",
            Expanded::Partial => "PARTIAL",
            Expanded::Open => "OPEN",
        }
    }
}

/// zombie.entity.components.crafting.recipe.CraftRecipeListNode: a recipe, or a group with its recipes
pub(super) struct ListNode {
    parent: Option<Weak<ListNode>>,
    /// `children`: a group's
    children: Option<Rc<ArrayListObject>>,
    recipe: Option<usize>,
    icon: Object,
    title: Option<String>,
    group: Option<&'static str>,
    expanded: Cell<Expanded>,
}
java_class!(ListNode, NODE);

impl ListNode {
    fn is_group(&self) -> bool {
        self.children.is_some()
    }
}

fn node_of(o: &Object) -> Result<Rc<ListNode>, Fail> {
    own::<ListNode>(o)
}

fn nodes_of(l: &ArrayListObject) -> Result<Vec<Rc<ListNode>>, Fail> {
    l.0.borrow().iter().map(node_of).collect()
}

/// zombie.entity.components.crafting.recipe.CraftRecipeListNodeCollection
#[derive(Default)]
pub(super) struct Collection {
    nodes: Rc<ArrayListObject>,
    group_nodes: RefCell<HashMap<&'static str, Rc<ListNode>>>,
}
java_class!(Collection, COLLECTION);

impl Collection {
    /// CraftRecipeListNodeCollection.add
    pub fn add(&self, s: &Js, recipe: usize) -> Result<(), Fail> {
        let info = recipe_info(s, recipe)?;
        let mut parent = None;
        let mut list = self.nodes.clone();
        if let Some(group) = info.recipe_group {
            let known = self.group_nodes.borrow().get(group).cloned();
            let node = match known {
                Some(n) => n,
                None => {
                    // CraftRecipeListNode.createGroupNode
                    let node = Rc::new(ListNode {
                        parent: None,
                        children: Some(Rc::new(ArrayListObject::default())),
                        recipe: None,
                        icon: super::script_objects::group_icon(s, group)?,
                        title: Some(super::script_objects::group_title(s, group)?),
                        group: Some(group),
                        expanded: Cell::new(Expanded::Partial),
                    });
                    self.group_nodes.borrow_mut().insert(group, node.clone());
                    self.nodes.0.borrow_mut().push(ud(node.clone()));
                    node
                }
            };
            list = node.children.clone().unwrap_or_default();
            parent = Some(Rc::downgrade(&node));
        }
        // CraftRecipeListNode.createRecipeNode
        let node = Rc::new(ListNode {
            parent,
            children: None,
            recipe: Some(recipe),
            icon: recipe_icon(s, recipe)?,
            title: info.translation_name.clone(),
            group: info.recipe_group,
            expanded: Cell::new(Expanded::Partial),
        });
        list.0.borrow_mut().push(ud(node));
        Ok(())
    }

    /// CraftRecipeListNodeCollection.addAll
    pub fn add_all(&self, s: &Js, recipes: &[usize]) -> Result<(), Fail> {
        recipes.iter().try_for_each(|r| self.add(s, *r))
    }

    /// CraftRecipeListNodeCollection.setInitialExpandedStates: `can` tells whether a recipe can be crafted
    pub fn set_initial_expanded_states(
        &self,
        can: &mut dyn FnMut(usize) -> Result<bool, Fail>,
    ) -> Result<(), Fail> {
        initial_states(None, &self.nodes, can)
    }

    pub fn clear(&self) {
        self.nodes.0.borrow_mut().clear();
        self.group_nodes.borrow_mut().clear();
    }

    /// CraftRecipeListNodeCollection.contains
    pub fn contains(&self, recipe: Option<usize>) -> Result<bool, Fail> {
        Ok(recipe.is_some() && self.all_recipes()?.contains(&recipe.unwrap_or_default()))
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.0.borrow().is_empty()
    }

    /// CraftRecipeListNodeCollection.removeIf: a group left without recipes stays
    pub fn remove_if(
        &self,
        filter: &mut dyn FnMut(usize) -> Result<bool, Fail>,
    ) -> Result<(), Fail> {
        remove_if(&self.nodes, filter)
    }

    /// CraftRecipeListNodeCollection.sort with RecipeNodeComparator: a group by its best recipe, its own sorted first
    /// (a list of one node is not compared, so its group stays unsorted)
    pub fn sort(&self, compare: &dyn Fn(usize, usize) -> Ordering) -> Result<(), Fail> {
        let nodes = nodes_of(&self.nodes)?;
        if nodes.len() < 2 {
            return Ok(());
        }
        let mut keyed = Vec::new();
        for n in nodes {
            let best = match (&n.children, n.recipe) {
                (None, r) => r,
                (Some(children), _) => {
                    let mut of = nodes_of(children)?;
                    of.sort_by(|a, b| match (a.recipe, b.recipe) {
                        (Some(a), Some(b)) => compare(a, b),
                        _ => Ordering::Equal,
                    });
                    let best = of.first().and_then(|n| n.recipe);
                    *children.0.borrow_mut() = of.into_iter().map(ud).collect();
                    best
                }
            };
            let best = best.ok_or_else(crate::zombie::lua::exposed_methods::npe)?;
            keyed.push((best, n));
        }
        keyed.sort_by(|a, b| compare(a.0, b.0));
        *self.nodes.0.borrow_mut() = keyed.into_iter().map(|(_, n)| ud(n)).collect();
        Ok(())
    }

    /// CraftRecipeListNodeCollection.getFirstRecipe
    pub fn first_recipe(&self) -> Result<Option<usize>, Fail> {
        Ok(self.all_recipes()?.first().copied())
    }

    /// CraftRecipeListNodeCollection.getAllRecipes
    pub fn all_recipes(&self) -> Result<Vec<usize>, Fail> {
        let mut out = Vec::new();
        for n in nodes_of(&self.nodes)? {
            match &n.children {
                None => out.extend(n.recipe),
                Some(l) => out.extend(nodes_of(l)?.iter().filter_map(|n| n.recipe)),
            }
        }
        Ok(out)
    }
}

fn initial_states(
    group: Option<&ListNode>,
    list: &ArrayListObject,
    can: &mut dyn FnMut(usize) -> Result<bool, Fail>,
) -> Result<(), Fail> {
    let nodes = nodes_of(list)?;
    for n in &nodes {
        if let Some(r) = n.recipe {
            n.expanded.set(if can(r)? {
                Expanded::Open
            } else {
                Expanded::Closed
            });
        }
        if let Some(children) = &n.children {
            initial_states(Some(n), children, can)?;
        }
    }
    if let Some(group) = group {
        let all = |e: Expanded| nodes.iter().all(|n| n.expanded.get() == e);
        if all(Expanded::Open) {
            group.expanded.set(Expanded::Open);
        } else if all(Expanded::Closed) {
            group.expanded.set(Expanded::Closed);
        }
    }
    Ok(())
}

fn remove_if(
    list: &ArrayListObject,
    filter: &mut dyn FnMut(usize) -> Result<bool, Fail>,
) -> Result<(), Fail> {
    let count = list.0.borrow().len();
    for i in (0..count).rev() {
        let o = list.0.borrow()[i].clone();
        let n = node_of(&o)?;
        if let Some(r) = n.recipe {
            if filter(r)? {
                list.0.borrow_mut().remove(i);
            }
        }
        if let Some(children) = &n.children {
            remove_if(children, filter)?;
        }
    }
    Ok(())
}

/// zombie.entity.components.crafting.recipe.InputItemNode: the player's items of one type for one line of the recipe
pub(super) struct InputNode {
    items: Rc<ArrayListObject>,
    input: Option<Io>,
    recipe: Option<usize>,
    /// Index of the item script
    item: usize,
    name: String,
    expanded_used: Cell<bool>,
    expanded_available: Cell<bool>,
    tool_left: bool,
    tool_right: bool,
    tool: bool,
    keep: bool,
    item_count: bool,
}
java_class!(InputNode, INPUT_NODE);

/// zombie.entity.components.crafting.recipe.InputItemNodeCollection (`filterItemsByRecipe` true, `startExpanded` false)
#[derive(Default)]
pub(super) struct InputNodes {
    /// The other way round: the items of a slot, also those that are no line's, and the nodes start expanded
    of_resource: bool,
    nodes: Rc<ArrayListObject>,
    dirty: Cell<bool>,
    recipe: Cell<Option<usize>>,
    items: RefCell<Vec<Value>>,
}

impl InputNodes {
    pub fn of_resource() -> InputNodes {
        InputNodes {
            of_resource: true,
            ..InputNodes::default()
        }
    }

    /// InputItemNodeCollection.setRecipe
    pub fn set_recipe(&self, recipe: Option<usize>) {
        self.recipe.set(recipe);
        self.dirty.set(true);
    }

    /// InputItemNodeCollection.setItems
    pub fn set_items(&self, items: &[Value]) {
        *self.items.borrow_mut() = items.to_vec();
        self.dirty.set(true);
    }

    /// InputItemNodeCollection.getInputItemNodes: rebuilt when dirty, the nodes keeping how they were expanded
    pub fn nodes(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: Option<&Rc<IsoPlayerObject>>,
    ) -> Result<Rc<ArrayListObject>, Fail> {
        if !self.dirty.get() {
            return Ok(self.nodes.clone());
        }
        let nodes = self.nodes.0.borrow();
        let old: Vec<Rc<InputNode>> = nodes.iter().map(own).collect::<Result<_, _>>()?;
        drop(nodes);
        // each new node with its items
        let mut made: Vec<(InputNode, Vec<Object>)> = Vec::new();
        if let Some(recipe) = self.recipe.get() {
            let items = self.items.borrow().clone();
            for item in &items {
                let script = super::script_index(s, item)?;
                let valid = super::manager::all_valid_input_scripts(s, t, recipe, item, character)?;
                let mut valid: Vec<Option<Io>> = valid.into_iter().map(Some).collect();
                if valid.is_empty() && self.of_resource {
                    valid.push(None);
                }
                for input in valid {
                    let known = made
                        .iter_mut()
                        .find(|(n, _)| n.input == input && n.item == script);
                    if let Some((_, of)) = known {
                        of.push(Object::Userdata(item.clone()));
                        continue;
                    }
                    let info = match input {
                        Some(io) => Some(super::script_objects::input_info(s, io)?),
                        None => None,
                    };
                    let info = info.as_ref();
                    let start = self.of_resource;
                    let before = old.iter().rfind(|n| n.input == input && n.item == script);
                    let node = InputNode {
                        items: Rc::new(ArrayListObject::default()),
                        input,
                        recipe: Some(recipe),
                        item: script,
                        name: super::scripts(s)?.items[script].full_name(),
                        expanded_used: Cell::new(before.map_or(start, |n| n.expanded_used.get())),
                        expanded_available: Cell::new(
                            before.map_or(start, |n| n.expanded_available.get()),
                        ),
                        tool_left: info.is_some_and(|i| i.has_flag(in_flag!("ToolLeft"))),
                        tool_right: info.is_some_and(|i| i.has_flag(in_flag!("ToolRight"))),
                        tool: info.is_some_and(|i| i.is_tool()),
                        keep: info.is_some_and(|i| i.is_keep()),
                        item_count: info.is_some_and(|i| i.is_item_count()),
                    };
                    made.push((node, vec![Object::Userdata(item.clone())]));
                }
            }
            made.sort_by(|a, b| super::compare_to(&a.0.name, &b.0.name));
        }
        let made = made.into_iter().map(|(n, items)| {
            *n.items.0.borrow_mut() = items;
            ud(Rc::new(n))
        });
        *self.nodes.0.borrow_mut() = made.collect();
        self.dirty.set(false);
        Ok(self.nodes.clone())
    }

    /// InputItemNodeCollection.getInputItemNodesForInput
    pub fn nodes_for(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: Option<&Rc<IsoPlayerObject>>,
        input: Option<Io>,
    ) -> Result<Vec<Object>, Fail> {
        let all = self.nodes(s, t, character)?;
        let all = all.0.borrow();
        let mut out = Vec::new();
        for o in all.iter() {
            if own::<InputNode>(o)?.input == input {
                out.push(o.clone());
            }
        }
        Ok(out)
    }
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    match class {
        NODE => list_node_method(name),
        COLLECTION => collection_method(name),
        INPUT_NODE => input_node_method(name),
        _ => None,
    }
}

fn list_node_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let group = node_of(&cf.get(0))?.is_group();
            ret(
                cf,
                enum_field(s, TYPE, if group { "GROUP" } else { "RECIPE" }),
            )
        },
        "getParent" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let parent = node_of(&cf.get(0))?.parent.as_ref().and_then(Weak::upgrade);
            ret(cf, parent.map_or(Object::Nil, ud))
        },
        "getRecipe" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, recipe_object(s, node_of(&cf.get(0))?.recipe))
        },
        "getIconTexture" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, node_of(&cf.get(0))?.icon.clone())
        },
        "getTitle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, node_of(&cf.get(0))?.title.as_deref())
        },
        "getGroup" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let group = node_of(&cf.get(0))?.group;
            ret(cf, super::script_objects::group_object(s, group))
        },
        "getExpandedState" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let state = node_of(&cf.get(0))?.expanded.get();
            ret(cf, enum_field(s, STATE, state.name()))
        },
        "setExpandedState" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let state = match super::enum_name(&cf.get(1), STATE)? {
                Some("OPEN") => Expanded::Open,
                Some("PARTIAL") => Expanded::Partial,
                _ => Expanded::Closed,
            };
            node_of(&cf.get(0))?.expanded.set(state);
            Ok(0)
        },
        "toggleExpandedState" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let node = node_of(&cf.get(0))?;
            node.expanded.set(match node.expanded.get() {
                Expanded::Closed => Expanded::Partial,
                Expanded::Partial => Expanded::Open,
                Expanded::Open => Expanded::Closed,
            });
            Ok(0)
        },
        "getChildren" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let children = node_of(&cf.get(0))?.children.clone();
            ret(cf, children.map_or(Object::Nil, ud))
        },
        _ => return None,
    })
}

fn collection_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getNodes" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(own::<Collection>(&cf.get(0))?.nodes.clone()))
        },
        "add" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(r) = recipe_arg(cf, 1)? {
                own::<Collection>(&cf.get(0))?.add(s, r)?;
            }
            Ok(0)
        },
        "addAll" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let recipes = super::script_objects::recipe_list_arg(cf, 1)?;
            own::<Collection>(&cf.get(0))?.add_all(s, &recipes.unwrap_or_default())?;
            Ok(0)
        },
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            own::<Collection>(&cf.get(0))?.clear();
            Ok(0)
        },
        "contains" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = own::<Collection>(&cf.get(0))?.contains(recipe_arg(cf, 1)?)?;
            ret_bool(cf, v)
        },
        "isEmpty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, own::<Collection>(&cf.get(0))?.is_empty())
        },
        "getFirstRecipe" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = own::<Collection>(&cf.get(0))?.first_recipe()?;
            ret(cf, recipe_object(s, r))
        },
        "getAllRecipes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = own::<Collection>(&cf.get(0))?.all_recipes()?;
            ret(
                cf,
                as_list(all.into_iter().map(|r| recipe_object(s, Some(r))).collect()),
            )
        },
        _ => return None,
    })
}

fn input_node_method(name: &str) -> Option<Imp> {
    macro_rules! flag {
        ($f:expr) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let node = own::<InputNode>(&cf.get(0))?;
                let f: fn(&InputNode) -> bool = $f;
                ret_bool(cf, f(&node))
            }
        };
    }
    Some(match name {
        "getRecipe" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, recipe_object(s, own::<InputNode>(&cf.get(0))?.recipe))
        },
        "getScriptItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, item_object(s, own::<InputNode>(&cf.get(0))?.item))
        },
        "getName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&own::<InputNode>(&cf.get(0))?.name))
        },
        "getFirstMatchedInputScript" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let input = own::<InputNode>(&cf.get(0))?.input;
            ret(cf, io_object(s, input)?)
        },
        "getItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(own::<InputNode>(&cf.get(0))?.items.clone()))
        },
        "isExpandedUsed" => flag!(|n| n.expanded_used.get()),
        "isExpandedAvailable" => flag!(|n| n.expanded_available.get()),
        "isToolLeft" => flag!(|n| n.tool_left),
        "isToolRight" => flag!(|n| n.tool_right),
        "isTool" => flag!(|n| n.tool),
        "isKeep" => flag!(|n| n.keep),
        "isItemCount" => flag!(|n| n.item_count),
        "setExpandedUsed" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            own::<InputNode>(&cf.get(0))?.expanded_used.set(v);
            Ok(0)
        },
        "setExpandedAvailable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            own::<InputNode>(&cf.get(0))?.expanded_available.set(v);
            Ok(0)
        },
        "toggleExpandedUsed" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let node = own::<InputNode>(&cf.get(0))?;
            node.expanded_used.set(!node.expanded_used.get());
            Ok(0)
        },
        "toggleExpandedAvailable" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let node = own::<InputNode>(&cf.get(0))?;
            node.expanded_available.set(!node.expanded_available.get());
            Ok(0)
        },
        _ => return None,
    })
}
