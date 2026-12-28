//! What the inventory's context menu asks of an item, of its script and of the recipes that take it: the recipes an
//! item goes in, the pinned and the unwanted marks, the alarm's place, the menu entries a script adds.
//! NOT PORTED (all behind isDebugEnabled): createCloneItem, isCraftRecipeProduct, canBeForaged, canSpawnAsLoot,
//! canResearch, getResearchSkillLevel, generateDebugText.
use std::collections::HashMap;
use std::rc::Rc;

use super::container_items::{outermost_container, with_script_and_all, world_item};
use super::container_search::list_result;
use super::crafting::item_ops as ops;
use super::crafting::{recipe_object, scripts};
use super::exposed_creation::string_list;
use super::exposed_game::ItemObject;
use super::exposed_inventory_item::{item_arg, item_name, script_fluid_text};
use super::exposed_methods::{
    bool_arg, hash, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg_nn, type_error, ud,
    want_args, with_this,
};
use super::exposed_player::{mod_data, object as player_object, player_receiver, IsoPlayerObject};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::item_place::read_item;
use super::item_tooltip::{unwanted_key, Attributes};
use super::new_game_player::{client, is_recipe_actually_known, see_not_learnt_recipe};
use super::world_object::call;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTableImpl, LuaValue};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::color::Color;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_complex, script_int, script_str,
};
use crate::zombie::scripting::entity::components::crafting::craft_recipe::{CraftRecipe, IoScript};
use crate::zombie::scripting::item::ContextEntry;

const SCRIPT_ITEM: &str = "zombie.scripting.objects.Item";
const CONFIG: &str = "zombie.entity.components.contextmenuconfig.ContextMenuConfig";
const ENTRY: &str =
    "zombie.scripting.entity.components.contextmenuconfig.ContextMenuConfigScript$EntryScript";

type Value = Rc<dyn Userdata>;

/// By an item's full name: `usedInRecipes` and `isUsedInBuildRecipes`
pub type RecipeUses = HashMap<String, (Vec<String>, bool)>;

/// zombie.entity.components.contextmenuconfig.ContextMenuConfig of an item: its script's entries
struct ConfigObject(Vec<ContextEntry>);
/// ContextMenuConfigScript.EntryScript
struct EntryObject(ContextEntry);

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(ConfigObject, CONFIG);
userdata!(EntryObject, ENTRY);

/// InputScript.OnPostWorldDictionaryInit's bookkeeping, over the craft recipes and then the entities' ones: every
/// item of an input line, and every item of its tags, takes the recipe's name (again for each line it is in).
fn recipe_uses(s: &Rc<JavaStatics>) -> Result<Rc<RecipeUses>, Fail> {
    if let Some(u) = &*s.state.recipe_uses.borrow() {
        return Ok(u.clone());
    }
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let scripts = &shared.scripts;
    let mut by_tag: HashMap<_, Vec<String>> = HashMap::new();
    for i in &shared.all_items {
        let item = &scripts.items[*i];
        for tag in &item.tags {
            by_tag.entry(tag).or_default().push(item.full_name());
        }
    }
    let mut out = RecipeUses::new();
    for r in scripts.craft_recipes.iter().chain(&scripts.entity_recipes) {
        let name = r.name.clone().unwrap_or_default();
        let build = r.has_tag("EntityRecipe");
        let mut add = |full: &str| {
            let of = out.entry(full.to_string()).or_default();
            of.0.push(name.clone());
            of.1 |= build;
        };
        // a line's `-` line first, then the line
        let lines =
            (r.inputs.iter()).flat_map(|l| [r.input(*l).consume_from_item_script, Some(*l)]);
        for line in lines.flatten() {
            let IoScript::Input(input) = &r.io_lines[line] else {
                continue;
            };
            if input.accepts_any_item {
                continue;
            }
            for item in &input.loaded_items {
                if let Some(full) = scripts.get_script(&shared.item_index, item) {
                    if shared.item_by_full_type.contains_key(&full) {
                        add(&full);
                    }
                }
            }
            for tag in input.item_tags.iter().flatten() {
                for full in by_tag.get(tag).into_iter().flatten() {
                    add(full);
                }
            }
        }
    }
    let out = Rc::new(out);
    *s.state.recipe_uses.borrow_mut() = Some(out.clone());
    Ok(out)
}

/// ScriptManager.getBuildableRecipe: the first entity's recipe of that name that has the EntityRecipe tag
fn buildable_recipe(s: &Rc<JavaStatics>, name: &str) -> Result<Option<usize>, Fail> {
    let scripts = scripts(s)?;
    let mut all = scripts.entities.iter().filter_map(|e| e.craft_recipe);
    Ok(all.find(|i| {
        (scripts.recipe(*i))
            .is_some_and(|r| r.has_tag("EntityRecipe") && r.name.as_deref() == Some(name))
    }))
}

/// `!needToBeLearn() || SeeNotLearntRecipe || character.isRecipeActuallyKnown(recipe)`
fn may_see(s: &JavaStatics, r: &CraftRecipe, p: &IsoPlayerObject) -> bool {
    !r.need_to_be_learn || see_not_learnt_recipe(s) || is_recipe_actually_known(p, r)
}

/// Item.getUsedInRecipes(character); a null character gets every one
fn used_in(
    s: &Rc<JavaStatics>,
    full: &str,
    p: Option<&IsoPlayerObject>,
) -> Result<Vec<String>, Fail> {
    let uses = recipe_uses(s)?;
    let Some((names, _)) = uses.get(full) else {
        return Ok(Vec::new());
    };
    let Some(p) = p else {
        return Ok(names.clone());
    };
    let scripts = scripts(s)?;
    let index = scripts.craft_recipe_index();
    let by_full: HashMap<String, &CraftRecipe> = (scripts.craft_recipes.iter())
        .map(|r| (r.get_script_object_full_type(), r))
        .collect();
    // ScriptManager.getCraftRecipe: the craft recipe, else the one of the entity of that name
    let of = |name: &str| {
        let craft = scripts
            .get_script(&index, name)
            .and_then(|f| by_full.get(&f).copied());
        craft.or_else(|| {
            let e = scripts.entities.iter().find(|e| e.name == name)?;
            scripts.recipe(e.craft_recipe?)
        })
    };
    let mut seen: HashMap<&str, bool> = HashMap::new();
    let mut out = Vec::new();
    for n in names.iter() {
        let keep = seen
            .entry(n.as_str())
            .or_insert_with(|| of(n).is_some_and(|r| may_see(s, r, p)));
        if *keep {
            out.push(n.clone());
        }
    }
    Ok(out)
}

/// The full name of the receiver Item script
fn script_name(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<String, Fail> {
    let client = client(s)?;
    with_this!(cf, ItemObject, o, {
        Ok(client.item(o.0).ok_or_else(npe)?.full_name())
    })
}

/// An IsoGameCharacter argument, nil as null
fn character_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            let p = u.as_any().downcast_ref::<IsoPlayerObject>();
            let p = p.and_then(|p| p.inventory.owner.upgrade());
            p.map(Some)
                .ok_or_else(|| type_error("IsoGameCharacter", &Object::Userdata(u)))
        }
        o => Err(type_error("IsoGameCharacter", &o)),
    }
}

/// zombie.scripting.objects.Item
fn script_method(name: &str) -> Option<Imp> {
    Some(match name {
        // (), (IsoGameCharacter)
        "getUsedInRecipes" => |s, _, cf, n| {
            let p = if n == 2 { character_arg(cf, 1)? } else { None };
            if n != 2 {
                want_args(n, true, 0)?;
            }
            let v = used_in(s, &script_name(s, cf)?, p.as_deref())?;
            ret(cf, string_list(v))
        },
        "isUsedInRecipes" => |s, _, cf, n| {
            let p = if n == 2 { character_arg(cf, 1)? } else { None };
            if n != 2 {
                want_args(n, true, 0)?;
            }
            let v = used_in(s, &script_name(s, cf)?, p.as_deref())?;
            ret_bool(cf, !v.is_empty())
        },
        "isUsedInBuildRecipes" => |s, _, cf, n| {
            let p = if n == 2 { character_arg(cf, 1)? } else { None };
            if n != 2 {
                want_args(n, true, 0)?;
            }
            let uses = recipe_uses(s)?;
            let used = uses.get(&script_name(s, cf)?);
            let Some((names, true)) = used else {
                return ret_bool(cf, false);
            };
            if n != 2 {
                return ret_bool(cf, true);
            }
            let scripts = scripts(s)?;
            for name in names {
                if let Some(r) = buildable_recipe(s, name)?.and_then(|i| scripts.recipe(i)) {
                    // a null character is only asked about a recipe to learn
                    let see = match &p {
                        Some(p) => may_see(s, r, p),
                        None if !r.need_to_be_learn || see_not_learnt_recipe(s) => true,
                        None => return Err(npe()),
                    };
                    if see {
                        return ret_bool(cf, true);
                    }
                }
            }
            ret_bool(cf, false)
        },
        // Item.getIconFluidMask: `iconFluidMask`
        "getIconFluidMask" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = client(s)?;
            with_this!(cf, ItemObject, o, {
                let i = client.item(o.0).ok_or_else(npe)?;
                ret_str(cf, script_complex(i, "iconfluidmask").map(java::trim))
            })
        },
        _ => return None,
    })
}

/// `replaceTypesMap.get(key)` of "key type;key type"
fn replace_type(types: &str, key: &str) -> Option<String> {
    let mut found = None;
    for pair in java::split_char(types, ';') {
        let mut words = java::trim(pair).split_ascii_whitespace();
        if let (Some(k), Some(v), None) = (words.next(), words.next(), words.next()) {
            if k == key {
                found = Some(v.to_string());
            }
        }
    }
    found
}

/// InventoryItem.getOriginX/Y/Z: 0 unless hasOrigin (OriginX or OriginY not 0)
fn origin(cf: &FrameRef, n: i32, axis: usize) -> Ret {
    want_args(n, true, 0)?;
    let o = read_item(&item_arg(cf, 0)?, |i| Ok(Attributes::of(i).origin))?;
    ret_int(cf, if o[0] != 0 || o[1] != 0 { o[axis] } else { 0 })
}

/// The methods of an InventoryItem of Java class `class`.
pub(super) fn item_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // InventoryItem.isTrap: the script's
        (_, "isTrap") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| script_bool(i, "trap"))?;
            ret_bool(cf, v)
        },
        // InventoryItem.getAnimalTracks. NOT PORTED: the tracks a hunter picked up (setAnimalTracks), none are made
        (_, "getAnimalTracks") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            ret(cf, Object::Nil)
        },
        (_, "getMediaData") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = read_item(&item_arg(cf, 0)?, |i| Ok(i.recorded_media_id.clone()))?;
            let data = id.and_then(|id| super::exposed_radio::media_of_id(s, &id));
            ret(cf, data.map_or(Object::Nil, Object::Userdata))
        },
        // InventoryItem.getColor: `col`
        (_, "getColor") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let [r, g, b] = super::item_state::item_colour(s, &item)?;
            let a = read_item(&item, |i| Ok(i.col[3]))?;
            ret(
                cf,
                super::crafting::skin::color_object(Color { r, g, b, a }),
            )
        },
        // InventoryItem.isSealed: the name says so
        (_, "isSealed") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let name = read_item(&item_arg(cf, 0)?, |i| item_name(s, i))?;
            let sealed = script_fluid_text(s, "Fluid_Sealed")?;
            ret_bool(cf, name.contains(&sealed))
        },
        // InventoryItem.isWorn: `IsClothing() && isWorn()`; Clothing has its own (`item_state`)
        (c, "isWorn") if c != "Clothing" && c != "AlarmClockClothing" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            ret_bool(cf, false)
        },
        (
            "Clothing" | "AlarmClockClothing" | "InventoryContainer" | "Radio",
            "getClothingExtraSubmenu",
        ) => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_str(i, "clothingExtraSubmenu").map(str::to_string)
            })?;
            ret_str(cf, v.as_deref())
        },
        // Clothing.canBe3DRender: a model for the ground, or something worn on the head (cosmetic only over the eyes)
        ("Clothing" | "AlarmClockClothing", "canBe3DRender") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let (model, full, cosmetic, eyes) = with_script_and_all(s, &item, |i, script, _| {
                let model = super::item_fields::world_static_model(i, script);
                let at = script_complex(script, "bodylocation").unwrap_or_default();
                let at = at.strip_prefix("base:").unwrap_or(at);
                (
                    model.is_some_and(|m| !m.is_empty()),
                    script.full_name(),
                    script_bool(script, "cosmetic"),
                    at.eq_ignore_ascii_case("Eyes"),
                )
            })?;
            if model {
                return ret_bool(cf, true);
            }
            super::exposed_boot::load_clothing_assets(s)?;
            let client = client(s)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let assets = s.state.menu_clothing_assets.borrow();
            let at = shared.item_by_full_type.get(&full).copied();
            let asset = at.and_then(|at| assets.as_ref()?.0.get(at)?.as_ref());
            let bone = asset.ok_or_else(npe)?.attach_bone.as_deref();
            let head = bone.is_some_and(|b| b.eq_ignore_ascii_case("Bip01_Head"));
            ret_bool(cf, head && (!cosmetic || eyes))
        },
        // InventoryItem.getCount: `count`, the script's (setCount is not reached)
        (_, "getCount") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| script_int(i, "count"))?;
            ret_int(cf, v)
        },
        (_, "hasOrigin") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = read_item(&item_arg(cf, 0)?, |i| Ok(Attributes::of(i).origin))?;
            ret_bool(cf, o[0] != 0 || o[1] != 0)
        },
        (_, "getOriginX") => |_, _, cf, n| origin(cf, n, 0),
        (_, "getOriginY") => |_, _, cf, n| origin(cf, n, 1),
        (_, "getOriginZ") => |_, _, cf, n| origin(cf, n, 2),
        // InventoryItem.getEquipWornOrHotbarParent: the owner that has it attached or on the back, else getEquipParent
        (_, "getEquipWornOrHotbarParent") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let me = Object::Userdata(item.clone());
            if let Some(p) = ops::owner(&item)? {
                let who = player_object(&p);
                let class = "zombie.characters.IsoPlayer";
                let on = call(s, t, class, "isAttachedItem", &[who.clone(), me.clone()])?;
                let back = call(
                    s,
                    t,
                    class,
                    "getClothingItem_Back",
                    std::slice::from_ref(&who),
                )?;
                let worn = matches!(&back, Object::Userdata(b) if Rc::ptr_eq(b, &item));
                if matches!(on, Object::Boolean(true)) || worn {
                    return ret(cf, who);
                }
            }
            let p = super::container_items::equip_parent(&item)?;
            ret(cf, p.map_or(Object::Nil, |p| player_object(&p)))
        },
        // InventoryItem.getGunTypeString: the display names of the gun types
        (_, "getGunTypeString") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = super::item_tooltip::gun_type_string(s, &item_arg(cf, 0)?)?;
            ret_str(cf, Some(&v))
        },
        // InventoryItem.setNoRecipes
        (_, "setNoRecipes") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let item = item_arg(cf, 0)?;
            let v = if bool_arg(cf, 2)? {
                let p = character_arg(cf, 1)?.ok_or_else(npe)?;
                let p = p.player.borrow();
                let d = p.character.descriptor.as_ref().ok_or_else(npe)?;
                LuaValue::String(format!("{} {}", d.forename, d.surname))
            } else {
                LuaValue::Boolean(false)
            };
            let key = LuaValue::String("itemNoRecipes".to_string());
            ops::write(&item, |i| ops::set_mod_data(i, key, v))?;
            Ok(0)
        },
        // InventoryItem.setUnwanted -> IsoPlayer.setUnwanted(key): modData "itemUnwanted:" + key
        (_, "setUnwanted") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let key = read_item(&item_arg(cf, 0)?, |i| Ok(unwanted_key(i)))?;
            let p = character_arg(cf, 1)?.ok_or_else(npe)?;
            let v = Object::Boolean(bool_arg(cf, 2)?);
            KahluaTableImpl::rawset(&mod_data(&p), Object::str(&key), v);
            Ok(0)
        },
        (_, "getReplaceType") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let key = string_arg_nn(cf, 1)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_complex(i, "replacetypes").and_then(|v| replace_type(v, &key))
            })?;
            ret_str(cf, v.as_deref())
        },
        ("DrainableComboItem", "canConsolidate") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                !script_bool(i, "cantBeConsolided")
            })?;
            ret_bool(cf, v)
        },
        ("Food", "isCookedInMicrowave") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| match &i.kind {
                ItemKind::Food(f) => Ok(f.cooked_in_microwave),
                _ => Err(npe()),
            })?;
            ret_bool(cf, v)
        },
        // HandWeapon.setAmmoPerShoot. PLACEHOLDER: getAmmoPerShoot stays 1 (a burst spends one round)
        ("HandWeapon", "setAmmoPerShoot") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            item_arg(cf, 0)?;
            int_arg(cf, 1)?;
            Ok(0)
        },
        // AlarmClock.getAlarmSquare, AlarmClockClothing.getAlarmSquare
        ("AlarmClock" | "AlarmClockClothing", "getAlarmSquare") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let mut sq = Object::Nil;
            if let Some(c) = outermost_container(&item)? {
                // the parent's own square too: getSourceGrid gives it for a map object, and a character has one
                let class = c.class().name;
                sq = call(s, t, class, "getSourceGrid", &[Object::Userdata(c.clone())])?;
                if matches!(sq, Object::Nil) {
                    if let Some(p) = super::item_place::character_of(&c)? {
                        sq = p.current.borrow().clone().map_or(Object::Nil, ud);
                    }
                }
                if matches!(sq, Object::Nil) {
                    if let Some(bag) = super::item_place::containing_item(&c)? {
                        sq = item_square(s, &bag)?;
                    }
                }
            }
            if matches!(sq, Object::Nil) {
                sq = item_square(s, &item)?;
            }
            ret(cf, sq)
        },
        // GameEntity.getComponent: the fluid container and the menu entries. NOT PORTED: the others
        (_, "getComponent") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let id = super::fluid_container::component_id(cf, 1)?;
            let item = item_arg(cf, 0)?;
            let has = |id: i16| {
                read_item(&item, |i| {
                    Ok((i.components.iter().flatten()).any(|(c, _)| *c == id))
                })
            };
            let v = match id {
                None => Object::Nil,
                Some(2) => {
                    let class = item.class().name;
                    let me = Object::Userdata(item.clone());
                    call(s, t, class, "getFluidContainer", &[me])?
                }
                Some(23) if has(23)? => {
                    let entries =
                        with_script_and_all(s, &item, |_, i, _| i.context_entries.clone())?;
                    ud(Rc::new(ConfigObject(entries)))
                }
                Some(id) if has(id)? => {
                    return Err(super::item_place::not_ported(
                        "GameEntity.getComponent of an item",
                    ))
                }
                Some(_) => Object::Nil,
            };
            ret(cf, v)
        },
        _ => return None,
    })
}

/// `item.getWorldItem().getSquare()`
fn item_square(s: &Rc<JavaStatics>, item: &Value) -> Result<Object, Fail> {
    Ok(world_item(item)?.map_or(Object::Nil, |w| {
        let (x, y, z) = w.at;
        Object::Userdata(super::exposed_player::square_object(&s.state, x, y, z))
    }))
}

/// ContextMenuConfig and EntryScript
fn config_method(class: &str, name: &str) -> Option<Imp> {
    macro_rules! text {
        ($field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, EntryObject, e, ret_str(cf, e.0.$field.as_deref()))
            }
        };
    }
    Some(match (class, name) {
        (CONFIG, "getEntries") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ConfigObject, c, {
                let all = c.0.iter().map(|e| ud(Rc::new(EntryObject(e.clone()))));
                ret(cf, list_result(all.collect()))
            })
        },
        (ENTRY, "getMenu") => text!(menu),
        (ENTRY, "getIcon") => text!(icon),
        (ENTRY, "getTimedAction") => text!(timed_action),
        (ENTRY, "getOpenWindow") => text!(open_window),
        (ENTRY, "getCustomSubmenu") => text!(custom_submenu),
        (ENTRY, "getCustomFunction") => text!(custom_function),
        (ENTRY, "getExtraParam") => text!(extra_param),
        (ENTRY, "getAllowDistance") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, EntryObject, e, ret_bool(cf, e.0.allow_distance))
        },
        (ENTRY, "getTime") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, EntryObject, e, ret_int(cf, e.0.time))
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        SCRIPT_ITEM => return script_method(name),
        CONFIG | ENTRY => return config_method(class, name),
        _ => {}
    }
    Some(match (class, name) {
        ("zombie.scripting.ScriptManager", "getBuildableRecipe") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let found = match cf.get(1) {
                Object::Nil => None,
                _ => buildable_recipe(s, &string_arg_nn(cf, 1)?)?,
            };
            ret(cf, recipe_object(s, found))
        },
        // WornItems.getBodyLocationGroup: the group its owner was made with, "Human"
        ("zombie.characters.WornItems.WornItems", "getBodyLocationGroup") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let g = s.state.body_locations.borrow_mut().get_group("Human")?;
            ret(cf, ud(g))
        },
        ("zombie.characters.IsoPlayer", "getAutoDrink") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.player.borrow().auto_drink;
            ret_bool(cf, v.unwrap_or(false))
        },
        ("zombie.characters.IsoPlayer", "setAutoDrink") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?.player.borrow_mut().auto_drink = Some(bool_arg(cf, 1)?);
            Ok(0)
        },
        // IsoPlayer.setBannedAttacking: only the joypad's focus on the inventory bans it, and the port binds none
        ("zombie.characters.IsoPlayer", "setBannedAttacking") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            bool_arg(cf, 1)?;
            Ok(0)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::replace_type;

    /// Item.DoParam "ReplaceTypes": `put` keeps the last of a key, a piece that is no pair is dropped
    #[test]
    fn replace_types() {
        let v =
            "WaterSource Base.WaterPot; PetrolSource  Base.GasPot;Bad;A b c;WaterSource Base.Pot2";
        assert_eq!(replace_type(v, "WaterSource").as_deref(), Some("Base.Pot2"));
        assert_eq!(
            replace_type(v, "PetrolSource").as_deref(),
            Some("Base.GasPot")
        );
        assert_eq!(replace_type(v, "Bad"), None);
        assert_eq!(replace_type(v, "A"), None);
    }
}
