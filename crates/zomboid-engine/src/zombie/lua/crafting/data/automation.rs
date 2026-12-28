//! The `Automation` side of zombie.entity.components.crafting.recipe.CraftRecipeData: a workbench that works on its own
//! takes the items from its slots (`Resource`) and puts what it made in others, with nobody crafting.
//!
//! NOT PORTED: the lines applied on each tick and the fluid and energy slots (no recipe of a drying rack has any).
use std::collections::HashSet;
use std::rc::Rc;

use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::zombie::entity::components::resources::resource_type::ResourceType;
use crate::zombie::inventory::inventory_item::InventoryItem;
use crate::zombie::iso::chunk_save::WORLD_VERSION;
use crate::zombie::lua::exposed_global_objects::saved_table;
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::with_factory;
use crate::zombie::lua::item_place::{loose_item, not_ported};

use super::super::resources::{items_bytes, read_items, Res};
use super::super::script_objects::{in_flag, input_info, recipe_info};
use super::super::{manager, script_index, scripts, Js, Value};
use super::{address, fluid_amount, full_type, script_indexes, uses, InputData, RecipeData};
use super::{ops, FLOAT_EPSILON};

/// What `loadInputs` reads of a line
struct LoadedInput {
    move_to_outputs: bool,
    fluid_consumed: f32,
    applied: Vec<InventoryItem>,
    most_recent: Option<InventoryItem>,
    can_consume: bool,
}

/// What `load` reads of a craft
struct Loaded {
    recipe: Option<usize>,
    elapsed: f64,
    inputs: Vec<LoadedInput>,
    mod_data: Option<KahluaTable>,
    has_consumed: bool,
    target_ratio: f32,
}

fn slot(r: &Res) -> *const () {
    Rc::as_ptr(r).cast()
}

impl RecipeData {
    /// CraftRecipeData.canConsumeInputs(List), consumeInputs(List): consumeInputsInternal without a character
    pub fn consume_from_slots(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        slots: &[Res],
    ) -> Result<bool, Fail> {
        if self.has_consumed.get() {
            return Ok(true);
        }
        self.clear_caches();
        let success = self.consume_recipe_from_slots(s, t, test_only, slots)?;
        if success {
            self.has_consumed.set(!test_only);
            self.has_tested.set(test_only);
        }
        Ok(success)
    }

    /// CraftRecipeData.consumeRecipeInputs
    fn consume_recipe_from_slots(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        slots: &[Res],
    ) -> Result<bool, Fail> {
        if self.recipe.get().is_none() {
            return Ok(false);
        }
        self.used.borrow_mut().clear();
        self.calculated_ratio.set(if self.is_variable() {
            self.target_ratio.get()
        } else {
            1.0
        });
        for d in self.inputs() {
            // craftMode is Automation
            if d.info.has_flag(in_flag!("HandcraftOnly")) || d.info.apply_on_tick() {
                continue;
            }
            let consumed = self.consume_input_from_slots(s, t, &d, slots, test_only)?;
            if !consumed {
                d.cache.soft_reset();
            }
            d.cache.can_consume.set(consumed);
            if !consumed {
                return Ok(false);
            }
        }
        if !test_only {
            for d in self.inputs() {
                let over = self.overfilled_slots.borrow();
                let Some((_, items)) = over.iter().find(|(i, _)| *i == d.input) else {
                    continue;
                };
                let most = self.calculated_ratio.get() * d.info.amount();
                let to_add = f64::from(most).ceil() as i32 - d.info.int_amount();
                // canMoveItemsToOutput is true of every resource
                for (r, i) in items.iter().take(to_add.max(0) as usize) {
                    r.remove(i);
                }
            }
        }
        // every item in the slots has to be of use
        let used = self.used.borrow();
        Ok(slots
            .iter()
            .all(|r| r.is_empty() || used.contains(&slot(r))))
    }

    /// CraftRecipeManager.consumeInputItem(InputScript, List<Resource>, boolean, CacheData, IsoGameCharacter, Set). The
    /// original walks every possible item of the line; only those in the slots are walked here, in the same order.
    fn consume_input_from_slots(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        d: &InputData,
        slots: &[Res],
        test_only: bool,
    ) -> Result<bool, Fail> {
        let input = &d.info;
        if !d.is_item() {
            return Err(not_ported("a recipe line that takes a fluid out of a slot"));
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
        let from_fluid = from
            .as_ref()
            .is_some_and(|f| f.r#type() == ResourceType::Fluid);
        let amount_of = |u: &Value| fluid_amount(u)?.ok_or_else(npe);
        let mut possible: Vec<(usize, usize)> = Vec::new();
        for r in slots {
            for i in script_indexes(s, &r.stored())? {
                if let Some(rank) = input.rank(i) {
                    if !possible.iter().any(|(r, _)| *r == rank) {
                        possible.push((rank, i));
                    }
                }
            }
        }
        possible.sort_unstable();
        let (mut required, mut allowed) = (target, most);
        let mut used_items: HashSet<*const ()> = HashSet::new();
        let mut used_slots: HashSet<*const ()> = HashSet::new();
        let mut consumed: Vec<(Res, Value)> = Vec::new();
        let mut over: Vec<(Res, Value)> = Vec::new();
        for (_, script) in possible {
            for r in slots {
                let id = slot(r);
                if r.is_empty() || self.used.borrow().contains(&id) || used_slots.contains(&id) {
                    continue;
                }
                for i in 0..r.len() as i32 {
                    let Some(item) = r.peek(i) else { continue };
                    if script_index(s, &item)? != script || used_items.contains(&address(&item)) {
                        continue;
                    }
                    let before = if !test_only && from_fluid {
                        amount_of(&item)?
                    } else {
                        0.0
                    };
                    let cache = Some(&d.cache);
                    if !manager::consume_input_item(s, t, input, &item, test_only, cache, None)? {
                        continue;
                    }
                    used_items.insert(address(&item));
                    used_slots.insert(id);
                    if !test_only {
                        if required > FLOAT_EPSILON {
                            consumed.push((r.clone(), item.clone()));
                        } else {
                            over.push((r.clone(), item.clone()));
                        }
                    }
                    let mut n = if input.is_item_count() {
                        1.0
                    } else {
                        uses(&item)? as f32
                    };
                    let mut scaled = n / input.relative_scale(&full_type(&item)?);
                    if from_fluid {
                        n = if test_only {
                            amount_of(&item)?
                        } else {
                            before - amount_of(&item)?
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
                if !test_only {
                    consumed.iter().for_each(|(r, i)| {
                        r.remove(i);
                    });
                    self.overfilled_slots.borrow_mut().push((d.input, over));
                }
                if input.is_variable() {
                    let filled = (target - required).min(most) / target;
                    let ratio = self.calculated_ratio.get().min(filled);
                    self.calculated_ratio.set(ratio);
                }
                self.used.borrow_mut().extend(used_slots);
                return Ok(true);
            }
            if input.is_exclusive() {
                (required, allowed) = (target, most);
                used_items.clear();
                used_slots.clear();
                over.clear();
            }
        }
        Ok(false)
    }

    /// CraftRecipeData.canCreateOutputs(List), createOutputs(List): createOutputsInternal without a character
    pub fn create_in_slots(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        slots: &[Res],
    ) -> Result<bool, Fail> {
        if !self.has_consumed.get() && !(test_only && self.has_tested.get()) {
            return Ok(false);
        }
        let success = self.create_recipe_in_slots(s, t, test_only, slots)?;
        if test_only {
            self.has_tested.set(false);
        } else {
            self.has_consumed.set(false);
            if success {
                for i in self.applied(super::InputInfo::is_destroy) {
                    ops::user_remove_item(s, t, &i)?;
                }
            }
        }
        Ok(success)
    }

    /// CraftRecipeData.createRecipeOutputs: items only go out to the slots
    pub fn create_recipe_in_slots(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        test_only: bool,
        slots: &[Res],
    ) -> Result<bool, Fail> {
        if !self.create_recipe_outputs_of(s, t, test_only, None, in_automation)? {
            return Ok(false);
        }
        // `processed` starts false of the kept items too: without slots to put them in they are only counted
        for d in &mut self.to_output.borrow_mut().0 {
            d.processed = false;
        }
        self.distribute(s, t, slots, test_only)?;
        let all = self.to_output.borrow();
        let done = all.0.iter().all(|d| d.processed);
        Ok(done)
    }

    /// CraftRecipeData.distributeItemsToResources: first the slots with something in, then the empty ones
    fn distribute(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        slots: &[Res],
        test_only: bool,
    ) -> Result<(), Fail> {
        for do_empty in [false, true] {
            for r in slots {
                if r.is_full() || r.is_empty() != do_empty {
                    continue;
                }
                let mut capacity = r.free_item_capacity();
                let mut all = self.to_output.borrow_mut();
                for d in all.0.iter_mut().filter(|d| !d.processed) {
                    if capacity <= 0 {
                        break;
                    }
                    if !r.can_fit(s, d.script)? {
                        continue;
                    }
                    if !test_only {
                        r.offer(s, t, d.item.as_ref().ok_or_else(npe)?, true)?;
                    }
                    d.processed = true;
                    capacity -= 1;
                }
            }
        }
        Ok(())
    }

    /// The scripts of `getToOutputItems`
    pub fn to_output_scripts(&self) -> Vec<usize> {
        self.to_output.borrow().0.iter().map(|d| d.script).collect()
    }

    /// CraftRecipeData.getPossibleCraftCount with the slots: the items count together, then those of each slot
    pub fn possible_count_with_slots(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        slots: &[Res],
        items: &[Value],
        limit_to_applied: bool,
    ) -> Result<i32, Fail> {
        let mut count = 100;
        let scripts = script_indexes(s, items)?;
        for d in self.inputs() {
            let none = &mut Vec::new();
            let of_items =
                self.input_craft_count(s, t, &d, items, &scripts, none, limit_to_applied)?;
            let mut of_slots = 0;
            for r in slots {
                let stored = r.stored();
                let scripts = script_indexes(s, &stored)?;
                of_slots +=
                    self.input_craft_count(s, t, &d, &stored, &scripts, none, limit_to_applied)?;
            }
            count = count.min(of_items + of_slots.min(100));
            if count == 0 {
                break;
            }
        }
        Ok(count)
    }

    // ---- save and load ----

    /// CraftRecipeData.save, with the block's length first (ByteBlock)
    pub fn save(&self, s: &Js) -> Result<Vec<u8>, Fail> {
        let mut w = ByteBufferWriter::new();
        w.put(i8::from(self.recipe.get().is_some()));
        if let Some(r) = self.recipe.get() {
            let info = recipe_info(s, r)?;
            write_string(&mut w, Some(&info.full_type));
            w.put_long(info.script_version);
        }
        w.put_double(self.elapsed.get());
        let inputs = self.inputs();
        w.put_int(inputs.len() as i32);
        for d in &inputs {
            w.put(i8::from(d.cache.move_to_outputs.get()));
            w.put_float(0.0); // PLACEHOLDER: usesConsumed, which nothing reads
            w.put_float(d.cache.fluid_consumed.get());
            w.put_float(0.0);
            // FluidSample.Save, FluidConsume.Save: empty without a fluid line
            w.put(0);
            w.put_float(0.0);
            w.put_int(0);
            w.put_float(0.0);
            w.put_int(0);
            w.put(0);
            w.put_bytes(&items_bytes(s, &d.cache.applied())?);
            w.put_bytes(&items_bytes(s, d.cache.most_recent().as_slice())?);
            w.put(i8::from(d.cache.can_consume.get()));
        }
        let mod_data = self.mod_data.borrow();
        match mod_data.as_ref().filter(|t| !t.borrow().is_empty()) {
            Some(t) => {
                w.put(1);
                saved_table(t, None).save(&mut w);
            }
            None => w.put(0),
        }
        w.put(i8::from(self.has_consumed.get()));
        w.put_float(self.target_ratio.get());
        let mut block = ByteBufferWriter::new();
        block.put_int(w.bytes().len() as i32);
        block.put_bytes(w.bytes());
        Ok(block.bytes().to_vec())
    }

    /// CraftRecipeData.load of the bytes inside the block; None when the recipe is gone or is another now
    pub fn load(s: &Js, bytes: &[u8]) -> Result<Option<Rc<RecipeData>>, Fail> {
        let all = scripts(s)?;
        let find = |name: &str| {
            let of = 0..all.craft_recipes.len() + all.entity_recipes.len();
            of.into_iter().find(|i| {
                let r = all.recipe(*i);
                r.is_some_and(|r| r.get_script_object_full_type() == name)
            })
        };
        let loaded = with_factory(s, |f| {
            let mut b = ByteBuffer::wrap(bytes);
            let b = &mut b;
            let mut recipe = None;
            if b.get()? != 0 {
                let name = read_string(b)?;
                let version = b.get_long()?;
                recipe = find(&name);
                let same = recipe.and_then(|r| all.recipe(r));
                if !same.is_some_and(|r| r.script_version == version) {
                    return Ok(None);
                }
            }
            let elapsed = b.get_double()?;
            let size = b.get_int()?;
            let lines = recipe.and_then(|r| all.recipe(r));
            if lines.map_or(0, |r| r.inputs.len()) as i32 != size {
                return Ok(None);
            }
            let mut inputs = Vec::new();
            for _ in 0..size {
                let move_to_outputs = b.get()? != 0;
                b.get_float()?;
                let fluid_consumed = b.get_float()?;
                b.get_float()?;
                // FluidSample.Load, FluidConsume.Load
                b.get()?;
                b.get_float()?;
                if b.get_int()? != 0 {
                    return Err("a craft with a fluid sample".into());
                }
                b.get_float()?;
                b.get_int()?;
                if b.get()? != 0 {
                    return Err("a craft with a fluid's properties".into());
                }
                inputs.push(LoadedInput {
                    move_to_outputs,
                    fluid_consumed,
                    applied: read_items(b, f)?,
                    most_recent: read_items(b, f)?.into_iter().next(),
                    can_consume: b.get()? != 0,
                });
            }
            let mod_data = if b.get()? != 0 {
                Some(KahluaTable::load(b, WORLD_VERSION)?)
            } else {
                None
            };
            Ok(Some(Loaded {
                recipe,
                elapsed,
                inputs,
                mod_data,
                has_consumed: b.get()? != 0,
                target_ratio: b.get_float()?,
            }))
        })?;
        let Some(l) = loaded else { return Ok(None) };
        let data = RecipeData::new(None);
        data.set_recipe(s, l.recipe)?;
        data.elapsed.set(l.elapsed);
        for (d, i) in data.inputs().iter().zip(l.inputs) {
            d.cache.move_to_outputs.set(i.move_to_outputs);
            d.cache.fluid_consumed.set(i.fluid_consumed);
            let items: Result<Vec<Value>, Fail> = i.applied.into_iter().map(loose_item).collect();
            *d.cache.applied.borrow_mut() = items?;
            *d.cache.most_recent.borrow_mut() = i.most_recent.map(loose_item).transpose()?;
            d.cache.can_consume.set(i.can_consume);
        }
        *data.mod_data.borrow_mut() = l.mod_data.map(|t| t.to_live());
        data.has_consumed.set(l.has_consumed);
        data.target_ratio.set(l.target_ratio);
        data.calculated_ratio.set(l.target_ratio);
        Ok(Some(data))
    }
}

/// The output lines left out: craftMode is Automation
fn in_automation(o: &super::OutputInfo) -> bool {
    o.has_flag(super::out_flag!("HandcraftOnly"))
}
