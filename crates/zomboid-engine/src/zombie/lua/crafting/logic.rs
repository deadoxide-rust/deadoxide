//! zombie.entity.components.crafting.BaseCraftingLogic with its HandcraftLogic and BuildLogic: the recipes the window
//! lists, sorted and filtered, the chosen one, what it takes and whether it can be made.
//!
//! A CraftBench has no resources (`getResources` makes an empty list), so `sourceResources` stays empty.
//!
//! NOT PORTED: the vehicle and the lock tests of isContainersAccessible.
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Throwable, Userdata};
use crate::zombie::entity::components::resources::resource_type::ResourceType;
use crate::zombie::lua::container_items::world_item;
use crate::zombie::lua::exposed_item_container::ContainerObject;
use crate::zombie::lua::exposed_methods::{
    bool_arg, float_arg, hash, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    table_arg, ud, want_args, ArrayListObject,
};
use crate::zombie::lua::exposed_player::{
    can_use_as_generic_crafting_surface, mod_data, GridSquareObject, IsoPlayerObject,
    MapObjectObject,
};
use crate::zombie::lua::exposed_ui::call_void;
use crate::zombie::lua::exposer::{class_named, Fail, Imp};
use crate::zombie::lua::item_place::{outer_container, read_item, write_container};

use super::data::{InputData, RecipeData};
use super::manager;
use super::nodes::{Collection, InputNodes};
use super::script_objects::{
    fluid_translated_name, input_arg, input_info, io_object, output_info, recipe_arg, recipe_info,
    recipe_list_arg, recipe_object, Io,
};
use super::{
    as_list, compare_to, java_class, list_arg, objects, own, position, same, values, Js, Value,
};

pub(super) const HANDCRAFT: &str = "zombie.entity.components.crafting.recipe.HandcraftLogic";
pub(super) const BUILD: &str = "zombie.entity.components.build.BuildLogic";
const BASE: &str = "zombie.entity.components.crafting.BaseCraftingLogic";
const CACHED: &str = "zombie.entity.components.crafting.BaseCraftingLogic$CachedRecipeInfo";

/// BaseCraftingLogic.CachedRecipeInfo
pub(super) struct CachedInfo {
    recipe: usize,
    valid: bool,
    can_perform: bool,
    available: bool,
}
java_class!(CachedInfo, CACHED);

/// BaseCraftingLogic.CachedRecipeComparator.CompareMode
#[derive(Clone, Copy, PartialEq)]
enum CompareMode {
    Name,
    LastUsed,
    MostUsed,
}

/// BaseCraftingLogic.FilterStringMatchType, best first
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Match {
    Exact,
    StartsWith,
    PartsAllExact,
    PartsAllStartWith,
    Contains,
    None,
}

/// CraftRecipeManager.FilterMode
#[derive(PartialEq)]
enum FilterMode {
    Name,
    ModName,
    Tags,
    InputName,
    OutputName,
}

type Handler = (Object, Object);

/// zombie.entity.components.crafting.recipe.HandcraftLogic, and zombie.entity.components.build.BuildLogic with
/// `in_progress`
pub(super) struct HandcraftLogic {
    /// BuildLogic.recipeDataInProgress. Its `selectedRecipe` is `data`'s recipe here.
    in_progress: Option<Rc<RecipeData>>,
    player: Rc<IsoPlayerObject>,
    iso_object: RefCell<Object>,
    /// `craftBench`: the component's Lua value, nil without one
    craft_bench: Object,
    events: RefCell<HashMap<&'static str, Vec<Handler>>>,
    all_items: Rc<ArrayListObject>,
    containers: Rc<ArrayListObject>,
    filter: RefCell<Option<String>>,
    category: RefCell<Option<String>>,
    complete: RefCell<Vec<usize>>,
    filtered: Rc<Collection>,
    data: Rc<RecipeData>,
    test_data: Rc<RecipeData>,
    manual_select: Cell<bool>,
    show_manual_select: Cell<bool>,
    manual_filter: Cell<Option<Io>>,
    /// `manualInputAllowedItemTypes`
    allowed_types: RefCell<HashSet<String>>,
    possible_count: Cell<i32>,
    multicraft_items: Rc<ArrayListObject>,
    input_nodes: InputNodes,
    compare_mode: Cell<CompareMode>,
    cached: RefCell<HashMap<usize, Rc<CachedInfo>>>,
    cached_dirty: Cell<bool>,
    can_perform: Cell<bool>,
    can_perform_dirty: Cell<bool>,
    craft_action_in_progress: Cell<bool>,
    craft_actions: Cell<i32>,
    craft_action_table: RefCell<Option<TableRef>>,
}
impl Userdata for HandcraftLogic {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class_name())
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class_name(), hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_rc(self: Rc<Self>) -> Option<Rc<dyn std::any::Any>> {
        Some(self)
    }
}

const EVENTS: [&str; 10] = [
    "onShowManualSelectChanged",
    "onRebuildInputItemNodes",
    "onManualSelectChanged",
    "onInputsChanged",
    "onUpdateRecipeList",
    "onSetRecipeList",
    "onUpdateContainers",
    "onRecipeChanged",
    "onStartCraft",
    "onStopCraft",
];

/// `StringUtils.isNullOrWhitespace`
fn blank(v: Option<&str>) -> bool {
    v.is_none_or(|v| v.trim().is_empty())
}

/// zombie.iso.IsoGridSquare.DistToProper(IsoMovingObject)
fn distance(at: (i32, i32, i32), p: &IsoPlayerObject) -> f32 {
    let player = p.player.borrow();
    let m = &player.character.moving;
    let (dx, dy) = (m.x - (at.0 as f32 + 0.5), m.y - (at.1 as f32 + 0.5));
    let (dx, dy) = (f64::from(dx), f64::from(dy));
    (dx * dx + dy * dy).sqrt() as f32
}

/// The square of a map object.
fn object_square(o: &Object) -> Result<Option<(i32, i32, i32)>, Fail> {
    match o {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            let m = u.as_any().downcast_ref::<MapObjectObject>();
            Ok(Some(m.ok_or_else(npe)?.at))
        }
        _ => Err(npe()),
    }
}

/// IsoGameCharacter.getCurrentSquare as (x, y, z)
fn current_square(p: &IsoPlayerObject) -> Option<Rc<GridSquareObject>> {
    p.current.borrow().clone()
}

impl HandcraftLogic {
    pub fn new(
        s: &Js,
        t: &mut KahluaThread,
        player: Rc<IsoPlayerObject>,
        iso_object: Object,
    ) -> Result<Rc<HandcraftLogic>, Fail> {
        HandcraftLogic::make(s, t, player, Object::Nil, iso_object, false)
    }

    fn make(
        s: &Js,
        t: &mut KahluaThread,
        player: Rc<IsoPlayerObject>,
        craft_bench: Object,
        iso_object: Object,
        build: bool,
    ) -> Result<Rc<HandcraftLogic>, Fail> {
        let logic = Rc::new(HandcraftLogic {
            in_progress: build.then(|| RecipeData::new(Some(player.clone()))),
            iso_object: RefCell::new(iso_object),
            craft_bench,
            events: RefCell::new(EVENTS.iter().map(|e| (*e, Vec::new())).collect()),
            all_items: Rc::default(),
            containers: Rc::default(),
            filter: RefCell::new(None),
            category: RefCell::new(None),
            complete: RefCell::new(Vec::new()),
            filtered: Rc::default(),
            data: RecipeData::new(Some(player.clone())),
            test_data: RecipeData::new(Some(player.clone())),
            manual_select: Cell::new(false),
            show_manual_select: Cell::new(false),
            manual_filter: Cell::new(None),
            allowed_types: RefCell::new(HashSet::new()),
            possible_count: Cell::new(0),
            multicraft_items: Rc::default(),
            input_nodes: InputNodes::default(),
            compare_mode: Cell::new(CompareMode::Name),
            cached: RefCell::new(HashMap::new()),
            cached_dirty: Cell::new(false),
            can_perform: Cell::new(false),
            can_perform_dirty: Cell::new(true),
            craft_action_in_progress: Cell::new(false),
            craft_actions: Cell::new(0),
            craft_action_table: RefCell::new(None),
            player,
        });
        let sort = logic.recipe_sort_mode()?;
        logic.set_sort_mode(&sort);
        let manual = matches!(logic.mod_data("ManualInputs")?, Object::String(v)
            if crate::se::krka::kahlua::vm::object::rstr(&v) == "true");
        logic.set_manual_select(s, t, manual)?;
        Ok(logic)
    }

    fn is_build(&self) -> bool {
        self.in_progress.is_some()
    }

    fn class_name(&self) -> &'static str {
        if self.is_build() {
            BUILD
        } else {
            HANDCRAFT
        }
    }

    /// The window's name before the key
    fn mod_data_key(&self, key: &str) -> Object {
        let panel = if self.is_build() {
            "build"
        } else {
            "handcraft"
        };
        Object::str(&format!("{panel}{key}"))
    }

    fn mod_data(&self, key: &str) -> Result<Object, Fail> {
        let key = self.mod_data_key(key);
        KahluaTableImpl::rawget(&mod_data(&self.player), &key).map_err(Fail::Lua)
    }

    fn set_mod_data(&self, key: &str, v: Object) {
        KahluaTableImpl::rawset(&mod_data(&self.player), self.mod_data_key(key), v);
    }

    /// BaseCraftingLogic.getRecipeSortMode
    fn recipe_sort_mode(&self) -> Result<String, Fail> {
        Ok(match self.mod_data("RecipeSort")? {
            Object::String(v) => crate::se::krka::kahlua::vm::object::rstr(&v),
            _ => "RecipeName".to_string(),
        })
    }

    /// BaseCraftingLogic.setSortModeInternal
    fn set_sort_mode(&self, mode: &str) {
        self.compare_mode.set(match mode {
            "LastUsed" => CompareMode::LastUsed,
            "MostUsed" => CompareMode::MostUsed,
            _ => CompareMode::Name,
        });
    }

    /// BaseCraftingLogic.triggerEvent: each listener with its target first, when it has one
    fn trigger(&self, t: &mut KahluaThread, event: &str, args: &[Object]) -> Result<(), Fail> {
        let count = self.events.borrow().get(event).map_or(0, Vec::len);
        for i in 0..count {
            let Some((f, target)) = self
                .events
                .borrow()
                .get(event)
                .and_then(|h| h.get(i))
                .cloned()
            else {
                break;
            };
            let mut params = Vec::with_capacity(args.len() + 1);
            if !matches!(target, Object::Nil) {
                params.push(target);
            }
            params.extend(args.iter().cloned());
            call_void(t, &f, &params)?;
        }
        Ok(())
    }

    /// BaseCraftingLogic.getCategoryList
    fn category_list(&self, s: &Js) -> Result<Vec<String>, Fail> {
        let mut out: Vec<String> = Vec::new();
        for r in self.complete.borrow().iter() {
            let c = recipe_info(s, *r)?.category().to_string();
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out.sort_by(|a, b| java::compare_to_ignore_case(a, b));
        Ok(out)
    }

    /// BaseCraftingLogic.filterRecipeList(filter, category, force, player), then HandcraftLogic's: the recipes for the
    /// right click menu only leave the list
    fn filter_recipe_list(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        filter: Option<String>,
        category: Option<String>,
        force: bool,
        player: Option<Rc<IsoPlayerObject>>,
    ) -> Result<(), Fail> {
        let player = match player {
            Some(p) => p,
            None => match s.state.iso_players.borrow().first().cloned().flatten() {
                Some(o) => super::manager::player_of(&o)?.ok_or_else(npe)?,
                None => self.player.clone(),
            },
        };
        let mut known = Vec::new();
        for r in self.complete.borrow().iter() {
            if !recipe_info(s, *r)?.need_to_be_learn
                || manager::has_player_learned_recipe(s, *r, &player)?
            {
                known.push(*r);
            }
        }
        let changed = *self.category.borrow() != category || *self.filter.borrow() != filter;
        if changed || force {
            *self.filter.borrow_mut() = filter.clone();
            *self.category.borrow_mut() = category.clone();
            self.rebuild_cached(s, t)?;
            self.filter_and_sort(s, t, filter, category, &known, &player)?;
            let cheat = is_build_cheat(&player);
            let mut can = |r: usize| {
                let i = self.cached_info(s, t, r)?;
                Ok(cheat || (i.valid && i.can_perform))
            };
            self.filtered.set_initial_expanded_states(&mut can)?;
            self.trigger(t, "onUpdateRecipeList", &[ud(self.filtered.clone())])?;
        }
        if self.is_build() {
            return Ok(());
        }
        self.filtered
            .remove_if(&mut |r| Ok(recipe_info(s, r)?.has_tag("RightClickOnly")))
    }

    /// BaseCraftingLogic.filterAndSortRecipeList with its CachedRecipeComparator
    fn filter_and_sort(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        filter: Option<String>,
        category: Option<String>,
        source: &[usize],
        player: &Rc<IsoPlayerObject>,
    ) -> Result<(), Fail> {
        let list = &self.filtered;
        let mut keys = HashMap::new();
        for r in source {
            keys.insert(*r, self.sort_key(s, t, *r)?);
        }
        let mode = self.compare_mode.get();
        let compare = |a: usize, b: usize| match (keys.get(&a), keys.get(&b)) {
            (Some(a), Some(b)) => a.compare(b, mode),
            _ => Ordering::Equal,
        };
        filter_and_sort_list(s, list, &compare, filter, category, source, player)
    }

    /// What BaseCraftingLogic.CachedRecipeComparator compares of a recipe.
    fn sort_key(&self, s: &Js, t: &mut KahluaThread, recipe: usize) -> Result<SortKey, Fail> {
        let cheat = is_build_cheat(&self.player);
        let info = self.cached_info(s, t, recipe)?;
        let r = recipe_info(s, recipe)?;
        let player = self.player.player.borrow();
        let history = manager::craft_history_for(&player, r.name());
        Ok(SortKey {
            valid: info.valid || cheat,
            can_perform: info.can_perform || cheat,
            name: r.translation_name.clone().unwrap_or_default(),
            last: history.last_craft_time,
            count: history.craft_count,
        })
    }

    /// HandcraftLogic.rebuildCachedRecipeInfo; BaseCraftingLogic's looks in no container and leaves the chosen recipe's
    /// answer as it is
    fn rebuild_cached(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        if self.cached_dirty.get() {
            let recipes = self.complete.borrow().clone();
            let containers = values(&self.containers);
            let allowed = values(&self.all_items);
            let of = (!self.is_build()).then_some(containers.as_slice());
            for r in recipes {
                self.create_cached(s, t, r, of, &allowed)?;
            }
            self.cached_dirty.set(false);
            if !self.is_build() {
                self.can_perform_dirty.set(true);
            }
        }
        Ok(())
    }

    /// BaseCraftingLogic.createCachedRecipeInfo with HandcraftLogic's surface test
    fn create_cached(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        recipe: usize,
        containers: Option<&[Value]>,
        items: &[Value],
    ) -> Result<Rc<CachedInfo>, Fail> {
        let valid = manager::is_valid_recipe_for_character(s, recipe, &self.player, containers)?;
        self.test_data.set_recipe(s, Some(recipe))?;
        let performs =
            self.test_data
                .can_perform(s, t, &self.player, Some(items), false, containers)?;
        let surface = !recipe_info(s, recipe)?.is_any_surface() || self.in_range()?;
        let info = Rc::new(CachedInfo {
            recipe,
            valid,
            can_perform: performs && surface,
            available: valid && performs,
        });
        self.cached.borrow_mut().insert(recipe, info.clone());
        Ok(info)
    }

    /// BaseCraftingLogic.getCachedRecipeInfo
    fn cached_info(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        recipe: usize,
    ) -> Result<Rc<CachedInfo>, Fail> {
        self.rebuild_cached(s, t)?;
        if let Some(i) = self.cached.borrow().get(&recipe) {
            return Ok(i.clone());
        }
        self.create_cached(s, t, recipe, None, &values(&self.all_items))
    }

    /// HandcraftLogic.isCharacterInRangeOfWorkbench; BaseCraftingLogic's is always true
    fn in_range(&self) -> Result<bool, Fail> {
        if self.is_build() {
            return Ok(true);
        }
        let at = object_square(&self.iso_object.borrow())?;
        Ok(at.is_some_and(|at| distance(at, &self.player) < 3.0))
    }

    /// BaseCraftingLogic.hasRequiredWorkstation
    fn has_required_workstation(&self, s: &Js) -> Result<bool, Fail> {
        let Some(r) = self.data.recipe() else {
            return Ok(false);
        };
        if !recipe_info(s, r)?.requires_specific_workstation() {
            return Ok(true);
        }
        if !self.in_range()? || matches!(self.craft_bench, Object::Nil) {
            return Ok(false);
        }
        // the recipes of the entity's script, not of the bench itself
        Ok(
            match super::entity::script_recipe_query(s, &self.iso_object.borrow())? {
                Some(query) => manager::query_recipes(s, &query)?.contains(&r),
                None => false,
            },
        )
    }

    /// HandcraftLogic.setRecipe
    fn set_recipe(&self, s: &Js, t: &mut KahluaThread, recipe: Option<usize>) -> Result<(), Fail> {
        if self.data.recipe() == recipe {
            return Ok(());
        }
        // setLastSelectedRecipe
        let full = match recipe {
            Some(r) => Object::str(&recipe_info(s, r)?.full_type),
            None => Object::Nil,
        };
        self.set_mod_data("LastRecipe", full);
        self.data.set_recipe(s, recipe)?;
        let items = values(&self.all_items);
        self.data
            .can_consume_inputs(s, t, Some(&items), true, true)?;
        self.input_nodes.set_recipe(recipe);
        self.allowed_types.borrow_mut().clear();
        self.auto_populate_inputs(s, t)?;
        self.trigger(t, "onRecipeChanged", &[recipe_object(s, recipe)])?;
        self.trigger(t, "onRebuildInputItemNodes", &[])
    }

    /// HandcraftLogic.setRecipeFromContextClick
    pub fn set_recipe_from_context_click(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        recipe: usize,
        item: &Value,
    ) -> Result<(), Fail> {
        self.set_manual_select(s, t, true)?;
        self.data.set_recipe(s, Some(recipe))?;
        self.data.offer_and_replace(s, t, item)?;
        self.input_nodes.set_recipe(Some(recipe));
        self.populate_inputs(s, t, &values(&self.all_items), false)?;
        self.data.can_consume_inputs(s, t, None, false, false)?;
        Ok(())
    }

    /// HandcraftLogic.setRecipes
    fn set_recipes(&self, s: &Js, t: &mut KahluaThread, recipes: Vec<usize>) -> Result<(), Fail> {
        self.filtered.clear();
        *self.complete.borrow_mut() = recipes;
        self.cached_dirty.set(true);
        self.sort_recipe_list(s, t)?;
        self.trigger(t, "onSetRecipeList", &[ud(self.filtered.clone())])?;
        // HandcraftLogic only; getLastSelectedRecipe always gives null
        if !self.is_build()
            && !self.filtered.is_empty()
            && !self.filtered.contains(self.data.recipe())?
        {
            let best = self.filtered.first_recipe()?;
            self.set_recipe(s, t, best)?;
        }
        Ok(())
    }

    /// BaseCraftingLogic.sortRecipeList
    fn sort_recipe_list(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        let (filter, category) = (self.filter.borrow().clone(), self.category.borrow().clone());
        self.filter_recipe_list(s, t, filter, category, true, None)
    }

    /// HandcraftLogic.checkValidRecipeSelected
    fn check_valid_recipe_selected(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        if !self.filtered.contains(self.data.recipe())? {
            let first = self.filtered.first_recipe()?;
            self.set_recipe(s, t, first)?;
        }
        Ok(())
    }

    /// Whether `allItems` now holds other items than `old`.
    fn items_changed(&self, old: &[Value]) -> bool {
        let old: HashSet<*const ()> = old.iter().map(address).collect();
        let now = values(&self.all_items);
        now.len() != old.len() || now.iter().any(|i| !old.contains(&address(i)))
    }

    /// BaseCraftingLogic.setContainers
    fn set_containers(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        containers: Vec<Object>,
    ) -> Result<bool, Fail> {
        let old = values(&self.all_items);
        *self.containers.0.borrow_mut() = containers;
        manager::all_items_from_containers(&values(&self.containers), &self.all_items)?;
        let changed = self.items_changed(&old);
        if changed {
            let all = values(&self.all_items);
            let mut current = self.data.all_input_items();
            self.data.can_consume_inputs(s, t, Some(&all), true, true)?;
            current.retain(|i| position(&all, i).is_some());
            self.populate_inputs(s, t, &current, true)?;
            self.input_nodes.set_items(&all);
            self.cached_dirty.set(true);
            self.can_perform_dirty.set(true);
            self.trigger(t, "onUpdateContainers", &[])?;
            self.trigger(t, "onRebuildInputItemNodes", &[])?;
        }
        Ok(changed)
    }

    /// BaseCraftingLogic.refresh
    fn refresh(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        if self.data.recipe().is_some() {
            let all = values(&self.all_items);
            for d in self.data.inputs() {
                self.data.verify_input_items(s, t, &d, &all)?;
            }
            let current = self.data.all_input_items();
            self.data.can_consume_inputs(s, t, Some(&all), true, true)?;
            self.populate_inputs(s, t, &current, true)?;
            let old = self.allowed_types.take();
            self.auto_populate_inputs(s, t)?;
            self.allowed_types.borrow_mut().extend(old);
        }
        Ok(())
    }

    /// BaseCraftingLogic.populateInputs
    fn populate_inputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        items: &[Value],
        clear_existing: bool,
    ) -> Result<(), Fail> {
        let mut items = items.to_vec();
        if !self.allowed_types.borrow().is_empty() {
            let mut kept = Vec::new();
            for i in items {
                let ty = read_item(&i, |i| Ok(i.full_type.clone()))?;
                if self.allowed_types.borrow().contains(&ty) {
                    kept.push(i);
                }
            }
            items = kept;
        }
        self.data.populate_inputs(s, t, &items, clear_existing)?;
        self.can_perform_dirty.set(true);
        Ok(())
    }

    /// BaseCraftingLogic.autoPopulateInputs
    fn auto_populate_inputs(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        let viable = match self.data.recipe() {
            Some(_) => self.data.viable_items(),
            None => Vec::new(),
        };
        self.populate_inputs(s, t, &viable, false)?;
        self.inputs_changed(s, t)
    }

    /// What follows a change of the inputs: canConsumeInputs of them, the count, `onInputsChanged`.
    fn inputs_changed(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        self.data.can_consume_inputs(s, t, None, true, false)?;
        self.possible_craft_count(s, t, true)?;
        self.trigger(t, "onInputsChanged", &[])
    }

    /// BaseCraftingLogic.getPossibleCraftCount
    fn possible_craft_count(&self, s: &Js, t: &mut KahluaThread, force: bool) -> Result<i32, Fail> {
        if force {
            let all = values(&self.all_items);
            let (count, consumed) =
                self.data
                    .possible_craft_count(s, t, &all, self.manual_select.get())?;
            *self.multicraft_items.0.borrow_mut() = objects(&consumed);
            self.possible_count.set(count);
        }
        Ok(self.possible_count.get())
    }

    /// BaseCraftingLogic.canPerformCurrentRecipe
    pub fn can_perform_current_recipe(&self, s: &Js, t: &mut KahluaThread) -> Result<bool, Fail> {
        self.can_perform_dirty.set(false);
        let all = values(&self.all_items);
        let items = (!self.manual_select.get()).then_some(all.as_slice());
        let containers = values(&self.containers);
        let mut can = self
            .data
            .can_perform(s, t, &self.player, items, true, Some(&containers))?;
        if let Some(r) = self.data.recipe() {
            let r = recipe_info(s, r)?;
            if r.is_any_surface() && !self.in_range()? {
                can = false;
            }
            if r.requires_specific_workstation() && !self.has_required_workstation(s)? {
                can = false;
            }
        }
        self.can_perform.set(can);
        Ok(can)
    }

    /// BaseCraftingLogic.setManualSelectInputs
    fn set_manual_select(&self, _: &Js, t: &mut KahluaThread, v: bool) -> Result<(), Fail> {
        if self.manual_select.get() != v {
            self.manual_select.set(v);
            self.trigger(t, "onManualSelectChanged", &[Object::Boolean(v)])?;
        }
        Ok(())
    }

    /// BaseCraftingLogic.isContainersAccessible
    fn containers_accessible(&self) -> Result<bool, Fail> {
        for c in values(&self.containers) {
            let mut outer = c.clone();
            for _ in 0..16 {
                match outer_container(&outer)? {
                    Some(o) if !same(&o, &c) => outer = o,
                    _ => break,
                }
            }
            // getSquare: the character's own, the map object's or the bag's on the floor
            let at = if let Some(m) = outer
                .as_any()
                .downcast_ref::<crate::zombie::lua::exposed_item_container::MapContainerObject>(
            ) {
                m.parent.upgrade().map(|p| p.at)
            } else if let Some(bag) = crate::zombie::lua::item_place::containing_item(&outer)? {
                world_item(&bag)?.map(|w| w.at)
            } else {
                None
            };
            if at.is_some_and(|at| distance(at, &self.player) > 2.5) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// BaseCraftingLogic.updateFloorContainer: what lies on the nine squares around
    fn update_floor_container(&self, s: &Js) -> Result<bool, Fail> {
        let old = values(&self.all_items);
        if let Some(q) = current_square(&self.player) {
            let mut floor = None;
            for c in values(&self.containers) {
                if write_container(&c, |c| c.r#type == "floor")? {
                    write_container(&c, |c| {
                        c.items.clear();
                        c.draw_clean = false;
                    })?;
                    crate::zombie::lua::exposed_item_container::items_of(&c)?
                        .0
                        .borrow_mut()
                        .clear();
                    floor = Some(c);
                    break;
                }
            }
            for x in q.x - 1..=q.x + 1 {
                for y in q.y - 1..=q.y + 1 {
                    let Some(square) = loaded_square(s, x, y, q.z)? else {
                        continue;
                    };
                    for o in square.objects(s)?.0.borrow().iter() {
                        let Object::Userdata(o) = o else { continue };
                        let Some(o) = o.as_any().downcast_ref::<MapObjectObject>() else {
                            continue;
                        };
                        let Some(item) = crate::zombie::lua::exposed_player::floor_item(s, o)?
                        else {
                            continue;
                        };
                        let floor = match &floor {
                            Some(f) => f,
                            None => {
                                let made: Value = ContainerObject::floor();
                                let made_ = Object::Userdata(made.clone());
                                self.containers.0.borrow_mut().push(made_);
                                floor.insert(made)
                            }
                        };
                        let copy = read_item(&item, |i| Ok(i.clone()))?;
                        write_container(floor, |c| c.items.push(copy))?;
                        crate::zombie::lua::exposed_item_container::items_of(floor)?
                            .0
                            .borrow_mut()
                            .push(Object::Userdata(item));
                    }
                }
            }
        }
        manager::all_items_from_containers(&values(&self.containers), &self.all_items)?;
        Ok(self.items_changed(&old))
    }

    /// HandcraftLogic.performCurrentRecipe
    fn perform_current_recipe(&self, s: &Js, t: &mut KahluaThread) -> Result<bool, Fail> {
        if !self.containers_accessible()? {
            return Ok(false);
        }
        self.update_floor_container(s)?;
        let all = values(&self.all_items);
        let items = (!self.manual_select.get()).then_some(all.as_slice());
        let containers = values(&self.containers);
        self.data
            .perform(s, t, &self.player, items, Some(&containers))
    }

    /// BuildLogic.updateFloorContainer
    fn update_build_floor(&self, s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
        if self.update_floor_container(s)? {
            self.possible_craft_count(s, t, true)?;
            self.can_perform_current_recipe(s, t)?;
        }
        Ok(())
    }

    /// BuildLogic.startCraftAction
    fn start_build(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        doing: &RecipeData,
        action: Object,
    ) -> Result<(), Fail> {
        self.craft_action_in_progress.set(true);
        doing.set_recipe(s, self.data.recipe())?;
        self.update_build_floor(s, t)?;
        if self.manual_select.get() {
            let recipe = recipe_info(s, self.data.recipe().ok_or_else(npe)?)?;
            for input in &recipe.inputs {
                let items = self.multicraft_items_for(s, t, *input, Vec::new())?;
                doing.set_manual_inputs_for(s, t, *input, &items)?;
            }
        }
        self.trigger(t, "onStartCraft", &[action])
    }

    /// BuildLogic.performCurrentRecipe
    fn perform_build(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        doing: &RecipeData,
    ) -> Result<bool, Fail> {
        // not in the original: nothing is used up for what this port cannot put in the world
        if let Some(what) = super::build::not_buildable(s, doing.recipe())? {
            return Err(crate::zombie::lua::item_place::not_ported(&what));
        }
        if !self.containers_accessible()? {
            return Ok(false);
        }
        self.update_build_floor(s, t)?;
        let all = values(&self.all_items);
        let items = (!self.manual_select.get()).then_some(all.as_slice());
        let containers = values(&self.containers);
        doing.perform(s, t, &self.player, items, Some(&containers))
    }

    /// BaseCraftingLogic.copyManualInputsFrom
    fn copy_manual_inputs_from(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        from: &HandcraftLogic,
    ) -> Result<(), Fail> {
        if std::ptr::eq(self, from)
            || !from.manual_select.get()
            || from.data.recipe() != self.data.recipe()
        {
            return Ok(());
        }
        self.set_manual_select(s, t, true)?;
        self.data.clear_manual_inputs(None);
        let recipe = recipe_info(s, from.data.recipe().ok_or_else(npe)?)?;
        for input in &recipe.inputs {
            if input_info(s, *input)?.r#type() == ResourceType::Item {
                let items = from.data.manual_inputs_for(s, *input)?;
                self.data.set_manual_inputs_for(s, t, *input, &items)?;
            }
        }
        self.data.can_consume_inputs(s, t, None, true, false)?;
        self.possible_craft_count(s, t, true)?;
        Ok(())
    }

    /// BaseCraftingLogic.getMulticraftConsumedItemsFor: `list` with what the line would use
    fn multicraft_items_for(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        input: Io,
        mut list: Vec<Value>,
    ) -> Result<Vec<Value>, Fail> {
        let consumed = values(&self.multicraft_items);
        let mut types = Vec::new();
        let d = self.data.data_for(input).ok_or_else(npe)?;
        for item in d.cache.applied() {
            let ty = super::script_index(s, &item)?;
            if !types.contains(&ty) {
                types.push(ty);
            }
            if position(&consumed, &item).is_some() {
                list.push(item);
            }
        }
        for item in &consumed {
            if position(&list, item).is_none()
                && manager::can_use_item(s, t, input, item, Some(&self.player))?
                && types.contains(&super::script_index(s, item)?)
            {
                list.push(item.clone());
            }
        }
        Ok(list)
    }

    /// The data of an input line of the chosen recipe, None when the line is another recipe's.
    fn data_of(&self, input: Option<Io>) -> Option<Option<Rc<InputData>>> {
        let input = input?;
        (self.data.recipe() == Some(input.recipe)).then(|| self.data.data_for(input))
    }

    /// BaseCraftingLogic.getInputUses
    fn input_uses(&self, s: &Js, input: Option<Io>) -> Result<f32, Fail> {
        let (Some(Some(d)), Some(input)) = (self.data_of(input), input) else {
            return Ok(0.0);
        };
        let info = input_info(s, input)?;
        if info.r#type() == ResourceType::Fluid {
            d.fluid_uses(s)
        } else {
            Ok(d.item_uses(s)? as f32)
        }
    }

    /// HandcraftLogic.getUsingRecipeAtHandItem
    fn recipe_at_hand_item(&self, s: &Js) -> Result<Option<Value>, Fail> {
        if manager::too_dark_to_read(&self.player) {
            return Ok(None);
        }
        let recipe = recipe_info(s, self.data.recipe().ok_or_else(npe)?)?;
        for c in values(&self.containers) {
            let found = manager::recipe_item(s, &c, recipe.name(), &self.player, false)?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Follows a change by hand of the inputs (offerInputItem, removeInputItem).
    fn after_hand_change(&self, s: &Js, t: &mut KahluaThread, success: bool) -> Result<bool, Fail> {
        if success {
            self.data.can_consume_inputs(s, t, None, true, false)?;
            self.possible_craft_count(s, t, true)?;
            self.can_perform_dirty.set(true);
            self.trigger(t, "onInputsChanged", &[])?;
        }
        Ok(success)
    }

    pub fn set_containers_for(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        containers: &[Value],
    ) -> Result<bool, Fail> {
        self.set_containers(s, t, objects(containers))
    }
}

fn address(v: &Value) -> *const () {
    Rc::as_ptr(v).cast()
}

/// HandcraftLogic.getResultTexture: the made item's icon, else the item the used ones map to, else the recipe's icon
fn result_texture(s: &Js, t: &mut KahluaThread, d: &Rc<RecipeData>) -> Result<Object, Fail> {
    use crate::zombie::lua::exposed_inventory_item::try_get_texture;
    use crate::zombie::lua::world_object::call;
    use crate::zombie::scripting::entity::components::crafting::craft_recipe::IoScript;
    use crate::zombie::scripting::entity::components::crafting::output_script::MapperRef;
    let me = Object::Userdata(d.clone());
    if let Object::Userdata(made) = call(s, t, d.class().name, "getFirstCreatedItem", &[me])? {
        let class = made.class().name;
        let icon = call(s, t, class, "getTexture", &[Object::Userdata(made)])?;
        if !matches!(icon, Object::Nil) {
            return Ok(icon);
        }
    }
    let Some(recipe) = d.recipe() else {
        return Ok(Object::Nil);
    };
    let r = recipe_info(s, recipe)?;
    for io in &r.outputs {
        let IoScript::Output(out) = &r.io_lines[io.line] else {
            continue;
        };
        let mapper = match &out.output_mapper {
            Some(MapperRef::Own(m)) => Some(m),
            Some(MapperRef::Recipe(n)) => {
                (r.output_mappers.iter().find(|(k, _)| k == n)).map(|(_, m)| m)
            }
            None => None,
        };
        for entree in mapper.iter().flat_map(|m| &m.entrees) {
            for full in &entree.pattern {
                for input in d.inputs() {
                    let used = input.items().first().cloned().ok_or_else(npe)?;
                    if read_item(&used, |i| Ok(i.full_type == *full))? {
                        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
                        let result = entree.result.as_deref().ok_or_else(npe)?;
                        let item = (client.find_item(result)).and_then(|i| client.item(i));
                        let icon = crate::zombie::inventory::item_picker_roll::script_complex(
                            item.ok_or_else(npe)?,
                            "icon",
                        );
                        let name = format!("Item_{}", icon.unwrap_or("null"));
                        let tex = try_get_texture(s, &name)?;
                        return Ok(crate::zombie::lua::instance_item::texture_value(
                            s,
                            tex.as_ref(),
                        ));
                    }
                }
            }
        }
    }
    super::script_objects::recipe_icon(s, recipe)
}

/// The Lua value of a square of the loaded cell.
fn loaded_square(s: &Js, x: i32, y: i32, z: i32) -> Result<Option<Rc<GridSquareObject>>, Fail> {
    use crate::zombie::iso::iso_grid_square::GetSquare;
    let there = crate::zombie::lua::exposed_player::with_tables(s, |g, _| {
        Ok(g.get_grid_square(x, y, z).is_some())
    })?;
    Ok(there.then(|| crate::zombie::lua::exposed_player::square_object(&s.state, x, y, z)))
}

/// IsoPlayer.isBuildCheat
fn is_build_cheat(p: &IsoPlayerObject) -> bool {
    p.player.borrow().character.cheats.is_set("Build")
}

struct SortKey {
    valid: bool,
    can_perform: bool,
    name: String,
    last: f64,
    count: i32,
}

impl SortKey {
    /// BaseCraftingLogic.CachedRecipeComparator.compare
    fn compare(&self, o: &SortKey, mode: CompareMode) -> Ordering {
        let name = compare_to(&self.name, &o.name);
        o.valid
            .cmp(&self.valid)
            .then(o.can_perform.cmp(&self.can_perform))
            .then(match mode {
                CompareMode::Name => Ordering::Equal,
                CompareMode::LastUsed => o.last.total_cmp(&self.last),
                CompareMode::MostUsed => o.count.cmp(&self.count),
            })
            .then(name)
    }
}

/// BaseCraftingLogic.filterAndSortRecipeList: `list` gets the recipes of `source` that match, sorted by `compare`
pub(super) fn filter_and_sort_list(
    s: &Js,
    list: &Collection,
    compare: &dyn Fn(usize, usize) -> Ordering,
    filter: Option<String>,
    category: Option<String>,
    source: &[usize],
    player: &Rc<IsoPlayerObject>,
) -> Result<(), Fail> {
    list.clear();
    if blank(filter.as_deref()) && blank(category.as_deref()) {
        list.add_all(s, source)?;
        return list.sort(compare);
    }
    let mut of_category = Vec::new();
    match category.as_deref().filter(|c| !blank(Some(c))) {
        Some(category) => {
            for r in source {
                let keep = if category == "*" {
                    manager::is_favourite_recipe(s, player, *r)?
                } else {
                    java::equals_ignore_case(recipe_info(s, *r)?.category(), category)
                };
                if keep {
                    of_category.push(*r);
                }
            }
        }
        None => of_category.extend_from_slice(source),
    }
    let Some(mut text) = filter.filter(|f| !blank(Some(f))) else {
        list.add_all(s, &of_category)?;
        return list.sort(compare);
    };
    let mut mode = FilterMode::Name;
    let mut full_name = false;
    if let Some(rest) = text.strip_prefix('!') {
        text = rest.to_string();
        full_name = true;
    }
    if let Some(rest) = text.strip_prefix('@') {
        mode = FilterMode::ModName;
        text = rest.to_string();
    } else if let Some(rest) = text.strip_prefix('$') {
        mode = FilterMode::Tags;
        text = rest.to_string();
    } else if text.contains("-@-") {
        let split: Vec<String> = java_split(&text, "-@-");
        let index = |i: usize| {
            split.get(i).cloned().ok_or_else(|| {
                Fail::Java(Throwable::Java {
                    class: "java.lang.ArrayIndexOutOfBoundsException",
                    message: None,
                })
            })
        };
        text = index(0)?;
        if java::equals_ignore_case(&index(1)?, "InputName") {
            mode = FilterMode::InputName;
        }
        if java::equals_ignore_case(&index(1)?, "OutputName") {
            mode = FilterMode::OutputName;
        }
    }
    let text = text.to_lowercase();
    // FluidType.FromNameLower
    let fluid_search = crate::zombie::lua::fluid_container::is_fluid_type_lower(&text);
    let parts = java_split(&text, " ");
    let test = |name: &str, exactly: bool| match_type(&text, name, &parts, exactly);
    let mut results: [Vec<usize>; 5] = Default::default();
    if mode == FilterMode::Tags {
        let mut approved = Vec::new();
        for tag in manager::all_recipe_tags(s)? {
            let m = test(&tag, false);
            if m != Match::None {
                approved.push((tag, m));
            }
        }
        for (ixx, r) in of_category.iter().enumerate() {
            let mut best = Match::None;
            for _ in 0..approved.len() {
                // `approvedTags.get(ixx)`: the recipe's index, not the tag's, as in the original
                let (tag, m) = approved.get(ixx).ok_or_else(|| {
                    Fail::Java(Throwable::Java {
                        class: "java.lang.IndexOutOfBoundsException",
                        message: Some(format!(
                            "Index {ixx} out of bounds for length {}",
                            approved.len()
                        )),
                    })
                })?;
                if recipe_info(s, *r)?.has_tag_value(tag)? && *m < best {
                    best = *m;
                }
            }
            if best != Match::None {
                results[best as usize].push(*r);
            }
        }
    } else {
        for r in &of_category {
            let info = recipe_info(s, *r)?;
            let mut best = Match::None;
            let mut see = |m: Match| {
                if m < best {
                    best = m;
                }
            };
            match mode {
                FilterMode::Name => {
                    if let Some(name) = &info.translation_name {
                        see(test(&name.to_lowercase(), false));
                    }
                }
                FilterMode::InputName if fluid_search => {
                    for io in info.input_lines(s)? {
                        let i = input_info(s, io)?;
                        if i.r#type() == ResourceType::Fluid {
                            for f in i.possible_fluids(s)?.iter() {
                                let name = fluid_translated_name(s, f)?.to_lowercase();
                                see(test(&name, full_name));
                            }
                        }
                    }
                }
                FilterMode::InputName => {
                    for io in &info.inputs {
                        for item in input_info(s, *io)?.items.iter() {
                            see(test(&item_text(s, *item, full_name)?, full_name));
                        }
                    }
                }
                FilterMode::OutputName => {
                    for io in &info.outputs {
                        if !fluid_search {
                            for item in output_info(s, *io)?.result_items(s)? {
                                see(test(&item_text(s, item, full_name)?, full_name));
                            }
                            continue;
                        }
                        for io in info.output_lines(s)? {
                            let o = output_info(s, io)?;
                            if o.r#type() == ResourceType::Fluid {
                                for f in o.possible_fluids() {
                                    let name = fluid_translated_name(s, &f)?.to_lowercase();
                                    see(test(&name, full_name));
                                }
                            }
                        }
                    }
                }
                FilterMode::ModName => {
                    if let Some(name) = info.mod_name(s)? {
                        see(test(&name.to_lowercase(), false));
                    }
                }
                FilterMode::Tags => {}
            }
            if best != Match::None {
                results[best as usize].push(*r);
            }
        }
    }
    for mut of in results {
        of.sort_by(|a, b| compare(*a, *b));
        list.add_all(s, &of)?;
    }
    Ok(())
}

/// `String.split` by a plain separator: no trailing empty parts.
fn java_split(v: &str, by: &str) -> Vec<String> {
    let mut parts: Vec<String> = v.split(by).map(str::to_string).collect();
    while parts.len() > 1 && parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    if parts.len() == 1 && parts[0].is_empty() && !v.is_empty() {
        parts.clear();
    }
    parts
}

/// BaseCraftingLogic.getFilterStringMatchType
fn match_type(filter: &str, name: &str, parts: &[String], exactly: bool) -> Match {
    if name == filter {
        return Match::Exact;
    }
    if exactly {
        return Match::None;
    }
    if name.starts_with(filter) {
        return Match::StartsWith;
    }
    let words = java_split(name, " ");
    let (mut all_exact, mut all_partial) = (true, true);
    for part in parts {
        let (mut exact, mut partial) = (false, false);
        for word in &words {
            if word.starts_with(part.as_str()) {
                partial = true;
            }
            if word == part {
                exact = true;
                break;
            }
        }
        if !exact {
            all_exact = false;
        }
        if !partial {
            all_partial = false;
            break;
        }
    }
    if all_exact {
        Match::PartsAllExact
    } else if all_partial {
        Match::PartsAllStartWith
    } else if name.contains(filter) {
        Match::Contains
    } else {
        Match::None
    }
}

/// The name an item is searched by, lower-cased: its full name or its display name.
fn item_text(s: &Js, item: usize, full_name: bool) -> Result<String, Fail> {
    let scripts = super::scripts(s)?;
    Ok(if full_name {
        scripts.items[item].full_name().to_lowercase()
    } else {
        super::script_objects::item_display_name(s, item)?.to_lowercase()
    })
}

fn logic(cf: &FrameRef) -> Result<Rc<HandcraftLogic>, Fail> {
    own(&cf.get(0))
}

/// KahluaThread.pcallBoolean of a function with one argument, or none when it fails or gives no boolean
fn pcall_boolean(t: &mut KahluaThread, f: &Object, args: &[Object]) -> Result<Option<bool>, Fail> {
    let r = t.pcall_args(f, args).map_err(Fail::Lua)?;
    crate::zombie::lua::exposed_ui::report_failure(&r);
    Ok(match (r.first(), r.get(1)) {
        (Some(Object::Boolean(true)), Some(Object::Boolean(v))) => Some(*v),
        _ => None,
    })
}

/// zombie.Lua.LuaManager.GlobalObject.callLuaBool: a name with a dot is no function here
pub(in crate::zombie::lua) fn call_lua_bool(
    s: &Js,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<i32, Fail> {
    want_args(n, false, 2)?;
    let f = KahluaTableImpl::rawget(&s.env()?, &cf.get(0)).map_err(Fail::Lua)?;
    let v = pcall_boolean(t, &f, &[cf.get(1), Object::Nil])?;
    ret(cf, v.map_or(Object::Nil, Object::Boolean))
}

/// BaseCraftingLogic.getFavouriteModDataString
pub(in crate::zombie::lua) fn favourite_mod_data_string(recipe: &str) -> String {
    format!("recipeFavourite:{recipe}")
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // HandcraftLogic(IsoGameCharacter, CraftBench, IsoObject)
        (HANDCRAFT, "new") => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let player = manager::player_of(&cf.get(0))?.ok_or_else(npe)?;
            let bench = super::entity::craft_bench_arg(cf, 1)?;
            let logic = HandcraftLogic::make(s, t, player, bench, cf.get(2), false)?;
            ret(cf, ud(logic))
        },
        (HANDCRAFT | BUILD | BASE, "callLuaBool") => |s, t, cf, n| {
            want_args(n, false, 2)?;
            let name = string_arg(cf, 0)?.unwrap_or_default();
            let v = match crate::zombie::lua::container_items::function_object(s, &name)? {
                Some(f) => pcall_boolean(t, &f, &[cf.get(1)])? == Some(true),
                None => false,
            };
            ret_bool(cf, v)
        },
        // BaseCraftingLogic.callLuaObject: what the function gives, null without one
        (HANDCRAFT | BUILD | BASE, "callLuaObject") => |s, t, cf, n| {
            want_args(n, false, 2)?;
            let name = string_arg(cf, 0)?.unwrap_or_default();
            let v = match crate::zombie::lua::container_items::function_object(s, &name)? {
                Some(f) => crate::zombie::lua::building::call_object(t, &f, &[cf.get(1)])?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        // BuildLogic(IsoGameCharacter, CraftBench, IsoObject)
        (BUILD, "new") => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let player = manager::player_of(&cf.get(0))?.ok_or_else(npe)?;
            let bench = super::entity::craft_bench_arg(cf, 1)?;
            let logic = HandcraftLogic::make(s, t, player, bench, cf.get(2), true)?;
            ret(cf, ud(logic))
        },
        // getFavouriteModDataString(CraftRecipe) and (String)
        (HANDCRAFT | BUILD | BASE, "getFavouriteModDataString") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = match cf.get(0) {
                Object::String(_) => string_arg(cf, 0)?,
                _ => match recipe_arg(cf, 0)? {
                    Some(r) => Some(recipe_info(s, r)?.name().to_string()),
                    None => None,
                },
            };
            ret_str(cf, name.map(|n| favourite_mod_data_string(&n)).as_deref())
        },
        _ => return None,
    })
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    if class == CACHED {
        return Some(match name {
            "getRecipe" => |s, _, cf, _| {
                let r = own::<CachedInfo>(&cf.get(0))?.recipe;
                ret(cf, recipe_object(s, Some(r)))
            },
            "isValid" => |_, _, cf, _| ret_bool(cf, own::<CachedInfo>(&cf.get(0))?.valid),
            "isCanPerform" => {
                |_, _, cf, _| ret_bool(cf, own::<CachedInfo>(&cf.get(0))?.can_perform)
            }
            "isAvailable" => |_, _, cf, _| ret_bool(cf, own::<CachedInfo>(&cf.get(0))?.available),
            _ => return None,
        });
    }
    if class == BUILD {
        let of_build = build_method(name);
        if of_build.is_some() {
            return of_build;
        }
    } else if class != HANDCRAFT && class != BASE {
        return None;
    }
    Some(match name {
        "copyManualInputsFrom" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            if !matches!(cf.get(1), Object::Nil) {
                let from = own::<HandcraftLogic>(&cf.get(1))?;
                logic(cf)?.copy_manual_inputs_from(s, t, &from)?;
            }
            Ok(0)
        },
        "addEventListener" => |_, _, cf, n| {
            if n != 4 {
                want_args(n, true, 2)?;
            }
            let event = string_arg(cf, 1)?.unwrap_or_default();
            let f = cf.get(2);
            if matches!(f, Object::Nil) {
                return Err(npe());
            }
            let target = if n == 4 { cf.get(3) } else { Object::Nil };
            // an unknown event is only a warning
            if let Some(h) = logic(cf)?.events.borrow_mut().get_mut(event.as_str()) {
                h.push((f, target));
            }
            Ok(0)
        },
        "getPlayer" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(
                cf,
                crate::zombie::lua::exposed_player::object(&logic(cf)?.player),
            )
        },
        "getCraftBench" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let bench = logic(cf)?.craft_bench.clone();
            ret(cf, bench)
        },
        "getIsoObject" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = logic(cf)?.iso_object.borrow().clone();
            ret(cf, o)
        },
        "setIsoObject" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            *logic(cf)?.iso_object.borrow_mut() = cf.get(1);
            Ok(0)
        },
        "getResultTexture" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = result_texture(s, t, &logic(cf)?.data)?;
            ret(cf, v)
        },
        // HandcraftLogic.findCraftSurface(player, radius): the square's own canReachTo is the surface's too
        "findCraftSurface" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            let radius = crate::zombie::lua::exposed_methods::int_arg(cf, 2)?;
            let Some(here) = current_square(&p) else {
                return ret(cf, Object::Nil);
            };
            for x in here.x - radius..here.x + radius {
                for y in here.y - radius..here.y + radius {
                    let Some(q) = loaded_square(s, x, y, here.z)? else {
                        continue;
                    };
                    for o in q.objects(s)?.0.borrow().iter() {
                        let Object::Userdata(u) = o else { continue };
                        if let Some(m) = u.as_any().downcast_ref::<MapObjectObject>() {
                            if can_use_as_generic_crafting_surface(s, &p, m)? {
                                return ret(cf, o.clone());
                            }
                        }
                    }
                }
            }
            ret(cf, Object::Nil)
        },
        "getRecipeData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(logic(cf)?.data.clone()))
        },
        "getRecipeList" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(logic(cf)?.filtered.clone()))
        },
        "getAllItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(logic(cf)?.all_items.clone()))
        },
        "getContainers" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(logic(cf)?.containers.clone()))
        },
        "getCategoryList" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?.category_list(s)?;
            ret(cf, as_list(l.iter().map(|c| Object::str(c)).collect()))
        },
        "getRecipe" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = logic(cf)?.data.recipe();
            ret(cf, recipe_object(s, r))
        },
        "setRecipe" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?;
            logic(cf)?.set_recipe(s, t, r)?;
            Ok(0)
        },
        "setRecipeFromContextClick" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let r = recipe_arg(cf, 1)?.ok_or_else(npe)?;
            let item = crate::zombie::lua::exposed_inventory_item::item_arg(cf, 2)?;
            logic(cf)?.set_recipe_from_context_click(s, t, r, &item)?;
            Ok(0)
        },
        "setRecipes" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let l = recipe_list_arg(cf, 1)?.ok_or_else(npe)?;
            logic(cf)?.set_recipes(s, t, l)?;
            Ok(0)
        },
        // filterRecipeList(filter, category[, force[, player]])
        "filterRecipeList" => |s, t, cf, n| {
            if !matches!(n, 3..=5) {
                want_args(n, true, 2)?;
            }
            let (filter, category) = (string_arg(cf, 1)?, string_arg(cf, 2)?);
            let force = n >= 4 && bool_arg(cf, 3)?;
            let player = if n == 5 {
                manager::player_of(&cf.get(4))?
            } else {
                None
            };
            logic(cf)?.filter_recipe_list(s, t, filter, category, force, player)?;
            Ok(0)
        },
        "sortRecipeList" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            logic(cf)?.sort_recipe_list(s, t)?;
            Ok(0)
        },
        "checkValidRecipeSelected" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            logic(cf)?.check_valid_recipe_selected(s, t)?;
            Ok(0)
        },
        "getCachedRecipeInfo" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?.ok_or_else(npe)?;
            let i = logic(cf)?.cached_info(s, t, r)?;
            ret(cf, ud(i))
        },
        "setContainers" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let l = list_arg(&cf.get(1))?.0.borrow().clone();
            let v = logic(cf)?.set_containers(s, t, l)?;
            ret_bool(cf, v)
        },
        "refresh" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            logic(cf)?.refresh(s, t)?;
            Ok(0)
        },
        "getRecipeSortMode" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.recipe_sort_mode()?;
            ret_str(cf, Some(&v))
        },
        "setRecipeSortMode" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let mode = string_arg(cf, 1)?.ok_or_else(npe)?;
            let l = logic(cf)?;
            l.set_mod_data("RecipeSort", Object::str(&mode));
            l.set_sort_mode(&mode);
            Ok(0)
        },
        "getSelectedRecipeStyle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.mod_data("RecipeView")?;
            ret(cf, v)
        },
        "setSelectedRecipeStyle" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            logic(cf)?.set_mod_data("RecipeView", cf.get(1));
            Ok(0)
        },
        "setLastManualInputMode" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = if bool_arg(cf, 1)? { "true" } else { "false" };
            logic(cf)?.set_mod_data("ManualInputs", Object::str(v));
            Ok(0)
        },
        "getVariableInputRatio" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, logic(cf)?.data.variable_input_ratio())
        },
        "setTargetVariableInputRatio" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            let l = logic(cf)?;
            l.data.set_target_ratio(v);
            l.can_perform_dirty.set(true);
            Ok(0)
        },
        "clearTargetVariableInputRatio" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            l.data.set_target_ratio(f32::MAX);
            l.can_perform_dirty.set(true);
            Ok(0)
        },
        "getModelHandOne" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.data.model_hand(s, true)?;
            ret_str(cf, v.as_deref())
        },
        "getModelHandTwo" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.data.model_hand(s, false)?;
            ret_str(cf, v.as_deref())
        },
        "areAllInputItemsSatisfied" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.data.all_input_items_satisfied(s, t)?;
            ret_bool(cf, v)
        },
        "isCharacterInRangeOfWorkbench" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.in_range()?;
            ret_bool(cf, v)
        },
        "hasRequiredWorkstation" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.has_required_workstation(s)?;
            ret_bool(cf, v)
        },
        "canPerformCurrentRecipe" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.can_perform_current_recipe(s, t)?;
            ret_bool(cf, v)
        },
        "cachedCanPerformCurrentRecipe" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            let v = if l.can_perform_dirty.get() {
                l.can_perform_current_recipe(s, t)?
            } else {
                l.can_perform.get()
            };
            ret_bool(cf, v)
        },
        "isManualSelectInputs" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, logic(cf)?.manual_select.get())
        },
        "setManualSelectInputs" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            logic(cf)?.set_manual_select(s, t, v)?;
            Ok(0)
        },
        "shouldShowManualSelectInputs" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            ret_bool(cf, l.manual_select.get() && l.show_manual_select.get())
        },
        "setShowManualSelectInputs" => |_, t, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let l = logic(cf)?;
            if l.show_manual_select.get() != v {
                l.show_manual_select.set(v);
                let show = l.manual_select.get() && v;
                l.trigger(t, "onShowManualSelectChanged", &[Object::Boolean(show)])?;
            }
            Ok(0)
        },
        "getManualSelectInputScriptFilter" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.manual_filter.get();
            ret(cf, io_object(s, v)?)
        },
        "setManualSelectInputScriptFilter" => |_, t, cf, n| {
            want_args(n, true, 1)?;
            let v = input_arg(cf, 1)?;
            let l = logic(cf)?;
            l.manual_filter.set(v);
            l.trigger(t, "onRebuildInputItemNodes", &[])?;
            Ok(0)
        },
        "clearManualInputs" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            logic(cf)?.data.clear_manual_inputs(None);
            Ok(0)
        },
        "clearManualInputsFor" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d = match cf.get(1) {
                Object::Nil => None,
                o => Some(own::<InputData>(&o)?),
            };
            logic(cf)?.data.clear_manual_inputs(d.as_ref());
            Ok(0)
        },
        "setManualInputsFor" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let input = input_arg(cf, 1)?;
            let items = values(&*list_arg(&cf.get(2))?);
            let l = logic(cf)?;
            let v = match input {
                Some(i) if l.manual_select.get() => {
                    l.data.set_manual_inputs_for(s, t, i, &items)?
                }
                _ => false,
            };
            ret_bool(cf, v)
        },
        "getManualInputsFor" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let input = input_arg(cf, 1)?;
            let list = list_arg(&cf.get(2))?;
            let l = logic(cf)?;
            if let (true, Some(i)) = (l.manual_select.get(), input) {
                let items = l.data.manual_inputs_for(s, i)?;
                list.0.borrow_mut().extend(objects(&items));
            }
            ret(cf, cf.get(2))
        },
        "updateManualInputAllowedItemTypes" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            l.allowed_types.borrow_mut().clear();
            if l.manual_select.get() {
                for i in l.data.all_input_items() {
                    let ty = read_item(&i, |i| Ok(i.full_type.clone()))?;
                    l.allowed_types.borrow_mut().insert(ty);
                }
            }
            Ok(0)
        },
        "autoPopulateInputs" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            logic(cf)?.auto_populate_inputs(s, t)?;
            Ok(0)
        },
        "getInputItemNodes" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            let v = l.input_nodes.nodes(s, t, Some(&l.player))?;
            ret(cf, ud(v))
        },
        "getInputItemNodesForInput" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let l = logic(cf)?;
            let v = l.input_nodes.nodes_for(s, t, Some(&l.player), input)?;
            ret(cf, as_list(v))
        },
        "getInputUses" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = logic(cf)?.input_uses(s, input_arg(cf, 1)?)?;
            ret_float(cf, v)
        },
        "getInputCount" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = logic(cf)?.input_uses(s, input_arg(cf, 1)?)?;
            ret_int(cf, v as i32)
        },
        "isInputSatisfied" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let l = logic(cf)?;
            let v = match (l.data_of(input), input) {
                (Some(d), Some(i)) => {
                    let d = d.ok_or_else(npe)?;
                    if input_info(s, i)?.r#type() == ResourceType::Item && l.manual_select.get() {
                        l.data.input_items_satisfied(s, t, &d)?
                    } else {
                        d.cache.can_consume.get()
                    }
                }
                _ => false,
            };
            ret_bool(cf, v)
        },
        "getSatisfiedInputFluids" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let l = logic(cf)?;
            let mut out = Vec::new();
            if let (Some(d), Some(i)) = (l.data_of(input), input) {
                // a line that takes from an item: the item line's
                let d = match d {
                    Some(d) => Some(d),
                    None => l.data.parent_data(s, i)?,
                };
                for item in d.iter().flat_map(|d| d.cache.applied()) {
                    if let Some(f) = crate::zombie::lua::fluid_container::primary_fluid(s, &item)? {
                        out.push(f);
                    }
                }
            }
            ret(cf, as_list(out))
        },
        "getSatisfiedInputItems" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let mut out = Vec::new();
            if let Some(d) = logic(cf)?.data_of(input) {
                for item in d.ok_or_else(npe)?.cache.applied() {
                    let i = super::script_index(s, &item)?;
                    out.push(crate::zombie::lua::exposed_game::item_object(s, i));
                }
            }
            ret(cf, as_list(out))
        },
        "getSatisfiedInputInventoryItems" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let mut out = Vec::new();
            if let Some(d) = logic(cf)?.data_of(input) {
                out = objects(&d.ok_or_else(npe)?.cache.applied());
            }
            ret(cf, as_list(out))
        },
        "offerInputItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = crate::zombie::lua::exposed_inventory_item::item_arg(cf, 1)?;
            let l = logic(cf)?;
            let done = match l.manual_filter.get() {
                Some(i) => {
                    let d = l.data.data_for(i).ok_or_else(npe)?;
                    l.data.offer_and_replace_in(s, t, &d, &item)?
                }
                None => l.data.offer_and_replace(s, t, &item)?,
            };
            let v = l.after_hand_change(s, t, done)?;
            ret_bool(cf, v)
        },
        "removeInputItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let item = crate::zombie::lua::exposed_inventory_item::item_arg(cf, 1)?;
            let l = logic(cf)?;
            let done = l.data.remove_input_item(&item);
            let v = l.after_hand_change(s, t, done)?;
            ret_bool(cf, v)
        },
        "getPossibleCraftCount" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = logic(cf)?.possible_craft_count(s, t, bool_arg(cf, 1)?)?;
            ret_int(cf, v)
        },
        "getMulticraftConsumedItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(logic(cf)?.multicraft_items.clone()))
        },
        "getMulticraftConsumedItemsFor" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let input = input_arg(cf, 1)?.ok_or_else(npe)?;
            let list = list_arg(&cf.get(2))?;
            let items = logic(cf)?.multicraft_items_for(s, t, input, values(&list))?;
            *list.0.borrow_mut() = objects(&items);
            ret(cf, cf.get(2))
        },
        "startCraftAction" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let table = table_arg(cf, 1)?.ok_or_else(npe)?;
            let l = logic(cf)?;
            l.craft_action_in_progress.set(true);
            *l.craft_action_table.borrow_mut() = Some(table.clone());
            l.craft_actions.set(l.craft_actions.get() + 1);
            let get = |k: &str| KahluaTableImpl::rawget(&table, &Object::str(k)).map_err(Fail::Lua);
            let recipe = match get("craftRecipe")? {
                Object::Userdata(u) => super::script_objects::recipe_of(&u),
                _ => None,
            };
            if recipe == l.data.recipe() {
                if let o @ Object::Userdata(_) = get("items")? {
                    let items = values(&*list_arg(&o)?);
                    l.populate_inputs(s, t, &items, true)?;
                }
            }
            l.trigger(t, "onStartCraft", &[Object::Table(table)])?;
            Ok(0)
        },
        "stopCraftAction" => |_, t, cf, n| {
            if n != 2 {
                want_args(n, true, 0)?;
            }
            let all = n == 2 && bool_arg(cf, 1)?;
            let l = logic(cf)?;
            l.craft_actions.set(if all {
                0
            } else {
                (l.craft_actions.get() - 1).max(0)
            });
            if l.craft_actions.get() == 0 {
                l.craft_action_in_progress.set(false);
                *l.craft_action_table.borrow_mut() = None;
            }
            l.trigger(t, "onStopCraft", &[])?;
            Ok(0)
        },
        "isCraftActionInProgress" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, logic(cf)?.craft_action_in_progress.get())
        },
        "getCraftActionTable" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let table = logic(cf)?.craft_action_table.borrow().clone();
            ret(cf, table.map_or(Object::Nil, Object::Table))
        },
        "performCurrentRecipe" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.perform_current_recipe(s, t)?;
            ret_bool(cf, v)
        },
        "getCreatedOutputItems" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let list = list_arg(&cf.get(1))?;
            let made = logic(cf)?.data.to_output.borrow().unprocessed(false);
            list.0.borrow_mut().extend(objects(&made));
            Ok(0)
        },
        // the residual fluid of the item line the given line takes from
        "getResidualFluidFromInput" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let l = logic(cf)?;
            let mut v = 0.0;
            if let Some(i) = input_arg(cf, 1)? {
                if let Some(d) = l.data.parent_data(s, i)? {
                    v = d.fluid_uses(s)? - input_info(s, i)?.amount();
                }
            }
            ret_float(cf, v)
        },
        "getUsingRecipeAtHandItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.recipe_at_hand_item(s)?;
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "isRecipeAtHand" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = logic(cf)?.recipe_at_hand_item(s)?.is_some();
            ret_bool(cf, v)
        },
        "isUsingRecipeAtHandBenefit" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            let v = !manager::too_dark_to_read(&l.player)
                && manager::can_benefit_from_recipe_at_hand(
                    s,
                    l.data.recipe().ok_or_else(npe)?,
                    &l.player,
                )?
                && l.recipe_at_hand_item(s)?.is_some();
            ret_bool(cf, v)
        },
        "isValidRecipeForCharacter" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?.ok_or_else(npe)?;
            let v = logic(cf)?.cached_info(s, t, r)?.valid;
            ret_bool(cf, v)
        },
        "canCharacterPerformRecipe" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?.ok_or_else(npe)?;
            let v = logic(cf)?.cached_info(s, t, r)?.can_perform;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

/// What BuildLogic adds to BaseCraftingLogic or does its own way.
fn build_method(name: &str) -> Option<Imp> {
    fn build(cf: &FrameRef) -> Result<(Rc<HandcraftLogic>, Rc<RecipeData>), Fail> {
        let l = logic(cf)?;
        let doing = l.in_progress.clone().ok_or_else(npe)?;
        Ok((l, doing))
    }
    Some(match name {
        "getRecipeDataInProgress" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(build(cf)?.1))
        },
        "getSelectedBuildObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let recipe = logic(cf)?.data.recipe();
            ret(cf, super::build::selected_build_object(s, recipe)?)
        },
        "getWallCoveringParams" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            ret(cf, super::build::wall_covering_params(s, &l.data)?)
        },
        "getAllBuildableRecipes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, super::build::all_buildable_recipes(s)?)
        },
        // BaseCraftingLogic.getLastSelectedRecipe always gives null
        "getLastSelectedRecipe" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Nil)
        },
        "areAllInputItemsSatisfied" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = logic(cf)?;
            let v = match l.data.recipe() {
                None => false,
                Some(r) => recipe_info(s, r)?.inputs.iter().all(|i| {
                    let d = l.data.data_for(*i);
                    d.is_some_and(|d| d.cache.can_consume.get())
                }),
            };
            ret_bool(cf, v)
        },
        "isInputSatisfied" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let input = input_arg(cf, 1)?;
            let v = match logic(cf)?.data_of(input) {
                Some(d) => d.ok_or_else(npe)?.cache.can_consume.get(),
                None => false,
            };
            ret_bool(cf, v)
        },
        "startCraftAction" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (l, doing) = build(cf)?;
            l.start_build(s, t, &doing, cf.get(1))?;
            Ok(0)
        },
        "stopCraftAction" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (l, doing) = build(cf)?;
            l.craft_action_in_progress.set(false);
            doing.set_recipe(s, None)?;
            l.trigger(t, "onStopCraft", &[])?;
            Ok(0)
        },
        "updateFloorContainer" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            logic(cf)?.update_build_floor(s, t)?;
            Ok(0)
        },
        "performCurrentRecipe" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (l, doing) = build(cf)?;
            let v = l.perform_build(s, t, &doing)?;
            ret_bool(cf, v)
        },
        "getAllConsumedItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let items = logic(cf)?.data.applied(|i| !i.is_keep());
            ret(cf, as_list(objects(&items)))
        },
        _ => return None,
    })
}
