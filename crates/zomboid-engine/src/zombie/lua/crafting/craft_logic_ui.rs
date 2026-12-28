//! zombie.entity.components.crafting.CraftLogicUILogic: what the window of a drying rack shows, the recipe chosen in it
//! and the items picked for the next craft.
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{rstr, Object, TableRef};
use crate::zombie::lua::exposed_game::{item_object, ItemObject};
use crate::zombie::lua::exposed_inventory_item::item_arg;
use crate::zombie::lua::exposed_methods::{
    bool_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, table_arg, translator_get_text, ud,
    want_args, ArrayListObject,
};
use crate::zombie::lua::exposed_player::{mod_data, IsoPlayerObject};
use crate::zombie::lua::exposed_ui::call_void;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::object_tooltip::{tooltip, Tooltip};
use crate::zombie::lua::sound_host::want_one_of;

use super::data::{InputData, RecipeData};
use super::drying::{self, Drying};
use super::entity::{full_type_debug, EntityComponent};
use super::logic::filter_and_sort_list;
use super::nodes::{Collection, InputNodes};
use super::resources::ResourceItem;
use super::script_objects::{
    icon_of_entity, input_arg, io_object, item_display_name, recipe_arg, recipe_info,
    recipe_object, Io,
};
use super::{
    as_list, compare_to, java_class, list_arg, manager, objects, own, position, script_index,
    values, Js, Value,
};

const CLASS: &str = "zombie.entity.components.crafting.CraftLogicUILogic";
const EVENTS: [&str; 6] = [
    "onRecipeChanged",
    "onRebuildInputItemNodes",
    "onInputsChanged",
    "onUpdateRecipeList",
    "onShowManualSelectChanged",
    "onResourceSlotContentsChanged",
];

/// CraftLogicUILogic.RecipeComparator.CompareMode
#[derive(Clone, Copy)]
enum CompareMode {
    Name,
    LastUsed,
    MostUsed,
}

pub(super) struct CraftLogicUi {
    player: Rc<IsoPlayerObject>,
    entity: Value,
    component: Object,
    selected: Cell<Option<usize>>,
    list: Rc<Collection>,
    compare_mode: Cell<CompareMode>,
    filter: RefCell<Option<String>>,
    input_nodes: InputNodes,
    resource_nodes: InputNodes,
    events: RefCell<HashMap<&'static str, Vec<(Object, Object)>>>,
    show_manual_select: Cell<bool>,
    manual_filter: Cell<Option<Io>>,
    manual_slot: RefCell<Option<TableRef>>,
    can_start: Cell<bool>,
    can_start_dirty: Cell<bool>,
    possible_count: Cell<i32>,
    selected_items: RefCell<Vec<Value>>,
    containers: Rc<ArrayListObject>,
    all_items: Rc<ArrayListObject>,
}
java_class!(CraftLogicUi, CLASS);

impl CraftLogicUi {
    fn new(
        s: &Js,
        t: &mut KahluaThread,
        player: Rc<IsoPlayerObject>,
        entity: Value,
        component: Object,
    ) -> Result<Rc<CraftLogicUi>, Fail> {
        let me = Rc::new(CraftLogicUi {
            player,
            entity,
            component,
            selected: Cell::new(None),
            list: Rc::default(),
            compare_mode: Cell::new(CompareMode::Name),
            filter: RefCell::new(None),
            input_nodes: InputNodes::default(),
            resource_nodes: InputNodes::of_resource(),
            events: RefCell::new(EVENTS.iter().map(|e| (*e, Vec::new())).collect()),
            show_manual_select: Cell::new(false),
            manual_filter: Cell::new(None),
            manual_slot: RefCell::new(None),
            can_start: Cell::new(false),
            can_start_dirty: Cell::new(true),
            possible_count: Cell::new(-1),
            selected_items: RefCell::default(),
            containers: Rc::default(),
            all_items: Rc::default(),
        });
        me.filter_recipe_list(s, t, None, true, None)?;
        let d = me.logic(s)?;
        me.selected.set(d.test.recipe());
        if me.selected.get().is_none() {
            me.selected.set(me.list.first_recipe()?);
            d.test.set_recipe(s, me.selected.get())?;
        }
        me.input_nodes.set_recipe(me.selected.get());
        me.resource_nodes.set_recipe(me.selected.get());
        let mode = me.sort_mode(s)?;
        me.set_sort_mode(&mode);
        Ok(me)
    }

    fn logic(&self, s: &Js) -> Result<Rc<Drying>, Fail> {
        let c = own::<EntityComponent>(&self.component)?;
        drying::of(s, &c.owner)?.ok_or_else(npe)
    }

    /// CraftLogicUILogic.triggerEvent
    fn trigger(&self, t: &mut KahluaThread, event: &str, args: &[Object]) -> Result<(), Fail> {
        let handlers = |i: usize| {
            let all = self.events.borrow();
            all.get(event).and_then(|h| h.get(i)).cloned()
        };
        let mut i = 0;
        while let Some((f, target)) = handlers(i) {
            let mut params = Vec::with_capacity(args.len() + 1);
            if !matches!(target, Object::Nil) {
                params.push(target);
            }
            params.extend_from_slice(args);
            call_void(t, &f, &params)?;
            i += 1;
        }
        Ok(())
    }

    fn mod_data_key(&self, s: &Js, key: &str) -> Result<Object, Fail> {
        let name = full_type_debug(s, &self.entity)?;
        Ok(Object::str(&format!("{name}{key}")))
    }
    fn mod_data(&self, s: &Js, key: &str) -> Result<Object, Fail> {
        let key = self.mod_data_key(s, key)?;
        KahluaTableImpl::rawget(&mod_data(&self.player), &key).map_err(Fail::Lua)
    }
    fn set_mod_data(&self, s: &Js, key: &str, v: Object) -> Result<(), Fail> {
        let key = self.mod_data_key(s, key)?;
        KahluaTableImpl::rawset(&mod_data(&self.player), key, v);
        Ok(())
    }

    /// CraftLogicUILogic.getRecipeSortMode
    fn sort_mode(&self, s: &Js) -> Result<String, Fail> {
        Ok(match self.mod_data(s, "RecipeSort")? {
            Object::String(v) => rstr(&v),
            _ => "RecipeName".to_string(),
        })
    }

    /// CraftLogicUILogic.setSortModeInternal
    fn set_sort_mode(&self, mode: &str) {
        self.compare_mode.set(match mode {
            "LastUsed" => CompareMode::LastUsed,
            "MostUsed" => CompareMode::MostUsed,
            _ => CompareMode::Name,
        });
    }

    /// CraftLogicUILogic.filterRecipeList: the category filter is never used
    fn filter_recipe_list(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        filter: Option<String>,
        force: bool,
        player: Option<Rc<IsoPlayerObject>>,
    ) -> Result<(), Fail> {
        let player = match player {
            Some(p) => p,
            // getSpecificPlayer(0)
            None => {
                let first = s.state.iso_players.borrow().first().cloned().flatten();
                let first = first.map(|o| manager::player_of(&o)).transpose()?.flatten();
                first.unwrap_or_else(|| self.player.clone())
            }
        };
        let mut known = Vec::new();
        for r in self.logic(s)?.recipes() {
            if !recipe_info(s, *r)?.need_to_be_learn
                || manager::has_player_learned_recipe(s, *r, &player)?
            {
                known.push(*r);
            }
        }
        if *self.filter.borrow() == filter && !force {
            return Ok(());
        }
        *self.filter.borrow_mut() = filter.clone();
        // RecipeComparator
        let mut keys: HashMap<usize, (String, f64, i32)> = HashMap::new();
        for r in &known {
            let info = recipe_info(s, *r)?;
            let history = manager::craft_history_for(&self.player.player.borrow(), info.name());
            let name = info.translation_name.clone().unwrap_or_default();
            keys.insert(*r, (name, history.last_craft_time, history.craft_count));
        }
        let mode = self.compare_mode.get();
        let compare = |a: usize, b: usize| {
            let (Some(a), Some(b)) = (keys.get(&a), keys.get(&b)) else {
                return Ordering::Equal;
            };
            let first = match mode {
                CompareMode::Name => Ordering::Equal,
                CompareMode::LastUsed => b.1.total_cmp(&a.1),
                CompareMode::MostUsed => b.2.cmp(&a.2),
            };
            first.then(compare_to(&a.0, &b.0))
        };
        filter_and_sort_list(s, &self.list, &compare, filter, None, &known, &player)?;
        self.trigger(t, "onUpdateRecipeList", &[ud(self.list.clone())])
    }

    /// CraftLogicUILogic.setRecipe
    fn set_recipe(&self, s: &Js, t: &mut KahluaThread, recipe: Option<usize>) -> Result<(), Fail> {
        if recipe == self.selected.get() {
            return Ok(());
        }
        self.selected.set(recipe);
        self.logic(s)?.test.set_recipe(s, recipe)?;
        self.input_nodes.set_recipe(recipe);
        self.resource_nodes.set_recipe(recipe);
        self.can_start_dirty.set(true);
        self.selected_items.borrow_mut().clear();
        self.trigger(t, "onRecipeChanged", &[recipe_object(s, recipe)])?;
        self.trigger(t, "onRebuildInputItemNodes", &[])
    }

    /// CraftLogicUILogic.cachedCanStart
    fn cached_can_start(&self, s: &Js, t: &mut KahluaThread, player: bool) -> Result<bool, Fail> {
        if self.can_start_dirty.get() {
            let items = self.selected_items.borrow().clone();
            let v = self.logic(s)?.can_start_with(s, t, player, &items)?;
            self.can_start.set(v);
            self.can_start_dirty.set(false);
        }
        Ok(self.can_start.get())
    }

    /// CraftLogicUILogic.getPossibleCraftCount
    fn possible_craft_count(&self, s: &Js, t: &mut KahluaThread, force: bool) -> Result<i32, Fail> {
        if force || self.possible_count.get() == -1 {
            let d = self.logic(s)?;
            let items = d.test.all_input_items();
            let count = (d.test).possible_count_with_slots(s, t, d.inputs(), &items, false)?;
            self.possible_count.set(count.min(d.free_output_slots()));
        }
        Ok(self.possible_count.get())
    }

    /// The end of offerInputItem, removeInputItem and clearManualInputsFor
    fn inputs_changed(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        self.can_start_dirty.set(true);
        self.possible_craft_count(s, t, true)?;
        self.trigger(t, "onInputsChanged", &[])
    }

    /// The items of the chosen slot, for the nodes of its window
    fn slot_items_to_nodes(&self) -> Result<(), Fail> {
        let items = match &*self.manual_slot.borrow() {
            Some(slot) => own::<ResourceItem>(&slot_field(slot, "resource")?)?.stored(),
            None => Vec::new(),
        };
        self.resource_nodes.set_items(&items);
        Ok(())
    }

    /// CraftLogicUILogic.setContainers
    fn set_containers(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        containers: Vec<Object>,
    ) -> Result<(), Fail> {
        *self.containers.0.borrow_mut() = containers;
        self.all_items.0.borrow_mut().clear();
        manager::all_items_from_containers(&values(&self.containers), &self.all_items)?;
        let all = values(&self.all_items);
        self.input_nodes.set_items(&all);
        self.can_start_dirty.set(true);
        let d = self.logic(s)?;
        self.selected_items.borrow_mut().retain(|i| {
            let there = position(&all, i).is_some();
            if !there {
                d.test.remove_input_item(i);
            }
            there
        });
        self.trigger(t, "onRebuildInputItemNodes", &[])
    }

    /// CraftLogicUILogic.offerInputItem
    fn offer_input_item(&self, s: &Js, t: &mut KahluaThread, item: &Value) -> Result<(), Fail> {
        let mut items = self.selected_items.borrow().clone();
        items.push(item.clone());
        let d = self.logic(s)?;
        if !d.will_inputs_accommodate(s, &items)? || !d.can_start_with(s, t, true, &items)? {
            return Ok(());
        }
        let Some(input) = self.manual_filter.get() else {
            return Ok(());
        };
        if d.test.offer_input_item(s, t, input, item)? {
            self.selected_items.borrow_mut().push(item.clone());
            self.inputs_changed(s, t)?;
        }
        Ok(())
    }

    fn drop_selected(&self, item: &Value) {
        let mut all = self.selected_items.borrow_mut();
        if let Some(at) = position(&all, item) {
            all.remove(at);
        }
    }

    /// The items of each craft under way, counted by type (CraftLogicUILogic.getItemsInProgress). PLACEHOLDER: the
    /// original's counts are boxed as Integer
    fn items_in_progress(&self, s: &Js) -> Result<TableRef, Fail> {
        let out = KahluaTableImpl::new_ref();
        for c in self.logic(s)?.crafts() {
            let mut scripts = Vec::new();
            for i in c.data.all_input_items() {
                scripts.push(script_index(s, &i)?);
            }
            if !scripts.is_empty() {
                let key = ud(c.data.clone());
                KahluaTableImpl::rawset(&out, key, Object::Table(count_items(s, &scripts)));
            }
        }
        Ok(out)
    }
}

/// How many there are of each item, by its Item
fn count_items(s: &Js, scripts: &[usize]) -> TableRef {
    let out = KahluaTableImpl::new_ref();
    let mut counts: Vec<(usize, f64)> = Vec::new();
    for i in scripts {
        match counts.iter_mut().find(|(of, _)| of == i) {
            Some((_, n)) => *n += 1.0,
            None => counts.push((*i, 1.0)),
        }
    }
    for (i, n) in counts {
        KahluaTableImpl::rawset(&out, item_object(s, i), Object::Number(n));
    }
    out
}

fn slot_field(slot: &TableRef, key: &str) -> Result<Object, Fail> {
    KahluaTableImpl::rawget(slot, &Object::str(key)).map_err(Fail::Lua)
}

/// The title of a slot's tooltip, and `y` under it
fn slot_title(ui: &Tooltip, text: &str) -> Result<i32, Fail> {
    ui.render()?;
    let (x, y) = (ui.pad_left(), ui.pad_top());
    ui.draw_text(text, (f64::from(x), f64::from(y)), [1.0, 1.0, 0.8, 1.0])?;
    ui.adjust_width(x, text)?;
    Ok(y + ui.line_spacing())
}

fn slot_end(ui: &Tooltip, y: i32) {
    ui.set_height(f64::from(y + ui.pad_bottom()));
    if ui.width() < 150.0 {
        ui.set_width(150.0);
    }
}

/// The ObjectTooltip of an argument
fn ui_arg<'a>(s: &'a Js, u: &'a Object) -> Result<Tooltip<'a>, Fail> {
    match u {
        Object::Userdata(u) => tooltip(s, u),
        _ => Err(npe()),
    }
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // CraftLogicUILogic(IsoPlayer, GameEntity, CraftLogic)
        (CLASS, "new") => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let player = manager::player_of(&cf.get(0))?.ok_or_else(npe)?;
            let Object::Userdata(entity) = cf.get(1) else {
                return Err(npe());
            };
            let v = CraftLogicUi::new(s, t, player, entity, cf.get(2))?;
            ret(cf, ud(v))
        },
        _ => return None,
    })
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    fn me(cf: &FrameRef) -> Result<Rc<CraftLogicUi>, Fail> {
        own::<CraftLogicUi>(&cf.get(0))
    }
    macro_rules! get {
        (|$s:ident, $t:ident, $cf:ident, $l:ident| $body:expr) => {
            |$s, $t, $cf, n| {
                want_args(n, true, 0)?;
                let $l = me($cf)?;
                $body
            }
        };
    }
    Some(match name {
        "addEventListener" => |_, _, cf, n| {
            let given = want_one_of(n, &[2, 3])?;
            let event = string_arg(cf, 1)?.unwrap_or_default();
            let target = if given == 3 { cf.get(3) } else { Object::Nil };
            // an unknown event is only a warning
            if let Some(h) = me(cf)?.events.borrow_mut().get_mut(event.as_str()) {
                h.push((cf.get(2), target));
            }
            Ok(0)
        },
        "getCraftLogic" => get!(|_s, _t, cf, l| ret(cf, l.component.clone())),
        "getEntity" => get!(|_s, _t, cf, l| ret(cf, Object::Userdata(l.entity.clone()))),
        "getEntityIcon" => get!(|s, _t, cf, l| {
            let v = icon_of_entity(s, &full_type_debug(s, &l.entity)?)?;
            ret(cf, v)
        }),
        "getRecipe" => get!(|s, _t, cf, l| ret(cf, recipe_object(s, l.selected.get()))),
        "setRecipe" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?;
            me(cf)?.set_recipe(s, t, r)?;
            Ok(0)
        },
        "getRecipeList" => get!(|_s, _t, cf, l| ret(cf, ud(l.list.clone()))),
        "getRecipeData" => get!(|s, _t, cf, l| ret(cf, ud(l.logic(s)?.test.clone()))),
        "cachedCanStart" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let player = manager::player_of(&cf.get(1))?.is_some();
            let v = me(cf)?.cached_can_start(s, t, player)?;
            ret_bool(cf, v)
        },
        "cachedCanPerformCurrentRecipe" => get!(|s, t, cf, l| {
            let v = l.cached_can_start(s, t, true)?;
            ret_bool(cf, v)
        }),
        "areAllInputItemsSatisfied" => get!(|s, t, cf, l| {
            let v = l.logic(s)?.test.all_input_items_satisfied(s, t)?;
            ret_bool(cf, v)
        }),
        "getSelectedRecipeStyle" => get!(|s, _t, cf, l| {
            let v = l.mod_data(s, "RecipeView")?;
            ret(cf, v)
        }),
        "setSelectedRecipeStyle" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            me(cf)?.set_mod_data(s, "RecipeView", cf.get(1))?;
            Ok(0)
        },
        "getRecipeSortMode" => get!(|s, _t, cf, l| {
            let v = l.sort_mode(s)?;
            ret_str(cf, Some(&v))
        }),
        "setRecipeSortMode" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let mode = string_arg(cf, 1)?.ok_or_else(npe)?;
            let l = me(cf)?;
            l.set_mod_data(s, "RecipeSort", cf.get(1))?;
            l.set_sort_mode(&mode);
            Ok(0)
        },
        // filterRecipeList(String, String[, boolean force[, IsoPlayer]])
        "filterRecipeList" => |s, t, cf, n| {
            let given = want_one_of(n, &[2, 3, 4])?;
            let filter = string_arg(cf, 1)?;
            string_arg(cf, 2)?;
            let force = given >= 3 && bool_arg(cf, 3)?;
            let player = if given == 4 {
                manager::player_of(&cf.get(4))?
            } else {
                None
            };
            me(cf)?.filter_recipe_list(s, t, filter, force, player)?;
            Ok(0)
        },
        "sortRecipeList" => get!(|s, t, _cf, l| {
            let filter = l.filter.borrow().clone();
            l.filter_recipe_list(s, t, filter, true, None)?;
            Ok(0)
        }),
        "getPossibleCraftCount" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let force = bool_arg(cf, 1)?;
            let v = me(cf)?.possible_craft_count(s, t, force)?;
            ret_int(cf, v)
        },
        "setCraftQuantity" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            me(cf)?;
            Ok(0)
        },
        "getItemsInProgress" => get!(|s, _t, cf, l| {
            let v = l.items_in_progress(s)?;
            ret(cf, Object::Table(v))
        }),
        // getStatusIconsForItemInProgress(InventoryItem, CraftRecipeData): the item is not looked at
        "getStatusIconsForItemInProgress" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let d = me(cf)?.logic(s)?;
            if !d.is_running() {
                return ret(cf, Object::Nil);
            }
            let v = d.status_icons(s, &own::<RecipeData>(&cf.get(2))?)?;
            ret(cf, v)
        },
        "getOutputItems" => get!(|s, t, cf, l| {
            let scripts = if l.cached_can_start(s, t, true)? {
                l.logic(s)?.test.to_output_scripts()
            } else {
                Vec::new()
            };
            ret(cf, Object::Table(count_items(s, &scripts)))
        }),
        "shouldShowManualSelectInputs" => {
            get!(|_s, _t, cf, l| ret_bool(cf, l.show_manual_select.get()))
        }
        "setShowManualSelectInputs" => |_, t, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let l = me(cf)?;
            if l.show_manual_select.replace(v) != v {
                l.trigger(t, "onShowManualSelectChanged", &[Object::Boolean(v)])?;
            }
            Ok(0)
        },
        "getManualSelectInputScriptFilter" => {
            get!(|s, _t, cf, l| ret(cf, io_object(s, l.manual_filter.get())?))
        }
        "getManualSelectItemSlot" => get!(|_s, _t, cf, l| {
            let v = l.manual_slot.borrow().clone();
            ret(cf, v.map_or(Object::Nil, Object::Table))
        }),
        "setManualSelectInputScriptFilter" => |_, t, cf, n| {
            want_args(n, true, 2)?;
            let l = me(cf)?;
            l.manual_filter.set(input_arg(cf, 1)?);
            *l.manual_slot.borrow_mut() = table_arg(cf, 2)?;
            l.slot_items_to_nodes()?;
            l.trigger(t, "onRebuildInputItemNodes", &[])?;
            Ok(0)
        },
        "onResourceSlotContentsChanged" => get!(|s, t, _cf, l| {
            l.slot_items_to_nodes()?;
            l.can_start_dirty.set(true);
            l.possible_craft_count(s, t, true)?;
            l.trigger(t, "onResourceSlotContentsChanged", &[])?;
            Ok(0)
        }),
        "getInputItemNodes" => get!(|s, t, cf, l| {
            let v = l.input_nodes.nodes(s, t, Some(&l.player))?;
            ret(cf, ud(v))
        }),
        "getInputItemNodesForInput" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let l = me(cf)?;
            let v = l.input_nodes.nodes_for(s, t, Some(&l.player), input)?;
            ret(cf, as_list(v))
        },
        "getResourceItemNodes" => get!(|s, t, cf, l| {
            let v = l.resource_nodes.nodes(s, t, None)?;
            ret(cf, ud(v))
        }),
        "setContainers" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let all = objects(&values(&*list_arg(&cf.get(1))?));
            me(cf)?.set_containers(s, t, all)?;
            Ok(0)
        },
        "getContainers" => get!(|_s, _t, cf, l| ret(cf, ud(l.containers.clone()))),
        "offerInputItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = item_arg(cf, 1)?;
            me(cf)?.offer_input_item(s, t, &item)?;
            Ok(0)
        },
        "removeInputItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = item_arg(cf, 1)?;
            let l = me(cf)?;
            l.logic(s)?.test.remove_input_item(&item);
            l.drop_selected(&item);
            l.inputs_changed(s, t)?;
            Ok(0)
        },
        "clearManualInputsFor" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let input = own::<InputData>(&cf.get(1))?;
            let l = me(cf)?;
            let test = l.logic(s)?.test.clone();
            let old = test.manual_inputs_for(s, input.input)?;
            test.clear_manual_inputs(Some(&input));
            old.iter().for_each(|i| l.drop_selected(i));
            l.inputs_changed(s, t)?;
            Ok(0)
        },
        "getInventoryItemsToTransfer" => get!(|_s, _t, cf, l| {
            let out = KahluaTableImpl::new_ref();
            for (i, item) in l.selected_items.borrow().iter().enumerate() {
                KahluaTableImpl::rawset_int(&out, i as i32 + 1, Object::Userdata(item.clone()));
            }
            ret(cf, Object::Table(out))
        }),
        // doProgressSlotTooltip(KahluaTable itemSlot, ObjectTooltip)
        "doProgressSlotTooltip" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let slot = table_arg(cf, 1)?.ok_or_else(npe)?;
            let u = cf.get(2);
            let ui = ui_arg(s, &u)?;
            let title = translator_get_text(s, "EC_CraftLogic_Progress", &[])?;
            let y = slot_title(&ui, &title)? + 5;
            let layout = ui.begin_layout();
            layout.set_min_widths(80, 0);
            let data = match slot_field(&slot, "craftRecipeData")? {
                Object::Nil => None,
                o => Some(own::<RecipeData>(&o)?),
            };
            let d = me(cf)?.logic(s)?;
            d.progress_tooltip(s, &layout, data.as_ref())?;
            let y = layout.render(ui.pad_left(), y, &ui)?;
            slot_end(&ui, y);
            Ok(0)
        },
        // doPreviewSlotTooltip(KahluaTable itemSlot, ObjectTooltip)
        "doPreviewSlotTooltip" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let slot = table_arg(cf, 1)?.ok_or_else(npe)?;
            let u = cf.get(2);
            let ui = ui_arg(s, &u)?;
            let title = match slot_field(&slot, "storedScriptItem")? {
                Object::Userdata(i) => {
                    let i = i.as_any().downcast_ref::<ItemObject>().ok_or_else(npe)?;
                    item_display_name(s, i.0)?
                }
                _ => translator_get_text(s, "EC_CraftLogicTooltip_NoOutput", &[])?,
            };
            let y = slot_title(&ui, &title)?;
            slot_end(&ui, y);
            Ok(0)
        },
        _ => return None,
    })
}
