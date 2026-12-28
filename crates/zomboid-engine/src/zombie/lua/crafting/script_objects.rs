//! zombie.scripting.entity.components.crafting.CraftRecipe, InputScript and OutputScript as Lua values, with what their
//! OnPostWorldDictionaryInit resolves (the items, fluids and icons): the loaded scripts stay as they are, each is
//! resolved the first time it is asked for.
//!
//! NOT PORTED: the energies (no script of the game names one an item gives), ModInfo.getName of a mod's recipe.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

use crate::java;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::characters::body_damage::body_part_type::from_string;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::entity::components::crafting::fluid_match_mode::FluidMatchMode;
use crate::zombie::entity::components::crafting::input_flag::InputFlag;
use crate::zombie::entity::components::crafting::item_apply_mode::ItemApplyMode;
use crate::zombie::entity::components::crafting::output_flag::OutputFlag;
use crate::zombie::entity::components::crafting::recipe::output_mapper::OutputMapper;
use crate::zombie::entity::components::resources::resource_type::ResourceType;
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{script_bool, script_float, script_str};
use crate::zombie::lua::exposed_game::{item_object, ItemObject};
use crate::zombie::lua::exposed_inventory_item::{item_arg, try_get_texture};
use crate::zombie::lua::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, string_arg_nn,
    type_error, ud, want_args, ArrayListObject,
};
use crate::zombie::lua::exposed_player::IsoPlayerObject;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::fluid_container::{
    all_fluids, fluid_object, get_fluid, is_empty_or_full, FluidFilter, Live,
};
use crate::zombie::lua::instance_item::{normal_texture, texture_value};
use crate::zombie::lua::item_place::read_item;
use crate::zombie::lua::new_game_player::{client, perk_level, PERKS};
use crate::zombie::scripting::entity::components::crafting::craft_recipe::{
    CraftRecipe, IoScript, RequiredSkill,
};
use crate::zombie::scripting::entity::components::crafting::input_script::InputScript;
use crate::zombie::scripting::entity::components::crafting::output_script::{
    MapperRef, OutputScript,
};
use crate::zombie::scripting::objects::timed_action_script::TimedActionScript;
use crate::zombie::scripting::script_manager::{GameEntityScript, ScriptManager};

use super::item_ops as ops;
use super::manager;
use super::{as_list, enum_field, enum_name, java_class, own, scripts, Js, Value};

const RECIPE: &str = "zombie.scripting.entity.components.crafting.CraftRecipe";
const INPUT: &str = "zombie.scripting.entity.components.crafting.InputScript";
const OUTPUT: &str = "zombie.scripting.entity.components.crafting.OutputScript";
const SKILL: &str = "zombie.scripting.entity.components.crafting.CraftRecipe$RequiredSkill";
const GROUP: &str = "zombie.scripting.objects.CraftRecipeGroup";
const TIMED_ACTION: &str = "zombie.scripting.objects.TimedActionScript";
const MAPPER: &str = "zombie.entity.components.crafting.recipe.OutputMapper";
const INPUT_FLAG: &str = "zombie.entity.components.crafting.InputFlag";
const OUTPUT_FLAG: &str = "zombie.entity.components.crafting.OutputFlag";
const RESOURCE_TYPE: &str = "zombie.entity.components.resources.ResourceType";

/// The ordinal of a constant, checked when the port is compiled.
pub(super) const fn ordinal(names: &[&str], name: &str) -> usize {
    let mut i = 0;
    while i < names.len() {
        let (a, b) = (names[i].as_bytes(), name.as_bytes());
        let mut j = 0;
        while a.len() == b.len() && j < a.len() && a[j] == b[j] {
            j += 1;
        }
        if a.len() == b.len() && j == a.len() {
            return i;
        }
        i += 1;
    }
    panic!("no such constant")
}

/// An InputFlag by its name.
macro_rules! in_flag {
    ($name:literal) => {{
        use crate::zombie::entity::components::crafting::input_flag as f;
        const F: f::InputFlag = f::InputFlag(
            $crate::zombie::lua::crafting::script_objects::ordinal(&f::NAMES, $name),
        );
        F
    }};
}
/// An OutputFlag by its name.
macro_rules! out_flag {
    ($name:literal) => {{
        use crate::zombie::entity::components::crafting::output_flag as f;
        const F: f::OutputFlag = f::OutputFlag(
            $crate::zombie::lua::crafting::script_objects::ordinal(&f::NAMES, $name),
        );
        F
    }};
}
pub(super) use {in_flag, out_flag};

/// A line of a recipe: its place in `ioLines`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Io {
    pub recipe: usize,
    pub line: usize,
}

/// `itemScriptCache` with the place of each item in it
type Items = (Rc<Vec<usize>>, Rc<HashMap<usize, usize>>);

/// What the crafting window keeps of the scripts.
#[derive(Default)]
pub struct CraftingState {
    recipes: RefCell<HashMap<usize, Rc<RecipeInfo>>>,
    inputs: RefCell<HashMap<Io, Rc<InputInfo>>>,
    outputs: RefCell<HashMap<Io, Rc<OutputInfo>>>,
    recipe_objects: RefCell<HashMap<usize, Rc<RecipeObject>>>,
    io_objects: RefCell<HashMap<Io, Object>>,
    /// The items a `*` line takes: all, those with a fluid container, the drainables
    any: RefCell<HashMap<AnyItem, Items>>,
    fluids: RefCell<Option<Rc<Vec<String>>>>,
    pub(super) tags: RefCell<Option<manager::Tags>>,
    /// SpriteConfigManager.objectInfosList
    pub(super) object_infos: RefCell<Option<Rc<Vec<Rc<super::build::ObjectInfo>>>>>,
    /// CraftRecipeManager.RecipeList
    pub(super) unique: Rc<ArrayListObject>,
    pub(super) drying: super::drying::DryingState,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum AnyItem {
    All,
    Fluid,
    Drainable,
}

struct RecipeObject(usize);
java_class!(RecipeObject, RECIPE);
struct InputObject(Io);
java_class!(InputObject, INPUT);
struct OutputObject(Io);
java_class!(OutputObject, OUTPUT);
struct SkillObject(RequiredSkill);
java_class!(SkillObject, SKILL);
struct TimedActionObject(Arc<ScriptManager>, usize, usize);
java_class!(TimedActionObject, TIMED_ACTION);

impl TimedActionObject {
    fn get(&self) -> &TimedActionScript {
        &self.0.timed_actions[self.1][self.2]
    }
}

// ---- CraftRecipe ----

pub(super) struct RecipeInfo {
    scripts: Arc<ScriptManager>,
    index: usize,
    /// getScriptObjectFullType
    pub full_type: String,
    pub inputs: Vec<Io>,
    pub outputs: Vec<Io>,
}

/// The recipe of an index `recipe_info` already found.
fn recipe_at(scripts: &ScriptManager, i: usize) -> &CraftRecipe {
    let of_entity = || &scripts.entity_recipes[i - scripts.craft_recipes.len()];
    scripts.craft_recipes.get(i).unwrap_or_else(of_entity)
}

impl Deref for RecipeInfo {
    type Target = CraftRecipe;
    fn deref(&self) -> &CraftRecipe {
        recipe_at(&self.scripts, self.index)
    }
}

pub(super) fn recipe_info(s: &Js, recipe: usize) -> Result<Rc<RecipeInfo>, Fail> {
    if let Some(r) = s.state.crafting.recipes.borrow().get(&recipe) {
        return Ok(r.clone());
    }
    let scripts = scripts(s)?;
    let r = scripts.recipe(recipe).ok_or_else(npe)?;
    let of = |v: &[usize]| v.iter().map(|&line| Io { recipe, line }).collect();
    let info = Rc::new(RecipeInfo {
        full_type: r.get_script_object_full_type(),
        inputs: of(&r.inputs),
        outputs: of(&r.outputs),
        index: recipe,
        scripts: scripts.clone(),
    });
    let mut all = s.state.crafting.recipes.borrow_mut();
    all.insert(recipe, info.clone());
    Ok(info)
}

impl RecipeInfo {
    /// CraftRecipe.getName
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or_default()
    }
    /// CraftRecipe.getCategory
    pub fn category(&self) -> &str {
        match self.category.as_deref() {
            Some(c) if !c.trim().is_empty() => c,
            _ => "Miscellaneous",
        }
    }
    fn lines(&self, of: impl Fn(&IoScript) -> bool) -> Vec<Io> {
        let recipe = self.index;
        let lines = self.io_lines.iter().enumerate().filter(|(_, l)| of(l));
        lines.map(|(line, _)| Io { recipe, line }).collect()
    }
    /// The inputs with their `+` and `-` lines
    pub fn input_lines(&self, _: &Js) -> Result<Vec<Io>, Fail> {
        Ok(self.lines(|l| matches!(l, IoScript::Input(_))))
    }
    pub fn output_lines(&self, _: &Js) -> Result<Vec<Io>, Fail> {
        Ok(self.lines(|l| matches!(l, IoScript::Output(_))))
    }
    /// CraftRecipe.getIOForIndex, when it is an input
    pub fn input_for_index(&self, index: i32) -> Option<Io> {
        let line = usize::try_from(index).ok()?;
        let recipe = self.index;
        matches!(self.io_lines.get(line)?, IoScript::Input(_)).then_some(Io { recipe, line })
    }
    pub fn has_tag_value(&self, tag: &str) -> Result<bool, Fail> {
        Ok(self.has_tag(tag))
    }
    /// CraftRecipe.getModName
    pub fn mod_name(&self, s: &Js) -> Result<Option<String>, Fail> {
        let id = self.mod_id.as_deref().unwrap_or_default();
        if id == "pz-vanilla" {
            return Ok(Some("Project Zomboid".to_string()));
        }
        let mods = crate::zombie::modding::loaded_mods::of(s.loader.borrow().game_root());
        Ok(Some(mods.name(id).unwrap_or("<unknown_mod>").to_string()))
    }
    pub fn is_any_surface(&self) -> bool {
        self.has_tag("AnySurfaceCraft")
    }
    /// CraftRecipe.requiresSpecificWorkstation
    pub fn requires_specific_workstation(&self) -> bool {
        let anywhere = ["InHandCraft", "AnySurfaceCraft", "EntityRecipe", "Outdoors"];
        !self.category_tags.is_empty() && !anywhere.iter().any(|t| self.has_tag(t))
    }
    /// CraftRecipe.getHighestRelevantSkillLevel
    pub fn highest_relevant_skill_level(&self, p: &IsoPlayerObject, auto_learn: bool) -> i32 {
        let skills = |v: &Option<Vec<RequiredSkill>>| -> Vec<&'static str> {
            v.iter().flatten().map(|s| s.perk).collect()
        };
        let mut perks = skills(&self.skill_required);
        perks.extend(self.xp_award.iter().flatten().map(|a| a.perk));
        if auto_learn {
            perks.extend(skills(&self.auto_learn_any));
            perks.extend(skills(&self.auto_learn_all));
        }
        perks.iter().map(|k| perk_level(p, k)).fold(0, i32::max)
    }
    /// CraftRecipe.getHighestRelevantSkill: of the skills it requires, the first of the highest level
    pub fn highest_relevant_skill(&self, p: &IsoPlayerObject) -> Option<&'static str> {
        let mut found = (-1, None);
        for skill in self.skill_required.iter().flatten() {
            let level = perk_level(p, skill.perk);
            if level > found.0 {
                found = (level, Some(skill.perk));
            }
        }
        found.1
    }
    /// CraftRecipe.getTime(IsoGameCharacter)
    pub fn time_for(&self, p: &IsoPlayerObject) -> i32 {
        let over =
            self.highest_relevant_skill_level(p, true) - self.get_highest_skill_requirement(false);
        if over <= 0 {
            self.time
        } else {
            self.time - over * (self.time / 20)
        }
    }
    /// CraftRecipe.characterHasRequiredSkills
    fn character_has_required_skills(&self, p: &IsoPlayerObject) -> bool {
        let mut skills = self.skill_required.iter().flatten();
        skills.all(|s| perk_level(p, s.perk) >= s.level)
    }
    /// CraftRecipe.getLuaCallString
    pub fn lua_call(&self, call: &str) -> Option<&str> {
        let calls = ["OnTest", "OnStart", "OnUpdate", "OnCreate", "OnFailed"];
        self.lua_calls[calls.iter().position(|c| *c == call)?].as_deref()
    }
    /// CraftRecipe.OnTestItem
    pub fn on_test_item(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        item: &Value,
        p: Option<&Rc<IsoPlayerObject>>,
    ) -> Result<bool, Fail> {
        let Some(name) = self.lua_call("OnTest") else {
            return Ok(true);
        };
        let Some(f) = crate::zombie::lua::container_items::function_object(s, name)? else {
            return Ok(true);
        };
        let p = p.map_or(Object::Nil, crate::zombie::lua::exposed_player::object);
        let args = [Object::Userdata(item.clone()), p];
        Ok(crate::zombie::lua::ui_input::pcall_boolean(t, &f, &args)?.unwrap_or(false))
    }
    /// `getTimedActionScript()`
    fn timed_action(&self) -> Option<TimedActionObject> {
        let want = self.timed_action_script.as_deref()?;
        let modules = self.scripts.timed_actions.iter().enumerate();
        for (m, of) in modules {
            let at = of
                .iter()
                .position(|a| want == format!("{}.{}", a.module, a.name));
            if let Some(i) = at {
                return Some(TimedActionObject(self.scripts.clone(), m, i));
            }
        }
        None
    }
    /// `getTimedActionScript().getProp1()` or getProp2; None without a script
    pub fn timed_action_prop(&self, _: &Js, one: bool) -> Result<Option<String>, Fail> {
        let action = self.timed_action();
        let action = action.as_ref().map(TimedActionObject::get);
        Ok(action.and_then(|a| {
            if one {
                a.prop1.clone()
            } else {
                a.prop2.clone()
            }
        }))
    }
}

/// CraftRecipe.getIconTexture: the script's icon, else the texture of its first output with one, else of its first
/// input's
pub(super) fn recipe_icon(s: &Js, recipe: usize) -> Result<Object, Fail> {
    let r = recipe_info(s, recipe)?;
    let mut icon = match &r.icon_name {
        Some(name) => try_get_texture(s, name)?,
        None => None,
    };
    for io in &r.outputs {
        if icon.is_none() {
            let o = output_info(s, *io)?;
            if let (ResourceType::Item, Some(i)) = (o.r#type(), o.result_items(s)?.first()) {
                icon = normal_texture(s, &r.scripts.items[*i])?;
            }
        }
    }
    for io in &r.inputs {
        if icon.is_none() {
            let input = input_info(s, *io)?;
            if let (ResourceType::Item, Some(i)) = (input.r#type(), input.items.first()) {
                icon = normal_texture(s, &r.scripts.items[*i])?;
            }
        }
    }
    if let Some(e) = r.scripts.entity_of_recipe(recipe) {
        icon = entity_icon(s, &r.scripts.entities[e], icon)?;
    }
    Ok(texture_value(s, icon.as_ref()))
}

/// CraftRecipeComponentScript.getIconTexture over the recipe's own: the entity style's, else the first tile's
fn entity_icon(
    s: &Js,
    e: &GameEntityScript,
    own: Option<TextureRef>,
) -> Result<Option<TextureRef>, Fail> {
    let client = client(s)?;
    let shared = |name: &str| {
        let mut textures = client.textures.borrow_mut();
        textures.get_shared_texture(&client.fs, Some(name))
    };
    let Some(ui) = &e.ui_config else {
        let tiles = e.sprite_config.as_ref().map(|c| &c.all_tile_names);
        let name = tiles.map(|t| t.first().map_or("default", String::as_str));
        return Ok(name.map_or(own, shared));
    };
    let scripts = scripts(s)?;
    let skin = scripts.xui_manager.get_skin(ui.xui_skin_name.as_deref());
    let Some(style) = skin.map(|k| k.get_entity_ui_style(ui.entity_style.as_deref())) else {
        return Ok(own);
    };
    let mut icon = None;
    for path in &style.icon_paths {
        match try_get_texture(s, path)? {
            Some(t) => icon = Some(t),
            None if icon.is_none() => icon = shared("media/inventory/Question_On.png"),
            None => {}
        }
    }
    Ok(icon.or(own))
}

/// CraftRecipeComponentScript.getIconTexture of an entity script by its full name
pub(super) fn icon_of_entity(s: &Js, name: &str) -> Result<Object, Fail> {
    let recipe = {
        let scripts = scripts(s)?;
        let mut all = scripts.entities.iter();
        let e = all.find(|e| format!("{}.{}", e.module, e.name) == name);
        e.and_then(|e| e.craft_recipe).ok_or_else(npe)?
    };
    recipe_icon(s, recipe)
}

// ---- CraftRecipeGroup ----

/// CraftRecipeGroup.OPEN_BOX, the only one
pub(super) fn group_object(s: &Js, id: Option<&str>) -> Object {
    id.map_or(Object::Nil, |_| enum_field(s, GROUP, "OPEN_BOX"))
}

/// CraftRecipeGroup.getTranslationName
pub(super) fn group_title(s: &Js, id: &str) -> Result<String, Fail> {
    let client = client(s)?;
    let name = format!("RecipeGroup_{id}");
    let v = client.translator.borrow().get_recipe_group_name(&name);
    Ok(v)
}

/// CraftRecipeGroup.getIconTexture
pub(super) fn group_icon(s: &Js, _: &str) -> Result<Object, Fail> {
    let client = client(s)?;
    let mut textures = client.textures.borrow_mut();
    let t = textures.get_shared_texture(&client.fs, Some("media/textures/Build_CrateWood.png"));
    drop(textures);
    Ok(texture_value(s, t.as_ref()))
}

// ---- the lines ----

pub(super) struct InputInfo {
    scripts: Arc<ScriptManager>,
    pub io: Io,
    /// getPossibleInputItems
    pub items: Rc<Vec<usize>>,
    rank: Rc<HashMap<usize, usize>>,
    /// The items by name, `items` in the original: those the amounts are read by
    names: Vec<String>,
    /// `fluidFilter`
    filter: FluidFilter,
    pub consume_from: Option<Io>,
    pub create_to: Option<Io>,
}

impl Deref for InputInfo {
    type Target = InputScript;
    fn deref(&self) -> &InputScript {
        recipe_at(&self.scripts, self.io.recipe).input(self.io.line)
    }
}

fn ranked(items: Vec<usize>) -> Items {
    let mut rank = HashMap::new();
    for (at, i) in items.iter().enumerate() {
        rank.entry(*i).or_insert(at);
    }
    (Rc::new(items), Rc::new(rank))
}

/// The items of a line that takes any.
fn any_items(s: &Js, which: AnyItem) -> Result<Items, Fail> {
    if let Some(v) = s.state.crafting.any.borrow().get(&which) {
        return Ok(v.clone());
    }
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let keep = |i: &usize| {
        let item = &shared.scripts.items[*i];
        match which {
            AnyItem::All => true,
            AnyItem::Fluid => item.fluid.is_some(),
            AnyItem::Drainable => is_type(item, ItemType::Drainable),
        }
    };
    let v = ranked(shared.all_items.iter().copied().filter(keep).collect());
    let mut all = s.state.crafting.any.borrow_mut();
    all.insert(which, v.clone());
    Ok(v)
}

/// Item.isItemType
fn is_type(item: &crate::zombie::scripting::item::Item, t: ItemType) -> bool {
    crate::zombie::inventory::item_picker_roll::script_item_type(item).is_ok_and(|of| of == t)
}

/// The input with what InputScript.OnPostWorldDictionaryInit resolves.
pub(super) fn input_info(s: &Js, io: Io) -> Result<Rc<InputInfo>, Fail> {
    if let Some(i) = s.state.crafting.inputs.borrow().get(&io) {
        return Ok(i.clone());
    }
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let scripts = &shared.scripts;
    let recipe = recipe_at(scripts, io.recipe);
    let input = recipe.input(io.line);
    let at = |line: Option<usize>| {
        line.map(|line| Io {
            recipe: io.recipe,
            line,
        })
    };
    let kind_of = |line: Option<usize>| {
        line.map(|l| match &recipe.io_lines[l] {
            IoScript::Input(i) => i.r#type,
            IoScript::Output(o) => o.r#type,
            IoScript::Null => ResourceType::Any,
        })
    };
    let linked = [
        kind_of(input.consume_from_item_script),
        kind_of(input.create_to_item_script),
    ];
    let mut names = Vec::new();
    let (items, rank) = if input.accepts_any_item {
        let has = |t| linked.contains(&Some(t));
        any_items(
            s,
            if input.flags.contains(in_flag!("ItemIsFluid")) || has(ResourceType::Fluid) {
                AnyItem::Fluid
            } else if input.flags.contains(in_flag!("ItemIsEnergy")) || has(ResourceType::Energy) {
                AnyItem::Drainable
            } else {
                AnyItem::All
            },
        )?
    } else {
        let mut items = Vec::new();
        for name in &input.loaded_items {
            let full = scripts.get_script(&shared.item_index, name);
            if let Some(i) = full.and_then(|f| shared.item_by_full_type.get(&f)) {
                if !names.contains(name) {
                    names.push(name.clone());
                    items.push(*i);
                }
            }
        }
        for tag in input.item_tags.iter().flatten() {
            for i in &shared.all_items {
                let item = &scripts.items[*i];
                if item.tags.contains(tag) && !names.contains(&item.full_name()) {
                    names.push(item.full_name());
                    items.push(*i);
                }
            }
        }
        ranked(items)
    };
    let info = Rc::new(InputInfo {
        scripts: scripts.clone(),
        io,
        items,
        rank,
        names,
        filter: FluidFilter::whitelist(&input.loaded_fluids, &input.categories),
        consume_from: at(input.consume_from_item_script),
        create_to: at(input.create_to_item_script),
    });
    let mut all = s.state.crafting.inputs.borrow_mut();
    all.insert(io, info.clone());
    Ok(info)
}

impl InputInfo {
    pub fn r#type(&self) -> ResourceType {
        self.r#type
    }
    pub fn amount(&self) -> f32 {
        self.amount
    }
    pub fn max_amount(&self) -> f32 {
        self.maxamount
    }
    pub fn int_amount(&self) -> i32 {
        self.amount as i32
    }
    pub fn int_max_amount(&self) -> i32 {
        self.maxamount as i32
    }
    pub fn is_variable(&self) -> bool {
        self.amount != self.maxamount
    }
    pub fn apply_on_tick(&self) -> bool {
        self.apply_on_tick
    }
    pub fn has_flag(&self, f: InputFlag) -> bool {
        self.flags.contains(f)
    }
    pub fn is_exclusive(&self) -> bool {
        self.has_flag(in_flag!("IsExclusive"))
    }
    pub fn is_item_count(&self) -> bool {
        self.has_flag(in_flag!("ItemCount"))
    }
    pub fn is_destroy(&self) -> bool {
        self.item_apply_mode == ItemApplyMode::Destroy
    }
    pub fn is_keep(&self) -> bool {
        self.item_apply_mode == ItemApplyMode::Keep
    }
    /// InputScript.isRecordInput; `entity`: the recipe has the EntityRecipe tag
    pub fn is_record_input(&self, entity: bool) -> bool {
        if self.has_flag(in_flag!("RecordInput")) {
            return true;
        }
        !self.is_keep() && !self.has_flag(in_flag!("DontRecordInput")) && entity
    }
    pub fn is_tool(&self) -> bool {
        self.has_flag(in_flag!("ToolRight")) || self.has_flag(in_flag!("ToolLeft"))
    }
    /// InputScript.containsItem
    pub fn contains_item(&self, script: usize) -> bool {
        self.rank.contains_key(&script)
    }
    pub fn rank(&self, script: usize) -> Option<usize> {
        self.rank.get(&script).copied()
    }
    /// getPossibleInputFluids: `filteredFluidCache`
    pub fn possible_fluids(&self, s: &Js) -> Result<Vec<String>, Fail> {
        let mut out = Vec::new();
        for f in all_fluid_names(s)?.iter() {
            if self.filter.allows_named(s, f)? {
                out.push(f.clone());
            }
        }
        Ok(out)
    }

    /// InputScript.getAmount(String) (`amounts`) and getMaxAmount(String)
    fn amount_of(&self, item: &str, amounts: &[f32], other: f32) -> f32 {
        let full = |n: &str| {
            if n.contains('.') {
                n.to_string()
            } else {
                format!("Base.{n}")
            }
        };
        let item = full(item);
        let mut names = self.names.iter();
        match names.position(|n| java::equals_ignore_case(&item, &full(n))) {
            Some(i) => amounts.get(i).copied().unwrap_or(other),
            None => 1.0,
        }
    }
    /// InputScript.getRelativeScale
    pub fn relative_scale(&self, item: &str) -> f32 {
        let amount = self.amount_of(item, &self.amounts, self.amount);
        if self.amount != 0.0 && amount != 0.0 {
            amount / self.amount
        } else {
            1.0
        }
    }

    fn contains_fluid(&self, s: &Js, name: Option<&str>) -> Result<bool, Fail> {
        Ok(match name {
            Some(n) => self.accepts_any_fluid || self.filter.allows_named(s, n)?,
            None => false,
        })
    }

    /// InputScript.isFluidMatch(FluidContainer)
    pub fn is_fluid_match(&self, s: &Js, c: &Live) -> Result<bool, Fail> {
        if self.r#type != ResourceType::Fluid || c.is_empty() {
            return Ok(false);
        }
        let fluids = c.fluid_names();
        Ok(match self.fluid_match_mode {
            FluidMatchMode::Exact => {
                fluids.len() <= 1 && self.contains_fluid(s, c.primary_name())?
            }
            FluidMatchMode::Mixture => {
                for f in &fluids {
                    if !self.contains_fluid(s, Some(f))? {
                        return Ok(false);
                    }
                }
                true
            }
            FluidMatchMode::Primary => self.contains_fluid(s, c.primary_name())?,
            FluidMatchMode::Anything => true,
        })
    }

    /// The doesItemPass…StatusTests of InputScript, in the order CraftRecipeManager.consumeInputItemInternal asks
    pub fn passes_status_tests(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        item: &Value,
        p: Option<&Rc<IsoPlayerObject>>,
    ) -> Result<bool, Fail> {
        Ok(self.passes_routine(s, item, p)?
            && self.passes_clothing(item)?
            && self.passes_sharpness(item)?
            && self.passes_damage(item)?
            && self.passes_empty_and_full(s, item)?
            && self.passes_food(s, t, item)?)
    }

    /// InputScript.doesItemPassRoutineStatusTests
    fn passes_routine(
        &self,
        s: &Js,
        item: &Value,
        p: Option<&Rc<IsoPlayerObject>>,
    ) -> Result<bool, Fail> {
        use crate::zombie::lua::item_state::rotten;
        let passes = read_item(item, |i| {
            if p.is_some_and(|p| crate::zombie::lua::item_tooltip::is_no_recipes(i, p)) {
                return Ok(false);
            }
            let food = match &i.kind {
                ItemKind::Food(f) => Some(f),
                _ => None,
            };
            Ok(
                (!i.favorite || self.is_keep() || self.has_flag(in_flag!("AllowFavorite")))
                    && (!food.is_some_and(|f| rotten(f))
                        || self.has_flag(in_flag!("AllowRottenItem")))
                    && (!food.is_some_and(|f| f.frozen)
                        || self.has_flag(in_flag!("AllowFrozenItem")))
                    && (!i.broken.unwrap_or(false)
                        || self.has_flag(in_flag!("AllowDestroyedItem"))),
            )
        })?;
        let (sealed, open) = (
            self.has_flag(in_flag!("IsSealed")),
            self.has_flag(in_flag!("IsNotSealed")),
        );
        if !passes || !(sealed || open) {
            return Ok(passes);
        }
        // passesSealedTest
        let name = read_item(item, |i| {
            crate::zombie::lua::exposed_inventory_item::item_name(s, i)
        })?;
        let text = client(s)?
            .translator
            .borrow()
            .get_fluid_text("Fluid_Sealed");
        Ok(name.contains(&text) == sealed)
    }

    /// InputScript.doesItemPassClothingTypeStatusTests (a corpse's container: NOT PORTED)
    fn passes_clothing(&self, item: &Value) -> Result<bool, Fail> {
        let worn = self.has_flag(in_flag!("IsWorn"));
        let not_worn = self.has_flag(in_flag!("IsNotWorn"));
        if !worn && !not_worn {
            return Ok(true);
        }
        let is = ops::is_worn(item)?;
        if worn && !is {
            return Ok(false);
        }
        Ok(!not_worn || !is && crate::zombie::lua::item_state::equipped_by(item)?.is_none())
    }

    /// InputScript.doesItemPassSharpnessStatusTests
    fn passes_sharpness(&self, item: &Value) -> Result<bool, Fail> {
        let sharpenable = self.has_flag(in_flag!("IsSharpenable"));
        let not_dull = self.has_flag(in_flag!("IsNotDull"));
        if !sharpenable && !not_dull {
            return Ok(true);
        }
        let has = ops::has_sharpness(item)?;
        if not_dull && has && ops::is_dull(item)? {
            return Ok(false);
        }
        if !sharpenable {
            return Ok(true);
        }
        if has {
            return Ok(ops::sharpness(item)? < ops::max_sharpness(item)?);
        }
        Ok(if ops::has_head_condition(item)? {
            ops::head_condition(item)? > 0
        } else {
            ops::conditions(item)?.0 > 0
        })
    }

    /// InputScript.doesItemPassDamageStatusTests
    fn passes_damage(&self, item: &Value) -> Result<bool, Fail> {
        let (condition, max) = ops::conditions(item)?;
        let damaged = condition < max;
        Ok((!self.has_flag(in_flag!("IsDamaged")) || damaged)
            && (!self.has_flag(in_flag!("IsUndamaged")) || !damaged))
    }

    /// InputScript.doesItemPassIsOrNotEmptyAndFullTests
    fn passes_empty_and_full(&self, s: &Js, item: &Value) -> Result<bool, Fail> {
        use crate::zombie::lua::item_uses::{current_uses, current_uses_float, max_uses};
        let is_full = self.has_flag(in_flag!("IsFull"));
        let is_empty = self.has_flag(in_flag!("IsEmpty"));
        let not_full = self.has_flag(in_flag!("NotFull"));
        let not_empty = self.has_flag(in_flag!("NotEmpty"));
        let energy = self.has_flag(in_flag!("ItemIsEnergy"));
        if !(is_full || is_empty || not_full || not_empty || energy) {
            return Ok(true);
        }
        let passes = |full: bool, empty: bool| {
            !(is_full && !full || is_empty && !empty || not_full && full || not_empty && empty)
        };
        if is_empty {
            if let Some(bag) = crate::zombie::lua::exposed_inventory_item::bag_container_of(item)? {
                let items = crate::zombie::lua::exposed_item_container::items_of(&bag)?;
                if !items.0.borrow().is_empty() {
                    return Ok(false);
                }
            }
        }
        let (kind, uses) = read_item(item, |i| Ok((i.item_type, current_uses(i))))?;
        if kind == ItemType::Drainable
            && !passes(
                uses >= max_uses(s, item)?,
                current_uses_float(s, item)? <= 0.0,
            )
        {
            return Ok(false);
        }
        let radio = read_item(item, |i| {
            Ok(match &i.kind {
                ItemKind::Radio(_, r) => {
                    let d = r.device_data.as_ref();
                    d.filter(|d| d.is_battery_powered)
                        .map(|d| (d.power_delta == 1.0, !d.has_battery))
                }
                _ => None,
            })
        })?;
        if radio.is_some_and(|(full, empty)| !passes(full, empty)) {
            return Ok(false);
        }
        if kind == ItemType::WeaponPart && !passes(uses == max_uses(s, item)?, uses <= 0) {
            return Ok(false);
        }
        if let Some((empty, full)) = is_empty_or_full(s, item)? {
            if is_full && !full || is_empty && !empty {
                return Ok(false);
            }
        }
        // no drainable of the game's scripts is an energy
        Ok(!energy)
    }

    /// InputScript.doesItemPassFoodAndCookingTests
    fn passes_food(&self, s: &Js, t: &mut KahluaThread, item: &Value) -> Result<bool, Fail> {
        let uncooked = read_item(item, |i| {
            Ok(match &i.kind {
                ItemKind::Food(f) => Some(!f.cooked && !f.burnt),
                _ => None,
            })
        })?;
        let Some(uncooked) = uncooked else {
            return Ok(true);
        };
        if self.has_flag(in_flag!("IsWholeFoodItem")) && !ops::is_whole_food_item(s, t, item)? {
            return Ok(false);
        }
        let (raw, cooked) = (
            self.has_flag(in_flag!("IsUncookedFoodItem")),
            self.has_flag(in_flag!("IsCookedFoodItem")),
        );
        if !raw && !cooked {
            return Ok(true);
        }
        let cookable = ops::script(s, item, |_, i| script_bool(i, "isCookable"))?;
        Ok(!(raw && cookable && !uncooked) && !(cooked && cookable && uncooked))
    }

    /// InputScript.isUsesPartialItem
    fn uses_partial(&self, item: Option<usize>) -> bool {
        if self.is_item_count() || self.is_destroy() || self.is_keep() {
            return false;
        }
        let Some(item) = item.map(|i| &self.scripts.items[i]) else {
            return false;
        };
        if is_type(item, ItemType::Drainable) {
            script_float(item, "useDelta") < 1.0
        } else {
            is_type(item, ItemType::Food) && script_float(item, "hungerChange").abs() > 1.0
        }
    }

    /// InputScript.dontAllowFrozenItem: a line that a food which can freeze fits
    fn dont_allow_frozen(&self) -> bool {
        let food = |i: &usize| {
            let item = &self.scripts.items[*i];
            is_type(item, ItemType::Food) && !script_bool(item, "cantBeFrozen")
        };
        self.r#type == ResourceType::Item
            && self.items.iter().any(food)
            && !self.has_flag(in_flag!("AllowFrozenItem"))
    }

    /// FluidFilter.getFilterDisplayName (`InputScript.getInputFluidFilterDisplayName`)
    fn filter_display_name(&self, s: &Js) -> Result<String, Fail> {
        let text = |key: &str, args: &[&str]| super::text(s, key, args);
        let (mut names, mut categories) = self.filter_names(s)?;
        if !names.is_empty() {
            names.sort_by(|a, b| super::compare_to(a, b));
            return match names.as_slice() {
                [one] => Ok(one.clone()),
                many => text("Fluid_And_Others", &[&many[0]]),
            };
        }
        categories.sort_by(|a, b| super::compare_to(a, b));
        match categories.as_slice() {
            [] => text("Fluid_Name_Any", &[]),
            [one] => text("Fluid_Any", &[one]),
            many => text("Fluid_Any_Others", &[&many[0]]),
        }
    }

    /// FluidFilter.getFilterTooltipText
    fn filter_tooltip(&self, s: &Js) -> Result<String, Fail> {
        let (names, categories) = self.filter_names(s)?;
        let list = if names.is_empty() { categories } else { names };
        if list.is_empty() {
            return super::text(s, "Fluid_Name_Any", &[]);
        }
        Ok(list.join("\n"))
    }

    /// The display names of the filter's fluids, each once, and its categories
    fn filter_names(&self, s: &Js) -> Result<(Vec<String>, Vec<String>), Fail> {
        if self.accepts_any_fluid {
            return Ok((Vec::new(), Vec::new()));
        }
        let (fluids, categories) = self.filter.names();
        let mut names: Vec<String> = Vec::new();
        for f in fluids {
            let name = fluid_translated_name(s, &f)?;
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Ok((names, categories))
    }
}

/// Fluid.getDisplayName (getTranslatedName)
pub(super) fn fluid_translated_name(s: &Js, name: &str) -> Result<String, Fail> {
    let def = crate::zombie::lua::item_tooltip::fluid_def(s, name)?.ok_or_else(npe)?;
    Ok(def.display_name)
}

fn all_fluid_names(s: &Js) -> Result<Rc<Vec<String>>, Fail> {
    if let Some(v) = &*s.state.crafting.fluids.borrow() {
        return Ok(v.clone());
    }
    let v = Rc::new(all_fluids(s)?);
    *s.state.crafting.fluids.borrow_mut() = Some(v.clone());
    Ok(v)
}

pub(super) struct OutputInfo {
    scripts: Arc<ScriptManager>,
    io: Io,
    result_items: Vec<usize>,
    /// The entries of the mapper: the result and its pattern
    entrees: Vec<(usize, Vec<usize>)>,
    default: Option<usize>,
    pub create_to: Option<Io>,
}

impl OutputInfo {
    fn line(&self) -> &OutputScript {
        match &recipe_at(&self.scripts, self.io.recipe).io_lines[self.io.line] {
            IoScript::Output(o) => o,
            _ => unreachable!("io line {:?} is an output", self.io),
        }
    }
    fn mapper(&self) -> Option<&OutputMapper> {
        mapper_of(recipe_at(&self.scripts, self.io.recipe), self.line())
    }
    pub fn r#type(&self) -> ResourceType {
        self.line().r#type
    }
    pub fn amount(&self) -> f32 {
        self.line().amount
    }
    pub fn int_amount(&self) -> i32 {
        self.line().amount as i32
    }
    pub fn int_max_amount(&self) -> i32 {
        self.line().maxamount as i32
    }
    pub fn is_variable(&self) -> bool {
        self.line().is_variable_amount()
    }
    pub fn chance(&self) -> f32 {
        self.line().chance
    }
    pub fn apply_on_tick(&self) -> bool {
        self.line().apply_on_tick
    }
    pub fn has_flag(&self, f: OutputFlag) -> bool {
        self.line().flags.iter().any(|o| o == f)
    }
    pub fn fluid(&self) -> Option<&str> {
        self.line().loaded_fluid.as_deref()
    }
    /// getPossibleResultItems
    pub fn result_items(&self, _: &Js) -> Result<Vec<usize>, Fail> {
        Ok(self.result_items.clone())
    }
    /// getPossibleResultFluids
    pub fn possible_fluids(&self) -> Vec<String> {
        let fluid = self
            .fluid()
            .filter(|_| self.r#type() == ResourceType::Fluid);
        fluid.map(str::to_string).into_iter().collect()
    }
    /// The lines the mapper reads
    pub fn mapper_inputs(&self) -> Vec<Io> {
        let recipe = self.io.recipe;
        let lines = self.mapper().map(|m| m.input_scripts.clone());
        let lines = lines.unwrap_or_default();
        lines.into_iter().map(|line| Io { recipe, line }).collect()
    }

    /// OutputMapper.getOutputItem over the item each line of `mapper_inputs` holds
    pub fn mapped_item(&self, found: &[Option<usize>], manual: bool) -> Option<usize> {
        for (result, pattern) in &self.entrees {
            if pattern.is_empty() {
                continue;
            }
            let mut matched = vec![false; found.len()];
            let all = pattern.iter().all(|item| {
                let at = (0..found.len()).find(|&k| !matched[k] && found[k] == Some(*item));
                if let Some(k) = at {
                    matched[k] = true;
                }
                at.is_some()
            });
            if all {
                return Some(*result);
            }
        }
        if manual && self.default.is_some() && found.iter().any(Option::is_none) {
            return None;
        }
        self.default
    }
}

fn mapper_of<'a>(recipe: &'a CraftRecipe, output: &'a OutputScript) -> Option<&'a OutputMapper> {
    match output.output_mapper.as_ref()? {
        MapperRef::Recipe(name) => recipe.get_output_mapper(name),
        MapperRef::Own(m) => Some(m),
    }
}

pub(super) fn output_info(s: &Js, io: Io) -> Result<Rc<OutputInfo>, Fail> {
    if let Some(o) = s.state.crafting.outputs.borrow().get(&io) {
        return Ok(o.clone());
    }
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let recipe = recipe_at(&shared.scripts, io.recipe);
    let IoScript::Output(output) = &recipe.io_lines[io.line] else {
        return Err(npe());
    };
    let index = |full: &String| shared.item_by_full_type.get(full).copied();
    let mapper = mapper_of(recipe, output);
    let mut entrees = Vec::new();
    for e in mapper.iter().flat_map(|m| &m.entrees) {
        if let Some(result) = e.result.as_ref().and_then(index) {
            entrees.push((result, e.pattern.iter().filter_map(index).collect()));
        }
    }
    let default = mapper.and_then(|m| m.default_output_entree.as_ref());
    let info = Rc::new(OutputInfo {
        scripts: shared.scripts.clone(),
        io,
        result_items: (mapper.iter())
            .flat_map(|m| m.result_items.iter().filter_map(index))
            .collect(),
        entrees,
        default: default.and_then(|e| e.result.as_ref()).and_then(index),
        create_to: output.create_to_item_script.map(|line| Io {
            recipe: io.recipe,
            line,
        }),
    });
    let mut all = s.state.crafting.outputs.borrow_mut();
    all.insert(io, info.clone());
    Ok(info)
}

/// Item.getDisplayName
pub(super) fn item_display_name(s: &Js, item: usize) -> Result<String, Fail> {
    let scripts = scripts(s)?;
    let i = scripts.items.get(item).ok_or_else(npe)?;
    Ok(match script_str(i, "displayName") {
        Some(d) if !d.is_empty() => d.to_string(),
        _ => i.full_name(),
    })
}

// ---- as Lua values ----

/// The one object of a recipe.
pub(in crate::zombie::lua) fn recipe_object(s: &Js, recipe: Option<usize>) -> Object {
    let Some(r) = recipe else {
        return Object::Nil;
    };
    let mut all = s.state.crafting.recipe_objects.borrow_mut();
    let o = all.entry(r).or_insert_with(|| Rc::new(RecipeObject(r)));
    ud(o.clone())
}

pub(super) fn recipe_of(u: &Value) -> Option<usize> {
    u.as_any().downcast_ref::<RecipeObject>().map(|r| r.0)
}

/// The recipe of an argument; None for nil.
pub(super) fn recipe_arg(cf: &FrameRef, i: i32) -> Result<Option<usize>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if recipe_of(&u).is_some() => Ok(recipe_of(&u)),
        o => Err(type_error("CraftRecipe", &o)),
    }
}

/// A List<CraftRecipe> argument; None for nil.
pub(super) fn recipe_list_arg(cf: &FrameRef, i: i32) -> Result<Option<Vec<usize>>, Fail> {
    if matches!(cf.get(i), Object::Nil) {
        return Ok(None);
    }
    let list = own::<ArrayListObject>(&cf.get(i))?;
    let of = super::values(&list);
    Ok(Some(of.iter().filter_map(recipe_of).collect()))
}

/// The one object of a line; nil for none and for a line that is null.
pub(super) fn io_object(s: &Js, io: Option<Io>) -> Result<Object, Fail> {
    let Some(io) = io else {
        return Ok(Object::Nil);
    };
    let scripts = scripts(s)?;
    let recipe = recipe_at(&scripts, io.recipe);
    let mut all = s.state.crafting.io_objects.borrow_mut();
    let o = all
        .entry(io)
        .or_insert_with(|| match recipe.io_lines.get(io.line) {
            Some(IoScript::Input(_)) => ud(Rc::new(InputObject(io))),
            Some(IoScript::Output(_)) => ud(Rc::new(OutputObject(io))),
            _ => Object::Nil,
        });
    Ok(o.clone())
}

/// The input line of an argument; None for nil.
pub(super) fn input_arg(cf: &FrameRef, i: i32) -> Result<Option<Io>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        o => Ok(Some(own::<InputObject>(&o)?.0)),
    }
}

/// The skill and level of a RequiredSkill argument; None for nil.
pub(super) fn required_skill_arg(
    cf: &FrameRef,
    i: i32,
) -> Result<Option<(&'static str, i32)>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        o => {
            let skill = own::<SkillObject>(&o)?;
            Ok(Some((skill.0.perk, skill.0.level)))
        }
    }
}

/// The index of a script Item argument; None for nil
fn item_script_arg(cf: &FrameRef, i: i32) -> Result<Option<usize>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<ItemObject>() => {
            Ok(u.as_any().downcast_ref::<ItemObject>().map(|o| o.0))
        }
        o => Err(type_error("Item", &o)),
    }
}

/// `InputFlag.valueOf(string)`
pub(super) fn input_flag_arg(cf: &FrameRef, i: i32) -> Result<InputFlag, Fail> {
    if let Object::Userdata(_) = cf.get(i) {
        let name = enum_name(&cf.get(i), INPUT_FLAG)?.ok_or_else(npe)?;
        return InputFlag::value_of(name).map_err(|_| npe());
    }
    let name = string_arg_nn(cf, i)?;
    InputFlag::value_of(&name).map_err(|_| {
        Fail::Java(crate::se::krka::kahlua::vm::object::Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some(format!("No enum constant {INPUT_FLAG}.{name}")),
        })
    })
}

fn strings(v: &[String]) -> Object {
    as_list(v.iter().map(|t| Object::str(t)).collect())
}

fn lines(s: &Js, v: &[Io]) -> Result<Object, Fail> {
    let of: Result<Vec<Object>, Fail> = v.iter().map(|io| io_object(s, Some(*io))).collect();
    Ok(as_list(of?))
}

fn items(s: &Js, v: &[usize]) -> Object {
    as_list(v.iter().map(|i| item_object(s, *i)).collect())
}

fn fluids(s: &Js, v: &[String]) -> Object {
    as_list(v.iter().map(|f| fluid_object(s, f)).collect())
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    match class {
        RECIPE => recipe_method(name),
        INPUT => input_method(name),
        OUTPUT => output_method(name),
        SKILL => skill_method(name),
        GROUP => group_method(name),
        TIMED_ACTION => timed_action_method(name),
        MAPPER => mapper_method(name),
        _ => None,
    }
}

fn skill_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getPerk" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, s.field(PERKS, own::<SkillObject>(&cf.get(0))?.0.perk))
        },
        "getLevel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, own::<SkillObject>(&cf.get(0))?.0.level)
        },
        _ => return None,
    })
}

fn group_method(name: &str) -> Option<Imp> {
    const ID: &str = "OpenBox";
    Some(match name {
        "getTranslationName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&group_title(s, ID)?))
        },
        "getIconTexture" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, group_icon(s, ID)?)
        },
        "toString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(ID))
        },
        _ => return None,
    })
}

fn timed_action_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$a:ident| $body:expr) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let o = own::<TimedActionObject>(&cf.get(0))?;
                let $a = o.get();
                $ret(cf, $body)
            }
        };
    }
    Some(match name {
        "getName" => get!(ret_str, |a| Some(&a.name)),
        "getFullType" => get!(ret_str, |a| Some(&format!("{}.{}", a.module, a.name))),
        "getTime" => get!(ret_int, |a| a.time),
        "isFaceObject" => get!(ret_bool, |a| a.face_object),
        "isCantSit" => get!(ret_bool, |a| a.cant_sit),
        "getProp1" => get!(ret_str, |a| a.prop1.as_deref()),
        "getProp2" => get!(ret_str, |a| a.prop2.as_deref()),
        "getActionAnim" => get!(ret_str, |a| a.action_anim.as_deref()),
        "getAnimVarKey" => get!(ret_str, |a| a.anim_var_key.as_deref()),
        "getAnimVarVal" => get!(ret_str, |a| a.anim_var_val.as_deref()),
        "getSound" => get!(ret_str, |a| a.sound.as_deref()),
        "getCompletionSound" => get!(ret_str, |a| a.completion_sound.as_deref()),
        "hasMuscleStrain" => get!(ret_bool, |a| !a.muscle_strain_parts.is_empty()
            && a.muscle_strain_factor > 0.0),
        "applyMuscleStrain" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let o = own::<TimedActionObject>(&cf.get(0))?;
            let a = o.get();
            if a.muscle_strain_parts.is_empty() || a.muscle_strain_factor <= 0.0 {
                return Ok(0);
            }
            let p = crate::zombie::lua::timed_action::character_arg(cf, 1)?;
            let mut strain = 0.0f32;
            crate::zombie::lua::exposed_game_time::with_game_time(s, |g| {
                strain = g.get_multiplier() * a.muscle_strain_factor;
            });
            if let Some(skill) = a.muscle_strain_skill {
                strain *= (1.0 - f64::from(perk_level(&p, skill)) * 0.5) as f32;
            }
            let mut player = p.player.borrow_mut();
            let parts = &mut player.character.body_damage.body_parts;
            for name in &a.muscle_strain_parts {
                // IsoGameCharacter.addStiffness, BodyPart.addStiffness
                let part = parts.get_mut(from_string(name)).ok_or_else(npe)?;
                let stiffness = part.stiffness;
                part.set_stiffness(stiffness + strain);
            }
            Ok(0)
        },
        "getSoundTime" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = own::<TimedActionObject>(&cf.get(0))?;
            let constant = o.get().sound_time.to_uppercase();
            let class = "zombie.scripting.objects.ActionSoundTime";
            ret(cf, enum_field(s, class, &constant))
        },
        "getMetabolics" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = own::<TimedActionObject>(&cf.get(0))?;
            let class = "zombie.characters.BodyDamage.Metabolics";
            ret(cf, enum_field(s, class, o.get().metabolics))
        },
        _ => return None,
    })
}

fn recipe_method(name: &str) -> Option<Imp> {
    /// A getter of the receiver: `|js, recipe|`.
    macro_rules! get {
        ($ret:ident, |$s:ident, $r:ident| $body:expr) => {
            |$s, _, cf, n| {
                want_args(n, true, 0)?;
                let $r = recipe_info($s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
                $ret(cf, $body)
            }
        };
    }
    macro_rules! tag {
        ($tag:literal) => {
            get!(ret_bool, |s, r| r.has_tag($tag))
        };
    }
    macro_rules! line_of {
        ($field:ident) => {
            get!(ret, |s, r| {
                let recipe = r.index;
                io_object(s, r.$field.map(|line| Io { recipe, line }))?
            })
        };
    }
    Some(match name {
        "isAutoRotate" => tag!("AutoRotate"),
        "getHighestRelevantSkill" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let p = super::manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            let perk = r.highest_relevant_skill(&p);
            ret(cf, perk.map_or(Object::Nil, |k| s.field(PERKS, k)))
        },
        // (IsoGameCharacter), (IsoGameCharacter, boolean autoLearn)
        "getHighestRelevantSkillLevel" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let p = super::manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            let learn = n != 3 || bool_arg(cf, 2)?;
            ret_int(cf, r.highest_relevant_skill_level(&p, learn))
        },
        "getName" => get!(ret_str, |s, r| r.name.as_deref()),
        "getTranslationName" => get!(ret_str, |s, r| r.translation_name.as_deref()),
        "getIconName" => get!(ret_str, |s, r| r.icon_name.as_deref()),
        "getIconTexture" => get!(ret, |s, r| recipe_icon(s, r.index)?),
        "getScriptObjectFullType" => get!(ret_str, |s, r| Some(&r.full_type)),
        "getScriptObjectName" => get!(ret_str, |s, r| Some(&r.script_object_name)),
        "getModName" => get!(ret_str, |s, r| r.mod_name(s)?.as_deref()),
        "getModID" => get!(ret_str, |s, r| r.mod_id.as_deref()),
        "needToBeLearn" => get!(ret_bool, |s, r| r.need_to_be_learn),
        "getTime" => |s, _, cf, n| {
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            if n == 1 {
                return ret_int(cf, r.time);
            }
            want_args(n, true, 1)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            ret_int(cf, r.time_for(&p))
        },
        "getTimedActionScript" => {
            get!(ret, |s, r| r
                .timed_action()
                .map_or(Object::Nil, |a| ud(Rc::new(a))))
        }
        "getRecipeGroup" => get!(ret, |s, r| group_object(s, r.recipe_group)),
        "getCategory" => get!(ret_str, |s, r| Some(r.category())),
        "getTags" => get!(ret, |s, r| strings(&r.category_tags)),
        "hasTag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let tag = match cf.get(1) {
                Object::Userdata(u) => u.java_to_string(),
                _ => string_arg_nn(cf, 1)?,
            };
            ret_bool(cf, r.has_tag(&tag))
        },
        "getInputCount" => get!(ret_int, |s, r| r.inputs.len() as i32),
        "getOutputCount" => get!(ret_int, |s, r| r.outputs.len() as i32),
        "getInputs" => get!(ret, |s, r| lines(s, &r.inputs)?),
        "getOutputs" => get!(ret, |s, r| lines(s, &r.outputs)?),
        "getIoLines" => get!(ret, |s, r| lines(s, &r.lines(|_| true))?),
        "getIndexForIO" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let io = match cf.get(1) {
                o @ Object::Userdata(_) => match own::<InputObject>(&o) {
                    Ok(i) => Some(i.0),
                    Err(_) => Some(own::<OutputObject>(&o)?.0),
                },
                _ => None,
            };
            let io = io.filter(|io| io.recipe == r.index);
            ret_int(cf, io.map_or(-1, |io| io.line as i32))
        },
        "getIOForIndex" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let recipe = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let line = usize::try_from(int_arg(cf, 1)?).ok();
            let count = recipe_info(s, recipe)?.io_lines.len();
            let line = line.filter(|l| *l < count);
            ret(cf, io_object(s, line.map(|line| Io { recipe, line }))?)
        },
        "isUsesTools" => get!(ret_bool, |s, r| r.uses_tools),
        "getToolLeft" => line_of!(tool_left),
        "getToolRight" => line_of!(tool_right),
        "getToolBoth" => get!(ret, |s, _r| Object::Nil),
        "getProp1" => line_of!(prop1),
        "getProp2" => line_of!(prop2),
        "getAnimation" => get!(ret_str, |s, r| r.animation.as_deref()),
        "hasOnTickInputs" => get!(ret_bool, |s, r| r.has_on_tick_inputs),
        "hasOnTickOutputs" => get!(ret_bool, |s, r| r.has_on_tick_outputs),
        "getTooltip" => get!(ret_str, |s, r| r.tooltip.as_deref()),
        "isAllowBatchCraft" => get!(ret_bool, |s, r| r.allow_batch_craft),
        "isCanWalk" => get!(ret_bool, |s, r| r.can_walk),
        "getOnAddToMenu" => get!(ret_str, |s, r| r.on_add_to_menu.as_deref()),
        "isAnySurfaceCraft" => tag!("AnySurfaceCraft"),
        "isWallLike" => tag!("WallLike"),
        "isInHandCraftCraft" => tag!("InHandCraft"),
        "canBeDoneInDark" => tag!("CanBeDoneInDark"),
        "isCanBeDoneFromFloor" => tag!("CanBeDoneFromFloor"),
        "isBuildableRecipe" => tag!("EntityRecipe"),
        "requiresSpecificWorkstation" => {
            get!(ret_bool, |s, r| r.requires_specific_workstation())
        }
        "getRequiredSkillCount" => {
            get!(ret_int, |s, r| r.skill_required.iter().flatten().count()
                as i32)
        }
        "getRequiredSkill" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let at = usize::try_from(int_arg(cf, 1)?).ok();
            let skill = at.and_then(|i| r.skill_required.as_ref()?.get(i).cloned());
            ret(
                cf,
                skill.map_or(Object::Nil, |k| ud(Rc::new(SkillObject(k)))),
            )
        },
        // CraftRecipe.isFavourite(character): `getModData().rawget(getFavouriteModDataString(this))`
        "isFavourite" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            ret_bool(cf, manager::is_favourite_recipe(s, &p, r)?)
        },
        "getHighestSkillRequirement" => {
            get!(ret_int, |s, r| r.get_highest_skill_requirement(false))
        }
        // canResearch(chr[, blacklistKnown])
        "canResearch" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let blacklist = n != 3 || crate::zombie::lua::exposed_methods::bool_arg(cf, 2)?;
            let p = manager::player_of(&cf.get(1))?;
            let v = p
                .is_some_and(|p| crate::zombie::lua::item_tooltip::can_research(&r, &p, blacklist));
            ret_bool(cf, v)
        },
        "getResearchSkillLevel" => |s, _, cf, n| {
            if n != 1 {
                want_args(n, true, 1)?;
            }
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let p = if n == 1 {
                None
            } else {
                manager::player_of(&cf.get(1))?
            };
            let mut r = CraftRecipe::clone(&r);
            let v = crate::zombie::lua::item_tooltip::research_skill_level(&mut r, p.as_deref());
            ret_int(cf, v)
        },
        "characterHasRequiredSkills" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let p = manager::player_of(&cf.get(1))?;
            ret_bool(cf, p.is_some_and(|p| r.character_has_required_skills(&p)))
        },
        "couldBenefitFromRecipeAtHand" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            ret_bool(cf, manager::could_benefit_from_recipe_at_hand(&r, &p))
        },
        "canBenefitFromRecipeAtHand" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            ret_bool(cf, manager::can_benefit_from_recipe_at_hand(s, r, &p)?)
        },
        "validateBenefitFromRecipeAtHand" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let r = recipe_arg(cf, 0)?.ok_or_else(npe)?;
            let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
            let containers = match cf.get(2) {
                Object::Nil => None,
                o => Some(super::values(&*super::list_arg(&o)?)),
            };
            let v = containers.as_deref();
            ret_bool(
                cf,
                manager::validate_benefit_from_recipe_at_hand(s, r, &p, v)?,
            )
        },
        "OnTestItem" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let r = recipe_info(s, recipe_arg(cf, 0)?.ok_or_else(npe)?)?;
            if matches!(cf.get(1), Object::Nil) {
                return ret_bool(cf, false);
            }
            let p = manager::player_of(&cf.get(2))?;
            ret_bool(cf, r.on_test_item(s, t, &item_arg(cf, 1)?, p.as_ref())?)
        },
        "getFavouriteModDataString" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = recipe_info(s, recipe_arg(cf, 1)?.ok_or_else(npe)?)?;
            ret_str(cf, Some(&super::logic::favourite_mod_data_string(r.name())))
        },
        _ => return None,
    })
}

fn input_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$s:ident, $i:ident| $body:expr) => {
            |$s, _, cf, n| {
                want_args(n, true, 0)?;
                let $i = input_info($s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
                $ret(cf, $body)
            }
        };
    }
    macro_rules! flag {
        ($flag:literal) => {
            get!(ret_bool, |s, i| i.has_flag(in_flag!($flag)))
        };
    }
    /// getAmount([String]) and its kin
    macro_rules! amount {
        ($ret:ident, $one:ident, $each:ident, $as:ty) => {
            |s, _, cf, n| {
                let i = input_info(s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
                if n == 1 {
                    return $ret(cf, i.$one as $as);
                }
                want_args(n, true, 1)?;
                let v = if let Object::String(_) = cf.get(1) {
                    i.amount_of(&string_arg_nn(cf, 1)?, &i.$each, i.$one)
                } else {
                    let at = int_arg(cf, 1)? as usize;
                    i.$each.get(at).copied().unwrap_or(i.$one)
                };
                $ret(cf, v as $as)
            }
        };
    }
    Some(match name {
        "getParentRecipe" => get!(ret, |s, i| recipe_object(s, Some(i.io.recipe))),
        "getRecipeLineIndex" => get!(ret_int, |s, i| i.io.line as i32),
        "getResourceType" => {
            get!(ret, |s, i| enum_field(s, RESOURCE_TYPE, i.r#type.name()))
        }
        "getOriginalLine" => get!(ret_str, |s, i| Some(&i.original_line)),
        "getPossibleInputItems" => get!(ret, |s, i| items(s, &i.items)),
        "getPossibleInputFluids" => get!(ret, |s, i| fluids(s, &i.possible_fluids(s)?)),
        "getPossibleInputEnergies" => get!(ret, |s, _i| as_list(Vec::new())),
        "getItems" => get!(ret, |s, i| strings(&i.loaded_items)),
        "getInputFluidFilterDisplayName" => {
            get!(ret_str, |s, i| Some(&i.filter_display_name(s)?))
        }
        "getInputFluidFilterTooltip" => get!(ret_str, |s, i| Some(&i.filter_tooltip(s)?)),
        "getAmount" => amount!(ret_float, amount, amounts, f32),
        "getIntAmount" => amount!(ret_int, amount, amounts, i32),
        "getMaxAmount" => amount!(ret_float, maxamount, maxamounts, f32),
        "getIntMaxAmount" => amount!(ret_int, maxamount, maxamounts, i32),
        "isVariableAmount" => get!(ret_bool, |s, i| i.is_variable()),
        "hasConsumeFromItem" => get!(ret_bool, |s, i| i.consume_from.is_some()),
        "getConsumeFromItemScript" => get!(ret, |s, i| io_object(s, i.consume_from)?),
        "hasCreateToItem" => get!(ret_bool, |s, i| i.create_to.is_some()),
        "getCreateToItemScript" => get!(ret, |s, i| io_object(s, i.create_to)?),
        "hasFlag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = input_info(s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
            ret_bool(cf, i.has_flag(input_flag_arg(cf, 1)?))
        },
        "containsItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = input_info(s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
            let item = item_script_arg(cf, 1)?;
            ret_bool(cf, item.is_some_and(|x| i.contains_item(x)))
        },
        "isUsesPartialItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = input_info(s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
            let item = item_script_arg(cf, 1)?;
            ret_bool(cf, i.uses_partial(item))
        },
        // (InventoryItem, IsoGameCharacter) and (String)
        "canUseItem" => |s, t, cf, n| {
            if n == 2 {
                let i = input_info(s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
                let name = string_arg(cf, 1)?;
                let v = i.r#type() == ResourceType::Item
                    && i.items.iter().any(|x| {
                        let x = &i.scripts.items[*x];
                        Some(x.full_name()) == name || Some(&x.name) == name.as_ref()
                    });
                return ret_bool(cf, v);
            }
            want_args(n, true, 2)?;
            let i = input_info(s, input_arg(cf, 0)?.ok_or_else(npe)?)?;
            let p = manager::player_of(&cf.get(2))?;
            let v = manager::can_use_item_info(s, t, &i, &item_arg(cf, 1)?, p.as_ref())?;
            ret_bool(cf, v)
        },
        "isDestroy" => get!(ret_bool, |s, i| i.is_destroy()),
        "isKeep" => get!(ret_bool, |s, i| i.is_keep()),
        "isTool" => get!(ret_bool, |s, i| i.is_tool()),
        "isApplyOnTick" => get!(ret_bool, |s, i| i.apply_on_tick),
        "isAcceptsAnyItem" => get!(ret_bool, |s, i| i.accepts_any_item),
        "isAcceptsAnyFluid" => get!(ret_bool, |s, i| i.accepts_any_fluid),
        "isAcceptsAnyEnergy" => get!(ret_bool, |s, i| i.accepts_any_energy),
        "dontAllowFrozenItem" => get!(ret_bool, |s, i| i.dont_allow_frozen()),
        "isCanBeDoneFromFloor" => get!(ret_bool, |s, i| i.has_flag(in_flag!("CanBeDoneFromFloor"))
            || recipe_info(s, i.io.recipe)?.has_tag("CanBeDoneFromFloor")),
        "isExclusive" => flag!("IsExclusive"),
        "isItemCount" => flag!("ItemCount"),
        "isToolLeft" => flag!("ToolLeft"),
        "isToolRight" => flag!("ToolRight"),
        "isWorn" => flag!("IsWorn"),
        "isNotWorn" => flag!("IsNotWorn"),
        "isFull" => flag!("IsFull"),
        "isEmpty" => flag!("IsEmpty"),
        "notFull" => flag!("NotFull"),
        "notEmpty" => flag!("NotEmpty"),
        "isDamaged" => flag!("IsDamaged"),
        "isUndamaged" => flag!("IsUndamaged"),
        "allowFrozenItem" => flag!("AllowFrozenItem"),
        "allowRottenItem" => flag!("AllowRottenItem"),
        "allowDestroyedItem" => flag!("AllowDestroyedItem"),
        "isEmptyContainer" => flag!("IsEmptyContainer"),
        "isWholeFoodItem" => flag!("IsWholeFoodItem"),
        "isUncookedFoodItem" => flag!("IsUncookedFoodItem"),
        "isCookedFoodItem" => flag!("IsCookedFoodItem"),
        "isHeadPart" => flag!("IsHeadPart"),
        "isSharpenable" => flag!("IsSharpenable"),
        "dontPutBack" => flag!("DontPutBack"),
        "inheritColor" => flag!("InheritColor"),
        "inheritCondition" => flag!("InheritCondition"),
        "inheritHeadCondition" => flag!("InheritHeadCondition"),
        "inheritSharpness" => flag!("InheritSharpness"),
        "inheritUses" => flag!("InheritUses"),
        "isNotDull" => flag!("IsNotDull"),
        "mayDegrade" => flag!("MayDegrade"),
        "mayDegradeLight" => flag!("MayDegradeLight"),
        "mayDegradeVeryLight" => flag!("MayDegradeVeryLight"),
        "mayDegradeHeavy" => flag!("MayDegradeHeavy"),
        "sharpnessCheck" => flag!("SharpnessCheck"),
        "isProp1" => flag!("Prop1"),
        "isProp2" => flag!("Prop2"),
        "isHandcraftOnly" => flag!("HandcraftOnly"),
        "isAutomationOnly" => flag!("AutomationOnly"),
        _ => return None,
    })
}

/// zombie.entity.components.crafting.recipe.OutputMapper, as far as Lua asks
struct MapperObject(Rc<OutputInfo>);
java_class!(MapperObject, MAPPER);

fn mapper_method(name: &str) -> Option<Imp> {
    Some(match name {
        // OutputMapper.getOutputItem (CraftRecipeData [, isManual])
        "getOutputItem" => |s, _, cf, n| {
            if n != 2 {
                want_args(n, true, 2)?;
            }
            let mapper = own::<MapperObject>(&cf.get(0))?;
            let data = own::<super::data::RecipeData>(&cf.get(1))?;
            let manual = n == 3 && bool_arg(cf, 2)?;
            let item = data.output_item(s, &mapper.0, manual)?;
            ret(cf, item.map_or(Object::Nil, |i| item_object(s, i)))
        },
        "getResultItems" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(
                cf,
                items(s, &own::<MapperObject>(&cf.get(0))?.0.result_items),
            )
        },
        _ => return None,
    })
}

fn output_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$s:ident, $o:ident| $body:expr) => {
            |$s, _, cf, n| {
                want_args(n, true, 0)?;
                let $o = output_info($s, own::<OutputObject>(&cf.get(0))?.0)?;
                $ret(cf, $body)
            }
        };
    }
    Some(match name {
        "getParentRecipe" => get!(ret, |s, o| recipe_object(s, Some(o.io.recipe))),
        "getRecipeLineIndex" => get!(ret_int, |s, o| o.io.line as i32),
        "getResourceType" => {
            get!(ret, |s, o| enum_field(s, RESOURCE_TYPE, o.r#type().name()))
        }
        "getOriginalLine" => get!(ret_str, |s, o| Some(&o.line().original_line)),
        "getChance" => get!(ret_float, |s, o| o.chance()),
        "getAmount" => get!(ret_float, |s, o| o.amount()),
        "getIntAmount" => get!(ret_int, |s, o| o.int_amount()),
        "getMaxAmount" => get!(ret_float, |s, o| o.line().maxamount),
        "getIntMaxAmount" => get!(ret_int, |s, o| o.int_max_amount()),
        "isVariableAmount" => get!(ret_bool, |s, o| o.is_variable()),
        "isApplyOnTick" => get!(ret_bool, |s, o| o.apply_on_tick()),
        "isAutomationOnly" => get!(ret_bool, |s, o| o.has_flag(out_flag!("AutomationOnly"))),
        "isHandcraftOnly" => get!(ret_bool, |s, o| o.has_flag(out_flag!("HandcraftOnly"))),
        "getPossibleResultItems" => get!(ret, |s, o| items(s, &o.result_items)),
        "getPossibleResultFluids" => get!(ret, |s, o| fluids(s, &o.possible_fluids())),
        "getPossibleResultEnergies" => get!(ret, |s, _o| as_list(Vec::new())),
        "getFluid" => get!(ret, |s, o| match o.fluid() {
            Some(f) => get_fluid(s, f)?,
            None => Object::Nil,
        }),
        "getEnergy" => get!(ret, |s, _o| Object::Nil),
        "hasCreateToItem" => get!(ret_bool, |s, o| o.create_to.is_some()),
        "getCreateToItemScript" => get!(ret, |s, o| io_object(s, o.create_to)?),
        "getOutputMapper" => get!(ret, |s, o| match o.mapper() {
            Some(_) => ud(Rc::new(MapperObject(o.clone()))),
            None => Object::Nil,
        }),
        "containsItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            ret_bool(cf, true)
        },
        "hasFlag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let o = output_info(s, own::<OutputObject>(&cf.get(0))?.0)?;
            let name = enum_name(&cf.get(1), OUTPUT_FLAG)?.ok_or_else(npe)?;
            let flag = OutputFlag::value_of(name).map_err(|_| npe())?;
            ret_bool(cf, o.has_flag(flag))
        },
        _ => return None,
    })
}
