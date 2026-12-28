//! The drying racks at work: zombie.entity.components.crafting.CraftLogic with DryingCraftLogic, the
//! zombie.entity.components.resources.Resources of the same object, and what CraftLogicSystem and ResourceUpdateSystem
//! do to them each tick of zombie.entity.EntitySimulation.
//!
//! A rack lives here from its chunk's load, or from the first time Lua asks for it, and goes back to the object's
//! saved bytes as it changes.
//!
//! NOT PORTED: the racks of a chunk that has left the loaded area (MetaEntity), which the original keeps drying: here
//! they stop until the chunk is back. The start modes `Automatic` and `Passive`, and the server.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::java;
use crate::java_formatter::{format, FormatArg};
use crate::java_nio::ByteBuffer;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::entity::components::component_save::{
    load_drying, save_drying, LogicSave, ResourceIo, DRYING_ID, RESOURCES_ID,
};
use crate::zombie::iso::weather::climate_manager::BOOL_IS_SNOW;
use crate::zombie::lua::exposed_doors::{map_object, object_at, player_arg};
use crate::zombie::lua::exposed_game_time::{with_climate, with_game_time};
use crate::zombie::lua::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_int, ret_opt, ret_str, string_arg,
    translator_get_text, ud, want_args, State,
};
use crate::zombie::lua::exposed_player::{square_is_outside, square_object};
use crate::zombie::lua::exposed_ui::with_tm;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::floor_items::add_world_inventory_item;
use crate::zombie::lua::item_place::not_ported;
use crate::zombie::lua::object_tooltip::LayoutObject;
use crate::zombie::lua::sound_host::want_one_of;

use super::data::RecipeData;
use super::entity::{bad, me, saved};
use super::resources::{
    io_arg, load_groups, reset_dirty, resource_list, save_groups, Res, ResourceGroup, ResourceItem,
    CHANNEL, TYPE,
};
use super::script_objects::{recipe_arg, recipe_info, recipe_object};
use super::{
    as_list, enum_field, enum_name, list_arg, manager, own, same, script_index, sprite_overlay,
    values, Js, Value,
};

/// EntitySimulation.getGameSecondsPerTick
const GAME_SECONDS_PER_TICK: f64 = 2.4000000000000004;
/// shortcut: the seconds of a craft under way go to the object's bytes once in this many ticks (about 10 s), so the
/// chunk is not marked as changed at every tick; write them as the world is saved when there is a hook for it
const TICKS_PER_SAVE: u32 = 100;

type Player = Rc<crate::zombie::lua::exposed_player::IsoPlayerObject>;

/// A craft under way, with its `temporaryWetnesses` and `previousTickElapsedTimes`
pub(super) struct Craft {
    pub data: Rc<RecipeData>,
    wetness: Cell<f64>,
    previous: Cell<f64>,
}

/// The CraftLogic and the Resources of one rack
pub(super) struct Drying {
    pub owner: Value,
    pub groups: Vec<Rc<ResourceGroup>>,
    logic: LogicSave,
    recipes: Vec<usize>,
    /// `craftData`
    pending: RefCell<Rc<RecipeData>>,
    /// `craftTestData`
    pub test: Rc<RecipeData>,
    running: RefCell<Vec<Rc<Craft>>>,
    start_requested: Cell<bool>,
    stop_requested: Cell<bool>,
    requesting_player: RefCell<Option<Player>>,
    /// Ticks since the last look at what there is to write
    unsaved: Cell<u32>,
    /// What the two components' bytes were last
    written: RefCell<(Vec<u8>, Vec<u8>)>,
}

/// EntitySimulation, and the racks in the world
#[derive(Default)]
pub struct DryingState {
    all: RefCell<Vec<Rc<Drying>>>,
    current: Cell<i64>,
    last: Cell<i64>,
}

/// The rack of a map object; None: it has no slots
pub(super) fn of(s: &Js, owner: &Value) -> Result<Option<Rc<Drying>>, Fail> {
    let all = &s.state.crafting.drying.all;
    if let Some(d) = all.borrow().iter().find(|d| same(&d.owner, owner)) {
        return Ok(Some(d.clone()));
    }
    let o = map_object(owner)?;
    let Some(resources) = saved(s, o, RESOURCES_ID)? else {
        return Ok(None);
    };
    let groups = load_groups(s, &resources)?;
    let logic_bytes = saved(s, o, DRYING_ID)?
        .ok_or_else(|| not_ported("the slots of a workbench that is not a drying rack"))?;
    let (logic, crafts) = load_drying(&mut ByteBuffer::wrap(&logic_bytes)).map_err(bad)?;
    let query = logic.recipe_tag_query.as_deref();
    let recipes = match query.filter(|q| !q.trim().is_empty()) {
        Some(q) => manager::query_recipes(s, q)?,
        None => Vec::new(),
    };
    let mut running = Vec::new();
    // CraftLogic.loadInProgressCraftData: one bad recipe takes the ones after it along
    for (bytes, wetness) in crafts {
        let Some(data) = RecipeData::load(s, &bytes)? else {
            break;
        };
        let previous = Cell::new(data.elapsed.get());
        running.push(Rc::new(Craft {
            data,
            wetness: Cell::new(wetness),
            previous,
        }));
    }
    let d = Rc::new(Drying {
        owner: owner.clone(),
        groups,
        logic,
        recipes,
        pending: RefCell::new(RecipeData::new(None)),
        test: RecipeData::new(None),
        running: RefCell::new(running),
        start_requested: Cell::new(false),
        stop_requested: Cell::new(false),
        requesting_player: RefCell::new(None),
        unsaved: Cell::new(0),
        written: RefCell::new((resources, logic_bytes)),
    });
    all.borrow_mut().push(d.clone());
    Ok(Some(d))
}

fn forget(state: &State, d: &Rc<Drying>) {
    let all = &state.crafting.drying.all;
    all.borrow_mut().retain(|o| !Rc::ptr_eq(o, d));
}

/// The racks of a chunk that went or was replaced
pub(in crate::zombie::lua) fn chunk_gone(state: &State, (wx, wy): (i32, i32)) {
    let all = &state.crafting.drying.all;
    all.borrow_mut().retain(|d| {
        let at = map_object(&d.owner).map(|o| o.at);
        !at.is_ok_and(|at| (at.0.div_euclid(8), at.1.div_euclid(8)) == (wx, wy))
    });
}

/// The racks of a chunk that came in (`found`: the objects with a DryingCraftLogic)
pub(in crate::zombie::lua) fn chunk_loaded(
    s: &Js,
    found: &[((i32, i32, i32), usize)],
) -> Result<(), Fail> {
    for (at, i) in found {
        if let Object::Userdata(u) = object_at(s, *at, Some(*i))? {
            of(s, &u)?;
        }
    }
    Ok(())
}

/// The object is about to lose or give its components (GameEntityFactory.TransferComponents): what it is at goes to
/// its bytes, and the rack is no more.
pub(super) fn leave(s: &Js, owner: &Value) -> Result<(), Fail> {
    let all = s.state.crafting.drying.all.borrow().clone();
    if let Some(d) = all.iter().find(|d| same(&d.owner, owner)) {
        d.write(s)?;
        forget(&s.state, d);
    }
    Ok(())
}

/// EntitySimulation.update, then CraftLogicSystem and ResourceUpdateSystem as many times as there are ticks
pub(in crate::zombie::lua) fn update_all(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    let state = &s.state.crafting.drying;
    let mut delta = 0.0f32;
    with_game_time(s, |g| delta = g.get_time_delta());
    let millis = (delta * 1000.0f32) as i64;
    state.current.set(state.current.get() + millis);
    let elapsed = state.current.get() - state.last.get();
    let mut ticks = 0;
    if elapsed >= 100 {
        ticks = elapsed / 100;
        (state.last).set(state.current.get() - (elapsed - ticks * 100));
    }
    let mut result = Ok(());
    let all = state.all.borrow().clone();
    for d in all {
        let gone = |d: &Drying| match map_object(&d.owner) {
            Ok(o) => o.index.get() == usize::MAX || !matches!(saved(s, o, DRYING_ID), Ok(Some(_))),
            Err(_) => true,
        };
        if gone(&d) {
            forget(&s.state, &d);
            continue;
        }
        let r = d.update(s, t, ticks as u32);
        if result.is_ok() {
            result = r;
        }
    }
    result
}

fn find_group<'a>(
    groups: &'a [Rc<ResourceGroup>],
    name: Option<&str>,
) -> Option<&'a Rc<ResourceGroup>> {
    groups.iter().find(|g| Some(g.name.as_str()) == name)
}

fn text(s: &Js, key: &str) -> Result<String, Fail> {
    translator_get_text(s, &format!("EC_CraftLogicTooltip_{key}"), &[])
}

impl Drying {
    fn group(&self, name: Option<&str>) -> Option<&Rc<ResourceGroup>> {
        find_group(&self.groups, name)
    }
    pub fn inputs(&self) -> &[Res] {
        let g = self.group(self.logic.inputs_group.as_deref());
        g.map_or(&[], |g| &g.resources)
    }
    pub fn outputs(&self) -> &[Res] {
        let g = self.group(self.logic.outputs_group.as_deref());
        g.map_or(&[], |g| &g.resources)
    }
    pub fn recipes(&self) -> &[usize] {
        &self.recipes
    }
    pub fn is_running(&self) -> bool {
        !self.running.borrow().is_empty()
    }
    pub fn crafts(&self) -> Vec<Rc<Craft>> {
        self.running.borrow().clone()
    }
    fn is_using(&self, player: bool) -> Result<bool, Fail> {
        Ok(player && map_object(&self.owner)?.used.get())
    }

    // ---- the systems ----

    fn update(&self, s: &Js, t: &mut KahluaThread, ticks: u32) -> Result<(), Fail> {
        for _ in 0..ticks {
            let inputs = self.group(self.logic.inputs_group.as_deref()).cloned();
            let outputs = self.group(self.logic.outputs_group.as_deref()).cloned();
            if let (Some(i), Some(o)) = (inputs, outputs) {
                self.update_craft_logic(s, t, &i, &o)?;
            }
            // ResourceUpdateSystem, and CraftLogic.onComponentEvent
            if reset_dirty(&self.groups) {
                let mut slots = self.groups.iter().flat_map(|g| &g.resources);
                let empty = slots.all(|r| r.io != ResourceIo::Output || r.is_empty());
                if !self.is_running() && empty {
                    sprite_overlay::set_style(s, &self.owner, None)?;
                }
                self.write(s)?;
            }
        }
        if self.is_running() {
            self.unsaved.set(self.unsaved.get() + ticks);
            if self.unsaved.get() >= TICKS_PER_SAVE {
                self.write(s)?;
            }
        }
        Ok(())
    }

    /// Resources.save and DryingCraftLogic.save, when they changed
    fn write(&self, s: &Js) -> Result<(), Fail> {
        self.unsaved.set(0);
        let mut crafts = Vec::new();
        for c in self.running.borrow().iter() {
            crafts.push((c.data.save(s)?, c.wetness.get()));
        }
        let logic = save_drying(&self.logic, &crafts).map_err(bad)?;
        let resources = save_groups(s, &self.groups)?;
        let mut old = self.written.borrow_mut();
        let o = map_object(&self.owner)?;
        if old.0 != resources {
            o.set_component_bytes(s, RESOURCES_ID, resources.clone())?;
            old.0 = resources;
        }
        if old.1 != logic {
            o.set_component_bytes(s, DRYING_ID, logic.clone())?;
            old.1 = logic;
        }
        Ok(())
    }

    /// CraftLogicSystem.updateCraftLogic
    fn update_craft_logic(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        inputs: &ResourceGroup,
        outputs: &ResourceGroup,
    ) -> Result<(), Fail> {
        if self.is_running() {
            for c in self.crafts() {
                if outputs.dirty.get() && !c.data.create_in_slots(s, t, true, &outputs.resources)? {
                    return self.finish(s, t, &c, true, outputs);
                }
                let time = f64::from(self.time_of(s, &c.data)?);
                if c.data.elapsed.get() >= time {
                    return self.finish(s, t, &c, false, outputs);
                }
                let elapsed = c.data.elapsed.get() + GAME_SECONDS_PER_TICK;
                c.data
                    .elapsed
                    .set(if elapsed > time { time } else { elapsed });
                self.on_update(s, &c, time)?;
                c.data.lua_call(s, t, "OnUpdate", &[])?;
            }
            if self.stop_requested.get() {
                for c in self.crafts().iter().rev() {
                    self.finish(s, t, c, true, outputs)?;
                }
                self.stop_requested.set(false);
                *self.requesting_player.borrow_mut() = None;
            }
        }
        if self.start_requested.replace(false) {
            let player = self.requesting_player.take();
            self.begin(s, t, player.as_ref(), inputs)?;
        }
        Ok(())
    }

    fn time_of(&self, s: &Js, data: &RecipeData) -> Result<i32, Fail> {
        Ok(recipe_info(s, data.recipe().ok_or_else(npe)?)?.time)
    }

    /// CraftLogicSystem.start
    fn begin(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        player: Option<&Player>,
        inputs: &ResourceGroup,
    ) -> Result<(), Fail> {
        if !self.can_start(s, t, player.is_some())? {
            return Ok(());
        }
        let Some(recipe) = self.possible_recipe(s, t)? else {
            return Ok(());
        };
        self.set_recipe(s, Some(recipe))?;
        let data = self.pending.borrow().clone();
        if !data.consume_from_slots(s, t, false, &inputs.resources)? {
            return self.set_recipe(s, None);
        }
        // DryingCraftLogic.onStart, CraftLogic.onStart
        data.set_target_ratio(data.variable_input_ratio());
        data.create_recipe_in_slots(s, t, true, &[])?;
        self.running.borrow_mut().push(Rc::new(Craft {
            data: data.clone(),
            wetness: Cell::new(0.0),
            previous: Cell::new(0.0),
        }));
        *self.pending.borrow_mut() = RecipeData::new(None);
        self.update_sprite_overlay(s, 0)?;
        data.lua_call(s, t, "OnStart", &[Object::Nil])?;
        if let Some(p) = player {
            manager::add_craft_history(p, recipe_info(s, recipe)?.name());
        }
        Ok(())
    }

    /// CraftLogicSystem.stop (cancel, finish)
    fn finish(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        c: &Rc<Craft>,
        cancelled: bool,
        outputs: &ResourceGroup,
    ) -> Result<(), Fail> {
        if cancelled {
            // returnConsumedItemsToResourcesOrSquare
            let slots: Vec<Res> = self
                .inputs()
                .iter()
                .chain(self.outputs())
                .cloned()
                .collect();
            for item in c.data.all_input_items() {
                let mut taken = false;
                for r in &slots {
                    if r.offer(s, t, &item, false)? {
                        taken = true;
                        break;
                    }
                }
                if !taken {
                    self.drop_item(s, &item)?;
                }
            }
            c.data.lua_call(s, t, "OnFailed", &[])?;
            sprite_overlay::set_style(s, &self.owner, None)?;
        } else {
            if c.data.create_in_slots(s, t, false, &outputs.resources)? {
                c.data.lua_call(s, t, "OnCreate", &[Object::Nil])?;
            }
            self.update_sprite_overlay(s, 100)?;
        }
        self.running.borrow_mut().retain(|o| !Rc::ptr_eq(o, c));
        self.write(s)
    }

    fn drop_item(&self, s: &Js, item: &Value) -> Result<(), Fail> {
        let at = map_object(&self.owner)?.at;
        let q = square_object(&s.state, at.0, at.1, at.2);
        add_world_inventory_item(s, &q, item, (0.0, 0.0, 0.0))
    }

    /// DryingCraftLogic.onUpdate
    fn on_update(&self, s: &Js, c: &Craft, time: f64) -> Result<(), Fail> {
        let (rain, snow) = with_climate(s, |c| {
            let snow = c.climate_booleans[BOOL_IS_SNOW].final_value;
            (c.get_precipitation_intensity(), snow)
        })
        .map_err(|e| not_ported(&e))?;
        let factor = f64::from(self.drying_factor(s)?);
        let wetness = c.wetness.get();
        if rain > 0.0 && square_is_outside(s, map_object(&self.owner)?.at)? {
            let snow_modifier = if snow { 0.5 } else { 1.0 };
            let amount = 0.001 * f64::from(rain) * snow_modifier * GAME_SECONDS_PER_TICK;
            c.wetness.set((wetness + amount).min(1.0));
        } else if wetness > 0.0 {
            let amount = 2.0e-4 * factor * GAME_SECONDS_PER_TICK;
            c.wetness.set((wetness - amount).max(0.0));
        }
        if c.wetness.get() > 0.0 {
            c.data.elapsed.set(c.previous.get());
        } else {
            let of = c.previous.get() + GAME_SECONDS_PER_TICK * factor;
            c.data.elapsed.set(of.min(time));
        }
        c.previous.set(c.data.elapsed.get());
        // CraftLogic.onUpdate
        let first = self.running.borrow().first().map(|c| c.data.clone());
        let progress = self.progress(s, first.as_deref())?;
        self.update_sprite_overlay(s, (progress * 100.0) as i32)
    }

    /// DryingCraftLogic.getDryingFactor of CraftUtil.getEntityTemperature
    fn drying_factor(&self, s: &Js) -> Result<f32, Fail> {
        let at = map_object(&self.owner)?.at;
        let in_room = crate::zombie::lua::exposed_player::with_tables(s, |g, _| {
            use crate::zombie::iso::iso_grid_square::GetSquare;
            let q = g.get_grid_square(at.0, at.1, at.2);
            Ok(q.is_some_and(|q| q.room_id != -1))
        })?;
        // shortcut: no grid power in the room, as the session's other readers of the temperature
        let temperature = with_climate(s, |c| {
            c.get_air_temperature_for_square(in_room, at.2, false, None, false)
        })
        .map_err(|e| not_ported(&e))?;
        let v = temperature.clamp(0.0, 40.0) / 20.0f32;
        Ok(if v < 1.0 { v * v } else { v })
    }

    // ---- the overlay ----

    /// CraftLogic.isCraftingMixedRecipes
    fn is_crafting_mixed(&self, s: &Js) -> Result<bool, Fail> {
        let mut first = None;
        for r in self.outputs() {
            for i in r.peek(0).iter().chain(&r.stored()) {
                let of = script_index(s, i)?;
                if *first.get_or_insert(of) != of {
                    return Ok(true);
                }
            }
        }
        let all = self.crafts();
        Ok(all.iter().any(|c| {
            let made = c.data.to_output_scripts();
            c.data.recipe() != all[0].data.recipe()
                || first.is_some_and(|f| made.iter().any(|m| *m != f))
        }))
    }

    /// CraftLogic.updateSpriteOverlay
    fn update_sprite_overlay(&self, s: &Js, percentage: i32) -> Result<(), Fail> {
        let available = sprite_overlay::available_styles(s, &self.owner)?;
        let best = self.best_style(s, percentage, &available)?;
        sprite_overlay::set_style(s, &self.owner, best)
    }

    /// CraftLogic.getBestStyleName
    fn best_style_name(&self, s: &Js, available: &[String]) -> Result<Option<String>, Fail> {
        let default = sprite_overlay::DEFAULT;
        if self.is_crafting_mixed(s)? && available.iter().any(|v| v.starts_with(default)) {
            return Ok(Some(default.into()));
        }
        let first = self.running.borrow().first().map(|c| c.data.clone());
        let Some((data, recipe)) = first.and_then(|d| d.recipe().map(|r| (d, r))) else {
            return Ok(None);
        };
        let info = recipe_info(s, recipe)?;
        let mapper = &info.overlay_mapper;
        let applied = mapper.input_script.map(|line| {
            let d = data.data_for(super::script_objects::Io { recipe, line });
            d.map_or(Vec::new(), |d| d.cache.applied())
        });
        let mut names = Vec::new();
        for i in applied.iter().flatten() {
            names.push(crate::zombie::lua::item_place::read_item(i, |i| {
                Ok(i.full_type.clone())
            })?);
        }
        let of = mapper.get_style(available, applied.as_ref().map(|_| &names[..]));
        Ok(of.map(str::to_string))
    }

    /// CraftLogic.getBestStyle
    fn best_style<'a>(
        &self,
        s: &Js,
        percentage: i32,
        available: &'a [String],
    ) -> Result<Option<&'a str>, Fail> {
        let Some(name) = self.best_style_name(s, available)? else {
            return Ok(None);
        };
        let (mut best, mut best_diff) = (None, 101);
        for style in available.iter().filter(|v| v.starts_with(&name)) {
            let progress = match style.split('_').nth(1) {
                Some(p) => java::parse_int(p).ok_or_else(npe)?,
                None => 0,
            };
            let diff = percentage - progress;
            if diff < best_diff && diff >= 0 {
                (best, best_diff) = (Some(style.as_str()), diff);
            }
        }
        Ok(best)
    }

    // ---- what the window asks ----

    /// CraftLogic.getProgress
    pub fn progress(&self, s: &Js, data: Option<&RecipeData>) -> Result<f64, Fail> {
        let Some(data) = data.filter(|d| d.elapsed.get() != 0.0) else {
            return Ok(0.0);
        };
        let time = f64::from(self.time_of(s, data)?);
        let elapsed = data.elapsed.get();
        Ok(if elapsed >= time { 1.0 } else { elapsed / time })
    }

    /// CraftLogic.setRecipe
    fn set_recipe(&self, s: &Js, recipe: Option<usize>) -> Result<(), Fail> {
        let pending = self.pending.borrow().clone();
        if pending.recipe() != recipe {
            pending.set_recipe(s, recipe)?;
            self.test.set_recipe(s, recipe)?;
        }
        Ok(())
    }

    /// CraftUtil.canPerformRecipe over the test data. luaCallOnTest is always true.
    pub fn can_perform(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        recipe: Option<usize>,
        inputs: &[Res],
    ) -> Result<bool, Fail> {
        if recipe.is_none() {
            return Ok(false);
        }
        self.test.set_recipe(s, recipe)?;
        Ok(self.test.consume_from_slots(s, t, true, inputs)?
            && self.test.create_in_slots(s, t, true, self.outputs())?)
    }

    /// CraftLogic.getPossibleRecipe
    fn possible_recipe(&self, s: &Js, t: &mut KahluaThread) -> Result<Option<usize>, Fail> {
        if self.inputs().is_empty() {
            return Ok(None);
        }
        for r in &self.recipes {
            if self.can_perform(s, t, Some(*r), self.inputs())? {
                return Ok(Some(*r));
            }
        }
        Ok(None)
    }

    /// CraftLogic.getFreeOutputSlotCount
    pub fn free_output_slots(&self) -> i32 {
        let pending = |c: &Rc<Craft>| c.data.to_output_scripts().len() as i32;
        let pending: i32 = self.running.borrow().iter().map(pending).sum();
        let free = self.outputs().iter().map(|r| r.free_item_capacity());
        free.sum::<i32>() - pending
    }

    fn will_outputs_accommodate(&self) -> bool {
        self.free_output_slots() >= self.test.to_output_scripts().len() as i32
    }

    /// CraftLogic.canStart
    fn can_start(&self, s: &Js, t: &mut KahluaThread, player: bool) -> Result<bool, Fail> {
        if !self.is_using(player)? || self.inputs().is_empty() || !self.will_outputs_accommodate() {
            return Ok(false);
        }
        self.can_perform(s, t, self.test.recipe(), self.inputs())
    }

    /// CraftLogic.canStartWithInventoryItems
    pub fn can_start_with(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        player: bool,
        items: &[Value],
    ) -> Result<bool, Fail> {
        if !self.is_using(player)? {
            return Ok(false);
        }
        let mut inputs = self.inputs().to_vec();
        if inputs.is_empty() && items.is_empty() {
            return Ok(false);
        }
        if !items.is_empty() && self.will_inputs_accommodate(s, items)? {
            inputs.push(ResourceItem::temporary(items));
        }
        let can = self.can_perform(s, t, self.test.recipe(), &inputs)?;
        Ok(can && self.will_outputs_accommodate())
    }

    /// CraftLogic.willInputsAccommodate. A HashMap of slots by identity in the original: here in the slots' order
    pub fn will_inputs_accommodate(&self, s: &Js, items: &[Value]) -> Result<bool, Fail> {
        let mut slots = Vec::new();
        for r in self.inputs() {
            let first = r.peek(0).map(|i| script_index(s, &i)).transpose()?;
            slots.push((r.free_item_capacity(), first, r.stack_any));
        }
        for i in items {
            let of = script_index(s, i)?;
            let fits = |(free, first, any): &&mut (i32, Option<usize>, bool)| {
                *free > 0 && first.is_none_or(|f| *any || f == of)
            };
            let Some(slot) = slots.iter_mut().find(fits) else {
                return Ok(false);
            };
            slot.0 -= 1;
        }
        Ok(true)
    }

    /// CraftLogic.doProgressTooltip, then DryingCraftLogic's
    pub fn progress_tooltip(
        &self,
        s: &Js,
        layout: &LayoutObject,
        data: Option<&Rc<RecipeData>>,
    ) -> Result<(), Fail> {
        const LABEL: [f32; 4] = [1.0; 4];
        if !self.is_running() {
            (layout.add_item()).set_label(text(s, "NoCraftInProgress")?, LABEL);
            return Ok(());
        }
        let row = |key: &str, value: String| -> Result<(), Fail> {
            let item = layout.add_item();
            item.set_label(format!("{}:", text(s, key)?), LABEL);
            item.set_value(value, [1.0, 1.0, 0.8, 1.0]);
            Ok(())
        };
        if let Some(d) = data {
            let progress = (self.progress(s, Some(d))? * 100.0) as i32;
            row("Progress", format!("{progress}%"))?;
            let left = self.time_of(s, d)? - d.elapsed.get() as i32;
            let (ss, mm, hh) = (left % 60, left / 60 % 60, left / 3600 % 24);
            let dd = left.div_euclid(86400);
            row(
                "TimeRemaining",
                format!("{dd:02}d {hh:02}h {mm:02}m {ss:02}s"),
            )?;
        }
        let wetness = data.map_or(0.0, |d| self.wetness_of(d));
        let factor = self.drying_factor(s)?;
        let wide = f64::from(factor);
        let key = if factor <= 0.0 {
            "TemperatureFrozen"
        } else if wide < 0.9 {
            "TemperatureCold"
        } else if factor >= 2.0 {
            "TemperatureHot"
        } else if wide > 1.1 {
            "TemperatureWarm"
        } else {
            "TemperatureNormal"
        };
        row("Temperature", text(s, key)?)?;
        let number = |f: &str, v: f64| java_format(f, &[FormatArg::Double(v)]).map_err(|_| npe());
        if wetness > 0.0 {
            row("Wetness", number("%.0f%%", wetness * 100.0)?)?;
        }
        let rate = if wetness > 0.0 || factor <= 0.0 {
            let mut reasons = Vec::new();
            if factor <= 0.0 {
                reasons.push(text(s, "TemperatureCold")?);
            }
            if wetness > 0.0 {
                reasons.push(text(s, "Wet")?);
            }
            format!("{} ({})", text(s, "Paused")?, reasons.join(", "))
        } else {
            number("%1.1fx", wide)?
        };
        row("DryingRate", rate)
    }

    fn wetness_of(&self, data: &Rc<RecipeData>) -> f64 {
        let all = self.running.borrow();
        let c = all.iter().find(|c| Rc::ptr_eq(&c.data, data));
        c.map_or(0.0, |c| c.wetness.get())
    }

    /// DryingCraftLogic.getStatusIconsForInputItem
    pub fn status_icons(&self, s: &Js, data: &Rc<RecipeData>) -> Result<Object, Fail> {
        use crate::zombie::lua::exposed_game::texture_object;
        use crate::zombie::ui::ui_font::UIFont;
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        // getIconSize
        let height = with_tm(s, |tm| tm.get_font_height(Some(UIFont::Small)))?;
        let scale = f64::from(height.map_err(|_| npe())?) / 19.0;
        let floor = scale.floor();
        let rounded = if scale - floor < 0.5 {
            floor
        } else {
            scale.ceil()
        };
        let size = match rounded.max(1.0) {
            v if v <= 1.0 => 12,
            v if v <= 2.0 => 24,
            _ => 48,
        };
        let factor = self.drying_factor(s)?;
        let mut out = Vec::new();
        for (on, icon) in [
            (f64::from(factor) >= 1.35, "hot"),
            (factor <= 0.0, "frozen"),
            (self.wetness_of(data) > 0.0, "wet"),
        ] {
            if on {
                let path = format!("media/ui/Entity/SlotStatus/{icon}_{size}.png");
                let mut all = client.textures.borrow_mut();
                let v = all.get_shared_texture(&client.fs, Some(&path));
                drop(all);
                out.push(v.map_or(Object::Nil, |v| texture_object(s, &v)));
            }
        }
        Ok(as_list(out))
    }

    /// The items of every craft under way, or in every slot (Component.dumpContentsInSquare)
    fn dump_contents(&self, s: &Js, slots: bool) -> Result<(), Fail> {
        if slots {
            let slots = self.groups.iter().flat_map(|g| &g.resources);
            for r in slots.filter(|r| !r.locked.get()) {
                for i in r.stored() {
                    r.remove(&i);
                    self.drop_item(s, &i)?;
                }
            }
        } else if self.is_running() {
            for c in self.crafts() {
                for i in c.data.all_input_items() {
                    self.drop_item(s, &i)?;
                }
            }
            self.stop_requested.set(true);
        }
        Ok(())
    }

    /// Component.isNoContainerOrEmpty
    pub fn is_empty(&self, id: i16) -> bool {
        if id == RESOURCES_ID {
            let mut slots = self.groups.iter().flat_map(|g| &g.resources);
            slots.all(|r| r.is_empty())
        } else {
            !self.is_running()
        }
    }
}

use format as java_format;

/// The rack behind the receiver, or behind a component given as an argument
pub(super) fn rack(s: &Js, cf: &FrameRef, i: i32) -> Result<Rc<Drying>, Fail> {
    let c = own::<super::entity::EntityComponent>(&cf.get(i))?;
    of(s, &c.owner)?.ok_or_else(npe)
}

/// Component.dumpContentsInSquare and isNoContainerOrEmpty of the two components
pub(super) fn dump(s: &Js, cf: &FrameRef) -> Result<(), Fail> {
    let c = me(cf)?;
    rack(s, cf, 0)?.dump_contents(s, c.id == RESOURCES_ID)
}

fn slot_or_nil(r: Option<&Res>) -> Object {
    r.map_or(Object::Nil, |r| ud(r.clone()))
}

/// zombie.entity.components.resources.Resources
pub(super) fn resources_method(name: &str) -> Option<Imp> {
    fn all(d: &Drying) -> Vec<Res> {
        d.groups.iter().flat_map(|g| g.resources.clone()).collect()
    }
    /// Those of `from` the io and type arguments let through, appended to the list
    fn select(cf: &FrameRef, from: &[Res], args: &[i32], list: i32) -> Result<Object, Fail> {
        let mut out: Vec<Res> = from.to_vec();
        for i in args {
            let o = cf.get(*i);
            let class = match &o {
                Object::Userdata(u) => u.class().name,
                _ => return Err(npe()),
            };
            match class {
                "zombie.entity.components.resources.ResourceIO" => {
                    // ResourceIO.Any takes all
                    let io = io_arg(&o)?;
                    out.retain(|r| io == Some(ResourceIo::Any) || Some(r.io) == io);
                }
                TYPE if matches!(enum_name(&o, TYPE)?, Some("Item" | "Any")) => {}
                CHANNEL if enum_name(&o, CHANNEL)? == Some("NO_CHANNEL") => {}
                _ => out.clear(),
            }
        }
        let v = cf.get(list);
        let more = out.into_iter().map(ud);
        list_arg(&v)?.0.borrow_mut().extend(more);
        Ok(v)
    }
    Some(match name {
        // getResources(), getResources(List, ResourceIO | ResourceType | ResourceChannel[, ...])
        "getResources" => |s, _, cf, n| {
            let given = want_one_of(n, &[0, 2, 3])?;
            let slots = all(&*rack(s, cf, 0)?);
            if given == 0 {
                return ret(cf, resource_list(&slots));
            }
            list_arg(&cf.get(1))?.0.borrow_mut().clear();
            let args = if given == 2 { &[2][..] } else { &[2, 3] };
            let v = select(cf, &slots, args, 1)?;
            ret(cf, v)
        },
        "getResourcesFromGroup" => |s, _, cf, n| {
            let given = want_one_of(n, &[3, 4])?;
            let name = string_arg(cf, 1)?;
            let d = rack(s, cf, 0)?;
            let g = d.group(name.as_deref());
            if g.is_none() && name.is_some() {
                return ret(cf, cf.get(2));
            }
            let slots = g.map_or(&[][..], |g| &g.resources);
            list_arg(&cf.get(2))?.0.borrow_mut().clear();
            let args = if given == 3 { &[3][..] } else { &[3, 4] };
            let v = select(cf, slots, args, 2)?;
            ret(cf, v)
        },
        "getResourceGroup" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let d = rack(s, cf, 0)?;
            ret_opt(cf, d.group(name.as_deref()).cloned())
        },
        "getResourcesForGroup" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let d = rack(s, cf, 0)?;
            let g = d.group(name.as_deref());
            ret(cf, g.map_or(Object::Nil, |g| resource_list(&g.resources)))
        },
        // getResource(String), getResource(int)
        "getResource" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let slots = all(&*rack(s, cf, 0)?);
            let r = if matches!(cf.get(1), Object::Number(_)) {
                let i = usize::try_from(int_arg(cf, 1)?).ok();
                i.and_then(|i| slots.get(i))
            } else {
                let id = string_arg(cf, 1)?.ok_or_else(npe)?;
                slots.iter().find(|r| java::equals_ignore_case(&r.id, &id))
            };
            ret(cf, slot_or_nil(r))
        },
        "getResourceIndex" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = own::<ResourceItem>(&cf.get(1))?;
            let slots = all(&*rack(s, cf, 0)?);
            let i = slots.iter().position(|o| Rc::ptr_eq(o, &r));
            ret_int(cf, i.map_or(-1, |i| i as i32))
        },
        "getResourceCount" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, all(&*rack(s, cf, 0)?).len() as i32)
        },
        _ => return None,
    })
}

/// zombie.entity.components.crafting.CraftLogic
pub(super) fn logic_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$d:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let $d = rack(s, cf, 0)?;
                let v = $body;
                $ret(cf, v)
            }
        };
    }
    Some(match name {
        "getStartMode" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = enum_field(s, "zombie.entity.components.crafting.StartMode", "Manual");
            ret(cf, v)
        },
        "isRunning" => get!(ret_bool, |d| d.is_running()),
        "isStartRequested" => get!(ret_bool, |d| d.start_requested.get()),
        "isStopRequested" => get!(ret_bool, |d| d.stop_requested.get()),
        "isDoAutomaticCraftCheck" => get!(ret_bool, |_d| false),
        "getRequestingPlayer" => get!(ret, |d| {
            use crate::zombie::lua::exposed_player::object;
            let p = d.requesting_player.borrow().as_ref().map(object);
            p.unwrap_or(Object::Nil)
        }),
        "getActiveCraftCount" => get!(ret_int, |d| d.running.borrow().len() as i32),
        "getInputsGroupName" => get!(ret_str, |d| d.logic.inputs_group.as_deref()),
        "getOutputsGroupName" => get!(ret_str, |d| d.logic.outputs_group.as_deref()),
        "getActionAnimOverride" => get!(ret_str, |d| d.logic.action_anim.as_deref()),
        "getRecipeTagQuery" => get!(ret_str, |d| d.logic.recipe_tag_query.as_deref()),
        "getInputResources" => get!(ret, |d| resource_list(d.inputs())),
        "getOutputResources" => get!(ret, |d| resource_list(d.outputs())),
        "getFreeOutputSlotCount" => get!(ret_int, |d| d.free_output_slots()),
        // getRecipes(), getRecipes(ArrayList)
        "getRecipes" => |s, _, cf, n| {
            let given = want_one_of(n, &[0, 1])?;
            let d = rack(s, cf, 0)?;
            let all = manager::recipes(s, d.recipes.clone());
            if given == 0 {
                return ret(cf, as_list(all));
            }
            let v = cf.get(1);
            *list_arg(&v)?.0.borrow_mut() = all;
            ret(cf, v)
        },
        "getCurrentRecipe" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let d = rack(s, cf, 0)?;
            ret(cf, recipe_object(s, d.test.recipe()))
        },
        "setRecipe" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 1)?;
            rack(s, cf, 0)?.set_recipe(s, r)?;
            Ok(0)
        },
        "getPossibleRecipe" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let r = rack(s, cf, 0)?.possible_recipe(s, t)?;
            ret(cf, recipe_object(s, r))
        },
        "getProgress" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let d = rack(s, cf, 0)?;
            let data = match cf.get(1) {
                Object::Nil => None,
                o => Some(own::<RecipeData>(&o)?),
            };
            let v = d.progress(s, data.as_deref())?;
            ret(cf, Object::Number(v))
        },
        "canStart" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let player = player_arg(cf, 1)?.is_some();
            let v = rack(s, cf, 0)?.can_start(s, t, player)?;
            ret_bool(cf, v)
        },
        "canStartWithInventoryItems" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let player = player_arg(cf, 1)?.is_some();
            let items = match cf.get(2) {
                Object::Nil => Vec::new(),
                o => values(&*list_arg(&o)?),
            };
            let v = rack(s, cf, 0)?.can_start_with(s, t, player, &items)?;
            ret_bool(cf, v)
        },
        "willInputsAccommodate" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let items = match cf.get(1) {
                Object::Nil => Vec::new(),
                o => values(&*list_arg(&o)?),
            };
            let v = rack(s, cf, 0)?.will_inputs_accommodate(s, &items)?;
            ret_bool(cf, v)
        },
        "start" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let player = manager::player_of(&cf.get(1))?;
            let d = rack(s, cf, 0)?;
            if d.is_using(player.is_some())? {
                d.start_requested.set(true);
                *d.requesting_player.borrow_mut() = player;
            }
            Ok(0)
        },
        // stop(IsoPlayer), stop(IsoPlayer, boolean force)
        "stop" => |s, _, cf, n| {
            let force = want_one_of(n, &[1, 2])? == 2 && bool_arg(cf, 2)?;
            let player = manager::player_of(&cf.get(1))?;
            let d = rack(s, cf, 0)?;
            if force || d.is_using(player.is_some())? {
                d.stop_requested.set(true);
                *d.requesting_player.borrow_mut() = player;
            }
            Ok(0)
        },
        // doProgressTooltip(Layout, Resource, CraftRecipeData)
        "doProgressTooltip" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let layout = own::<LayoutObject>(&cf.get(1))?;
            let data = match cf.get(3) {
                Object::Nil => None,
                o => Some(own::<RecipeData>(&o)?),
            };
            rack(s, cf, 0)?.progress_tooltip(s, &layout, data.as_ref())?;
            Ok(0)
        },
        _ => return None,
    })
}
