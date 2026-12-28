//! zombie.scripting.objects.EvolvedRecipe over the session's items: what can go into a dish, and putting it there; the
//! parts of zombie.inventory.RecipeManager about them.
//!
//! NOT PORTED: UniqueRecipe (`checkUniqueRecipe`: 42.23 has no `uniquerecipe` script), Food's `alcoholic`, `tainted`
//! and `reduceInfectionPower` of the dish (no save of the port keeps them: they stay the script's), the unhappiness and
//! the boredom of a result that is not a Food.
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::container_search::{compare_type, list_result, short_type};
use super::crafting::item_ops as ops;
use super::exposed_client::static_args;
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, want_args, ArrayListObject,
};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::fluid_container::fluid_of;
use super::item_place::{add_item, loose_item, not_ported, read_item, remove, values_of};
use super::item_state::{
    endurance_change, hunger_change, rotten, stress_change, thirst_change, unhappy_change,
};
use super::item_tooltip::{fluid_def, is_no_recipes, mod_text_of};
use super::item_uses::{current_uses_float, use_item};
use super::new_game_player::{client, create_item, perk_level};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{has_tag, script_bool, script_int, script_str};
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::scripting::item::Item as ScriptItem;
use crate::zombie::scripting::objects::evolved_recipe::{two_decimals, EvolvedRecipe, ItemRecipe};

const RECIPE: &str = "zombie.scripting.objects.EvolvedRecipe";
const ITEM_RECIPE: &str = "zombie.scripting.objects.ItemRecipe";
const MANAGER: &str = "zombie.inventory.RecipeManager";
const COOKING: &str = "Cooking";

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;
type Player = Rc<IsoPlayerObject>;

/// An EvolvedRecipe, by its place in `ScriptManager::evolved_recipes`
struct EvolvedRecipeObject(usize);
impl Userdata for EvolvedRecipeObject {
    fn class(&self) -> &'static JavaClass {
        class_named(RECIPE)
    }
    fn java_to_string(&self) -> String {
        format!("{RECIPE}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct ItemRecipeObject(ItemRecipe);
impl Userdata for ItemRecipeObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ITEM_RECIPE)
    }
    fn java_to_string(&self) -> String {
        format!("{ITEM_RECIPE}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Runs `f` on every evolved recipe
fn with_recipes<R>(s: &Js, f: impl FnOnce(&[EvolvedRecipe]) -> Result<R, Fail>) -> Result<R, Fail> {
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    f(&shared.scripts.evolved_recipes)
}

/// Runs `f` on the receiver
fn this<R>(
    s: &Js,
    cf: &FrameRef,
    f: impl FnOnce(&EvolvedRecipe) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let at = match cf.get(0) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<EvolvedRecipeObject>()
            .map(|r| r.0),
        _ => None,
    };
    let at = at.ok_or_else(npe)?;
    with_recipes(s, |all| f(all.get(at).ok_or_else(npe)?))
}

fn character(cf: &FrameRef, i: i32) -> Result<Player, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .and_then(|p| p.inventory.owner.upgrade())
            .ok_or_else(npe),
        _ => Err(npe()),
    }
}

fn cooking(p: &IsoPlayerObject) -> i32 {
    perk_level(p, COOKING)
}

/// IsoGameCharacter.getFullName
fn full_name(p: &IsoPlayerObject) -> String {
    let player = p.player.borrow();
    match &player.character.descriptor {
        Some(d) => format!("{} {}", d.forename, d.surname),
        None => "Bob Smith".into(),
    }
}

fn food(i: &InventoryItem) -> Option<&FoodSave> {
    match &i.kind {
        ItemKind::Food(f) => Some(f),
        _ => None,
    }
}

/// zombie.characters.IsoGameCharacter.isKnownPoison(InventoryItem)
pub(super) fn is_known_poison(s: &Js, p: &IsoPlayerObject, item: &Value) -> Result<bool, Fail> {
    with_script_and_all(s, item, |i, script, _| {
        if has_tag(script, "base:nodetect") {
            return false;
        }
        if has_tag(script, "base:showpoison") {
            return true;
        }
        let Some(f) = food(i) else {
            return false;
        };
        if f.poison_power <= 0 {
            return false;
        }
        if script_str(script, "herbalistType").is_some_and(|v| !v.is_empty()) {
            // isRecipeActuallyKnown("Herbalist")
            let player = p.player.borrow();
            let c = &player.character;
            return c.cheats.is_set("KnowAllRecipes")
                || c.known_recipes.iter().any(|r| r == "Herbalist");
        }
        f.poison_detection_level >= 0 && cooking(p) >= 10 - f.poison_detection_level
            || mod_text_of(i, "addedPoisonBy") == Some(full_name(p).as_str())
    })
}

/// InventoryItem.isSpice; Food's own is the script's too
fn is_spice(script: &ScriptItem) -> bool {
    script_bool(script, "spice")
}

fn is_result_item(r: &EvolvedRecipe, i: &InventoryItem) -> bool {
    r.result_type() == short_type(i)
}

/// zombie.scripting.objects.EvolvedRecipe.isSpiceAdded
fn is_spice_added(r: &EvolvedRecipe, base: &InventoryItem, full_type: &str, spice: bool) -> bool {
    if !is_result_item(r, base) || !spice {
        return false;
    }
    food(base)
        .and_then(|f| f.spices.as_ref())
        .is_some_and(|l| l.iter().any(|v| v == full_type))
}

/// zombie.scripting.objects.EvolvedRecipe.hasMinimumWater
fn has_minimum_water(s: &Js, r: &EvolvedRecipe, base: &InventoryItem) -> Result<bool, Fail> {
    let Some(fluid) = fluid_of(base) else {
        return Ok(false);
    };
    for (name, _) in &fluid.fluids {
        if !fluid_def(s, name)?.ok_or_else(npe)?.is("Water") {
            return Ok(false);
        }
    }
    let less = fluid.filled_ratio() < r.minimum_water;
    Ok(!less)
}

fn same(a: &Value, b: &Value) -> bool {
    Rc::ptr_eq(a, b)
}

/// The containers argument with the character's inventory in it: the original adds it to the caller's own list
fn containers_with_inventory(o: &Object, p: &Player) -> Result<Vec<Value>, Fail> {
    let own: Value = p.inventory.clone();
    let list = match o {
        Object::Nil => return Ok(vec![own]),
        Object::Userdata(u) => u.as_any().downcast_ref::<ArrayListObject>(),
        _ => None,
    };
    let mut list = list.ok_or_else(npe)?.0.borrow_mut();
    let is_own = |o: &Object| matches!(o, Object::Userdata(u) if same(u, &own));
    if !list.iter().any(is_own) {
        list.push(Object::Userdata(own));
    }
    Ok(list
        .iter()
        .filter_map(|o| match o {
            Object::Userdata(u) => Some(u.clone()),
            _ => None,
        })
        .collect())
}

/// zombie.scripting.objects.EvolvedRecipe.getItemsCanBeUse
fn items_can_be_use(
    s: &Js,
    r: &EvolvedRecipe,
    p: &Player,
    base: &Value,
    containers: &Object,
) -> Result<Vec<Value>, Fail> {
    let level = cooking(p);
    let base = read_item(base, |i| Ok(i.clone()))?;
    let extra = base.extra_item_types.len();
    if extra == 0 {
        let fluid = || fluid_of(&base).map(|f| f.filled_ratio() > 0.0);
        if r.minimum_water > 0.0 && !has_minimum_water(s, r, &base)?
            || r.minimum_water == 0.0 && fluid() == Some(true)
        {
            return Ok(Vec::new());
        }
    }
    let containers = containers_with_inventory(containers, p)?;
    let mut contents = Vec::new();
    for c in &containers {
        contents.push(values_of(c)?);
    }
    let mut result: Vec<Value> = Vec::new();
    for (ty, item_recipe) in r.items_in_order() {
        for u in contents.iter().flatten() {
            // checkItemCanBeUse
            let ok = with_script_and_all(s, u, |i, script, _| {
                compare_type(ty, i)
                    && can_be_used(r, item_recipe, &base, i, script, level)
                    && !is_no_recipes(i, p)
            })?;
            if ok {
                result.push(u.clone());
            }
        }
    }
    if extra >= 3 {
        for u in contents.iter().flatten() {
            // Food.poisonLevelForRecipe: the script's PoisonDetectionLevel (Item.InstanceItem)
            let candidate = with_script_and_all(s, u, |i, script, _| {
                food(i).is_some()
                    && script_int(script, "poisonDetectionLevel") >= 0
                    && !is_no_recipes(i, p)
            })?;
            if candidate && is_known_poison(s, p, u)? && !result.iter().any(|v| same(v, u)) {
                result.push(u.clone());
            }
        }
    }
    Ok(result)
}

/// The test of zombie.scripting.objects.EvolvedRecipe.checkItemCanBeUse on one item
fn can_be_used(
    r: &EvolvedRecipe,
    item_recipe: &ItemRecipe,
    base: &InventoryItem,
    i: &InventoryItem,
    script: &ScriptItem,
    cooking_level: i32,
) -> bool {
    let spice = is_spice(script);
    let spice_fits = || {
        if is_result_item(r, base) {
            !is_spice_added(r, base, &i.full_type, spice)
        } else {
            r.can_add_spices_empty
        }
    };
    match food(i).filter(|_| item_recipe.use_ != -1) {
        Some(f) => {
            let spoiled = f.burnt || rotten(f) && cooking_level < 7;
            let ok = if spice {
                spice_fits() && !spoiled
            } else {
                let extra = base.extra_item_types.len() as i32;
                (extra == 0 || extra < r.max_items) && !spoiled
            };
            ok && !(f.frozen && !r.allow_frozen_item)
        }
        None if spice => spice_fits(),
        None => true,
    }
}

/// zombie.scripting.objects.EvolvedRecipe.needToBeCooked
fn need_to_be_cooked(r: &EvolvedRecipe, i: &InventoryItem) -> bool {
    let (cooked, burnt) = food(i).map_or((false, false), |f| (f.cooked, f.burnt));
    match r.item(short_type(i)) {
        None => true,
        Some(k) => k.cooked == cooked || k.cooked == burnt || !k.cooked,
    }
}

/// `abs(getBaseHunger() - (getBaseHunger() - part * getBaseHunger()))` with two decimals: what a cook of that level
/// takes of a rotten food; None below level 7
fn rotten_hunger(f: &FoodSave, cooking_level: i32) -> Option<f32> {
    let part = match cooking_level {
        7 | 8 => 0.05f32,
        9 | 10 => 0.1f32,
        _ => return None,
    };
    let v = f.base_hunger - (f.base_hunger - part * f.base_hunger);
    Some(two_decimals(v.abs(), true))
}

/// `Math.abs(a / b)`, at most 1
fn part_used(a: f32, b: f32) -> f32 {
    let v = (a / b).abs();
    if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// Adds the part of the four nutrients and, with `take`, takes it from the ingredient
fn add_nutrition(base: &mut FoodSave, used: &FoodSave, boost: f32, part: f32) {
    base.calories += used.calories * boost * part;
    base.proteins += used.proteins * boost * part;
    base.carbohydrates += used.carbohydrates * boost * part;
    base.lipids += used.lipids * boost * part;
}

fn take_nutrition(used: &mut FoodSave, part: f32) {
    used.calories -= used.calories * part;
    used.proteins -= used.proteins * part;
    used.carbohydrates -= used.carbohydrates * part;
    used.lipids -= used.lipids * part;
}

/// The herbal tea's part of EvolvedRecipe.addItem; only a spice gives its endurance
fn add_herbs(
    base: &mut FoodSave,
    used: &InventoryItem,
    script: &ScriptItem,
    spice: bool,
) -> Result<(), Fail> {
    let f = food(used).ok_or_else(npe)?;
    base.food_sickness_change = base.get_food_sickness_change() + f.get_food_sickness_change();
    base.pain_reduction += f.pain_reduction;
    base.flu_reduction += f.flu_reduction;
    base.stress_change = base_stress(base) + stress_change(used)?;
    if spice && endurance_change(f) > 0.0 {
        base.end_change = endurance_change(base) + endurance_change(f);
    }
    if base.get_food_sickness_change() > 12 {
        base.food_sickness_change = 12;
    }
    if has_tag(script, "base:boostsflurecovery") {
        base.flu_reduction += 5;
    }
    Ok(())
}

/// Food.getStressChange of the dish itself
fn base_stress(f: &FoodSave) -> f32 {
    let v = f.stress_change;
    if f.burnt {
        v / 4.0f32
    } else if rotten(f) {
        v / 2.0f32
    } else if f.age >= f.off_age as f32 {
        v / 1.3f32
    } else if f.cooked {
        v * 1.3f32
    } else {
        v
    }
}

/// zombie.scripting.objects.EvolvedRecipe.useSpice(Food, Food, float, int, IsoGameCharacter)
fn use_spice(
    s: &Js,
    t: &mut KahluaThread,
    r: &EvolvedRecipe,
    used: &Value,
    base: &Value,
    mut used_hunger: f32,
    cooking_level: i32,
) -> Result<(), Fail> {
    let mut u = read_item(used, |i| Ok(i.clone()))?;
    if read_item(base, |b| Ok(is_spice_added(r, b, &u.full_type, true)))? {
        return Ok(());
    }
    let real_used_hunger = used_hunger;
    let full_type = u.full_type.clone();
    let ItemKind::Food(f) = &mut u.kind else {
        return Err(npe());
    };
    if rotten(f) {
        used_hunger = rotten_hunger(f, cooking_level).unwrap_or(used_hunger);
    }
    let boost = cooking_level as f32 / 15.0f32 + 1.0f32;
    ops::write(base, |b| {
        let ItemKind::Food(b) = &mut b.kind else {
            return Err(npe());
        };
        b.spices.get_or_insert_with(Vec::new).push(full_type);
        b.unhappy_change -= used_hunger * 200.0f32;
        b.boredom_change -= used_hunger * 200.0f32;
        add_nutrition(b, f, boost, part_used(used_hunger, f.hung_change));
        Ok(())
    })??;
    take_nutrition(f, part_used(real_used_hunger, f.hung_change));
    f.hung_change += real_used_hunger;
    let left = f64::from(hunger_change(f));
    ops::write(used, |i| i.kind = u.kind)?;
    if left > -0.01 {
        use_item(s, t, used)?;
    }
    Ok(())
}

/// The first part of zombie.scripting.objects.EvolvedRecipe.addItem: the result item in place of the base one
fn make_result(
    s: &Js,
    t: &mut KahluaThread,
    r: &EvolvedRecipe,
    old: &Value,
    p: &Player,
) -> Result<Value, Fail> {
    let result = r.result_item.as_deref().ok_or_else(npe)?;
    let Some(mut item) = create_item(s, t, result)? else {
        return Ok(old.clone());
    };
    let o = read_item(old, |i| Ok(i.clone()))?;
    if [o.color_red, o.color_green, o.color_blue] != [1.0f32; 3] {
        item.color_red = o.color_red;
        item.color_green = o.color_green;
        item.color_blue = o.color_blue;
    }
    if o.model_index != -1 {
        item.model_index = o.model_index;
    }
    if let ItemKind::Food(f) = &mut item.kind {
        f.calories = 0.0;
        f.carbohydrates = 0.0;
        f.proteins = 0.0;
        f.lipids = 0.0;
        f.is_cookable = r.cookable;
        f.hung_change = 0.0;
        f.base_hunger = 0.0;
        if let Some(prev) = food(&o) {
            f.hung_change = prev.hung_change;
            f.base_hunger = prev.base_hunger;
            if prev.off_age_max != 1_000_000_000 && f.off_age_max != 1_000_000_000 {
                f.age = f.off_age_max as f32 * (prev.age / prev.off_age_max as f32);
            }
            f.calories = prev.calories;
            f.proteins = prev.proteins;
            f.lipids = prev.lipids;
            f.carbohydrates = prev.carbohydrates;
            f.thirst_change = thirst_change(prev);
        }
        f.unhappy_change = 0.0;
        f.boredom_change = 0.0;
    }
    item.favorite = o.favorite;
    let item = loose_item(item)?;
    if matches!(o.kind, ItemKind::Weapon(_)) {
        ops::set_condition_from(s, t, &item, old)?;
        let key = LuaValue::String(format!("condition:{}", short_type(&o)));
        let value = f64::from(o.condition) / f64::from(o.condition_max);
        ops::write(&item, |i| {
            ops::set_mod_data(i, key, LuaValue::Number(value))
        })?;
    }
    ops::set_condition(s, t, &item, o.condition, false)?;
    let c: Value = p.inventory.clone();
    remove(s, t, &c, old)?;
    add_item(s, t, &c, &item)?;
    Ok(item)
}

/// zombie.scripting.objects.EvolvedRecipe.addItem
fn add_ingredient(
    s: &Js,
    t: &mut KahluaThread,
    r: &EvolvedRecipe,
    base: Value,
    used: &Value,
    p: &Player,
) -> Result<Value, Fail> {
    let level = cooking(p);
    let base = if read_item(&base, |i| Ok(is_result_item(r, i)))? {
        base
    } else {
        make_result(s, t, r, &base, p)?
    };
    let used_item = read_item(used, |i| Ok(i.clone()))?;
    let base_is_food = read_item(&base, |i| Ok(food(i).is_some()))?;
    if let Some(use_) = r
        .item(short_type(&used_item))
        .map(|k| k.use_)
        .filter(|u| *u > -1)
    {
        let spice = with_script_and_all(s, used, |_, script, _| is_spice(script))?;
        if food(&used_item).is_none() {
            if spice && base_is_food {
                // useSpice(InventoryItem, Food, int, int, IsoGameCharacter)
                let ty = &used_item.full_type;
                if !read_item(&base, |b| Ok(is_spice_added(r, b, ty, true)))? {
                    ops::write(&base, |b| {
                        if let ItemKind::Food(f) = &mut b.kind {
                            f.spices.get_or_insert_with(Vec::new).push(ty.clone());
                        }
                    })?;
                    use_item(s, t, used)?;
                }
                return Ok(base);
            }
            use_item(s, t, used)?;
        } else {
            // `(Food)baseItem`
            if !base_is_food {
                return Err(not_ported(
                    "ClassCastException: a Food into a dish that is not one",
                ));
            }
            let used_hunger = use_ as f32 / 100.0f32;
            let tea = |s: &Js, u: &Value| {
                with_script_and_all(s, u, |_, i, _| has_tag(i, "base:herbaltea"))
            };
            let herbal_tea = tea(s, &base)? && tea(s, used)?;
            if spice {
                if herbal_tea {
                    herbs(s, &base, used, true)?;
                }
                use_spice(s, t, r, used, &base, used_hunger, level)?;
                return Ok(base);
            }
            add_food(s, t, &base, used, used_hunger, level, herbal_tea)?;
        }
        add_extra_item(s, &base, &used_item.full_type)?;
    }
    if food(&used_item).is_some_and(|f| f.poison_power > 0) && base_is_food {
        add_poison(&base, used, p)?;
    }
    // checkUniqueRecipe: no script of that kind (see the module's note)
    super::exposed_xp::add_xp(s, t, p, COOKING, 3.0, true, false)?;
    Ok(base)
}

fn herbs(s: &Js, base: &Value, used: &Value, spice: bool) -> Result<(), Fail> {
    let mut b = read_item(base, |i| Ok(i.clone()))?;
    let ItemKind::Food(f) = &mut b.kind else {
        return Err(npe());
    };
    with_script_and_all(s, used, |u, script, _| add_herbs(f, u, script, spice))??;
    ops::write(base, |i| i.kind = b.kind)
}

/// The part of EvolvedRecipe.addItem for a food that is not a spice
fn add_food(
    s: &Js,
    t: &mut KahluaThread,
    base: &Value,
    used: &Value,
    mut used_hunger: f32,
    level: i32,
    herbal_tea: bool,
) -> Result<(), Fail> {
    let mut u = read_item(used, |i| Ok(i.clone()))?;
    let used_type = u.full_type.clone();
    let ItemKind::Food(f) = &mut u.kind else {
        return Err(npe());
    };
    let mut use_all = false;
    if rotten(f) {
        used_hunger = rotten_hunger(f, level).unwrap_or(used_hunger);
        use_all = true;
    }
    if hunger_change(f).abs() < used_hunger {
        used_hunger = two_decimals(hunger_change(f), false);
        use_all = true;
    }
    let (dried, dish) = (
        with_script_and_all(s, used, |_, i, _| has_tag(i, "base:driedfood"))?,
        read_item(base, |i| Ok(i.extra_item_types.clone()))?,
    );
    // the fewer times it is in the dish already, the happier
    let mut changer = dish.iter().filter(|v| **v == used_type).count() as i32;
    let extra = dish.len() as i32;
    if extra > 0 && extra - 2 > level {
        changer += extra - 2 - level * 3;
    }
    let mut real_used_hunger = used_hunger - (3 * level) as f32 / 100.0f32 * used_hunger;
    let part = part_used(real_used_hunger, f.hung_change);
    let boost = level as f32 / 15.0f32 + 1.0f32;
    let thirst = f.thirst_change * boost * part;
    ops::write(base, |b| {
        let ItemKind::Food(b) = &mut b.kind else {
            return Err(npe());
        };
        b.hung_change -= used_hunger;
        b.base_hunger -= used_hunger;
        if f.dangerous_uncooked && !f.cooked && !f.burnt {
            b.dangerous_uncooked = true;
        }
        b.unhappy_change -= (5 - changer * 5) as f32;
        Ok(())
    })??;
    if with_script_and_all(s, base, |b, script, _| unhappy_change(b, script))?? > 25.0 {
        ops::write(base, |b| {
            if let ItemKind::Food(b) = &mut b.kind {
                b.unhappy_change = 25.0;
            }
        })?;
    }
    ops::write(base, |b| {
        if let ItemKind::Food(b) = &mut b.kind {
            add_nutrition(b, f, boost, part);
            if !dried {
                b.thirst_change += thirst;
            }
        }
    })?;
    if f.cooked {
        real_used_hunger = (f64::from(real_used_hunger) / 1.3) as f32;
    }
    f.hung_change += real_used_hunger;
    f.base_hunger += real_used_hunger;
    f.thirst_change = thirst_change(f) - thirst;
    ops::write(used, |i| i.kind = u.kind)?;
    let unhappy = with_script_and_all(s, used, |i, script, _| unhappy_change(i, script))??;
    let left = ops::write(used, |i| {
        let ItemKind::Food(f) = &mut i.kind else {
            return Err(npe());
        };
        f.unhappy_change = unhappy - unhappy * part;
        take_nutrition(f, part);
        Ok(hunger_change(f))
    })??;
    if herbal_tea {
        herbs(s, base, used, false)?;
    }
    // the item keeps its fatigue change when it is used up here: the original changes it on the object it still holds
    let fatigue = read_item(used, |i| Ok(food(i).map_or(0.0, |f| f.fatigue_change)))?;
    if fatigue < 0.0 {
        ops::write(base, |b| {
            if let ItemKind::Food(b) = &mut b.kind {
                b.fatigue_change = fatigue * part;
            }
        })?;
        ops::write(used, |i| {
            if let ItemKind::Food(f) = &mut i.kind {
                f.fatigue_change = fatigue - fatigue * part;
            }
        })?;
    }
    if f64::from(left) >= -0.02 || use_all {
        use_item(s, t, used)?;
    }
    Ok(())
}

/// zombie.inventory.InventoryItem.addExtraItem(String), with the registry id the save writes
pub(super) fn add_extra_item(s: &Js, u: &Value, full_type: &str) -> Result<(), Fail> {
    let id = super::exposed_player::with_tables(s, |_, t| {
        let id = t.dictionary.item_types.get(full_type).copied();
        id.ok_or_else(|| not_ported("addExtraItem of an item the world's dictionary lacks"))
    })?;
    ops::write(u, |i| {
        i.extra_items.push(id);
        i.extra_item_types.push(full_type.to_string());
    })
}

/// zombie.scripting.objects.EvolvedRecipe.addPoison
fn add_poison(base: &Value, used: &Value, p: &Player) -> Result<(), Fail> {
    let (detection, power) = read_item(used, |i| {
        let f = food(i).ok_or_else(npe)?;
        Ok((f.poison_detection_level, f.poison_power))
    })?;
    let name = full_name(p);
    ops::write(base, |b| {
        if let ItemKind::Food(f) = &mut b.kind {
            if f.poison_detection_level == -1 {
                f.poison_detection_level = 0;
            }
            f.poison_detection_level = (f.poison_detection_level + detection).min(10);
            f.poison_power += power;
        }
        let key = LuaValue::String("addedPoisonBy".into());
        ops::set_mod_data(b, key, LuaValue::String(name));
    })?;
    ops::write(used, |i| {
        if let ItemKind::Food(f) = &mut i.kind {
            f.poison_power = 0;
        }
    })
}

fn recipe_list(cf: &FrameRef, list: impl Iterator<Item = usize>) -> Ret {
    let of = |i| Object::Userdata(Rc::new(EvolvedRecipeObject(i)));
    ret(cf, list_result(list.map(of).collect()))
}

/// The Java method of EvolvedRecipe that answers a String field
macro_rules! text {
    (|$r:ident| $v:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v: Option<String> = this(s, cf, |$r| Ok($v))?;
            ret_str(cf, v.as_deref())
        }
    };
}

macro_rules! get {
    ($ret:ident, |$r:ident| $v:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = this(s, cf, |$r| Ok($v))?;
            $ret(cf, v)
        }
    };
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == ITEM_RECIPE {
        return item_recipe_method(name);
    }
    if class != RECIPE {
        return None;
    }
    Some(match name {
        "getName" => text!(|r| Some(r.display_name.clone())),
        "getOriginalname" => text!(|r| Some(r.original_name.clone())),
        "getUntranslatedName" => text!(|r| Some(r.name.clone())),
        "getBaseItem" => text!(|r| r.base_item.clone()),
        "getResultItem" => text!(|r| Some(r.result_type().to_string())),
        "getFullResultItem" => text!(|r| r.result_item.clone()),
        "getAddIngredientSound" => text!(|r| r.add_ingredient_sound.clone()),
        "getMinimumWater" => get!(ret_float, |r| r.minimum_water),
        "getMaxItems" => get!(ret_int, |r| r.max_items),
        "isCookable" => get!(ret_bool, |r| r.cookable),
        // setIsHidden and setAllowFrozenItem, which only mods call: NOT PORTED
        "isHidden" => get!(ret_bool, |r| r.hidden),
        "isAllowFrozenItem" => get!(ret_bool, |r| r.allow_frozen_item),
        "getPossibleItems" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let of = |(_, k): &(String, ItemRecipe)| {
                Object::Userdata(Rc::new(ItemRecipeObject(k.clone())) as Value)
            };
            let v = this(s, cf, |r| {
                Ok(r.items_in_order().into_iter().map(of).collect())
            })?;
            ret(cf, list_result(v))
        },
        "getItemRecipe" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let ty = read_item(&item_arg(cf, 1)?, |i| Ok(short_type(i).to_string()))?;
            let v = this(s, cf, |r| Ok(r.item(&ty).cloned()))?;
            ret(
                cf,
                v.map_or(Object::Nil, |k| {
                    Object::Userdata(Rc::new(ItemRecipeObject(k)))
                }),
            )
        },
        "needToBeCooked" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let item = item_arg(cf, 1)?;
            let v = this(s, cf, |r| read_item(&item, |i| Ok(need_to_be_cooked(r, i))))?;
            ret_bool(cf, v)
        },
        "isResultItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if matches!(cf.get(1), Object::Nil) {
                return ret_bool(cf, false);
            }
            let item = item_arg(cf, 1)?;
            let v = this(s, cf, |r| read_item(&item, |i| Ok(is_result_item(r, i))))?;
            ret_bool(cf, v)
        },
        "isSpiceAdded" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (base, item) = (item_arg(cf, 1)?, item_arg(cf, 2)?);
            let (ty, spice) = with_script_and_all(s, &item, |i, script, _| {
                (i.full_type.clone(), is_spice(script))
            })?;
            let v = this(s, cf, |r| {
                read_item(&base, |b| Ok(is_spice_added(r, b, &ty, spice)))
            })?;
            ret_bool(cf, v)
        },
        "hasMinimumWater" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let item = read_item(&item_arg(cf, 1)?, |i| Ok(i.clone()))?;
            let v = this(s, cf, |r| has_minimum_water(s, r, &item))?;
            ret_bool(cf, v)
        },
        "getItemsCanBeUse" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (p, base) = (character(cf, 1)?, item_arg(cf, 2)?);
            let v = this(s, cf, |r| items_can_be_use(s, r, &p, &base, &cf.get(3)))?;
            ret(
                cf,
                list_result(v.into_iter().map(Object::Userdata).collect()),
            )
        },
        "isItemUsableInRecipe" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (p, base, id) = (character(cf, 1)?, item_arg(cf, 2)?, int_arg(cf, 3)?);
            let v = this(s, cf, |r| items_can_be_use(s, r, &p, &base, &Object::Nil))?;
            for u in v {
                if read_item(&u, |i| Ok(i.id))? == id {
                    return ret_bool(cf, true);
                }
            }
            ret_bool(cf, false)
        },
        "addItem" => |s, t, cf, n| {
            want_args(n, true, 3)?;
            let (base, used, p) = (item_arg(cf, 1)?, item_arg(cf, 2)?, character(cf, 3)?);
            // out of the shared scripts: OnCreate and OnUse run Lua
            let r = this(s, cf, |r| Ok(r.clone()))?;
            let v = add_ingredient(s, t, &r, base, &used, &p)?;
            ret(cf, Object::Userdata(v))
        },
        _ => return None,
    })
}

fn item_recipe_method(name: &str) -> Option<Imp> {
    fn of(cf: &FrameRef, n: i32) -> Result<ItemRecipe, Fail> {
        want_args(n, true, 0)?;
        match cf.get(0) {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<ItemRecipeObject>()
                .map(|k| k.0.clone())
                .ok_or_else(npe),
            _ => Err(npe()),
        }
    }
    Some(match name {
        "getUse" => |_, _, cf, n| ret_int(cf, of(cf, n)?.use_),
        "getName" => |_, _, cf, n| ret_str(cf, Some(&of(cf, n)?.name)),
        "getModule" => |_, _, cf, n| ret_str(cf, Some(&of(cf, n)?.module)),
        "getFullType" => |_, _, cf, n| {
            let k = of(cf, n)?;
            ret_str(cf, Some(&format!("{}.{}", k.module, k.name)))
        },
        _ => return None,
    })
}

/// Methods of the items the dishes' Lua (ISAddItemInRecipe) calls
pub(super) fn item_method(class: &str, name: &str) -> Option<Imp> {
    Some(match name {
        "addExtraItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let ty = super::container_search::type_arg(cf, 1)?.ok_or_else(npe)?;
            add_extra_item(s, &item_arg(cf, 0)?, &ty)?;
            Ok(0)
        },
        // PLACEHOLDER: a copy of the list; the original hands out its own
        "getSpices" if class == "Food" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok(food(i).and_then(|f| f.spices.clone()))
            })?;
            ret(
                cf,
                v.map_or(Object::Nil, |v| {
                    list_result(v.iter().map(|t| Object::str(t)).collect())
                }),
            )
        },
        "setHeat" if class == "Food" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            ops::write(&item_arg(cf, 0)?, |i| match &mut i.kind {
                ItemKind::Food(f) => {
                    f.heat = v;
                    Ok(0)
                }
                _ => Err(npe()),
            })?
        },
        _ => return None,
    })
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != MANAGER {
        return None;
    }
    Some(match name {
        "getAllEvolvedRecipes" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let count = with_recipes(s, |all| Ok(all.len()))?;
            recipe_list(cf, 0..count)
        },
        // RecipeManager.getEvolvedRecipe
        "getEvolvedRecipe" => |s, _, cf, n| {
            want_args(n, false, 4)?;
            let (base, p) = (item_arg(cf, 0)?, character(cf, 1)?);
            let need_ingredient = bool_arg(cf, 3)?;
            let i = read_item(&base, |i| Ok(i.clone()))?;
            let f = food(&i);
            if f.is_some_and(rotten) && cooking(&p) < 7 {
                return recipe_list(cf, std::iter::empty());
            }
            let water_pot =
                short_type(&i) == "WaterPot" && f64::from(current_uses_float(s, &base)?) < 0.75;
            let found = with_recipes(s, |all| {
                let mut found = Vec::new();
                for (at, r) in all.iter().enumerate() {
                    let own = |ty: &Option<String>| ty.as_deref() == Some(i.full_type.as_str());
                    if f.is_some_and(|f| f.cooked) && !r.add_ingredient_if_cooked
                        || !(own(&r.base_item) || own(&r.result_item))
                        || water_pot
                    {
                        continue;
                    }
                    if need_ingredient {
                        let items = items_can_be_use(s, r, &p, &base, &cf.get(2))?;
                        let frozen = f.is_some_and(|f| f.frozen);
                        if items.is_empty() || frozen && !r.allow_frozen_item {
                            continue;
                        }
                    }
                    found.push(at);
                }
                Ok(found)
            })?;
            recipe_list(cf, found.into_iter())
        },
        _ => return None,
    })
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getEvolvedRecipes" => |s, _, cf, n| {
            static_args(n, 0)?;
            let count = with_recipes(s, |all| Ok(all.len()))?;
            recipe_list(cf, 0..count)
        },
        "hasItemTag" => |s, _, cf, n| {
            static_args(n, 2)?;
            let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
            let tag = super::container_search::tag_arg(cf, 1)?;
            let client = client(s)?;
            let item = client.find_item(&ty).and_then(|i| client.item(i));
            ret_bool(cf, item.is_some_and(|i| has_tag(i, tag)))
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::part_used;

    #[test]
    fn no_more_than_the_whole_ingredient() {
        assert_eq!(part_used(0.1, -0.2), 0.5);
        assert_eq!(part_used(0.3, -0.2), 1.0);
        assert!(part_used(0.0, 0.0).is_nan());
    }
}
