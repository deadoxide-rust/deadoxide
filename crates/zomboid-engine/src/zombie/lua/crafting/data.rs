//! zombie.entity.components.crafting.recipe.CraftRecipeData as the hand-crafting window makes it (`Handcraft`, items
//! in, resources and items out): which of the offered items fill each line, and what the craft makes and wears down.
//!
//! `automation` has the other way, of the drying racks: from and to the slots of the workbench, with save and load.
//!
//! NOT PORTED: the lines applied on each tick, the monitor, the counters and the fluid sample only they read.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};
use crate::zombie::entity::components::crafting::input_flag::InputFlag;
use crate::zombie::entity::components::resources::resource_type::ResourceType;
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::script_str;
use crate::zombie::lua::exposed_inventory_item::item_arg;
use crate::zombie::lua::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, ud, want_args,
};
use crate::zombie::lua::exposed_player::{object, IsoPlayerObject};
use crate::zombie::lua::exposed_ui::call_void;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::fluid_container::container_amount;
use crate::zombie::lua::item_place::{hand, not_ported, read_item, set_hand};
use crate::zombie::lua::item_uses::current_uses;

mod automation;

use super::item_ops as ops;
use super::manager::{self, is_smithing};
use super::resources::Res;
use super::script_objects::{
    in_flag, input_arg, input_info, io_object, out_flag, output_info, recipe_arg, recipe_info,
    recipe_object, InputInfo, Io, OutputInfo,
};
use super::{
    as_list, java_class, list_arg, objects, own, position, same, script_index, values, Js, Value,
};

const DATA: &str = "zombie.entity.components.crafting.recipe.CraftRecipeData";
const INPUT_DATA: &str = "zombie.entity.components.crafting.recipe.CraftRecipeData$InputScriptData";
const FLOAT_EPSILON: f32 = 1.0e-5;

type Player = Rc<IsoPlayerObject>;

/// CraftRecipeData.CacheData: what a line used of the items, or made
#[derive(Default)]
pub(super) struct Cache {
    most_recent: RefCell<Option<Value>>,
    applied: RefCell<Vec<Value>>,
    pub move_to_outputs: Cell<bool>,
    pub fluid_consumed: Cell<f32>,
    pub can_consume: Cell<bool>,
    /// `recipeData.calculatedVariableInputRatio`
    ratio: Rc<Cell<f32>>,
}

impl Cache {
    fn new(ratio: &Rc<Cell<f32>>) -> Cache {
        Cache {
            ratio: ratio.clone(),
            ..Cache::default()
        }
    }
    pub fn applied(&self) -> Vec<Value> {
        self.applied.borrow().clone()
    }
    pub fn first_applied(&self) -> Option<Value> {
        self.applied.borrow().first().cloned()
    }
    pub fn most_recent(&self) -> Option<Value> {
        self.most_recent.borrow().clone()
    }
    /// CacheData.addAppliedItem
    pub fn add_applied(&self, item: &Value) {
        *self.most_recent.borrow_mut() = Some(item.clone());
        self.applied.borrow_mut().push(item.clone());
    }
    /// CacheData.softReset
    pub fn soft_reset(&self) {
        *self.most_recent.borrow_mut() = None;
        self.applied.borrow_mut().clear();
        self.fluid_consumed.set(0.0);
    }
    /// CacheData.clearCache
    fn clear(&self) {
        self.soft_reset();
        self.move_to_outputs.set(false);
    }
    /// CraftRecipeData.getVariableInputRatio
    pub fn variable_ratio(&self) -> f32 {
        variable_ratio(self.ratio.get())
    }
}

fn variable_ratio(calculated: f32) -> f32 {
    if calculated == f32::MAX {
        1.0
    } else {
        calculated
    }
}

/// CraftRecipeData.InputScriptData: a line of the recipe with the items put in it by hand
pub(super) struct InputData {
    pub input: Io,
    pub info: Rc<InputInfo>,
    /// `inputItems`
    pub items: RefCell<Vec<Value>>,
    pub cache: Cache,
    recipe_data: std::rc::Weak<RecipeData>,
}
java_class!(InputData, INPUT_DATA);

impl InputData {
    fn is_item(&self) -> bool {
        self.info.r#type() == ResourceType::Item
    }
    pub(super) fn items(&self) -> Vec<Value> {
        self.items.borrow().clone()
    }
    fn remove_item(&self, item: &Value) -> bool {
        let at = position(&self.items.borrow(), item);
        at.map(|at| self.items.borrow_mut().remove(at)).is_some()
    }
    /// InputScriptData.getInputItemUses
    pub fn item_uses(&self, _: &Js) -> Result<i32, Fail> {
        let items = self.items();
        if self.info.is_item_count() {
            return Ok(items.len() as i32);
        }
        items.iter().try_fold(0, |n, i| Ok(n + uses(i)?))
    }
    /// InputScriptData.getInputItemFluidUses
    pub fn fluid_uses(&self, _: &Js) -> Result<f32, Fail> {
        let mut n = 0.0;
        for i in self.items() {
            n += fluid_amount(&i)?.unwrap_or(0.0);
        }
        Ok(n)
    }
}

fn uses(u: &Value) -> Result<i32, Fail> {
    read_item(u, |i| Ok(current_uses(i)))
}

/// `getFluidContainer().getAmount()`; None without a fluid container
fn fluid_amount(u: &Value) -> Result<Option<f32>, Fail> {
    read_item(u, |i| Ok(container_amount(i)))
}

fn full_type(u: &Value) -> Result<String, Fail> {
    read_item(u, |i| Ok(i.full_type.clone()))
}

fn address(v: &Value) -> *const () {
    Rc::as_ptr(v).cast()
}

struct OutputData {
    info: Rc<OutputInfo>,
    cache: Cache,
}

/// ItemDataList.ItemData: an item script (a test) or an item, already in the player's hands when `existing`
struct ItemData {
    item: Option<Value>,
    script: usize,
    processed: bool,
    existing: bool,
}

/// zombie.entity.components.crafting.recipe.ItemDataList
#[derive(Default)]
pub(super) struct ItemDataList(Vec<ItemData>);

impl ItemDataList {
    fn add(&mut self, item: Option<Value>, script: usize, existing: bool) {
        self.0.push(ItemData {
            item,
            script,
            processed: existing,
            existing,
        });
    }
    /// ItemDataList.getUnprocessed
    pub fn unprocessed(&self, include_existing: bool) -> Vec<Value> {
        if !self.0.iter().any(|d| !d.processed) {
            return Vec::new();
        }
        let of = self
            .0
            .iter()
            .filter(|d| !d.processed && (!d.existing || include_existing));
        of.filter_map(|d| d.item.clone()).collect()
    }
}

pub(super) struct RecipeData {
    me: std::rc::Weak<RecipeData>,
    character: RefCell<Option<Player>>,
    recipe: Cell<Option<usize>>,
    inputs: RefCell<Vec<Rc<InputData>>>,
    outputs: RefCell<Vec<Rc<OutputData>>>,
    used: RefCell<HashSet<*const ()>>,
    has_consumed: Cell<bool>,
    has_tested: Cell<bool>,
    pub to_output: RefCell<ItemDataList>,
    /// A HashSet of items by identity in the original, in no fixed order: here in the order they went in
    consumed_used: RefCell<Vec<Value>>,
    viable: RefCell<Vec<Value>>,
    target_ratio: Cell<f32>,
    calculated_ratio: Rc<Cell<f32>>,
    /// `variableInputOverfilledItems`
    overfilled: RefCell<Vec<(Io, Vec<Value>)>>,
    /// `variableInputOverfilledResources`, a HashMap by identity in the original: here in the order they went in
    #[allow(clippy::type_complexity)]
    overfilled_slots: RefCell<Vec<(Io, Vec<(Res, Value)>)>>,
    /// `elapsedTime`
    pub elapsed: Cell<f64>,
    eat_percentage: Cell<i32>,
    mod_data: RefCell<Option<TableRef>>,
}
java_class!(RecipeData, DATA);

/// The first item of a line with the flag (CraftRecipeData.getFirstInputItemWithFlag).
macro_rules! first_with {
    ($d:expr, $flag:literal) => {
        $d.first_with_flag(in_flag!($flag))
    };
}

impl RecipeData {
    pub fn new(character: Option<Player>) -> Rc<RecipeData> {
        Rc::new_cyclic(|me| RecipeData {
            me: me.clone(),
            character: RefCell::new(character),
            recipe: Cell::new(None),
            inputs: RefCell::default(),
            outputs: RefCell::default(),
            used: RefCell::default(),
            has_consumed: Cell::new(false),
            has_tested: Cell::new(false),
            to_output: RefCell::default(),
            consumed_used: RefCell::default(),
            viable: RefCell::default(),
            target_ratio: Cell::new(f32::MAX),
            calculated_ratio: Rc::new(Cell::new(1.0)),
            overfilled: RefCell::default(),
            overfilled_slots: RefCell::default(),
            elapsed: Cell::new(0.0),
            eat_percentage: Cell::new(0),
            mod_data: RefCell::new(None),
        })
    }

    pub fn recipe(&self) -> Option<usize> {
        self.recipe.get()
    }
    pub fn inputs(&self) -> Vec<Rc<InputData>> {
        self.inputs.borrow().clone()
    }
    pub fn viable_items(&self) -> Vec<Value> {
        self.viable.borrow().clone()
    }
    fn chr(&self) -> Option<Player> {
        self.character.borrow().clone()
    }

    /// CraftRecipeData.clearRecipe
    fn clear_recipe(&self) {
        self.recipe.set(None);
        self.inputs.borrow_mut().clear();
        self.outputs.borrow_mut().clear();
        self.clear_caches();
        self.viable.borrow_mut().clear();
        self.target_ratio.set(f32::MAX);
    }

    /// CraftRecipeData.clearCaches: `consumedUsedItems` stays
    fn clear_caches(&self) {
        for i in self.inputs.borrow().iter() {
            i.cache.clear();
        }
        for o in self.outputs.borrow().iter() {
            o.cache.clear();
        }
        self.has_consumed.set(false);
        self.has_tested.set(false);
        self.used.borrow_mut().clear();
        self.to_output.borrow_mut().0.clear();
        if let Some(t) = &*self.mod_data.borrow() {
            t.borrow_mut().wipe();
        }
        self.calculated_ratio.set(1.0);
        self.overfilled.borrow_mut().clear();
        self.overfilled_slots.borrow_mut().clear();
    }

    /// CraftRecipeData.setRecipe
    pub fn set_recipe(&self, s: &Js, recipe: Option<usize>) -> Result<(), Fail> {
        let Some(r) = recipe else {
            self.clear_recipe();
            return Ok(());
        };
        if self.recipe.get() == recipe {
            self.clear_caches();
            return Ok(());
        }
        self.clear_recipe();
        self.recipe.set(recipe);
        let info = recipe_info(s, r)?;
        for io in &info.inputs {
            self.inputs.borrow_mut().push(Rc::new(InputData {
                input: *io,
                info: input_info(s, *io)?,
                items: RefCell::default(),
                cache: Cache::new(&self.calculated_ratio),
                recipe_data: self.me.clone(),
            }));
        }
        for io in &info.outputs {
            self.outputs.borrow_mut().push(Rc::new(OutputData {
                info: output_info(s, *io)?,
                cache: Cache::new(&self.calculated_ratio),
            }));
        }
        Ok(())
    }

    /// CraftRecipeData.getDataForInputScript: also by the line that takes from the item
    pub fn data_for(&self, input: Io) -> Option<Rc<InputData>> {
        let inputs = self.inputs.borrow();
        inputs
            .iter()
            .find(|d| d.input == input || d.info.consume_from == Some(input))
            .cloned()
    }

    /// The item line whose consumeFromItemScript the given line is.
    pub fn parent_data(&self, _: &Js, input: Io) -> Result<Option<Rc<InputData>>, Fail> {
        let inputs = self.inputs.borrow();
        Ok(inputs
            .iter()
            .find(|d| d.info.consume_from == Some(input))
            .cloned())
    }

    // ---- items put in by hand ----

    /// InputScriptData.isInputItemsSatisfied
    pub fn input_items_satisfied(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
    ) -> Result<bool, Fail> {
        let items = d.items();
        if !d.is_item() || items.is_empty() {
            return Ok(false);
        }
        let chr = self.chr();
        self.consume_input_from_items(s, t, d, &items, None, true, None, true, chr.as_ref())
    }

    /// InputScriptData.isInputItemsSatisifiedToMaximum
    fn satisfied_to_maximum(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
    ) -> Result<bool, Fail> {
        if !self.input_items_satisfied(s, t, d)? {
            return Ok(false);
        }
        let used = self.used.borrow().len();
        let over = self.overfilled.borrow();
        let over = over.iter().find(|(i, _)| *i == d.input);
        let total = used + over.map_or(0, |(_, v)| v.len());
        let most = (d.info.amount() * self.target_ratio.get()).min(d.info.int_max_amount() as f32);
        Ok(total as i32 >= most as i32)
    }

    /// InputScriptData.addInputItem
    fn add_input_item(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        item: &Value,
    ) -> Result<bool, Fail> {
        if self.accepts(s, t, d, item)?
            && (!self.input_items_satisfied(s, t, d)? || !self.satisfied_to_maximum(s, t, d)?)
        {
            d.items.borrow_mut().push(item.clone());
            return Ok(true);
        }
        Ok(false)
    }

    /// InputScriptData.acceptsInputItem
    fn accepts(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        item: &Value,
    ) -> Result<bool, Fail> {
        if position(&d.items.borrow(), item).is_some() {
            return Ok(false);
        }
        let chr = self.chr();
        manager::consume_input_item(s, t, &d.info, item, true, None, chr.as_ref())
    }

    /// InputScriptData.verifyInputItems
    pub fn verify_input_items(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        player_items: &[Value],
    ) -> Result<(), Fail> {
        let chr = self.chr();
        for i in d.items().iter().rev() {
            let accepts = manager::consume_input_item(s, t, &d.info, i, true, None, chr.as_ref())?;
            if !(d.info.is_keep() && position(player_items, i).is_some() && accepts) {
                d.remove_item(i);
            }
        }
        Ok(())
    }

    /// CraftRecipeData.canOfferInputItem
    fn can_offer(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        item: &Value,
    ) -> Result<bool, Fail> {
        Ok(self.recipe.get().is_some() && d.is_item() && self.accepts(s, t, d, item)?)
    }

    /// CraftRecipeData.containsInputItem
    pub fn contains_input_item(&self, item: &Value) -> bool {
        let of = |d: &Rc<InputData>| d.is_item() && position(&d.items.borrow(), item).is_some();
        self.inputs.borrow().iter().any(of)
    }

    /// Whether the line only takes one type and holds an item of another.
    fn holds_other_type(&self, d: &InputData, item: &Value) -> Result<bool, Fail> {
        let first = d.items.borrow().first().cloned();
        Ok(match first {
            Some(f) if d.info.is_exclusive() => full_type(&f)? != full_type(item)?,
            _ => false,
        })
    }

    /// CraftRecipeData.offerInputItem
    pub fn offer_input_item(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        input: Io,
        item: &Value,
    ) -> Result<bool, Fail> {
        let Some(d) = self
            .data_for(input)
            .filter(|_| self.recipe.get() == Some(input.recipe))
        else {
            return Ok(false);
        };
        if self.can_offer(s, t, &d, item)? && !self.contains_input_item(item) {
            if self.holds_other_type(&d, item)? {
                return Ok(false);
            }
            if !self.input_items_satisfied(s, t, &d)? || !self.satisfied_to_maximum(s, t, &d)? {
                return self.add_input_item(s, t, &d, item);
            }
        }
        Ok(false)
    }

    /// CraftRecipeData.offerAndReplaceInputItem(InventoryItem)
    pub fn offer_and_replace(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        item: &Value,
    ) -> Result<bool, Fail> {
        for d in self.inputs() {
            if self.offer_and_replace_in(s, t, &d, item)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// CraftRecipeData.offerAndReplaceInputItem(InputScriptData, InventoryItem)
    pub fn offer_and_replace_in(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        item: &Value,
    ) -> Result<bool, Fail> {
        if !self.can_offer(s, t, d, item)? || self.contains_input_item(item) {
            return Ok(false);
        }
        if self.holds_other_type(d, item)? {
            d.items.borrow_mut().clear();
        }
        if self.input_items_satisfied(s, t, d)? && self.satisfied_to_maximum(s, t, d)? {
            d.items.borrow_mut().pop();
        }
        self.add_input_item(s, t, d, item)
    }

    /// CraftRecipeData.removeInputItem
    pub fn remove_input_item(&self, item: &Value) -> bool {
        self.inputs.borrow().iter().any(|d| d.remove_item(item))
    }

    /// CraftRecipeData.areAllInputItemsSatisfied
    pub fn all_input_items_satisfied(&self, s: &Js, t: &mut KahluaThread) -> Result<bool, Fail> {
        for d in self.inputs() {
            if !self.input_items_satisfied(s, t, &d)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// CraftRecipeData.populateInputs
    pub fn populate_inputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        items: &[Value],
        clear_existing: bool,
    ) -> Result<(), Fail> {
        for d in self.inputs() {
            if clear_existing {
                d.items.borrow_mut().clear();
            }
            if !self.input_items_satisfied(s, t, &d)? {
                for i in items {
                    self.offer_input_item(s, t, d.input, i)?;
                    if self.input_items_satisfied(s, t, &d)? {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// CraftRecipeData.clearManualInputs
    pub fn clear_manual_inputs(&self, only: Option<&Rc<InputData>>) {
        for d in self.inputs.borrow().iter() {
            if only.is_none_or(|o| Rc::ptr_eq(o, d)) {
                d.items.borrow_mut().clear();
            }
        }
    }

    /// CraftRecipeData.setManualInputsFor
    pub fn set_manual_inputs_for(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        input: Io,
        items: &[Value],
    ) -> Result<bool, Fail> {
        if self.recipe.get() != Some(input.recipe)
            || input_info(s, input)?.r#type() != ResourceType::Item
        {
            return Ok(false);
        }
        let d = self.data_for(input).ok_or_else(npe)?;
        d.items.borrow_mut().clear();
        for i in items {
            if manager::is_somewhere(i)? && !self.contains_input_item(i) {
                self.add_input_item(s, t, &d, i)?;
            }
        }
        self.input_items_satisfied(s, t, &d)
    }

    /// CraftRecipeData.getManualInputsFor
    pub fn manual_inputs_for(&self, s: &Js, input: Io) -> Result<Vec<Value>, Fail> {
        if self.recipe.get() != Some(input.recipe)
            || input_info(s, input)?.r#type() != ResourceType::Item
        {
            return Ok(Vec::new());
        }
        Ok(self.data_for(input).ok_or_else(npe)?.items())
    }

    // ---- what the lines used ----

    /// CraftRecipeData.getAllInputItems, or those of the lines `keep` accepts.
    pub fn applied(&self, keep: impl Fn(&InputInfo) -> bool) -> Vec<Value> {
        let inputs = self.inputs.borrow();
        let of = inputs.iter().filter(|d| d.is_item() && keep(&d.info));
        of.flat_map(|d| d.cache.applied()).collect()
    }

    /// getAllCreatedItems
    pub fn created(&self) -> Vec<Value> {
        let outputs = self.outputs.borrow();
        let of = outputs
            .iter()
            .filter(|o| o.info.r#type() == ResourceType::Item);
        of.flat_map(|o| o.cache.applied()).collect()
    }

    pub fn eat_percentage(&self) -> i32 {
        self.eat_percentage.get()
    }

    pub fn all_input_items(&self) -> Vec<Value> {
        self.applied(|_| true)
    }

    /// CraftRecipeData.getFirstInputItemWithTag
    pub fn first_with_tag(&self, s: &Js, tag: &str) -> Result<Option<Value>, Fail> {
        for d in self.inputs() {
            if let Some(i) = d.cache.first_applied().filter(|_| d.is_item()) {
                if ops::item_has_tag(s, &i, tag)? {
                    return Ok(Some(i));
                }
            }
        }
        Ok(None)
    }

    pub fn first_with_flag(&self, flag: InputFlag) -> Option<Value> {
        let inputs = self.inputs.borrow();
        inputs
            .iter()
            .filter(|d| d.is_item() && d.info.has_flag(flag))
            .find_map(|d| d.cache.first_applied())
    }

    pub fn variable_input_ratio(&self) -> f32 {
        variable_ratio(self.calculated_ratio.get())
    }
    pub fn set_target_ratio(&self, v: f32) {
        self.target_ratio.set(v);
    }
    fn is_variable(&self) -> bool {
        self.inputs.borrow().iter().any(|d| d.info.is_variable())
    }

    /// CraftRecipeData.getModel
    pub fn model_hand(&self, s: &Js, one: bool) -> Result<Option<String>, Fail> {
        let Some(r) = self.recipe.get() else {
            return Ok(None);
        };
        let flag = if one {
            in_flag!("Prop1")
        } else {
            in_flag!("Prop2")
        };
        for d in self.inputs() {
            if d.is_item() && d.info.has_flag(flag) {
                if let Some(i) = d.cache.most_recent() {
                    return manager::static_model(s, &i);
                }
            }
        }
        recipe_info(s, r)?.timed_action_prop(s, one)
    }

    // ---- consume ----

    /// CraftRecipeData.canConsumeInputs
    pub fn can_consume_inputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        items: Option<&[Value]>,
        force_test_all: bool,
        clear_all_viable: bool,
    ) -> Result<bool, Fail> {
        let chr = self.chr();
        self.consume_inputs(
            s,
            t,
            chr.as_ref(),
            true,
            items,
            force_test_all,
            clear_all_viable,
        )
    }

    /// CraftRecipeData.canPerform
    pub fn can_perform(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: &Player,
        items: Option<&[Value]>,
        force_test_all: bool,
        containers: Option<&[Value]>,
    ) -> Result<bool, Fail> {
        let Some(recipe) = self.recipe.get() else {
            return Ok(false);
        };
        Ok(
            manager::is_valid_recipe_for_character(s, recipe, character, containers)?
                && self.consume_inputs(
                    s,
                    t,
                    Some(character),
                    true,
                    items,
                    force_test_all,
                    false,
                )?
                && self.create_outputs(s, t, true, Some(character))?,
        )
    }

    /// CraftRecipeData.perform
    pub fn perform(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: &Player,
        items: Option<&[Value]>,
        containers: Option<&[Value]>,
    ) -> Result<bool, Fail> {
        let Some(recipe) = self.recipe.get() else {
            return Ok(false);
        };
        if !manager::is_valid_recipe_for_character(s, recipe, character, containers)?
            || !self.consume_inputs(s, t, Some(character), false, items, false, false)?
        {
            return Ok(false);
        }
        self.lua_call(s, t, "OnStart", &[object(character)])?;
        if !self.create_outputs(s, t, false, Some(character))? {
            return Ok(false);
        }
        manager::add_recipe_xp(s, t, recipe, character)?;
        manager::add_craft_history(character, recipe_info(s, recipe)?.name());
        Ok(true)
    }

    /// CraftRecipeData.luaCallOnStart, luaCallOnUpdate, luaCallOnCreate, luaCallOnFailed: `this` and the rest
    pub fn lua_call(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        call: &str,
        args: &[Object],
    ) -> Result<(), Fail> {
        let Some(r) = self.recipe.get() else {
            return Ok(());
        };
        if let Some(name) = recipe_info(s, r)?.lua_call(call) {
            if let Some(f) = crate::zombie::lua::container_items::function_object(s, name)? {
                let mut all = vec![ud(self.me.upgrade().ok_or_else(npe)?)];
                all.extend_from_slice(args);
                call_void(t, &f, &all)?;
            }
        }
        Ok(())
    }

    /// CraftRecipeData.consumeInputsInternal
    #[allow(clippy::too_many_arguments)]
    fn consume_inputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: Option<&Player>,
        test_only: bool,
        items: Option<&[Value]>,
        force_test_all: bool,
        clear_all_viable: bool,
    ) -> Result<bool, Fail> {
        if self.has_consumed.get() {
            return Ok(true);
        }
        if let (Some(r), Some(p)) = (self.recipe.get(), character) {
            if !recipe_info(s, r)?.has_tag("CanBeDoneInDark") && manager::too_dark_to_read(p) {
                return Ok(false);
            }
        }
        self.clear_caches();
        let success = self.consume_recipe_inputs(
            s,
            t,
            character,
            test_only,
            items,
            force_test_all,
            clear_all_viable,
        )?;
        if success {
            self.has_consumed.set(!test_only);
            self.has_tested.set(test_only);
        }
        Ok(success)
    }

    /// CraftRecipeData.consumeRecipeInputs
    #[allow(clippy::too_many_arguments)]
    fn consume_recipe_inputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: Option<&Player>,
        test_only: bool,
        items: Option<&[Value]>,
        force_test_all: bool,
        clear_all_viable: bool,
    ) -> Result<bool, Fail> {
        if self.recipe.get().is_none() {
            return Ok(false);
        }
        self.used.borrow_mut().clear();
        if clear_all_viable {
            self.viable.borrow_mut().clear();
        }
        self.calculated_ratio.set(if self.is_variable() {
            self.target_ratio.get()
        } else {
            1.0
        });
        let given = match items {
            Some(items) => Some(script_indexes(s, items)?),
            None => None,
        };
        let mut failed = false;
        for d in self.inputs() {
            // craftMode is Handcraft
            if d.info.has_flag(in_flag!("AutomationOnly")) || d.info.apply_on_tick() {
                continue;
            }
            let mut consumed = false;
            let own_items;
            let (list, scripts) = match items {
                Some(items) => (items, given.as_deref()),
                None => {
                    own_items = d.items();
                    (own_items.as_slice(), None)
                }
            };
            if !list.is_empty() && d.is_item() {
                consumed = self.consume_input_from_items(
                    s,
                    t,
                    &d,
                    list,
                    scripts,
                    test_only,
                    Some(&d.cache),
                    false,
                    character,
                )?;
            }
            d.cache.can_consume.set(consumed);
            if !consumed {
                failed = true;
                if !force_test_all {
                    break;
                }
            }
        }
        if failed {
            return Ok(false);
        }
        if !test_only {
            for d in self.inputs() {
                let over = self.overfilled.borrow();
                if let Some((_, items)) = over.iter().find(|(i, _)| *i == d.input) {
                    let most = self.calculated_ratio.get() * d.info.amount();
                    let to_add = f64::from(most).ceil() as i32 - d.info.int_amount();
                    for i in items.iter().take(to_add.max(0) as usize) {
                        self.add_consumed(i);
                    }
                }
            }
        }
        Ok(true)
    }

    fn add_consumed(&self, item: &Value) {
        let mut all = self.consumed_used.borrow_mut();
        if position(&all, item).is_none() {
            all.push(item.clone());
        }
    }

    /// CraftRecipeData.consumeInputFromItems. `scripts`: the item scripts of `items`, when already known. The original
    /// walks every possible item of the line; one none of the items is of changes nothing, so only the others are
    /// walked here, in the same order.
    #[allow(clippy::too_many_arguments)]
    fn consume_input_from_items(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        items: &[Value],
        scripts: Option<&[usize]>,
        test_only: bool,
        cache: Option<&Cache>,
        clear_used: bool,
        character: Option<&Player>,
    ) -> Result<bool, Fail> {
        let input = &d.info;
        if items.is_empty() {
            return Ok(false);
        }
        let from = match input.consume_from {
            Some(io) => Some(input_info(s, io)?),
            None => None,
        };
        let (target, most) = match &from {
            Some(f) => (f.amount(), f.max_amount()),
            None => (input.int_amount() as f32, input.int_max_amount() as f32),
        };
        if target <= 0.0 {
            return Ok(false);
        }
        if clear_used {
            self.used.borrow_mut().clear();
        }
        let known;
        let scripts = match scripts {
            Some(v) => v,
            None => {
                known = script_indexes(s, items)?;
                &known
            }
        };
        let mut possible: Vec<(usize, usize)> = Vec::new();
        for i in scripts {
            if let Some(rank) = input.rank(*i) {
                if !possible.iter().any(|(r, _)| *r == rank) {
                    possible.push((rank, *i));
                }
            }
        }
        possible.sort_unstable();
        let from_fluid = from
            .as_ref()
            .is_some_and(|f| f.r#type() == ResourceType::Fluid);
        let amount_of = |u: &Value| fluid_amount(u)?.ok_or_else(npe);
        let mut used: HashSet<*const ()> = HashSet::new();
        let (mut viable, mut consumed, mut over) = (Vec::new(), Vec::new(), Vec::new());
        let (mut required, mut allowed) = (target, most);
        for (_, script) in possible {
            for (item, of) in items.iter().zip(scripts) {
                let id = address(item);
                if *of != script || used.contains(&id) || self.used.borrow().contains(&id) {
                    continue;
                }
                let before = if !test_only && from_fluid {
                    amount_of(item)?
                } else {
                    0.0
                };
                if !manager::consume_input_item(s, t, input, item, test_only, cache, character)? {
                    continue;
                }
                used.insert(id);
                viable.push(item.clone());
                if !test_only {
                    if required > FLOAT_EPSILON {
                        consumed.push(item.clone());
                    } else {
                        over.push(item.clone());
                    }
                }
                let mut n = if input.is_item_count() {
                    1.0
                } else {
                    uses(item)? as f32
                };
                let queued = if test_only {
                    manager::item_get_queued_amount(s, character, item, cache)?
                } else {
                    0.0
                };
                if queued != f32::MAX {
                    n = (n - queued).max(0.0);
                    let mut scaled = n / input.relative_scale(&full_type(item)?);
                    if from_fluid {
                        n = if test_only {
                            (amount_of(item)? - queued).max(0.0)
                        } else {
                            before - amount_of(item)?
                        };
                        scaled = n;
                    }
                    n = scaled.min(n);
                    required -= n;
                    allowed -= n;
                    if allowed <= FLOAT_EPSILON {
                        break;
                    }
                }
            }
            if required <= FLOAT_EPSILON {
                self.used.borrow_mut().extend(used);
                consumed.iter().for_each(|i| self.add_consumed(i));
                let mut all = self.viable.borrow_mut();
                for i in viable {
                    if position(&all, &i).is_none() {
                        all.push(i);
                    }
                }
                if input.is_variable() {
                    let filled = (target - required).min(most) / target;
                    let ratio = self.calculated_ratio.get().min(filled);
                    self.calculated_ratio.set(ratio);
                    let mut list = self.overfilled.borrow_mut();
                    list.retain(|(i, _)| *i != d.input);
                    list.push((d.input, over));
                }
                return Ok(true);
            }
            if input.is_exclusive() {
                (required, allowed) = (target, most);
                used.clear();
                viable.clear();
                consumed.clear();
                over.clear();
            }
        }
        Ok(false)
    }

    // ---- create ----

    /// CraftRecipeData.createOutputsInternal
    fn create_outputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        character: Option<&Player>,
    ) -> Result<bool, Fail> {
        if !self.has_consumed.get() && !(test_only && self.has_tested.get()) {
            return Ok(false);
        }
        let success = self.create_recipe_outputs(s, t, test_only, character)?;
        if test_only {
            self.has_tested.set(false);
        } else {
            self.has_consumed.set(false);
            if success {
                // destroyAllSurvivingDestroyInputs
                for i in self.applied(InputInfo::is_destroy) {
                    ops::user_remove_item(s, t, &i)?;
                }
            }
        }
        Ok(success)
    }

    /// CraftRecipeData.createRecipeOutputs without resources
    fn create_recipe_outputs(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        character: Option<&Player>,
    ) -> Result<bool, Fail> {
        // craftMode is Handcraft
        let skip = |o: &OutputInfo| o.has_flag(out_flag!("AutomationOnly"));
        self.create_recipe_outputs_of(s, t, test_only, character, skip)
    }

    fn create_recipe_outputs_of(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        character: Option<&Player>,
        skip: impl Fn(&OutputInfo) -> bool,
    ) -> Result<bool, Fail> {
        if self.recipe.get().is_none() {
            return Ok(false);
        }
        self.to_output.borrow_mut().0.clear();
        let outputs = self.outputs.borrow().clone();
        for d in &outputs {
            if skip(&d.info) || d.info.apply_on_tick() {
                continue;
            }
            if d.info.r#type() != ResourceType::Item
                || !self.create_output_items(s, t, d, test_only, character)?
            {
                return Ok(false);
            }
        }
        // collectKeepItems
        for d in self.inputs() {
            if d.is_item() && d.cache.move_to_outputs.get() {
                for i in d.cache.applied() {
                    let script = script_index(s, &i)?;
                    self.to_output.borrow_mut().add(Some(i), script, true);
                }
            }
        }
        // the hand-craft data allows items out
        if let Some(p) = character {
            if first_with!(self, "ResearchInput").is_some() {
                let flag = in_flag!("ResearchInput");
                for i in self.applied(|d| d.has_flag(flag)) {
                    manager::research_recipes(s, &i, p)?;
                }
            }
        }
        Ok(true)
    }

    /// CraftRecipeData.createOutputItems
    fn create_output_items(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &OutputData,
        test_only: bool,
        character: Option<&Player>,
    ) -> Result<bool, Fail> {
        let output = &d.info;
        if output.int_amount() <= 0 {
            return Ok(false);
        }
        let Some(item) = self.output_item(s, output, false)? else {
            return Ok(false);
        };
        let mut count = output.int_amount();
        if output.is_variable() {
            let ratio = if test_only {
                self.calculated_ratio.get()
            } else {
                self.target_ratio.get()
            };
            let made = f64::from(output.amount() * ratio).ceil() as i32;
            count = made.min(output.int_max_amount());
        }
        if test_only {
            for _ in 0..count {
                self.to_output.borrow_mut().add(None, item, false);
            }
            return Ok(true);
        }
        let recipe = recipe_info(s, self.recipe.get().ok_or_else(npe)?)?;
        if recipe.has_tag("RemoveResultItems") {
            return Ok(true);
        }
        for _ in 0..count {
            if !manager::create_output_item(s, t, output, item, &d.cache, character)? {
                return Ok(true);
            }
            if let Some(made) = d.cache.most_recent() {
                let made_script = script_index(s, &made)?;
                (self.to_output.borrow_mut()).add(Some(made.clone()), made_script, false);
                self.inherit(s, t, output, &made, character)?;
            }
        }
        Ok(true)
    }

    /// OutputScript.getItem: OutputMapper.getOutputItem over the items the lines used
    pub fn output_item(
        &self,
        s: &Js,
        output: &OutputInfo,
        manual: bool,
    ) -> Result<Option<usize>, Fail> {
        let mut found = Vec::new();
        for io in output.mapper_inputs() {
            let d = self.data_for(io);
            let item = d.and_then(|d| {
                if manual {
                    d.items.borrow().first().cloned()
                } else {
                    d.cache.most_recent()
                }
            });
            found.push(match item {
                Some(i) => Some(script_index(s, &i)?),
                None => None,
            });
        }
        Ok(output.mapped_item(&found, manual))
    }

    /// What a made item takes from the items it was made of (the end of CraftRecipeData.createOutputItems).
    fn inherit(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        output: &OutputInfo,
        item: &Value,
        character: Option<&Player>,
    ) -> Result<(), Fail> {
        let is_radio = |u: &Value| read_item(u, |i| Ok(matches!(i.kind, ItemKind::Radio(..))));
        if let Some(from) = first_with!(self, "InheritColor") {
            let [r, g, b] = crate::zombie::lua::item_state::item_colour(s, &from)?;
            ops::write(item, |i| {
                (i.color_red, i.color_green, i.color_blue) = (r, g, b);
                i.col = [r, g, b, 1.0];
                i.custom_color = true;
            })?;
        }
        if let Some(from) = first_with!(self, "InheritModelVariation") {
            let (model, texture) = read_item(&from, |i| {
                Ok((i.model_index, i.visual.as_ref().map(|v| v.texture_choice)))
            })?;
            ops::write(item, |i| {
                i.model_index = model;
                if let (Some(v), Some(choice)) = (&mut i.visual, texture) {
                    v.texture_choice = choice;
                }
            })?;
        }
        if let Some(from) = first_with!(self, "InheritCondition") {
            if !ops::item_has_tag(s, item, "base:dontinheritcondition")?
                && !output.has_flag(out_flag!("DontInheritCondition"))
            {
                ops::set_condition_from(s, t, item, &from)?;
                let repaired = read_item(&from, |i| Ok(i.have_been_repaired))?;
                ops::write(item, |i| i.have_been_repaired = repaired)?;
            }
        }
        if let Some(from) = first_with!(self, "IsHeadPart") {
            if ops::has_head_condition(item)? {
                ops::set_head_condition_from_condition(s, t, item, &from)?;
                ops::set_sharpness_from(item, &from)?;
                let repaired = read_item(&from, |i| Ok(i.have_been_repaired))?;
                ops::set_times_head_repaired(item, repaired)?;
            }
        }
        if let Some(from) = first_with!(self, "InheritHeadCondition") {
            if ops::has_head_condition(item)? {
                ops::set_head_condition(s, t, item, ops::head_condition(&from)?)?;
            } else {
                ops::set_condition_from_head_condition(s, t, item, &from)?;
            }
            ops::set_sharpness_from(item, &from)?;
            let repaired = ops::times_head_repaired(&from)?;
            ops::write(item, |i| i.have_been_repaired = repaired)?;
        }
        if let (Some(from), Some(p)) = (first_with!(self, "InheritEquipped"), character) {
            for primary in [true, false] {
                if hand(p, primary)?.is_some_and(|h| same(&h, &from)) {
                    set_hand(s, t, p, primary, Some(item))?;
                }
            }
        }
        if let Some(from) = first_with!(self, "InheritSharpness") {
            ops::set_sharpness_from(item, &from)?;
        }
        if let Some(from) = first_with!(self, "InheritUses") {
            if is_radio(item)? {
                return Err(not_ported("the battery a made radio takes over"));
            }
            manager::set_current_uses_from(s, item, &from)?;
        }
        if let Some(from) = first_with!(self, "InheritUsesAndEmpty") {
            manager::set_current_uses_from(s, item, &from)?;
            if is_radio(&from)? {
                return Err(not_ported("the battery taken out of a radio"));
            }
            crate::zombie::lua::item_uses::set_used_delta(s, &from, 0.0)?;
        }
        if let Some(from) = first_with!(self, "InheritFavorite") {
            let favorite = read_item(&from, |i| Ok(i.favorite))?;
            ops::write(item, |i| i.favorite = favorite)?;
        }
        if let Some(from) = first_with!(self, "InheritAmmunition") {
            ops::inherit_ammunition(s, item, &from)?;
        }
        if let Some(from) = first_with!(self, "CopyClothing") {
            ops::copy_clothing(s, t, item, &from)?;
        }
        if let Some(from) = first_with!(self, "InheritWeight") {
            manager::set_half_weight(s, item, &from)?;
        }
        if let Some(from) = first_with!(self, "InheritFreezingTime") {
            if is_food(item)? && is_food(&from)? {
                ops::copy_frozen_from(s, item, &from)?;
            }
        }
        if let Some(from) = first_with!(self, "InheritName") {
            let name = crate::zombie::lua::exposed_inventory_item::item_name;
            let name = read_item(&from, |i| name(s, i))?;
            manager::set_custom_name(item, name)?;
        }
        if let Some(from) = first_with!(self, "InheritFood") {
            if is_food(item)? && is_food(&from)? {
                ops::copy_food_from_split(s, item, &from, output.int_amount())?;
            }
        }
        if let Some(from) = first_with!(self, "InheritCooked") {
            if is_food(item)? && is_food(&from)? {
                ops::copy_cooked_burnt_from(s, item, &from)?;
            }
        }
        if first_with!(self, "InheritFoodAge").is_some() && is_food(item)? {
            let flag = in_flag!("InheritFoodAge");
            let (mut oldest, mut old) = (0.0, None);
            for food in self.applied(|d| d.has_flag(flag)) {
                let age = read_item(&food, |i| {
                    Ok(match &i.kind {
                        ItemKind::Food(f) => f.age,
                        _ => 0.0,
                    })
                })?;
                if age > oldest {
                    oldest = age;
                    ops::copy_age_from(item, &food)?;
                    old = Some(food);
                }
                if let Some(old) = &old {
                    ops::copy_age_from(item, old)?;
                }
            }
        }
        Ok(())
    }

    // ---- after ----

    /// CraftRecipeData.processDestroyAndUsedItems
    fn process_destroy_and_used_items(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        character: Option<&Player>,
    ) -> Result<(), Fail> {
        let inputs = self.inputs();
        let mut required: Vec<f32> = inputs
            .iter()
            .map(|d| {
                let n = d.info.int_amount() as f32;
                if d.info.is_variable() {
                    n * self.calculated_ratio.get()
                } else {
                    n
                }
            })
            .collect();
        let used = self.consumed_used.borrow().clone();
        for item in &used {
            for (j, d) in inputs.iter().enumerate() {
                if position(&d.cache.applied(), item).is_none() {
                    continue;
                }
                let input = &d.info;
                if !input.is_item_count()
                    && (input.consume_from.is_some() || fluid_amount(item)?.is_some())
                {
                    continue;
                }
                self.process_keep_input_item(s, t, d, character, item)?;
                if required[j] <= FLOAT_EPSILON {
                    continue;
                }
                let tally = f64::from(required[j]).ceil() as f32;
                let mut destroy = input.is_destroy();
                if input.has_flag(in_flag!("DontReplace")) && replaces(s, item)? {
                    destroy = true;
                }
                let scale = input.relative_scale(&full_type(item)?);
                if input.is_item_count() {
                    let n = uses(item)?;
                    ops::user_use_item(s, t, item, true, false, n, input.is_keep(), destroy)?;
                    required[j] -= 1.0f32 / scale;
                } else {
                    let n = ((tally * scale) as i32).min(tally as i32);
                    let n =
                        ops::user_use_item(s, t, item, true, false, n, input.is_keep(), destroy)?;
                    required[j] -= n as f32 / scale;
                }
            }
        }
        Ok(())
    }

    /// CraftRecipeData.processKeepInputItem
    fn process_keep_input_item(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        character: Option<&Player>,
        item: &Value,
    ) -> Result<(), Fail> {
        let input = &d.info;
        if !input.is_keep() {
            return Ok(());
        }
        let recipe = recipe_info(s, d.input.recipe)?;
        let skill = || {
            Ok::<_, Fail>(match character {
                Some(p) => {
                    recipe.highest_relevant_skill_level(p, true)
                        + ops::maintenance_mod_of(s, item, p)?
                }
                None => 0,
            })
        };
        let wear = [
            (in_flag!("MayDegradeHeavy"), 1.0f32),
            (in_flag!("MayDegrade"), 2.0),
            (in_flag!("MayDegradeLight"), 3.0),
            (in_flag!("MayDegradeVeryLight"), 6.0),
        ];
        if let Some((_, multiplier)) = wear.iter().find(|(f, _)| input.has_flag(*f)) {
            ops::damage_check(s, t, item, skill()?, *multiplier, false, true)?;
        }
        if input.has_flag(in_flag!("SharpnessCheck")) {
            let skill = skill()?;
            if ops::has_sharpness(item)? {
                ops::sharpness_check(s, t, item, skill, 1.0, false, true)?;
            } else {
                ops::damage_check(s, t, item, skill, 6.0, false, true)?;
            }
        }
        if input.has_flag(in_flag!("Unseal")) {
            crate::zombie::lua::fluid_container::unseal(s, item)?;
        }
        if ops::item_has_tag(s, item, "base:breakonsmithing")? && is_smithing(&recipe) {
            ops::set_condition(s, t, item, 0, true)?;
        }
        Ok(())
    }

    /// CraftRecipeData.getPossibleCraftCount: the count and the items it would use
    pub fn possible_craft_count(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        items: &[Value],
        limit_to_applied: bool,
    ) -> Result<(i32, Vec<Value>), Fail> {
        let mut consumed = Vec::new();
        let mut count = 100;
        let scripts = script_indexes(s, items)?;
        for d in self.inputs() {
            let n =
                self.input_craft_count(s, t, &d, items, &scripts, &mut consumed, limit_to_applied)?;
            count = count.min(n);
            if count == 0 {
                break;
            }
        }
        Ok((count, consumed))
    }

    /// CraftRecipeData.getInputCraftCount
    #[allow(clippy::too_many_arguments)]
    fn input_craft_count(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        items: &[Value],
        scripts: &[usize],
        consumed: &mut Vec<Value>,
        limit_to_applied: bool,
    ) -> Result<i32, Fail> {
        let input = &d.info;
        let fluid = |io: Option<Io>| match io {
            Some(io) => Ok::<_, Fail>(
                Some(input_info(s, io)?).filter(|f| f.r#type() == ResourceType::Fluid),
            ),
            None => Ok(None),
        };
        let from_fluid = fluid(input.consume_from)?;
        let to_fluid = match input.create_to {
            Some(io) => Some(output_info(s, io)?).filter(|o| o.r#type() == ResourceType::Fluid),
            None => None,
        };
        let mut applied = Vec::new();
        for i in d.cache.applied() {
            applied.push(script_index(s, &i)?);
        }
        let chr = self.chr();
        let mut filled = 0.0f64;
        let mut slots = 0;
        for (item, script) in items.iter().zip(scripts) {
            if limit_to_applied && !applied.contains(script) {
                continue;
            }
            if !manager::can_use_item_info(s, t, input, item, chr.as_ref())? {
                continue;
            }
            let scale = f64::from(input.relative_scale(&full_type(item)?));
            let n = if input.is_item_count() {
                1
            } else {
                uses(item)?
            };
            let mut scaled = f64::from(n) / scale;
            if !input.is_item_count() {
                if from_fluid.is_some() {
                    scaled = f64::from(fluid_amount(item)?.ok_or_else(npe)?);
                }
                if let Some(o) = &to_fluid {
                    let free = crate::zombie::lua::fluid_container::free_capacity(s, item)?;
                    let of = f64::from(free / o.amount());
                    slots += if o.has_flag(out_flag!("RespectCapacity")) {
                        of.floor() as i32
                    } else {
                        of.ceil() as i32
                    };
                }
            }
            filled += scaled;
            consumed.push(item.clone());
        }
        filled += f64::from(FLOAT_EPSILON);
        if input.is_keep() && input.consume_from.is_none() && input.create_to.is_none() {
            return Ok(if filled < f64::from(input.int_amount()) {
                0
            } else {
                100
            });
        }
        let mut each = input.amount();
        if let (Some(f), false) = (&from_fluid, input.is_item_count()) {
            each = f.amount();
        }
        if input.create_to.is_some() && !input.is_item_count() {
            return Ok(slots);
        }
        Ok((filled / f64::from(each)).floor() as i32)
    }
}

/// The item has something it turns into when used up (getReplaceOnUse or getReplaceOnDeplete).
pub(super) fn replaces(s: &Js, item: &Value) -> Result<bool, Fail> {
    ops::script(s, item, |_, i| {
        ["replaceOnUse", "replaceOnDeplete"]
            .iter()
            .any(|f| script_str(i, f).is_some())
    })
}

fn is_food(u: &Value) -> Result<bool, Fail> {
    read_item(u, |i| Ok(i.item_type == ItemType::Food))
}

fn script_indexes(s: &Js, items: &[Value]) -> Result<Vec<usize>, Fail> {
    items.iter().map(|i| script_index(s, i)).collect()
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    match class {
        DATA => data_method(name),
        INPUT_DATA => input_data_method(name),
        _ => None,
    }
}

fn input_data_method(name: &str) -> Option<Imp> {
    macro_rules! with {
        (|$s:ident, $t:ident, $cf:ident, $d:ident| $body:expr) => {
            |$s, $t, $cf, n| {
                want_args(n, true, 0)?;
                let $d = own::<InputData>(&$cf.get(0))?;
                $body
            }
        };
    }
    fn first(v: Option<&Value>) -> Object {
        v.cloned().map_or(Object::Nil, Object::Userdata)
    }
    Some(match name {
        "getInputScript" => with!(|s, _t, cf, d| ret(cf, io_object(s, Some(d.input))?)),
        "getRecipeData" => {
            with!(|_s, _t, cf, d| ret(cf, d.recipe_data.upgrade().map_or(Object::Nil, ud)))
        }
        "getMostRecentItem" => {
            with!(|_s, _t, cf, d| ret(cf, first(d.cache.most_recent().as_ref())))
        }
        "getFirstAppliedItem" => {
            with!(|_s, _t, cf, d| ret(cf, first(d.cache.first_applied().as_ref())))
        }
        "getAppliedItemsCount" => {
            with!(|_s, _t, cf, d| ret_int(cf, d.cache.applied().len() as i32))
        }
        "getAppliedItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let applied = own::<InputData>(&cf.get(0))?.cache.applied();
            ret(cf, first(applied.get(i as usize)))
        },
        "isMoveToOutputs" => {
            with!(|_s, _t, cf, d| ret_bool(cf, d.cache.move_to_outputs.get()))
        }
        "isCachedCanConsume" => {
            with!(|_s, _t, cf, d| ret_bool(cf, d.cache.can_consume.get()))
        }
        "getFirstInputItem" => {
            with!(|_s, _t, cf, d| {
                let v = first(d.items.borrow().first());
                ret(cf, v)
            })
        }
        "getLastInputItem" => {
            with!(|_s, _t, cf, d| {
                let v = first(d.items.borrow().last());
                ret(cf, v)
            })
        }
        "getInputItemUses" => with!(|s, _t, cf, d| ret_int(cf, d.item_uses(s)?)),
        "getInputItemFluidUses" => with!(|s, _t, cf, d| ret_float(cf, d.fluid_uses(s)?)),
        "isInputItemsSatisfied" => with!(|s, t, cf, d| {
            let data = d.recipe_data.upgrade().ok_or_else(npe)?;
            ret_bool(cf, data.input_items_satisfied(s, t, &d)?)
        }),
        "isInputItemsSatisifiedToMaximum" => with!(|s, t, cf, d| {
            let data = d.recipe_data.upgrade().ok_or_else(npe)?;
            ret_bool(cf, data.satisfied_to_maximum(s, t, &d)?)
        }),
        _ => return None,
    })
}

fn data_method(name: &str) -> Option<Imp> {
    macro_rules! with {
        (|$s:ident, $t:ident, $cf:ident, $d:ident| $body:expr) => {
            |$s, $t, $cf, n| {
                want_args(n, true, 0)?;
                let $d = own::<RecipeData>(&$cf.get(0))?;
                $body
            }
        };
    }
    macro_rules! items_of {
        ($keep:expr) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let d = own::<RecipeData>(&cf.get(0))?;
                ret(cf, as_list(objects(&d.applied($keep))))
            }
        };
    }
    fn item(v: Option<Value>) -> Object {
        v.map_or(Object::Nil, Object::Userdata)
    }
    /// InputFlag.valueOf, only reached when the recipe takes an item
    fn flag_arg(
        cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
        d: &RecipeData,
    ) -> Result<Option<InputFlag>, Fail> {
        if !d.inputs.borrow().iter().any(|d| d.is_item()) {
            return Ok(None);
        }
        super::script_objects::input_flag_arg(cf, 1).map(Some)
    }
    Some(match name {
        "getRecipe" => with!(|s, _t, cf, d| ret(cf, recipe_object(s, d.recipe()))),
        "setRecipe" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?;
            own::<RecipeData>(&cf.get(0))?.set_recipe(s, r)?;
            Ok(0)
        },
        "getCharacter" => {
            with!(|_s, _t, cf, d| ret(cf, d.chr().map_or(Object::Nil, |p| object(&p))))
        }
        "setCharacter" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = manager::player_of(&cf.get(1))?;
            *own::<RecipeData>(&cf.get(0))?.character.borrow_mut() = p;
            Ok(0)
        },
        // reset: the modes it also puts back are those of a workbench
        "reset" => with!(|_s, _t, _cf, d| {
            d.clear_recipe();
            Ok(0)
        }),
        "getModData" => with!(|_s, _t, cf, d| {
            let mut table = d.mod_data.borrow_mut();
            let table = table.get_or_insert_with(KahluaTableImpl::new_ref);
            ret(cf, Object::Table(table.clone()))
        }),
        "getEatPercentage" => with!(|_s, _t, cf, d| ret_int(cf, d.eat_percentage.get())),
        "setEatPercentage" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?.clamp(0, 100);
            own::<RecipeData>(&cf.get(0))?.eat_percentage.set(v);
            Ok(0)
        },
        "getVariableInputRatio" => {
            with!(|_s, _t, cf, d| ret_float(cf, d.variable_input_ratio()))
        }
        "setTargetVariableInputRatio" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            own::<RecipeData>(&cf.get(0))?.set_target_ratio(v);
            Ok(0)
        },
        "clearTargetVariableInputRatio" => with!(|_s, _t, _cf, d| {
            d.set_target_ratio(f32::MAX);
            Ok(0)
        }),
        "isVariableAmount" => with!(|_s, _t, cf, d| ret_bool(cf, d.is_variable())),
        "getModelHandOne" => {
            with!(|s, _t, cf, d| ret_str(cf, d.model_hand(s, true)?.as_deref()))
        }
        "getModelHandTwo" => {
            with!(|s, _t, cf, d| ret_str(cf, d.model_hand(s, false)?.as_deref()))
        }
        "areAllInputItemsSatisfied" => {
            with!(|s, t, cf, d| ret_bool(cf, d.all_input_items_satisfied(s, t)?))
        }
        "getAllInputItems" => items_of!(|_| true),
        "getAllConsumedItems" => |_, _, cf, n| {
            // (), (ArrayList), (ArrayList, boolean includeKeep)
            let d = own::<RecipeData>(&cf.get(0))?;
            let keep = n == 3 && bool_arg(cf, 2)?;
            let items = objects(&d.applied(|i| keep || !i.is_keep()));
            if n == 1 {
                return ret(cf, as_list(items));
            }
            list_arg(&cf.get(1))?.0.borrow_mut().extend(items);
            ret(cf, cf.get(1))
        },
        // CraftRecipeData.getAllRecordedConsumedItems: InputScript.isRecordInput
        "getAllRecordedConsumedItems" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let entity = match d.recipe() {
                Some(r) => recipe_info(s, r)?.has_tag("EntityRecipe"),
                None => false,
            };
            let items = d.applied(|i| !i.is_keep() && i.is_record_input(entity));
            ret(cf, as_list(objects(&items)))
        },
        "getAllKeepInputItems" => items_of!(InputInfo::is_keep),
        "getAllDestroyInputItems" => items_of!(InputInfo::is_destroy),
        "getAllNotKeepInputItems" => items_of!(|i| !i.is_keep()),
        "getAllPutBackInputItems" => {
            items_of!(|i| !i.has_flag(in_flag!("DontPutBack")))
        }
        "getAllInputItemsWithFlag" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let items = match flag_arg(cf, &d)? {
                Some(f) => d.applied(|i| i.has_flag(f)),
                None => Vec::new(),
            };
            ret(cf, as_list(objects(&items)))
        },
        "getFirstInputItemWithFlag" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let found = flag_arg(cf, &d)?.and_then(|f| d.first_with_flag(f));
            ret(cf, item(found))
        },
        "getFirstInputItemWithTag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let tag = manager::item_tag_arg(&cf.get(1))?;
            let found = own::<RecipeData>(&cf.get(0))?.first_with_tag(s, &tag)?;
            ret(cf, item(found))
        },
        "getInputItems" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let inputs = own::<RecipeData>(&cf.get(0))?.inputs();
            let d = inputs.get(i as usize).ok_or_else(npe)?;
            ret(cf, as_list(objects(&d.items())))
        },
        "getFirstCreatedItem" => with!(|_s, _t, cf, d| {
            let outputs = d.outputs.borrow();
            let mut of = outputs
                .iter()
                .filter(|o| o.info.r#type() == ResourceType::Item);
            ret(cf, item(of.find_map(|o| o.cache.first_applied())))
        }),
        "getAllCreatedItems" => {
            with!(|_s, _t, cf, d| ret(cf, as_list(objects(&d.created()))))
        }
        "getDataForInputScript" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let found = input_arg(cf, 1)?.and_then(|i| d.data_for(i));
            ret(cf, found.map_or(Object::Nil, ud))
        },
        "getFirstManualInputFor" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let found = match input_arg(cf, 1)?.filter(|i| Some(i.recipe) == d.recipe()) {
                Some(i) => {
                    let of = d.data_for(i).ok_or_else(npe)?;
                    let first = of.items.borrow().first().cloned();
                    first
                }
                None => None,
            };
            ret(cf, item(found))
        },
        "getManualInputsFor" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let list = list_arg(&cf.get(2))?;
            if let Some(i) = input_arg(cf, 1)? {
                let items = d.manual_inputs_for(s, i)?;
                list.0.borrow_mut().extend(objects(&items));
            }
            ret(cf, cf.get(2))
        },
        "setManualInputsFor" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let d = own::<RecipeData>(&cf.get(0))?;
            let items = values(&*list_arg(&cf.get(2))?);
            let v = match input_arg(cf, 1)? {
                Some(i) => d.set_manual_inputs_for(s, t, i, &items)?,
                None => false,
            };
            ret_bool(cf, v)
        },
        "clearManualInputs" => |_, _, cf, n| {
            let d = own::<RecipeData>(&cf.get(0))?;
            let only = if n == 2 {
                Some(own::<InputData>(&cf.get(1))?)
            } else {
                want_args(n, true, 0)?;
                None
            };
            d.clear_manual_inputs(only.as_ref());
            Ok(0)
        },
        "containsInputItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = item_arg(cf, 1)?;
            ret_bool(cf, own::<RecipeData>(&cf.get(0))?.contains_input_item(&i))
        },
        // offerInputItem(InputScript, InventoryItem[, verbose])
        "offerInputItem" => |s, t, cf, n| {
            if n != 4 {
                want_args(n, true, 2)?;
            }
            let input = input_arg(cf, 1)?.ok_or_else(npe)?;
            let i = item_arg(cf, 2)?;
            let v = own::<RecipeData>(&cf.get(0))?.offer_input_item(s, t, input, &i)?;
            ret_bool(cf, v)
        },
        "offerAndReplaceInputItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let i = item_arg(cf, 1)?;
            let v = own::<RecipeData>(&cf.get(0))?.offer_and_replace(s, t, &i)?;
            ret_bool(cf, v)
        },
        "removeInputItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = item_arg(cf, 1)?;
            ret_bool(cf, own::<RecipeData>(&cf.get(0))?.remove_input_item(&i))
        },
        // perform(IsoGameCharacter, List<Resource>, List<InventoryItem>, ArrayList<ItemContainer>)
        "perform" => |s, t, cf, n| {
            want_args(n, true, 4)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            let list = |i: i32| match cf.get(i) {
                Object::Nil => Ok(None),
                o => Ok::<_, Fail>(Some(values(&*list_arg(&o)?))),
            };
            let (items, containers) = (list(3)?, list(4)?);
            let d = own::<RecipeData>(&cf.get(0))?;
            let v = d.perform(s, t, &p, items.as_deref(), containers.as_deref())?;
            ret_bool(cf, v)
        },
        "processDestroyAndUsedItems" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = manager::player_of(&cf.get(1))?;
            let d = own::<RecipeData>(&cf.get(0))?;
            d.process_destroy_and_used_items(s, t, p.as_ref())?;
            Ok(0)
        },
        // luaCallOnCreate([IsoGameCharacter]), luaCallOnStart: an absent character is null
        "luaCallOnCreate" => |s, t, cf, n| {
            let chr = if n == 2 { cf.get(1) } else { Object::Nil };
            own::<RecipeData>(&cf.get(0))?.lua_call(s, t, "OnCreate", &[chr])?;
            Ok(0)
        },
        "luaCallOnStart" => |s, t, cf, n| {
            let chr = if n == 2 { cf.get(1) } else { Object::Nil };
            own::<RecipeData>(&cf.get(0))?.lua_call(s, t, "OnStart", &[chr])?;
            Ok(0)
        },
        "luaCallOnUpdate" => with!(|s, t, _cf, d| {
            d.lua_call(s, t, "OnUpdate", &[])?;
            Ok(0)
        }),
        "luaCallOnFailed" => with!(|s, t, _cf, d| {
            d.lua_call(s, t, "OnFailed", &[])?;
            Ok(0)
        }),
        _ => return None,
    })
}
