//! zombie.entity.components.crafting.recipe.CraftRecipeManager: which recipes a query gives, whether a character may
//! craft one, whether an item satisfies a line and what the craft takes from it or puts in it.
//!
//! NOT PORTED: the resources of a workbench, the energy of an item (no item script of the game has one), the list of
//! all recipes written to a file, IsoGameCharacter.tooDarkToRead (the light on the character's square).
use std::collections::HashSet;
use std::rc::Rc;

use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTableImpl, LuaValue};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{rstr, Object, TableRef};
use crate::zombie::characters::player_craft_history::CraftHistoryEntry;
use crate::zombie::entity::components::resources::resource_type::ResourceType;
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{script_complex, script_str};
use crate::zombie::lua::exposed_inventory_item::{bag_container_of, item_arg};
use crate::zombie::lua::exposed_item_container::items_of;
use crate::zombie::lua::exposed_methods::{
    npe, ret, ret_bool, string_arg, type_error, ud, want_args, ArrayListObject,
};
use crate::zombie::lua::exposed_player::{has_trait, mod_data, object, IsoPlayerObject};
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::fluid_container::{create_into, take_from, CreateFlags};
use crate::zombie::lua::item_place::{
    container_of, hand, item_of, loose_item, not_ported, read_item, set_hand,
};
use crate::zombie::lua::item_uses::{current_uses, max_uses, set_current_uses};
use crate::zombie::lua::new_game_player::{client, create_item, perk_level};

use super::data::Cache;
use super::item_ops as ops;
use super::script_objects::{
    in_flag, input_info, io_object, out_flag, output_info, recipe_arg, recipe_info,
    recipe_list_arg, recipe_object, required_skill_arg, InputInfo, Io, OutputInfo, RecipeInfo,
};
use super::{as_list, list_arg, own, position, same, scripts, values, Js, Value};

const MANAGER: &str = "zombie.entity.components.crafting.recipe.CraftRecipeManager";
const FLOAT_EPSILON: f32 = 1.0e-5;

type Player = Rc<IsoPlayerObject>;

/// The character of a Lua value; None for nil.
pub(in crate::zombie::lua) fn player_of(o: &Object) -> Result<Option<Player>, Fail> {
    match o {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            let p = u.as_any().downcast_ref::<IsoPlayerObject>();
            let p = p.and_then(|p| p.inventory.owner.upgrade());
            p.map(Some).ok_or_else(|| type_error("IsoGameCharacter", o))
        }
        o => Err(type_error("IsoGameCharacter", o)),
    }
}

// ---- the tags ----

/// zombie.util.TaggedObjectManager over the recipes: the tags in the order they were met, each recipe's as indexes
pub(super) struct Tags {
    registered: Vec<String>,
    of_recipe: Vec<HashSet<usize>>,
}

impl Tags {
    /// TaggedObjectManager.registerObjectsFromBackingList
    fn new(s: &Js) -> Result<Tags, Fail> {
        let mut tags = Tags {
            registered: vec!["untagged".to_string()],
            of_recipe: Vec::new(),
        };
        for r in &scripts(s)?.craft_recipes {
            let mut set = HashSet::new();
            for t in &r.category_tags {
                set.insert(tags.index(t));
            }
            if set.is_empty() {
                set.insert(0);
            }
            tags.of_recipe.push(set);
        }
        Ok(tags)
    }

    fn index(&mut self, tag: &str) -> usize {
        let tag = java::trim(tag).to_lowercase();
        match self.registered.iter().position(|t| *t == tag) {
            Some(i) => i,
            None => {
                self.registered.push(tag);
                self.registered.len() - 1
            }
        }
    }

    /// The tags before the first `-` and those after it; `register`: one never met is added, else it is ignored
    fn sides(&mut self, query: &str, register: bool) -> [HashSet<usize>; 2] {
        let (white, black) = match query.split_once('-') {
            Some((w, b)) => (w, b.split('-').next().unwrap_or("")),
            None => (query, ""),
        };
        [white, black].map(|list| {
            let tags = list.split(';').filter(|t| !t.trim().is_empty());
            tags.filter_map(|t| {
                if register {
                    Some(self.index(t))
                } else {
                    let t = java::trim(t).to_lowercase();
                    self.registered.iter().position(|r| *r == t)
                }
            })
            .collect()
        })
    }

    fn filter(&self, [white, black]: &[HashSet<usize>; 2], source: &[usize]) -> Vec<usize> {
        let keep = |r: &&usize| {
            let of = &self.of_recipe[**r];
            (white.is_empty() || !of.is_disjoint(white)) && of.is_disjoint(black)
        };
        source.iter().filter(keep).copied().collect()
    }
}

fn with_tags<R>(s: &Js, f: impl FnOnce(&mut Tags) -> R) -> Result<R, Fail> {
    let mut tags = s.state.crafting.tags.borrow_mut();
    if tags.is_none() {
        *tags = Some(Tags::new(s)?);
    }
    Ok(f(tags.as_mut().ok_or_else(npe)?))
}

/// CraftRecipeManager.getAllRecipeTags
pub(super) fn all_recipe_tags(s: &Js) -> Result<Vec<String>, Fail> {
    with_tags(s, |t| t.registered.clone())
}

fn every(s: &Js) -> Result<Vec<usize>, Fail> {
    Ok((0..scripts(s)?.craft_recipes.len()).collect())
}

/// CraftRecipeManager.queryRecipes(String)
pub(super) fn query_recipes(s: &Js, query: &str) -> Result<Vec<usize>, Fail> {
    if query == "*" {
        return every(s);
    }
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let all = every(s)?;
    with_tags(s, |t| {
        let sides = t.sides(query, true);
        if sides.iter().all(HashSet::is_empty) {
            return Vec::new();
        }
        t.filter(&sides, &all)
    })
}

/// CraftRecipeManager.filterRecipeList
fn filter_recipe_list(s: &Js, filter: &str, source: &[usize]) -> Result<Vec<usize>, Fail> {
    if filter.trim().is_empty() {
        return Ok(source.to_vec());
    }
    if let Some(tag) = filter.strip_prefix('$') {
        let tag = tag.to_lowercase();
        return with_tags(s, |t| {
            let found: Vec<&str> = t.registered.iter().map(String::as_str).collect();
            let found: Vec<&str> = found.into_iter().filter(|r| r.contains(&tag)).collect();
            let query = found.join(";");
            // filterList: a query without tags leaves the cleared list
            if query.is_empty() {
                return source.to_vec();
            }
            let sides = t.sides(&query, false);
            if sides.iter().all(HashSet::is_empty) {
                return Vec::new();
            }
            t.filter(&sides, source)
        });
    }
    let mod_name = filter.strip_prefix('@');
    let text = mod_name.unwrap_or(filter).to_lowercase();
    let mut out = Vec::new();
    for r in source {
        let info = recipe_info(s, *r)?;
        let name = match mod_name {
            Some(_) => info.mod_name(s)?,
            None => info.translation_name.clone(),
        };
        if name.is_some_and(|n| n.to_lowercase().contains(&text)) {
            out.push(*r);
        }
    }
    Ok(out)
}

// ---- the character ----

/// zombie.characters.IsoPlayer.tooDarkToRead. PLACEHOLDER: never; the light of the character's square is the world
/// scene's.
pub(super) fn too_dark_to_read(_: &IsoPlayerObject) -> bool {
    false
}

/// CraftRecipeManager.getAllItemsFromContainers
pub(super) fn all_items_from_containers(
    containers: &[Value],
    items: &ArrayListObject,
) -> Result<(), Fail> {
    let mut all = Vec::new();
    for c in containers {
        all.extend(items_of(c)?.0.borrow().iter().cloned());
    }
    *items.0.borrow_mut() = all;
    Ok(())
}

/// IsoGameCharacter.isRecipeKnown(CraftRecipe, ignoreSandbox)
pub(super) fn is_recipe_known(
    s: &Js,
    p: &Player,
    r: &RecipeInfo,
    ignore_sandbox: bool,
) -> Result<bool, Fail> {
    if !ignore_sandbox && crate::zombie::lua::new_game_player::see_not_learnt_recipe(s) {
        return Ok(true);
    }
    Ok(crate::zombie::lua::new_game_player::is_recipe_actually_known(p, r))
}

/// CraftRecipe.hasPlayerLearned
pub(super) fn has_player_learned_recipe(s: &Js, recipe: usize, p: &Player) -> Result<bool, Fail> {
    let r = recipe_info(s, recipe)?;
    Ok(!r.need_to_be_learn || is_recipe_known(s, p, &r, false)?)
}

/// CraftRecipeManager.isValidRecipeForCharacter
pub(super) fn is_valid_recipe_for_character(
    s: &Js,
    recipe: usize,
    p: &Player,
    containers: Option<&[Value]>,
) -> Result<bool, Fail> {
    let r = recipe_info(s, recipe)?;
    // validateHasRequiredSkill
    for skill in r.skill_required.iter().flatten() {
        if perk_level(p, skill.perk) < skill.level {
            let Some(containers) = containers else {
                return Ok(false);
            };
            if !validate_benefit_from_recipe_at_hand(s, recipe, p, Some(containers))? {
                return Ok(false);
            }
        }
    }
    Ok(!r.need_to_be_learn || is_recipe_known(s, p, &r, true)?)
}

/// CraftRecipe.couldBenefitFromRecipeAtHand
pub(super) fn could_benefit_from_recipe_at_hand(r: &RecipeInfo, p: &Player) -> bool {
    let skills = r.skill_required.as_deref().unwrap_or_default();
    r.need_to_be_learn
        && crate::zombie::lua::new_game_player::is_recipe_actually_known(p, r)
        && !skills.is_empty()
        && skills.iter().all(|s| s.level - perk_level(p, s.perk) <= 1)
}

/// CraftRecipe.canBenefitFromRecipeAtHand
pub(super) fn can_benefit_from_recipe_at_hand(
    s: &Js,
    recipe: usize,
    p: &Player,
) -> Result<bool, Fail> {
    let r = recipe_info(s, recipe)?;
    Ok(!too_dark_to_read(p) && could_benefit_from_recipe_at_hand(&r, p))
}

/// CraftRecipe.validateBenefitFromRecipeAtHand with hasRecipeAtHand
pub(super) fn validate_benefit_from_recipe_at_hand(
    s: &Js,
    recipe: usize,
    p: &Player,
    containers: Option<&[Value]>,
) -> Result<bool, Fail> {
    if !can_benefit_from_recipe_at_hand(s, recipe, p)? {
        return Ok(false);
    }
    let r = recipe_info(s, recipe)?;
    let inventory: Value = p.inventory.clone();
    let has = |c: &Value, name: &str, recursive| {
        Ok::<_, Fail>(recipe_item(s, c, name, p, recursive)?.is_some())
    };
    if let Some(meta) = &r.meta_recipe {
        if has(&inventory, meta, true)? {
            return Ok(true);
        }
    }
    let Some(containers) = containers else {
        return has(&inventory, r.name(), true);
    };
    for c in containers {
        if has(c, r.name(), false)? {
            return Ok(true);
        }
        if let Some(meta) = &r.meta_recipe {
            if has(c, meta, false)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// ItemContainer.getRecipeItem (and hasRecipe, which only asks whether there is one): the first thing to read that
/// teaches the recipe
pub(super) fn recipe_item(
    s: &Js,
    c: &Value,
    recipe: &str,
    p: &Player,
    recursive: bool,
) -> Result<Option<Value>, Fail> {
    recipe_item_in(s, c, recipe, p, recursive, 0, &mut Vec::new())
}

fn recipe_item_in(
    s: &Js,
    c: &Value,
    recipe: &str,
    p: &Player,
    recursive: bool,
    depth: i32,
    visited: &mut Vec<Value>,
) -> Result<Option<Value>, Fail> {
    visited.push(c.clone());
    if too_dark_to_read(p) {
        return Ok(None);
    }
    let illiterate = has_trait(p, &["illiterate"]);
    for item in values(&*items_of(c)?) {
        let teaches = ops::script(s, &item, |i, script| match &i.kind {
            ItemKind::Literature(l) => {
                crate::zombie::lua::item_tooltip::learned_recipes(i, l, script)
                    .is_some_and(|l| l.iter().any(|r| r == recipe))
            }
            _ => false,
        })?;
        if teaches && (!illiterate || ops::item_has_tag(s, &item, "base:picturebook")?) {
            return Ok(Some(item));
        }
        if recursive && depth < 16 {
            if let Some(bag) = bag_container_of(&item)? {
                if position(visited, &bag).is_none() {
                    let found = recipe_item_in(s, &bag, recipe, p, true, depth + 1, visited)?;
                    if found.is_some() {
                        return Ok(found);
                    }
                }
            }
        }
    }
    Ok(None)
}

/// IsoPlayer.isFavouriteRecipe
pub(super) fn is_favourite_recipe(s: &Js, p: &Player, recipe: usize) -> Result<bool, Fail> {
    let name = super::logic::favourite_mod_data_string(recipe_info(s, recipe)?.name());
    let v = KahluaTableImpl::rawget(&mod_data(p), &Object::str(&name)).map_err(Fail::Lua)?;
    Ok(matches!(v, Object::Boolean(true)))
}

/// CraftRecipe.isSmithing: a skill it asks for or teaches is Blacksmith, or its category
pub(super) fn is_smithing(r: &RecipeInfo) -> bool {
    let skill = |p: &str| p == "Blacksmith";
    r.skill_required.iter().flatten().any(|s| skill(s.perk))
        || r.xp_award.iter().flatten().any(|a| skill(a.perk))
        || r.category.as_deref() == Some("Blacksmithing")
}

/// CraftRecipe.addXP
pub(super) fn add_recipe_xp(
    s: &Js,
    t: &mut KahluaThread,
    recipe: usize,
    p: &Player,
) -> Result<(), Fail> {
    let show = crate::zombie::lua::exposed_core::bool_option(s, "optionShowCraftingXp");
    let r = recipe_info(s, recipe)?;
    for a in r.xp_award.iter().flatten() {
        crate::zombie::lua::exposed_xp::add_xp(s, t, p, a.perk, a.amount as f32, true, show)?;
    }
    Ok(())
}

/// zombie.characters.PlayerCraftHistory.getCraftHistoryFor
pub(super) fn craft_history_for(
    p: &crate::zombie::characters::iso_player::IsoPlayer,
    recipe: &str,
) -> CraftHistoryEntry {
    let of = p.craft_history.craft_history.get(recipe);
    of.map_or(
        CraftHistoryEntry {
            craft_count: 0,
            last_craft_time: 0.0,
        },
        |e| CraftHistoryEntry {
            craft_count: e.craft_count,
            last_craft_time: e.last_craft_time,
        },
    )
}

/// zombie.characters.PlayerCraftHistory.addCraftHistoryCraftedEvent
pub(super) fn add_craft_history(p: &Player, recipe: &str) {
    let mut player = p.player.borrow_mut();
    let hours = player.hours_survived;
    player.craft_history.add_crafted_event(recipe, hours);
}

// ---- an item for a line ----

/// `table.rawget(key)` as a table
fn table_in(t: &TableRef, key: &Object) -> Result<Option<TableRef>, Fail> {
    match KahluaTableImpl::rawget(t, key).map_err(Fail::Lua)? {
        Object::Table(t) => Ok(Some(t)),
        _ => Ok(None),
    }
}

/// CraftRecipeManager.isCurrentCraftActionPending
fn is_current_craft_action_pending(p: &Player, action: &TableRef) -> Result<bool, Fail> {
    let started = KahluaTableImpl::rawget(action, &Object::str("craftStarted"));
    let current = crate::zombie::lua::timed_action::current_table(p)?;
    Ok(current.is_some_and(|t| Rc::ptr_eq(&t, action))
        && !matches!(started.map_err(Fail::Lua)?, Object::Boolean(true)))
}

/// CraftRecipeManager.itemGetQueuedAmount: what the crafts waiting in the character's queue will take of the item;
/// Float.MAX_VALUE when one takes all of it
pub(super) fn item_get_queued_amount(
    s: &Js,
    p: Option<&Player>,
    item: &Value,
    cache: Option<&Cache>,
) -> Result<f32, Fail> {
    let Some(p) = p else {
        return Ok(0.0);
    };
    let key = |k: &str| Object::str(k);
    let table = table_in(&s.env()?, &key("ISTimedActionQueue"))?.ok_or_else(npe)?;
    let queues = table_in(&table, &key("queues"))?.ok_or_else(npe)?;
    let Some(queue) = table_in(&queues, &object(p))? else {
        return Ok(0.0);
    };
    let Some(actions) = table_in(&queue, &key("queue"))? else {
        return Ok(0.0);
    };
    let mut amount = 0.0f32;
    for (_, action) in KahluaTableImpl::iterate_snapshot(&actions) {
        let Object::Table(action) = action else {
            continue;
        };
        let meta = action.borrow().metatable.clone().ok_or_else(npe)?;
        let ty = KahluaTableImpl::rawget(&meta, &key("Type")).map_err(Fail::Lua)?;
        if !matches!(ty, Object::String(v) if rstr(&v) == "ISHandcraftAction")
            || is_current_craft_action_pending(p, &action)?
        {
            continue;
        }
        let Some(inputs) = table_in(&action, &key("manualInputs"))? else {
            continue;
        };
        let recipe = KahluaTableImpl::rawget(&action, &key("craftRecipe")).map_err(Fail::Lua)?;
        for (index, list) in KahluaTableImpl::iterate_snapshot(&inputs) {
            let Object::Userdata(_) = &list else { continue };
            let list = values(&*own::<ArrayListObject>(&list)?);
            if list.len() != 1 || !same(&list[0], item) {
                continue;
            }
            let Object::Number(index) = index else {
                return Err(type_error("Double", &index));
            };
            let recipe = match &recipe {
                Object::Userdata(u) => super::script_objects::recipe_of(u),
                _ => None,
            };
            let recipe = recipe_info(s, recipe.ok_or_else(npe)?)?;
            let Some(io) = recipe.input_for_index(index as i32) else {
                continue;
            };
            let input = input_info(s, io)?;
            if let Some(from) = input.consume_from {
                let from = input_info(s, from)?;
                amount += match from.r#type() {
                    ResourceType::Fluid => from.amount(),
                    _ => (from.amount() as i32) as f32,
                };
                continue;
            }
            // consumesEntireItem
            if input.is_destroy()
                || (input.has_flag(in_flag!("DontReplace")) && super::data::replaces(s, item)?)
                || input.is_item_count()
            {
                return Ok(f32::MAX);
            }
            if !input.is_keep() {
                let mut n = input.int_amount() as f32;
                if input.is_variable() {
                    n *= cache.map_or(1.0, Cache::variable_ratio);
                }
                let n = if n > FLOAT_EPSILON {
                    f64::from(n).ceil() as f32
                } else {
                    0.0
                };
                let full_type = read_item(item, |i| Ok(i.full_type.clone()))?;
                amount += ((n * input.relative_scale(&full_type)) as i32) as f32;
            }
        }
    }
    Ok(amount)
}

/// CraftRecipeManager.isItemValidForInputScript (InputScript.canUseItem)
pub(super) fn can_use_item_info(
    s: &Js,
    t: &mut KahluaThread,
    input: &InputInfo,
    item: &Value,
    p: Option<&Player>,
) -> Result<bool, Fail> {
    Ok(input.r#type() == ResourceType::Item
        && consume_input_item(s, t, input, item, true, None, p)?)
}

pub(super) fn can_use_item(
    s: &Js,
    t: &mut KahluaThread,
    input: Io,
    item: &Value,
    p: Option<&Player>,
) -> Result<bool, Fail> {
    can_use_item_info(s, t, &*input_info(s, input)?, item, p)
}

/// CraftRecipeManager.getAllValidInputScriptsForItem
pub(super) fn all_valid_input_scripts(
    s: &Js,
    t: &mut KahluaThread,
    recipe: usize,
    item: &Value,
    p: Option<&Player>,
) -> Result<Vec<Io>, Fail> {
    let mut out = Vec::new();
    for io in &recipe_info(s, recipe)?.inputs {
        if can_use_item(s, t, *io, item, p)? {
            out.push(*io);
        }
    }
    Ok(out)
}

/// CraftRecipeManager.consumeInputItem(InputScript, InventoryItem, boolean, CacheData, IsoGameCharacter)
pub(super) fn consume_input_item(
    s: &Js,
    t: &mut KahluaThread,
    input: &InputInfo,
    item: &Value,
    test_only: bool,
    cache: Option<&Cache>,
    p: Option<&Player>,
) -> Result<bool, Fail> {
    if input.r#type() != ResourceType::Item {
        return Ok(false);
    }
    let uses = |item: &Value| read_item(item, |i| Ok(current_uses(i)));
    let mut success = consume_internal(s, t, input, item, cache, p)?;
    let queued = if success && test_only {
        item_get_queued_amount(s, p, item, cache)?
    } else {
        0.0
    };
    if test_only
        && success
        && (queued == f32::MAX || input.consume_from.is_none() && uses(item)? < queued as i32)
    {
        success = false;
    }
    let mut move_to_output = input.is_keep();
    if let (true, Some(from)) = (success, input.consume_from) {
        let from = input_info(s, from)?;
        match from.r#type() {
            ResourceType::Item => {
                success = consume_uses(s, &from, item, test_only, queued as i32)?;
                if success && !input.is_destroy() {
                    move_to_output = (uses(item)? as f32) < input.amount() + queued;
                }
            }
            ResourceType::Fluid => {
                success = consume_fluid(s, &from, input, item, test_only, cache, queued)?;
                if success {
                    let amount = read_item(item, |i| {
                        crate::zombie::lua::fluid_container::container_amount(i).ok_or_else(npe)
                    })?;
                    move_to_output = amount < input.amount() + queued;
                }
            }
            // an energy no item gives
            _ => success = false,
        }
    }
    if let (true, Some(to)) = (success, input.create_to) {
        success = create_to_item(s, &*output_info(s, to)?, item, test_only, queued)?;
    }
    if let Some(cache) = cache {
        if success {
            cache.move_to_outputs.set(move_to_output);
        } else {
            cache.soft_reset();
        }
    }
    Ok(success)
}

/// CraftRecipeManager.consumeInputItemInternal: the tests of the line on the item
fn consume_internal(
    s: &Js,
    t: &mut KahluaThread,
    input: &InputInfo,
    item: &Value,
    cache: Option<&Cache>,
    p: Option<&Player>,
) -> Result<bool, Fail> {
    if !input.contains_item(super::script_index(s, item)?)
        || !recipe_info(s, input.io.recipe)?.on_test_item(s, t, item, p)?
        || !input.passes_status_tests(s, t, item, p)?
    {
        return Ok(false);
    }
    if let Some(cache) = cache {
        cache.add_applied(item);
    }
    Ok(true)
}

/// (is a DrainableComboItem, getCurrentUses, getMaxUses)
fn drainable(s: &Js, item: &Value) -> Result<Option<(i32, i32)>, Fail> {
    if !read_item(item, |i| Ok(i.item_type == ItemType::Drainable))? {
        return Ok(None);
    }
    let uses = read_item(item, |i| Ok(current_uses(i)))?;
    Ok(Some((uses, max_uses(s, item)?)))
}

/// CraftRecipeManager.consumeInputItemUsesInternal
fn consume_uses(
    s: &Js,
    input: &InputInfo,
    item: &Value,
    test_only: bool,
    queued: i32,
) -> Result<bool, Fail> {
    let Some((uses, max)) = drainable(s, item)? else {
        return Ok(false);
    };
    if !input.contains_item(super::script_index(s, item)?)
        || (input.has_flag(in_flag!("IsFull")) && uses != max)
    {
        return Ok(false);
    }
    let amount = if input.amount() > 0.0 {
        input.amount() as i32
    } else {
        0
    };
    if uses < amount + queued {
        return Ok(false);
    }
    if !test_only && !input.is_keep() {
        set_current_uses(s, item, uses - amount)?;
    }
    Ok(true)
}

/// CraftRecipeManager.consumeInputFluidInternal
fn consume_fluid(
    s: &Js,
    input: &InputInfo,
    parent: &InputInfo,
    item: &Value,
    test_only: bool,
    cache: Option<&Cache>,
    queued: f32,
) -> Result<bool, Fail> {
    let required = input.amount() - cache.map_or(0.0, |c| c.fluid_consumed.get());
    let count = parent.is_item_count();
    let full = input.has_flag(in_flag!("IsFull"));
    let taken = take_from(s, item, |c| {
        if c.is_empty()
            || (full && !c.is_full())
            || (count && c.amount() < input.amount() + queued)
            || !input.is_fluid_match(s, c)?
        {
            return Ok(None);
        }
        let take = required.min((c.amount() - queued).max(0.0));
        if take < FLOAT_EPSILON {
            return Ok(None);
        }
        Ok(Some((take, !test_only && !input.is_keep())))
    })?;
    if let (Some(taken), Some(cache)) = (taken, cache) {
        cache.fluid_consumed.set(cache.fluid_consumed.get() + taken);
    }
    Ok(taken.is_some())
}

/// `getChance() < 1 && Rand.Next(0, 1) > getChance()`
fn by_chance(s: &Js, output: &OutputInfo) -> Result<bool, Fail> {
    Ok(output.chance() >= 1.0
        || client(s)?.rand_standard.borrow_mut().next_float(0.0, 1.0) <= output.chance())
}

/// The `+` line of an input or an output: createOutputItemUsesInternal, createOutputFluidInternal
fn create_to_item(
    s: &Js,
    output: &OutputInfo,
    item: &Value,
    test_only: bool,
    queued: f32,
) -> Result<bool, Fail> {
    match output.r#type() {
        ResourceType::Item => create_uses(s, output, item, test_only, queued as i32),
        ResourceType::Fluid => {
            let Some(fluid) = output.fluid() else {
                return Ok(false);
            };
            let flags = CreateFlags {
                force_empty: output.has_flag(out_flag!("ForceEmpty")),
                is_empty: output.has_flag(out_flag!("IsEmpty")),
                always_fill: output.has_flag(out_flag!("AlwaysFill")),
                respect_capacity: output.has_flag(out_flag!("RespectCapacity")),
            };
            let chance = || by_chance(s, output);
            create_into(
                s,
                item,
                fluid,
                output.amount(),
                &flags,
                queued,
                test_only,
                chance,
            )
        }
        _ => Ok(false),
    }
}

/// CraftRecipeManager.createOutputItemUsesInternal
fn create_uses(
    s: &Js,
    output: &OutputInfo,
    item: &Value,
    test_only: bool,
    queued: i32,
) -> Result<bool, Fail> {
    let Some((uses, max)) = drainable(s, item)? else {
        return Ok(false);
    };
    let mut uses = uses;
    let mut stored = (uses - queued).max(0);
    if stored > 0 && output.has_flag(out_flag!("ForceEmpty")) {
        stored = 0;
        if !test_only {
            set_current_uses(s, item, 0)?;
            uses = 0;
        }
    }
    if stored > 0 && output.has_flag(out_flag!("IsEmpty")) {
        return Ok(false);
    }
    let create = if output.amount() > 0.0 {
        output.amount() as i32
    } else {
        1
    };
    let mut amount = create.min(max - stored);
    if output.has_flag(out_flag!("AlwaysFill")) {
        amount = max - stored;
    }
    if amount <= 0 || (amount < create && output.has_flag(out_flag!("RespectCapacity"))) {
        return Ok(false);
    }
    if !test_only && by_chance(s, output)? {
        set_current_uses(s, item, (uses + amount).min(max))?;
    }
    Ok(true)
}

/// CraftRecipeManager.createOutputItem with createOutputItemInternal
pub(super) fn create_output_item(
    s: &Js,
    t: &mut KahluaThread,
    output: &OutputInfo,
    item: usize,
    cache: &Cache,
    character: Option<&Player>,
) -> Result<bool, Fail> {
    if output.r#type() != ResourceType::Item {
        return Ok(false);
    }
    if by_chance(s, output)? {
        let full_name = scripts(s)?.items[item].full_name();
        if let Some(made) = create_item(s, t, &full_name)? {
            let made = loose_item(made)?;
            cache.add_applied(&made);
            if output.has_flag(out_flag!("IsBlunt")) {
                ops::set_sharpness(&made, 0.0)?;
            }
            if output.has_flag(out_flag!("HasOneUse")) {
                set_current_uses(s, &made, 1)?;
            }
            if output.has_flag(out_flag!("HasNoUses")) || output.has_flag(out_flag!("SetActivated"))
            {
                set_current_uses(s, &made, 0)?;
            }
            if let (true, Some(p)) = (output.has_flag(out_flag!("EquipSecondary")), character) {
                let both = match (hand(p, true)?, hand(p, false)?) {
                    (Some(a), Some(b)) => same(&a, &b),
                    (None, None) => true,
                    _ => false,
                };
                if both {
                    set_hand(s, t, p, true, None)?;
                }
                set_hand(s, t, p, false, Some(&made))?;
            }
        }
    }
    if let (Some(to), Some(made)) = (output.create_to, cache.most_recent()) {
        create_to_item(s, &*output_info(s, to)?, &made, false, 0.0)?;
    }
    Ok(true)
}

// ---- small item operations of a craft ----

/// `getContainer() != null || getWorldItem() != null && getWorldObjectIndex() != -1`
pub(super) fn is_somewhere(item: &Value) -> Result<bool, Fail> {
    Ok(container_of(item_of(item)?)?.is_some()
        || crate::zombie::lua::container_items::world_item(item)?
            .is_some_and(|w| w.index.get() != usize::MAX))
}

/// InventoryItem.setCurrentUsesFrom
pub(super) fn set_current_uses_from(s: &Js, item: &Value, other: &Value) -> Result<(), Fail> {
    let uses = read_item(other, |i| Ok(current_uses(i)))?;
    let part = uses as f32 / max_uses(s, other)? as f32;
    set_current_uses(s, item, (part * max_uses(s, item)? as f32) as i32)
}

/// `setWeight(from.getWeight() / 2)` and `setActualWeight(from.getActualWeight() / 2)`: only the second is saved
pub(super) fn set_half_weight(s: &Js, item: &Value, from: &Value) -> Result<(), Fail> {
    let weight = ops::script(s, from, |i, script| {
        i.custom_weight.unwrap_or_else(|| {
            crate::zombie::inventory::item_picker_roll::script_actual_weight(script)
        })
    })?;
    ops::write(item, |i| i.custom_weight = Some(weight / 2.0f32))
}

/// `setName(name)` and `setCustomName(true)`, which also writes modData "customName"
pub(super) fn set_custom_name(item: &Value, name: String) -> Result<(), Fail> {
    ops::write(item, |i| {
        let key = LuaValue::String("customName".into());
        ops::set_mod_data(i, key, LuaValue::String("true".into()));
        i.name = Some(name);
        i.custom_name = true;
    })
}

/// InventoryItem.getStaticModel, and HandWeapon's own
pub(in crate::zombie::lua) fn static_model(s: &Js, item: &Value) -> Result<Option<String>, Fail> {
    ops::script(s, item, |i, script| {
        if let ItemKind::Weapon(w) = &i.kind {
            if let Some(list) = script_complex(script, "weaponspritesbyindex") {
                if i.model_index != -1 {
                    let of = java::split_char(list, ';').into_iter().map(java::trim);
                    return of.map(str::to_string).nth(i.model_index as usize);
                }
            }
            let own = script_str(script, "staticModel").or(w.weapon_sprite.as_deref());
            return own
                .or(script_str(script, "weaponSprite"))
                .map(str::to_string);
        }
        if i.activated {
            if let Some(on) = script_str(script, "staticModelOn") {
                return Some(on.to_string());
            }
        }
        if let Some(v) = crate::zombie::lua::item_tooltip::mod_text_of(i, "staticModel") {
            return Some(v.to_string());
        }
        if let Some(list) = script_complex(script, "staticmodelsbyindex") {
            if i.model_index != -1 {
                let of = java::split_char(list, ';').into_iter().map(java::trim);
                return of.map(str::to_string).nth(i.model_index as usize);
            }
        }
        script_str(script, "staticModel").map(str::to_string)
    })
}

/// zombie.scripting.objects.Item.researchRecipes
pub(super) fn research_recipes(s: &Js, item: &Value, p: &Player) -> Result<(), Fail> {
    let found = crate::zombie::lua::item_tooltip::researchable_recipes(s, item, p)?;
    for r in found {
        let r = recipe_info(s, r)?;
        crate::zombie::lua::new_game_player::learn_recipe_named(s, p, r.name())?;
        // HaloTextHelper.addGoodText of a character already in the world: NOT PORTED
    }
    Ok(())
}

/// An ItemTag argument, by its name.
pub(super) fn item_tag_arg(o: &Object) -> Result<String, Fail> {
    match o {
        Object::Userdata(u) => Ok(u.java_to_string()),
        Object::Nil => Err(npe()),
        o => Err(type_error("ItemTag", o)),
    }
}

/// HandcraftLogic.findCraftSurface
fn find_craft_surface(s: &Js, p: &Player, radius: i32) -> Result<Object, Fail> {
    crate::zombie::lua::exposed_player::craft_surface_near(s, p, radius)
}

/// CraftRecipeManager.getUniqueRecipeItems: the recipes the character can craft with the item, now
fn unique_recipe_items(
    s: &Js,
    t: &mut KahluaThread,
    item: &Value,
    p: &Player,
    containers: &[Value],
) -> Result<Vec<usize>, Fail> {
    let all = query_recipes(s, "InHandCraft;AnySurfaceCraft;")?;
    let logic = super::logic::HandcraftLogic::new(s, t, p.clone(), find_craft_surface(s, p, 2)?)?;
    logic.set_containers_for(s, t, containers)?;
    let mut out = Vec::new();
    for r in all {
        if is_valid_recipe_for_character(s, r, p, Some(containers))?
            && !all_valid_input_scripts(s, t, r, item, Some(p))?.is_empty()
            && recipe_info(s, r)?.on_test_item(s, t, item, Some(p))?
        {
            logic.set_recipe_from_context_click(s, t, r, item)?;
            if logic.can_perform_current_recipe(s, t)? {
                out.push(r);
            }
        }
    }
    Ok(out)
}

pub(super) fn recipes(s: &Js, v: Vec<usize>) -> Vec<Object> {
    v.into_iter().map(|r| recipe_object(s, Some(r))).collect()
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != MANAGER {
        return None;
    }
    Some(match name {
        "queryRecipes" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let query = string_arg(cf, 0)?.unwrap_or_default();
            ret(cf, as_list(recipes(s, query_recipes(s, &query)?)))
        },
        // filterRecipeList(filter, listToPopulate[, sourceList])
        "filterRecipeList" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, false, 2)?;
            }
            let filter = string_arg(cf, 0)?.unwrap_or_default();
            let source = if n == 3 {
                recipe_list_arg(cf, 2)?
            } else {
                Some(every(s)?)
            };
            if let o @ Object::Userdata(_) = cf.get(1) {
                let list = list_arg(&o)?;
                list.0.borrow_mut().clear();
                if let Some(source) = source {
                    let found = recipes(s, filter_recipe_list(s, &filter, &source)?);
                    *list.0.borrow_mut() = found;
                }
            }
            ret(cf, cf.get(1))
        },
        "getAllRecipeTags" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let tags = all_recipe_tags(s)?;
            ret(cf, as_list(tags.iter().map(|t| Object::str(t)).collect()))
        },
        "getAllItemsFromContainers" => |_, _, cf, n| {
            want_args(n, false, 2)?;
            let containers = values(&*list_arg(&cf.get(0))?);
            all_items_from_containers(&containers, &*list_arg(&cf.get(1))?)?;
            ret(cf, cf.get(1))
        },
        "getAllValidItemsForRecipe" => |s, t, cf, n| {
            want_args(n, false, 4)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let p = player_of(&cf.get(3))?.ok_or_else(npe)?;
            let out = list_arg(&cf.get(2))?;
            for i in values(&*list_arg(&cf.get(1))?) {
                if !all_valid_input_scripts(s, t, r, &i, Some(&p))?.is_empty() {
                    out.0.borrow_mut().push(Object::Userdata(i));
                }
            }
            ret(cf, cf.get(2))
        },
        "getValidInputScriptForItem" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let p = player_of(&cf.get(2))?.ok_or_else(npe)?;
            let item = item_arg(cf, 1)?;
            for io in &recipe_info(s, r)?.inputs {
                if can_use_item(s, t, *io, &item, Some(&p))? {
                    return ret(cf, io_object(s, Some(*io))?);
                }
            }
            ret(cf, Object::Nil)
        },
        "getAllValidInputScriptsForItem" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let p = player_of(&cf.get(2))?.ok_or_else(npe)?;
            let mut out = Vec::new();
            for io in all_valid_input_scripts(s, t, r, &item_arg(cf, 1)?, Some(&p))? {
                out.push(io_object(s, Some(io))?);
            }
            ret(cf, as_list(out))
        },
        "isItemValidForRecipe" | "isItemToolForRecipe" => {
            |_, _, _, _| Err(not_ported("CraftRecipeManager.isItemValidForRecipe"))
        }
        // isValidRecipeForCharacter(CraftRecipe, IsoGameCharacter, CraftRecipeMonitor, ArrayList<ItemContainer>)
        "isValidRecipeForCharacter" => |s, _, cf, n| {
            want_args(n, false, 4)?;
            let Some(r) = recipe_arg(cf, 0)? else {
                return ret_bool(cf, false);
            };
            let containers = match cf.get(3) {
                Object::Nil => None,
                o => Some(values(&*list_arg(&o)?)),
            };
            let v = match player_of(&cf.get(1))? {
                Some(p) => is_valid_recipe_for_character(s, r, &p, containers.as_deref())?,
                None => true,
            };
            ret_bool(cf, v)
        },
        "hasPlayerLearnedRecipe" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let v = match player_of(&cf.get(1))? {
                Some(p) => has_player_learned_recipe(s, r, &p)?,
                None => false,
            };
            ret_bool(cf, v)
        },
        "hasPlayerRequiredSkill" => |_, _, cf, n| {
            want_args(n, false, 2)?;
            let skill = required_skill_arg(cf, 0)?;
            let v = match (skill, player_of(&cf.get(1))?) {
                (Some((perk, level)), Some(p)) => perk_level(&p, perk) >= level,
                _ => false,
            };
            ret_bool(cf, v)
        },
        "getUniqueRecipeItems" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let item = item_arg(cf, 0)?;
            let p = player_of(&cf.get(1))?.ok_or_else(npe)?;
            let containers = values(&*list_arg(&cf.get(2))?);
            let found = unique_recipe_items(s, t, &item, &p, &containers)?;
            // RecipeList: one list, cleared by each call
            let list = s.state.crafting.unique.clone();
            *list.0.borrow_mut() = recipes(s, found);
            ret(cf, ud(list))
        },
        _ => return None,
    })
}
