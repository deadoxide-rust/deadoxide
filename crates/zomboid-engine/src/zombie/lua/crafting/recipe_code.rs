//! zombie.scripting.logic.RecipeCodeOnTest and RecipeCodeOnCreate (with RecipeCodeHelper): what a recipe asks of each
//! item it is offered, and what it does with the items it made.
//!
//! The original writes some numbers of a box's or a jar's modData as Java Integer and Float, which its save drops;
//! here they are numbers, which a save keeps. NOT PORTED: the server's branches, `makeCoffee` (no recipe calls it), `shotgunSawnoff`, the cut of a hand
//! that slips on a can (BodyDamage.DamageFromWeapon), the icon and the world model a function gives an item (a save
//! keeps neither), the tint of a dyed garment's visual.
use std::rc::Rc;

use crate::java;
use crate::java_formatter::FormatArg;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, KahluaTableImpl, LuaValue};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::math::pz_math::{clamp, clamp_i32};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::clothing::nbr_of_covered_parts;
use crate::zombie::inventory::item_picker_roll::{script_int, script_str};
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::lua::exposed_inventory_item::item_arg;
use crate::zombie::lua::exposed_methods::{npe, ret_bool, translator_get_text, want_args};
use crate::zombie::lua::exposed_player::{actual_weight, has_trait, object, IsoPlayerObject};
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::fluid_container as fluids;
use crate::zombie::lua::item_place::{add_item, loose_item, not_ported, read_item, remove};
use crate::zombie::lua::item_uses::{
    current_uses, current_uses_float, max_uses, set_current_uses, set_used_delta,
};
use crate::zombie::lua::new_game_player as player;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

use super::data::RecipeData;
use super::item_ops as ops;
use super::script_objects::{in_flag, recipe_info};
use super::{manager, own, scripts, Js, Value};

const MYSTERY_CANS: [&str; 12] = [
    "Base.CannedBologneseOpen",
    "Base.CannedCarrotsOpen",
    "Base.CannedChiliOpen",
    "Base.CannedCornOpen",
    "Base.CannedFruitCocktailOpen",
    "Base.CannedPeachesOpen",
    "Base.CannedPeasOpen",
    "Base.CannedPineappleOpen",
    "Base.CannedPotatoOpen",
    "Base.CannedTomatoOpen",
    "Base.DogfoodOpen",
    "Base.OpenBeans",
];

type R<T = ()> = Result<T, Fail>;

fn is_kind(u: &Value, f: impl FnOnce(&InventoryItem) -> bool) -> R<bool> {
    read_item(u, |i| Ok(f(i)))
}
fn drainable(i: &InventoryItem) -> bool {
    i.item_type == ItemType::Drainable
}
fn food(i: &InventoryItem) -> bool {
    matches!(i.kind, ItemKind::Food(..))
}
fn clothing(i: &InventoryItem) -> bool {
    matches!(i.kind, ItemKind::Clothing(..))
}
fn weapon(i: &InventoryItem) -> bool {
    matches!(i.kind, ItemKind::Weapon(..))
}
fn full_type(u: &Value) -> R<String> {
    read_item(u, |i| Ok(i.full_type.clone()))
}
fn is(u: &Value, types: &[&str]) -> R<bool> {
    Ok(types.contains(&full_type(u)?.as_str()))
}
fn first(v: Vec<Value>) -> R<Value> {
    // List.getFirst of an empty list throws
    v.into_iter().next().ok_or_else(npe)
}
fn mod_data(u: &Value, key: &str) -> R<Option<LuaValue>> {
    read_item(u, |i| {
        let entries = i.table.iter().flat_map(|t| &t.entries);
        let mut of = entries.filter(|(k, _)| matches!(k, LuaValue::String(k) if k == key));
        Ok(of.next().map(|(_, v)| v.clone()))
    })
}
fn mod_number(u: &Value, key: &str) -> R<Option<f64>> {
    Ok(match mod_data(u, key)? {
        Some(LuaValue::Number(v)) => Some(v),
        _ => None,
    })
}
fn put(u: &Value, key: &str, v: LuaValue) -> R {
    ops::write(u, |i| ops::set_mod_data(i, LuaValue::String(key.into()), v))
}
fn put_number(u: &Value, key: &str, v: f64) -> R {
    put(u, key, LuaValue::Number(v))
}
fn put_text(u: &Value, key: &str, v: &str) -> R {
    put(u, key, LuaValue::String(v.into()))
}
fn clear(u: &Value, key: &str) -> R {
    ops::write(u, |i| {
        if let Some(t) = &mut i.table {
            t.entries
                .retain(|(k, _)| !matches!(k, LuaValue::String(k) if k == key));
        }
    })
}
fn food_of(u: &Value) -> R<FoodSave> {
    read_item(u, |i| match &i.kind {
        ItemKind::Food(f) => Ok((**f).clone()),
        _ => Err(npe()),
    })
}
fn change_food(u: &Value, f: impl FnOnce(&mut FoodSave)) -> R {
    ops::write(u, |i| {
        if let ItemKind::Food(food) = &mut i.kind {
            f(food);
        }
    })
}
/// (getDirtiness, getBloodLevel) of a Clothing
fn grime(u: &Value) -> R<(f32, f32)> {
    read_item(u, |i| {
        Ok(match &i.kind {
            ItemKind::Clothing(c, _) => (c.dirtyness.unwrap_or(0.0), c.blood_level.unwrap_or(0.0)),
            _ => (0.0, 0.0),
        })
    })
}
fn weight(s: &Js, u: &Value) -> R<f32> {
    let scripts = scripts(s)?;
    read_item(u, |i| {
        actual_weight(&scripts, i).map_err(|e| not_ported(&e))
    })
}
/// `setActualWeight(weight)` and `setCustomWeight(true)`
fn custom_weight(u: &Value, weight: f32) -> R {
    ops::write(u, |i| i.custom_weight = Some(weight.max(0.0)))
}
/// InventoryItem.getDisplayName: `name`
fn display(s: &Js, u: &Value) -> R<String> {
    ops::script(
        s,
        u,
        crate::zombie::lua::exposed_inventory_item::display_name,
    )
}
fn set_name(u: &Value, name: String) -> R {
    ops::write(u, |i| i.name = Some(name))
}
fn text(s: &Js, key: &str, args: &[&str]) -> R<String> {
    let args: Vec<FormatArg> = args.iter().map(|a| FormatArg::Str(a.to_string())).collect();
    translator_get_text(s, key, &args)
}
/// InventoryItem.incrementCondition: neither clamped nor checked
fn increment_condition(u: &Value, by: i32) -> R {
    ops::write(u, |i| i.condition += by)
}
fn is_broken(u: &Value) -> R<bool> {
    read_item(u, |i| Ok(i.broken.unwrap_or(i.condition <= 0)))
}

/// Clothing.hasFilter and hasTank. `!= "none"` compares references: a string of the save is never that one.
fn has_part(s: &Js, u: &Value, filter: bool) -> R<bool> {
    let (tags, key): (&[&str], _) = if filter {
        let masks = &["base:gasmask", "base:respirator", "base:improvisedgasmask"];
        (masks, "filterType")
    } else {
        (&["base:scba"], "tankType")
    };
    for tag in tags {
        if ops::item_has_tag(s, u, tag)? {
            return Ok(mod_data(u, key)?.is_some());
        }
    }
    Ok(false)
}

// ---- RecipeCodeOnTest ----

/// Food.isNormalAndFullFood. The tainted and fertilized flags are not kept by a save: NOT PORTED.
fn is_normal_and_full_food(s: &Js, t: &mut KahluaThread, u: &Value) -> R<bool> {
    let f = food_of(u)?;
    if f.age >= f.off_age_max as f32 || f.spices.is_some() || f.compost_time != 0.0 {
        return Ok(false);
    }
    let script_poison = ops::script(s, u, |_, i| script_int(i, "poisonPower"))?;
    Ok(f.poison_power == script_poison
        && ops::is_whole_food_item(s, t, u)?
        && !f.cooked
        && !f.burnt)
}

fn generic_packing(s: &Js, t: &mut KahluaThread, u: &Value) -> R<bool> {
    if is_kind(u, food)? && !is_normal_and_full_food(s, t, u)? {
        return Ok(false);
    }
    if read_item(u, crate::zombie::lua::transfer::blood_level)? > 0.0 || grime(u)?.0 > 0.0 {
        return Ok(false);
    }
    let full_bag = |i: &InventoryItem| matches!(&i.kind, ItemKind::Container(c) if !c.container.items.is_empty());
    if is_kind(u, full_bag)? {
        return Ok(false);
    }
    let (condition, max) = ops::conditions(u)?;
    Ok(condition == max
        && ops::script(s, u, |i, script| {
            i.color_red == script_int(script, "colorRed") as f32 / 255.0
                && i.color_green == script_int(script, "colorGreen") as f32 / 255.0
                && i.color_blue == script_int(script, "colorBlue") as f32 / 255.0
        })?)
}

/// zombie.scripting.logic.RecipeCodeOnTest
pub fn on_test_method(name: &str) -> Option<Imp> {
    macro_rules! test {
        (|$s:ident, $t:ident, $u:ident| $body:expr) => {
            |$s, $t, cf, n| {
                want_args(n, false, 2)?;
                let $u = &item_arg(cf, 0)?;
                let v: bool = $body;
                ret_bool(cf, v)
            }
        };
    }
    Some(match name {
        "cutFish" => test!(|s, _t, u| !is_kind(u, food)? || weight(s, u)? > 0.6f32),
        "breakGlass" => {
            test!(|s, _t, u| fluids::is_empty_or_full(s, u)?.is_none_or(|(empty, _)| empty))
        }
        "hotFluidContainer" => test!(|s, _t, u| {
            // getItemHeat of a session's item is 1.0: nothing heats one yet
            fluids::is_empty_or_full(s, u)?.is_none()
        }),
        "cutFillet" => test!(|s, _t, u| !is_kind(u, food)? || weight(s, u)? > 1.0f32),
        "purifyWater" => {
            test!(|s, _t, u| fluids::amount_of(s, u, "TaintedWater")?.is_none_or(|a| a.is_some()))
        }
        "canAddToPack" => test!(|s, _t, u| {
            !is_kind(u, drainable)?
                || !ops::item_has_tag(s, u, "base:packed")?
                || current_uses_float(s, u)? < 1.0
        }),
        "genericPacking" => test!(|s, t, u| generic_packing(s, t, u)?),
        "scratchTicket" => {
            test!(|_s, _t, u| !matches!(mod_data(u, "scratched")?, Some(LuaValue::Boolean(true))))
        }
        "haveFilter" => test!(|s, _t, u| has_part(s, u, true)?),
        "noFilter" => test!(|s, _t, u| !is_kind(u, clothing)? || !has_part(s, u, true)?),
        "haveOxygenTank" => test!(|s, _t, u| has_part(s, u, false)?),
        "noOxygenTank" => test!(|s, _t, u| !is_kind(u, clothing)? || !has_part(s, u, false)?),
        // PLACEHOLDER: no fire can be lit in a session yet; one a save left burning is not seen
        "openFire" => test!(|_s, _t, _u| false),
        "copyKey" => test!(|s, _t, u| {
            !ops::item_has_tag(s, u, "base:buildingkey")? || read_item(u, |i| Ok(i.key_id))? != -1
        }),
        _ => return None,
    })
}

// ---- RecipeCodeOnCreate ----

struct Code<'a> {
    s: &'a Js,
    t: &'a mut KahluaThread,
    d: Rc<RecipeData>,
    p: Rc<IsoPlayerObject>,
}

impl Code<'_> {
    fn rand<T>(&self, f: impl FnOnce(&mut RandAbstract<CellularAutomatonRng>) -> T) -> R<T> {
        Ok(f(&mut player::client(self.s)?.rand_standard.borrow_mut()))
    }
    fn next(&self, max: i32) -> R<i32> {
        self.rand(|r| r.next(max))
    }
    fn perk(&self, perk: &str) -> i32 {
        player::perk_level(&self.p, perk)
    }
    fn tag(&self, u: &Value, tag: &str) -> R<bool> {
        ops::item_has_tag(self.s, u, tag)
    }
    fn consumed(&self) -> Vec<Value> {
        self.d.applied(|i| !i.is_keep())
    }
    fn kept(&self) -> Vec<Value> {
        self.d.applied(|i| i.is_keep())
    }
    fn of(&self, v: Vec<Value>, f: impl Fn(&InventoryItem) -> bool) -> R<Vec<Value>> {
        let mut out = Vec::new();
        for u in v {
            if is_kind(&u, &f)? {
                out.push(u);
            }
        }
        Ok(out)
    }
    fn tagged(&self, v: Vec<Value>, tags: &[&str]) -> R<Vec<Value>> {
        let mut out = Vec::new();
        for u in v {
            for tag in tags {
                if self.tag(&u, tag)? {
                    out.push(u);
                    break;
                }
            }
        }
        Ok(out)
    }
    /// InventoryItemFactory.CreateItem
    fn create(&mut self, item: &str) -> R<Value> {
        let made = player::create_item(self.s, self.t, item)?.ok_or_else(npe)?;
        loose_item(made)
    }
    fn inventory(&self) -> R<Value> {
        Ok(self.p.inventory.clone())
    }
    /// addItemToCharacterInventory
    fn give(&mut self, u: &Value) -> R {
        let c = self.inventory()?;
        add_item(self.s, self.t, &c, u).map(drop)
    }
    fn give_new(&mut self, item: &str) -> R<Value> {
        let u = self.create(item)?;
        self.give(&u)?;
        Ok(u)
    }
    fn take(&mut self, u: &Value) -> R {
        let c = self.inventory()?;
        remove(self.s, self.t, &c, u)
    }
    /// HaloTextHelper.addGoodText
    fn halo(&self, text: &str) {
        let good = player::highlight(self.s, true);
        player::add_text(
            self.s,
            &self.p,
            &player::coloured(text, good),
            player::SEPARATOR,
        );
    }
    fn give_battery(&mut self, uses: f32) -> R {
        let battery = self.give_new("Base.Battery")?;
        set_used_delta(self.s, &battery, uses)
    }

    fn copy_food_values(&self, foods: &[Value]) -> R {
        let mut sum = [0.0f32; 5];
        for u in foods {
            let spice = ops::script(self.s, u, |_, i| {
                crate::zombie::inventory::item_picker_roll::script_bool(i, "spice")
            })?;
            if !spice || is(u, &["Base.FishRoe"])? {
                let f = food_of(u)?;
                sum[0] += f.base_hunger;
                sum[1] += f.calories;
                sum[2] += f.carbohydrates;
                sum[3] += f.proteins;
                sum[4] += f.lipids;
            }
        }
        let [hunger, calories, carbs, protein, lipids] = sum;
        change_food(&first(self.d.created())?, |f| {
            f.base_hunger = hunger;
            f.hung_change = hunger;
            f.calories = calories;
            f.carbohydrates = carbs;
            f.proteins = protein;
            f.lipids = lipids;
        })
    }

    fn cut_fish(&mut self) -> R {
        let fish = first(self.of(self.consumed(), food)?)?;
        let (fish_weight, f) = (weight(self.s, &fish)?, food_of(&fish)?);
        let hunger = java::math_max_f32(f.base_hunger, f.hung_change);
        let mut roe_mult = 0.0f32;
        let name = display(self.s, &fish)?;
        let month = crate::zombie::lua::exposed_game_time::month(self.s);
        let roe_chance = match month {
            3 => 2,
            2 | 4 => 4,
            _ => 10,
        };
        if self.rand(|r| r.next_bool(roe_chance))? {
            roe_mult = if name.contains(&text(self.s, "IGUI_Fish_Legendary", &[])?) {
                0.15
            } else if name.contains(&text(self.s, "IGUI_Fish_Big", &[])?) {
                0.1
            } else {
                0.05
            };
        }
        // (their setWeight is not kept: only a custom weight is)
        if !f.cooked {
            let guts = self.create("Base.FishGuts")?;
            change_food(&guts, |g| {
                let hunger = java::math_max_f32(g.base_hunger, g.hung_change);
                (g.base_hunger, g.hung_change) = (hunger, hunger);
            })?;
            self.give(&guts)?;
        }
        if roe_mult > 0.0 {
            let roe = self.create("Base.FishRoeSac")?;
            change_food(&roe, |g| {
                (g.base_hunger, g.hung_change) = (hunger * roe_mult, hunger * roe_mult);
            })?;
            self.give(&roe)?;
        }
        for u in self.of(self.d.created(), food)? {
            change_food(&u, |g| {
                g.base_hunger = hunger / 2.0;
                g.hung_change = hunger / 2.0;
                g.carbohydrates = f.carbohydrates / 2.0;
                g.lipids = f.lipids / 2.0;
                g.proteins = f.proteins / 2.0;
                g.calories = f.calories / 2.0;
                g.cooked = f.cooked;
            })?;
            custom_weight(&u, fish_weight * (0.1f32 + roe_mult) / 2.0)?;
        }
        Ok(())
    }

    fn make_sushi(&mut self) -> R {
        let rice = self.tagged(self.consumed(), &["base:ricerecipe"])?;
        if rice.is_empty() {
            return Ok(());
        }
        let mut needed = 0.0f32;
        for d in self.d.inputs() {
            let i = &d.info;
            if i.has_flag(in_flag!("IsCookedFoodItem"))
                && i.item_tags
                    .iter()
                    .flatten()
                    .any(|t| t.to_string() == "base:ricerecipe")
            {
                needed = i.amount() / 100.0;
                break;
            }
        }
        for u in rice {
            let amount = food_of(&u)?.hung_change.abs();
            if amount - needed <= 0.01f32 {
                let left = ops::script(self.s, &u, |_, i| {
                    script_str(i, "replaceOnUse").map(|r| match r.contains('.') {
                        true => r.to_string(),
                        false => format!("{}.{r}", i.module),
                    })
                })?;
                if let Some(left) = left {
                    let empty = self.create(&left)?;
                    let condition = ops::conditions(&u)?.0;
                    ops::set_condition(self.s, self.t, &empty, condition, true)?;
                    self.give(&empty)?;
                }
                needed -= amount;
            } else {
                needed = 0.0;
            }
            if needed <= 0.01f32 {
                break;
            }
        }
        Ok(())
    }

    fn dismantle_electronics(&mut self) -> R {
        for u in self.consumed() {
            if is(&u, &["Base.RadioRed", "Base.RadioBlack"])? {
                self.dismantle_radio()?;
            }
            if is(
                &u,
                &[
                    "Base.WalkieTalkie1",
                    "Base.WalkieTalkie2",
                    "Base.WalkieTalkie3",
                    "Base.WalkieTalkie4",
                    "Base.WalkieTalkie5",
                    "Base.ManPackRadio",
                    "Base.HamRadio1",
                    "Base.HamRadio2",
                ],
            )? {
                self.chances(&["Base.RadioTransmitter", "Base.LightBulbGreen"])?;
                self.dismantle_radio()?;
            }
            if is(&u, &["Base.TvAntique", "Base.TvWideScreen", "Base.TvBlack"])? {
                self.radio_base_items()?;
                self.chances(&["Base.Amplifier", "Base.LightBulb"])?;
                if !is(&first(self.consumed())?, &["Base.TvAntique"])? {
                    self.chances(&["Base.LightBulbRed", "Base.LightBulbGreen"])?;
                }
            }
        }
        Ok(())
    }
    /// each with the chance of the electrical skill
    fn chances(&mut self, items: &[&str]) -> R {
        let success = 50 + self.perk("Electricity") * 5;
        for i in items {
            if self.next(100)? < success {
                self.give_new(i)?;
            }
        }
        Ok(())
    }
    fn radio_base_items(&mut self) -> R {
        for _ in 0..self.next(3)? {
            let item = match self.next(3)? {
                0 => "Base.ElectronicsScrap",
                1 => "Base.ElectricWire",
                _ => "Base.AluminumFragments",
            };
            self.give_new(item)?;
        }
        Ok(())
    }
    fn dismantle_radio(&mut self) -> R {
        self.radio_base_items()?;
        self.chances(&["Base.Amplifier", "Base.LightBulb", "Base.RadioReceiver"])?;
        for u in self.of(self.consumed(), |i| matches!(i.kind, ItemKind::Radio(..)))? {
            // DeviceData.getBattery and addHeadphonesToInventory
            let taken = ops::write(&u, |i| match &mut i.kind {
                ItemKind::Radio(_, r) => r.device_data.as_mut().map(|d| {
                    let battery = d.has_battery.then_some(d.power_delta);
                    if d.has_battery {
                        (d.has_battery, d.power_delta) = (false, 0.0);
                    }
                    (battery, std::mem::replace(&mut d.headphone_type, -1))
                }),
                _ => None,
            })?;
            let (battery, headphones) = taken.ok_or_else(npe)?;
            if let Some(power) = battery {
                let battery = self.create("Base.Battery")?;
                let uses = max_uses(self.s, &battery)? as f32 * power;
                set_current_uses(self.s, &battery, uses as i32)?;
                self.give(&battery)?;
            }
            match headphones {
                0 => drop(self.give_new("Base.Headphones")?),
                1 => drop(self.give_new("Base.Earbuds")?),
                _ => {}
            }
        }
        Ok(())
    }

    fn radio_craft(&mut self) -> R {
        let made = first(self.d.created())?;
        if !is_kind(&made, |i| matches!(i.kind, ItemKind::Radio(..)))? {
            return Ok(());
        }
        let perk = self.perk("Electricity");
        let inverse = 10 - perk + 1;
        let value = |min: f32, max: f32, perk: i32| {
            let range = max - min;
            let (low, high) = ((perk - 1) as f32 / 10.0, perk as f32 / 10.0);
            Ok::<_, Fail>(self.rand(|r| r.next_float(range * low, range * high))? + min)
        };
        let floor = |v: f32| f64::from(v).floor() as i32;
        let mut use_delta = value(0.007, 0.3, inverse)?;
        let volume = value(8.0, 16.0, perk)?;
        let min = floor(value(200.0, 88000.0, inverse)?);
        let max = floor(value(108000.0, 1000000.0, perk)?);
        let mut transmit = floor(value(500.0, 5000.0, perk)?);
        let high_tier = perk == 10 && self.next(100)? < 25;
        if high_tier {
            transmit = floor(value(5500.0, 7500.0, perk)?);
            use_delta = value(0.002, 0.007, perk)?;
        }
        ops::write(&made, |i| {
            if let ItemKind::Radio(_, r) = &mut i.kind {
                if let Some(d) = &mut r.device_data {
                    d.use_delta = use_delta;
                    d.base_volume_range = volume;
                    d.min_channel_range = min;
                    d.max_channel_range = max;
                    d.transmit_range = transmit;
                    (d.has_battery, d.power_delta) = (false, 0.0);
                    d.is_high_tier |= high_tier;
                }
            }
        })
    }

    /// `max(coveredParts - (holes + patches), 1)`
    fn whole_parts(&self, u: &Value) -> R<i32> {
        let parts = ops::script(self.s, u, |_, i| nbr_of_covered_parts(i))?.map_err(|_| npe())?;
        let gone = read_item(u, |i| {
            let holes = i.visual.as_ref().and_then(|v| v.holes);
            let holes = holes.iter().flatten().filter(|h| **h != 0).count();
            let patches = match &i.kind {
                ItemKind::Clothing(c, _) => c.patches.as_ref().map_or(0, |p| p.len()),
                _ => 0,
            };
            Ok((holes + patches) as i32)
        })?;
        Ok((parts - gone).max(1))
    }

    fn rip_clothing(&mut self) -> R {
        let u = first(self.of(self.consumed(), clothing)?)?;
        let fabric = ops::script(self.s, &u, |_, i| {
            script_str(i, "fabricType").map(str::to_string)
        })?;
        let Some(fabric) = fabric.filter(|f| !f.is_empty()) else {
            return Ok(());
        };
        let mut table = self.s.env()?;
        for key in ["ClothingRecipesDefinitions", "FabricType", &fabric] {
            match KahluaTableImpl::rawget(&table, &Object::str(key)).map_err(Fail::Lua)? {
                Object::Table(t) => table = t,
                _ => return Err(npe()),
            }
        }
        let name = |key: &str| match KahluaTableImpl::rawget(&table, &Object::str(key)) {
            Ok(Object::Nil) => Ok(None),
            Ok(o) => Ok(Some(o.java_to_string())),
            Err(e) => Err(Fail::Lua(e)),
        };
        let (material, dirty_material) = (name("material")?, name("materialDirty")?);
        let most = self.whole_parts(&u)?;
        let least = if most == 1 { 1 } else { 2 };
        let n = self.rand(|r| r.next_inclusive(least, most))?;
        let n = clamp_i32(n + self.perk("Tailoring") / 2, 1, most);
        let (dirt, blood) = grime(&u)?;
        let filter_life = 1.0f32 - java::math_min_f32(dirt + blood, 100.0) / 100.0;
        for _ in 0..n {
            let dirty = (self.next(99)? + 1) as f32 <= dirt + blood;
            let of = if dirty { &dirty_material } else { &material };
            let scrap = self.create(of.as_deref().ok_or_else(npe)?)?;
            if !dirty && is(&scrap, &["Base.RippedSheets"])? {
                put_number(&scrap, "filterLife", f64::from(filter_life))?;
            }
            self.give(&scrap)?;
        }
        if self.tag(&u, "base:buckle")? {
            self.give_new("Base.Buckle")?;
        }
        Ok(())
    }

    fn random_spear_condition(&mut self, u: &Value, default: i32) -> R {
        let most = default + self.perk("Carving");
        let most = self.rand(|r| r.next_range(most, most + 2))?;
        let v = clamp_i32(most, 2, ops::conditions(u)?.1);
        ops::set_condition(self.s, self.t, u, v, true)
    }

    fn open_can(&mut self) -> R {
        let (mut can_opener, mut chipped_stone) = (false, false);
        for u in self.d.applied(|i| !i.is_keep()) {
            let stone = is(&u, &["Base.SharpedStone"])?;
            chipped_stone |= stone;
            can_opener |= self.tag(&u, "base:canopener")?;
            if is_kind(&u, weapon)? || self.tag(&u, "base:sharpknife")? || stone {
                ops::damage_check(self.s, self.t, &u, 0, 1.0, true, true)?;
            }
        }
        if can_opener {
            return Ok(());
        }
        let mut chance = 3;
        if chipped_stone {
            chance += 1;
        }
        if has_trait(&self.p, &["base:dextrous"]) {
            chance -= 2;
        }
        if has_trait(&self.p, &["base:clumsy"]) {
            chance += 2;
        }
        if self.perk("SmallBlade") > 5 {
            chance -= 2;
        } else if self.perk("SmallBlade") > 3 {
            chance -= 1;
        } else if self.perk("Cooking") < 1 {
            chance += 1;
        }
        let mut roll = 20;
        if chance < 1 {
            chance = 1;
            roll = 30;
        }
        if self.next(roll)? <= chance {
            return Err(not_ported("BodyDamage.DamageFromWeapon of a slipped can"));
        }
        Ok(())
    }
    fn mystery_can(&mut self) -> R<Value> {
        let i = self.next(MYSTERY_CANS.len() as i32)?;
        self.give_new(MYSTERY_CANS[i as usize])
    }
    fn open_mystery_can(&mut self) -> R {
        let u = self.mystery_can()?;
        put_text(&u, "staticModel", "Base.MysteryCanOpen")?;
        put(&u, "NoLabel", LuaValue::Boolean(true))
    }
    fn open_water_can(&mut self) -> R {
        let u = self.give_new("Base.WaterRationCanEmpty")?;
        fluids::add_fluid(self.s, &u, "Water", Some(0.3))
    }
    fn open_dented_can(&mut self) -> R {
        let u = self.mystery_can()?;
        let mut model = "Base.DentedCanOpen";
        put(&u, "NoLabel", LuaValue::Boolean(true))?;
        let f = food_of(&u)?;
        if self.rand(|r| r.next_bool(10))? {
            change_food(&u, |g| g.age = f.off_age_max as f32)?;
            model = "Base.DentedCanOpenGross";
        } else if !self.rand(|r| r.next_bool(10))? {
            let age = self.rand(|r| r.next_range(f.off_age, f.off_age_max))?;
            change_food(&u, |g| g.age = age as f32)?;
        }
        if food_of(&u)?.age >= f.off_age as f32 && self.rand(|r| r.next_bool(4))? {
            let (power, level) = (self.next(10)?, self.next(5)?);
            change_food(&u, |g| {
                (g.poison_power, g.poison_detection_level) = (power, level)
            })?;
        }
        put_text(&u, "staticModel", model)
    }

    fn scratch_ticket(&mut self) -> R {
        const WINNINGS: [(&str, i32); 11] = [
            ("$1", 500),
            ("$2", 300),
            ("$5", 200),
            ("$10", 100),
            ("$20", 50),
            ("$50", 25),
            ("$100", 10),
            ("$500", 5),
            ("$1000", 2),
            ("$5000", 1),
            ("$10000", 1),
        ];
        let literature = |i: &InventoryItem| i.item_type == ItemType::Literature;
        let u = first(self.of(self.d.created(), literature)?)?;
        put(&u, "scratched", LuaValue::Boolean(true))?;
        let name = display(self.s, &u)?;
        if !self.rand(|r| r.next_bool(5))? {
            return set_name(
                &u,
                text(self.s, "IGUI_ScratchingTicketNameLoser", &[&name])?,
            );
        }
        // `Map.ofEntries` iterates in an order salted per run of the JVM: here the source's
        let rand = self.next(WINNINGS.iter().map(|w| w.1).sum())?;
        let mut weight = 0;
        let won = WINNINGS.iter().find(|w| {
            weight += w.1;
            rand < weight
        });
        let won = won.map_or("null", |w| w.0);
        self.halo(won);
        set_name(
            &u,
            text(self.s, "IGUI_ScratchingTicketNameWinner", &[&name, won])?,
        )
    }

    /// Clothing.setNoFilter / setNoTank and setFilterType / setTankType
    fn set_part(&self, u: &Value, filter: bool, part: Option<&str>) -> R {
        let (key, own, icons) = if filter {
            let icons = ["Item_GasMask_Crafted", "Item_GasMask_Crafted_Filtre"];
            ("filterType", "Base.Hat_ImprovisedGasMask", icons)
        } else {
            ("tankType", "Base.SCBA", ["Item_SCBA", "Item_SCBA_Tank"])
        };
        match part {
            Some(part) => put_text(u, key, part)?,
            None => clear(u, key)?,
        }
        if is(u, &[own])? {
            put_text(u, "customInventoryIcon", icons[usize::from(part.is_some())])?;
        }
        Ok(())
    }
    fn used_delta(&self, u: &Value) -> R<f32> {
        Ok(mod_number(u, "usedDelta")?.unwrap_or(0.0) as f32)
    }
    fn remove_part(&mut self, filter: bool) -> R {
        let u = first(self.of(self.kept(), clothing)?)?;
        let key = if filter { "filterType" } else { "tankType" };
        let Some(LuaValue::String(part)) = mod_data(&u, key)? else {
            return Err(npe());
        };
        let part = self.create(&part)?;
        let left = self.used_delta(&u)?;
        if is(&part, &["Base.RagFilter"])? {
            if left >= 0.3f32 {
                let rag = self.create("Base.RippedSheets")?;
                put_number(&rag, "filterLife", f64::from(left))?;
                self.give(&rag)?;
            } else {
                self.give_new("Base.RippedSheetsDirty")?;
            }
        } else {
            set_used_delta(self.s, &part, left)?;
            self.give(&part)?;
        }
        set_current_uses(self.s, &u, 0)?;
        self.set_part(&u, filter, None)?;
        let without = ops::script(self.s, &u, |_, i| {
            script_str(i, "withoutDrainable").map(str::to_string)
        })?;
        if let Some(without) = without.filter(|w| !w.is_empty()) {
            let without = self.create(&without)?;
            if let Some(model) = manager::static_model(self.s, &without)? {
                put_text(&u, "staticModel", &model)?;
            }
        }
        Ok(())
    }
    fn attach_part(&mut self, filter: bool) -> R {
        let u = first(self.kept())?;
        let part = first(self.d.applied(|i| i.is_destroy()))?;
        let left = if is(&part, &["Base.RippedSheets"])? {
            self.set_part(&u, true, Some("Base.RagFilter"))?;
            mod_number(&part, "filterLife")?.map_or(1.0, |v| v as f32)
        } else {
            self.set_part(&u, filter, Some(&full_type(&part)?))?;
            current_uses_float(self.s, &part)?
        };
        self.set_clothing_uses(&u, left)?;
        let model = ops::script(self.s, &u, |_, i| {
            script_str(i, "staticModel").map(str::to_string)
        })?;
        match model {
            Some(m) => put_text(&u, "staticModel", &m),
            None => clear(&u, "staticModel"),
        }
    }
    /// Clothing.setUsedDelta and setCurrentUsesFloat
    fn set_clothing_uses(&self, u: &Value, left: f32) -> R {
        let left = if left < 0.0 { 0.0 } else { left };
        put_number(u, "usedDelta", f64::from(left))?;
        set_used_delta(self.s, u, left)
    }

    fn scrap_jewellery(&mut self) -> R {
        for u in self.consumed() {
            for (tag, item, n) in [
                ("base:diamondjewellery", "Base.Diamond", 1),
                ("base:twodiamondjewellery", "Base.Diamond", 2),
                ("base:emeraldjewellery", "Base.Emerald", 1),
                ("base:twoemeraldjewellery", "Base.Emerald", 2),
                ("base:rubyjewellery", "Base.Ruby", 1),
                ("base:tworubyjewellery", "Base.Ruby", 2),
                ("base:sapphirejewellery", "Base.Sapphire", 1),
                ("base:twosapphirejewellery", "Base.Sapphire", 2),
                ("base:amethystjewellery", "Base.Amethyst", 1),
            ] {
                if self.tag(&u, tag)? {
                    for _ in 0..n {
                        self.give_new(item)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn minor_condition(&mut self) -> R {
        let recipe = recipe_info(self.s, self.d.recipe().ok_or_else(npe)?)?;
        let highest = |perks: Vec<&'static str>| {
            let mut found: Option<(&str, i32)> = None;
            for p in perks {
                let level = self.perk(p);
                if level > found.map_or(-1, |f| f.1) {
                    found = Some((p, level));
                }
            }
            found
        };
        let required = recipe.skill_required.iter().flatten().map(|s| s.perk);
        let award = recipe.xp_award.iter().flatten().map(|a| a.perk);
        let found = highest(required.collect()).or_else(|| highest(award.collect()));
        let skill = found.map_or(0, |f| f.1);
        for u in self.d.created() {
            let percent = self.rand(|r| r.next_range(5 + skill * 10, 10 + skill * 20))?;
            let percent = clamp_i32(percent, 5, 100);
            let max = ops::conditions(&u)?.1;
            let of = java::math_max_f32(max as f32 * (percent as f32 / 100.0), max as f32 / 2.0);
            let condition = if skill >= 10 {
                max
            } else {
                java::math_round_f32(of)
            };
            ops::set_condition(self.s, self.t, &u, condition, true)?;
        }
        Ok(())
    }

    fn sharpen(&mut self, u: &Value, mut damage_chance: i32, stone: Option<&Value>) -> R {
        damage_chance -= self.perk("Maintenance");
        let mut most = ops::max_sharpness(u)?;
        let stone_ok =
            |stone: Option<&Value>| stone.map_or(Ok::<_, Fail>(true), |w| Ok(!is_broken(w)?));
        if ops::has_sharpness(u)? {
            let mut i = 0;
            while i < 10 && ops::sharpness(u)? < most && !is_broken(u)? && stone_ok(stone)? {
                ops::set_sharpness(u, ops::sharpness(u)? + 0.1f32)?;
                if self.next(100)? <= damage_chance {
                    if ops::has_head_condition(u)? {
                        let head = ops::head_condition(u)?;
                        ops::set_head_condition(self.s, self.t, u, head - 1)?;
                    } else {
                        increment_condition(u, -1)?;
                    }
                    most = ops::max_sharpness(u)?;
                }
                self.wear_stone(stone)?;
                i += 1;
            }
        } else {
            loop {
                let (condition, max) = ops::conditions(u)?;
                if condition >= max || !stone_ok(stone)? {
                    break;
                }
                increment_condition(u, 1)?;
                self.wear_stone(stone)?;
            }
        }
        ops::set_sharpness(u, java::math_max_f32(ops::sharpness(u)?, most))
    }
    fn wear_stone(&mut self, stone: Option<&Value>) -> R {
        if let Some(w) = stone {
            if ops::next_bool(self.s, ops::condition_lower_chance(self.s, w)?)? {
                increment_condition(w, -1)?;
            }
        }
        Ok(())
    }

    fn fix(&mut self, factor: i32) -> R {
        let damaged = self.d.first_with_flag(in_flag!("IsDamaged"));
        let u = damaged.ok_or_else(npe)?;
        let skill = self.perk("Maintenance");
        let mut repaired = read_item(&u, |i| Ok(i.have_been_repaired))?;
        ops::write(&u, |i| i.have_been_repaired = repaired + 1)?;
        let mut fail = 25 - factor * 5;
        if skill > 0 {
            fail -= skill * 5;
        } else {
            fail += 10;
        }
        fail += repaired * 2;
        if self.next(100)? <= clamp_i32(fail, 0, 95) {
            return increment_condition(&u, -1);
        }
        repaired = repaired.max(1);
        let part = (factor * 10) as f32 * (1.0f32 / repaired as f32) + (skill * 5).min(25) as f32;
        let (condition, max) = ops::conditions(&u)?;
        let fixed = (max - condition) as f32 * (part / 100.0);
        increment_condition(&u, java::math_max_f32(1.0, fixed) as i32)
    }

    fn cut_chicken(&mut self) -> R {
        let chicken = first(self.of(self.consumed(), food)?)?;
        let whole = food_of(&chicken)?;
        let made = self.of(self.d.created(), food)?;
        let mut total = 0.0f32;
        for u in &made {
            let f = food_of(u)?;
            total += java::math_max_f32(f.base_hunger, f.hung_change);
        }
        let ratio = java::math_max_f32(whole.base_hunger, whole.hung_change) / total;
        for u in &made {
            change_food(u, |f| {
                f.base_hunger *= ratio;
                f.hung_change *= ratio;
            })?;
            custom_weight(u, weight(self.s, u)? * 0.9f32 * ratio)?;
            change_food(u, |f| {
                f.carbohydrates *= ratio;
                f.lipids *= ratio;
                f.proteins *= ratio;
                f.calories *= ratio;
                f.cooked = whole.cooked;
            })?;
        }
        Ok(())
    }

    fn cut_small_animal(&mut self) -> R {
        let animals = self.of(self.consumed(), food)?;
        let Some(animal) = animals.first() else {
            return Ok(());
        };
        let from = food_of(animal)?;
        let of = weight(self.s, animal)?;
        let unhappy = ops::script(
            self.s,
            animal,
            crate::zombie::lua::item_state::unhappy_change,
        )??;
        for u in self.of(self.d.created(), food)? {
            change_food(&u, |f| {
                f.base_hunger = from.hung_change;
                f.hung_change = from.hung_change;
                f.lipids = from.lipids * 0.75;
                f.proteins = from.proteins * 0.75;
                f.calories = from.calories * 0.75;
                f.carbohydrates = from.carbohydrates * 0.75;
                f.unhappy_change = unhappy * 0.75;
            })?;
            custom_weight(&u, of * 0.7f32)?;
        }
        Ok(())
    }

    fn pack_types(&mut self) -> R {
        let u = first(self.d.created())?;
        let packed = self.consumed();
        for (i, p) in packed.iter().enumerate() {
            put_text(&u, &format!("packedItem{i}"), &full_type(p)?)?;
            let (condition, favorite) = read_item(p, |i| Ok((i.condition, i.favorite)))?;
            put_number(&u, &format!("packedItemCondition{i}"), f64::from(condition))?;
            put(
                &u,
                &format!("packedItemFavorite{i}"),
                LuaValue::Boolean(favorite),
            )?;
        }
        put_number(&u, "numberOfPackedItems", packed.len() as f64)
    }
    fn unpack_types(&mut self) -> R {
        let u = first(self.consumed())?;
        let n = mod_number(&u, "numberOfPackedItems")?.map_or(-1, |v| v as i32);
        if n <= 0 {
            return Ok(());
        }
        for made in self.d.created() {
            self.take(&made)?;
        }
        for i in 0..n {
            let Some(LuaValue::String(kind)) = mod_data(&u, &format!("packedItem{i}"))? else {
                break;
            };
            if kind.is_empty() {
                break;
            }
            let Some(made) = player::create_item(self.s, self.t, &kind)? else {
                continue;
            };
            let made = loose_item(made)?;
            if let Some(v) = mod_number(&u, &format!("packedItemCondition{i}"))? {
                ops::set_condition(self.s, self.t, &made, v as i32, true)?;
            }
            let favorite = mod_data(&u, &format!("packedItemFavorite{i}"))?;
            let favorite = matches!(favorite, Some(LuaValue::Boolean(true)));
            ops::write(&made, |i| i.favorite = favorite)?;
            self.give(&made)?;
        }
        Ok(())
    }

    fn smelt(&mut self, add: i32) -> R {
        let from = self.of(self.consumed(), drainable)?;
        let uses = match from.first() {
            Some(u) => read_item(u, |i| Ok(current_uses(i)))?,
            None => 0,
        };
        let u = first(self.of(self.d.created(), drainable)?)?;
        let most = max_uses(self.s, &u)?;
        set_current_uses(self.s, &u, most.min(uses + add))
    }

    fn pick_aramid_thread(&mut self) -> R {
        let u = first(self.tagged(self.consumed(), &["base:pickaramidthread"])?)?;
        let parts = self.whole_parts(&u)?;
        let skill = self.perk("Tailoring") / 2;
        let n = self.rand(|r| r.next_range(parts, parts * 2 + skill))?;
        set_current_uses(self.s, &first(self.d.created())?, clamp_i32(n, 1, 10))?;
        if self.tag(&u, "base:buckle")? {
            self.give_new("Base.Buckle")?;
        }
        Ok(())
    }

    fn open_and_eat(&mut self) -> R {
        let percent = self.d.eat_percentage();
        let full = self
            .p
            .moodles
            .borrow()
            .as_ref()
            .map_or(0, |m| m.get_moodle_level(MoodleType::FoodEaten));
        if percent as f32 <= 0.0 || full >= 3 {
            return Ok(());
        }
        let env = self.s.env()?;
        let table = |name: &str| match KahluaTableImpl::rawget(&env, &Object::str(name)) {
            Ok(Object::Table(t)) => Ok(t),
            Ok(_) => Err(npe()),
            Err(e) => Err(Fail::Lua(e)),
        };
        let action = table("ISEatFoodAction")?;
        let new = KahluaTableImpl::rawget(&action, &Object::str("new")).map_err(Fail::Lua)?;
        // `getEatPercentage() / 100` of ints: 0 or 1
        let args = [
            Object::Table(action),
            object(&self.p),
            Object::Userdata(first(self.d.created())?),
            Object::Number(f64::from(percent / 100)),
        ];
        let made = self.t.pcall_args(&new, &args).map_err(Fail::Lua)?;
        if matches!(made.first(), Some(Object::Boolean(true))) {
            let queue = table("ISTimedActionQueue")?;
            let add = KahluaTableImpl::rawget(&queue, &Object::str("add")).map_err(Fail::Lua)?;
            let action = made.get(1).cloned().unwrap_or(Object::Nil);
            self.t.pcall_args(&add, &[action]).map_err(Fail::Lua)?;
        }
        Ok(())
    }

    fn inherit_color(&self) -> R {
        let from = self.d.first_with_flag(in_flag!("InheritColor"));
        let Some(from) = from else {
            for d in self.d.inputs() {
                if d.info.has_flag(in_flag!("InheritColor")) {
                    return Err(not_ported("the colour a made item takes from a fluid"));
                }
            }
            return Ok(());
        };
        let c = read_item(&from, |i| Ok(i.col))?;
        let mut results = self.d.created();
        if results.is_empty() {
            results = self.d.applied(|i| i.has_flag(in_flag!("IsNotWorn")));
        }
        results.iter().try_for_each(|u| set_color(u, c))
    }

    fn lid_condition(&mut self) -> R {
        let lids = self.consumed();
        let mut lid = None;
        for u in lids {
            if lid.is_none() && is(&u, &["Base.JarLid"])? {
                lid = Some(u);
            }
        }
        let condition = ops::conditions(&lid.ok_or_else(npe)?)?.0;
        let worse = self.next(11)? >= self.perk("Cooking");
        let v = if worse { condition - 1 } else { condition };
        put_number(&first(self.d.created())?, "LidCondition", f64::from(v))
    }
}

/// RecipeCodeHelper.setColor
fn set_color(u: &Value, c: [f32; 4]) -> R {
    ops::write(u, |i| {
        [i.color_red, i.color_green, i.color_blue] = [c[0], c[1], c[2]];
        i.col = c;
        i.custom_color = true;
        if let (ItemKind::Clothing(..), Some(v)) = (&i.kind, &mut i.visual) {
            v.tint = Some([c[0], c[1], c[2]].map(|c| (c * 255.0) as i32));
        }
    })
}

/// zombie.network.ServerOptions.getRandomCard: the card at that place of `cardList`
fn card(i: i32) -> String {
    const NAMES: [&str; 13] = [
        "the Ace",
        "a Two",
        "a Three",
        "a Four",
        "a Five",
        "a Six",
        "a Seven",
        "an Eight",
        "a Nine",
        "a Ten",
        "the Jack",
        "the Queen",
        "the King",
    ];
    let suit = ["Clubs", "Diamonds", "Hearts", "Spades"][(i / 13) as usize];
    format!("{} of {suit}", NAMES[(i % 13) as usize])
}

/// zombie.scripting.logic.RecipeCodeOnCreate: (CraftRecipeData, IsoGameCharacter)
pub fn on_create_method(name: &str) -> Option<Imp> {
    macro_rules! code {
        (|$c:ident| $body:expr) => {
            |s, t, cf, n| {
                want_args(n, false, 2)?;
                let d = own::<RecipeData>(&cf.get(0))?;
                let p = manager::player_of(&cf.get(1))?.ok_or_else(npe)?;
                #[allow(unused_mut)]
                let mut $c = Code { s, t, d, p };
                let done: R = $body;
                done?;
                Ok(0)
            }
        };
    }
    Some(match name {
        "refillBlowTorch" => code!(|c| {
            let (new, old) = (first(c.d.created())?, first(c.consumed())?);
            let tank = first(c.kept())?;
            if is_kind(&new, drainable)? && is_kind(&old, drainable)? && is_kind(&tank, drainable)?
            {
                set_used_delta(c.s, &new, current_uses_float(c.s, &old)?)?;
                let condition = ops::conditions(&old)?.0;
                ops::set_condition(c.s, c.t, &new, condition, true)?;
                let per_torch =
                    c.s.state
                        .zomboid_globals
                        .borrow()
                        .refill_blowtorch_propane_amount;
                let most = f64::from(max_uses(c.s, &new)?) * per_torch;
                let now = f64::from(current_uses_float(c.s, &new)?) * most;
                let in_tank = read_item(&tank, |i| Ok(current_uses(i)))?;
                let moved = (most - now).min(f64::from(in_tank));
                if moved > 0.0 {
                    set_used_delta(c.s, &new, ((now + moved) / most) as f32)?;
                    let left = (f64::from(in_tank) - moved + 0.5).floor() as i32;
                    set_current_uses(c.s, &tank, left)?;
                }
            }
            Ok(())
        }),
        "refillLighter" => code!(|c| {
            let (lighter, fluid) = (first(c.kept())?, first(c.consumed())?);
            if is_kind(&lighter, drainable)? && is_kind(&fluid, drainable)? {
                set_used_delta(c.s, &lighter, current_uses_float(c.s, &fluid)? + 0.3f32)?;
            }
            Ok(())
        }),
        "refillLighterGasoline" => code!(|c| {
            let lighter = first(c.kept())?;
            if is_kind(&lighter, drainable)? {
                set_current_uses(c.s, &lighter, max_uses(c.s, &lighter)?)?;
            }
            Ok(())
        }),
        "refillHurricaneLantern" => code!(|c| {
            let made = first(c.of(c.d.created(), drainable)?)?;
            let mut petrol = None;
            for u in c.kept() {
                if petrol.is_none()
                    && matches!(fluids::amount_of(c.s, &u, "Petrol")?, Some(Some(_)))
                {
                    petrol = Some(u);
                }
            }
            let petrol = petrol.ok_or_else(npe)?;
            let mut lantern = None;
            for u in c.consumed() {
                let lanterns = [
                    "Base.Lantern_Hurricane",
                    "Base.Lantern_Hurricane_Copper",
                    "Base.Lantern_Hurricane_Forged",
                    "Base.Lantern_Hurricane_Gold",
                ];
                if lantern.is_none() && is(&u, &lanterns)? {
                    lantern = Some(u);
                }
            }
            let most = max_uses(c.s, &made)?;
            let per_100ml = most / 10;
            let uses = |u: &Value| read_item(u, |i| Ok(current_uses(i)));
            set_current_uses(c.s, &made, uses(&lantern.ok_or_else(npe)?)? + per_100ml)?;
            while uses(&made)? < most && fluids::amount(c.s, &petrol)? >= 0.1f32 {
                set_current_uses(c.s, &made, (uses(&made)? + per_100ml).min(most))?;
                let left = fluids::amount(c.s, &petrol)? - 0.1f32;
                fluids::adjust_amount(c.s, &petrol, left)?;
            }
            Ok(())
        }),
        "setEcruColor" => code!(|c| set_color(&first(c.d.created())?, [0.76, 0.7, 0.5, 1.0])),
        "torchBatteryInsert" => code!(|c| {
            let (battery, u) = (first(c.consumed())?, first(c.kept())?);
            let light = |i: &InventoryItem| drainable(i) || i.item_type == ItemType::WeaponPart;
            if is_kind(&u, light)? {
                manager::set_current_uses_from(c.s, &u, &battery)?;
            } else {
                let power = clamp(current_uses_float(c.s, &battery)?, 0.0, 1.0);
                ops::write(&u, |i| {
                    if let ItemKind::Radio(_, r) = &mut i.kind {
                        if let Some(d) = &mut r.device_data {
                            (d.power_delta, d.has_battery) = (power, true);
                        }
                    }
                })?;
            }
            Ok(())
        }),
        "dismantleFlashlight" => code!(|c| {
            let of = c.of(c.consumed(), drainable)?;
            for u in c.tagged(of, &["base:flashlight", "base:usesbattery"])? {
                let left = current_uses_float(c.s, &u)?;
                if left > 0.0 {
                    c.give_battery(left)?;
                }
            }
            Ok(())
        }),
        "dismantleMiscElectronics" => code!(|c| {
            for u in c.consumed() {
                let power = read_item(&u, |i| {
                    Ok(match &i.kind {
                        ItemKind::Radio(_, r) => {
                            let d = r.device_data.as_ref();
                            d.filter(|d| d.is_battery_powered).map(|d| d.power_delta)
                        }
                        _ => None,
                    })
                })?;
                if let Some(power) = power.filter(|p| *p > 0.0) {
                    c.give_battery(power)?;
                } else if c.tag(&u, "base:usesbattery")? && current_uses_float(c.s, &u)? > 0.0 {
                    let left = current_uses_float(c.s, &u)?;
                    c.give_battery(left)?;
                } else if is(&u, &["Base.Remote"])? && c.next(100)? < 60 {
                    let battery = c.give_new("Base.Battery")?;
                    let left = c.rand(|r| r.next_float(0.01, 1.0))?;
                    set_used_delta(c.s, &battery, left)?;
                }
            }
            Ok(())
        }),
        "inheritColorFromMaterial" => code!(|c| c.inherit_color()),
        "shotgunSawnoff" => code!(|_c| Err(not_ported("RecipeCodeOnCreate.shotgunSawnoff"))),
        "inheritFoodNameBowl" => code!(|c| {
            for from in c.of(c.consumed(), food)? {
                for u in c.of(c.d.created(), food)? {
                    let evolved = ops::script(c.s, &from, |i, script| {
                        let own = !i.custom_name;
                        let name = script_str(script, "evolvedRecipeName").map(str::to_string);
                        name.filter(|n| own && !n.is_empty())
                    })?;
                    let name = match evolved {
                        Some(n) => n,
                        None => match display(c.s, &from)? {
                            n if n.contains("Pasta") => "Pasta".into(),
                            n if n.contains("Rice") => "Rice".into(),
                            n => n,
                        },
                    };
                    let name = text(c.s, "Tooltip_food_Bowl", &[&name])?;
                    manager::set_custom_name(&u, name)?;
                }
            }
            Ok(())
        }),
        "inheritFoodDisplayName" => code!(|c| {
            for from in c.of(c.consumed(), food)? {
                let name = display(c.s, &from)?;
                if name.is_empty() {
                    continue;
                }
                for u in c.of(c.d.created(), food)? {
                    let name = text(c.s, "Tooltip_food_Slice", &[&name])?;
                    manager::set_custom_name(&u, name)?;
                }
            }
            Ok(())
        }),
        "cutFish" => code!(|c| c.cut_fish()),
        "makeJar" => code!(|c| {
            c.copy_food_values(&c.of(c.consumed(), food)?)?;
            c.lid_condition()?;
            // setWeight(0.8F) is not kept: the custom weight is the actual one
            let u = first(c.d.created())?;
            custom_weight(&u, weight(c.s, &u)?)
        }),
        "applyLidCondition" => code!(|c| {
            let lid = c.create("Base.JarLid")?;
            let v = mod_number(&first(c.consumed())?, "LidCondition")?.map_or(-1, |v| v as i32);
            let v = if v == -1 { 9 } else { v };
            ops::set_condition(c.s, c.t, &lid, v, true)?;
            c.give(&lid)
        }),
        "makeSushi" => code!(|c| c.make_sushi()),
        "name_muffins" => code!(|c| {
            let from = first(c.consumed())?;
            if is_kind(&from, |i| !i.extra_items.is_empty())? {
                let name = display(c.s, &from)?;
                for u in c.of(c.d.created(), food)? {
                    set_name(&u, name.clone())?;
                }
            }
            Ok(())
        }),
        "cutSmallAnimal" => code!(|c| c.cut_small_animal()),
        "createLogStack" => code!(|c| {
            let mut table = KahluaTable::default();
            for (i, rope) in c.tagged(c.consumed(), &["base:rope"])?.iter().enumerate() {
                let entry = (
                    LuaValue::Number(i as f64),
                    LuaValue::String(full_type(rope)?),
                );
                table.entries.push(entry);
            }
            put(&first(c.d.created())?, "ropeItems", LuaValue::Table(table))
        }),
        "splitLogStack" => code!(|c| {
            let Some(LuaValue::Table(ropes)) = mod_data(&first(c.consumed())?, "ropeItems")? else {
                return Err(npe());
            };
            for (_, rope) in ropes.entries {
                if let LuaValue::String(rope) = rope {
                    c.give_new(&rope)?;
                }
            }
            Ok(())
        }),
        "fixFishingRope" => code!(|c| {
            let made = first(c.d.created())?;
            for u in c.consumed() {
                if c.tag(&u, "base:fishingline")? {
                    put_text(&made, "fishing_LineType", &full_type(&u)?)?;
                }
                if c.tag(&u, "base:fishinghook")? {
                    put_text(&made, "fishing_HookType", &full_type(&u)?)?;
                }
            }
            Ok(())
        }),
        "dismantleFishingNet" => code!(|c| {
            let n = c.rand(|r| r.next_inclusive(1, 5))?;
            set_current_uses(c.s, &first(c.d.created())?, n)
        }),
        "makeOmelette" => code!(|c| c.copy_food_values(&c.tagged(c.consumed(), &["base:egg"])?)),
        "dismantleElectronics" => code!(|c| c.dismantle_electronics()),
        "radioCraft" => code!(|c| c.radio_craft()),
        "ripClothing" => code!(|c| c.rip_clothing()),
        "makeMilkFromPowder" => {
            code!(|c| fluids::add_fluid(c.s, &first(c.kept())?, "AnimalMilk", None))
        }
        "purifyWater" => code!(|c| {
            let u = first(c.kept())?;
            let tainted = fluids::amount_of(c.s, &u, "TaintedWater")?.ok_or_else(npe)?;
            let tainted = tainted.unwrap_or(0.0);
            let amount = java::math_min_f32(1.0, tainted);
            fluids::adjust_specific(c.s, &u, "TaintedWater", tainted - amount)?;
            fluids::add_fluid(c.s, &u, "Water", Some(amount))
        }),
        "carveSpear" => code!(|c| {
            let u = first(c.d.created())?;
            c.random_spear_condition(&u, 2)
        }),
        "fireHardenSpear" => code!(|c| {
            let u = first(c.d.created())?;
            ops::copy_condition_states_from(c.s, c.t, &u, &first(c.consumed())?)?;
            let condition = ops::conditions(&u)?.0;
            c.random_spear_condition(&u, condition)
        }),
        "dismantleSpear" => code!(|c| {
            let spear = first(c.consumed())?;
            for u in c.d.created() {
                if is(&u, &["Base.LongStick"])? {
                    ops::set_condition_from(c.s, c.t, &u, &spear)?;
                } else if !is(&u, &["Base.LongStick_Broken"])? {
                    ops::set_condition_from_head_condition(c.s, c.t, &u, &spear)?;
                }
            }
            Ok(())
        }),
        "openCan" => code!(|c| c.open_can()),
        "openMysteryCan" => code!(|c| c.open_mystery_can()),
        "openMysteryCanKnife" => code!(|c| c.open_can().and_then(|()| c.open_mystery_can())),
        "openWaterCan" => code!(|c| c.open_water_can()),
        "openWaterCanKnife" => code!(|c| c.open_can().and_then(|()| c.open_water_can())),
        "openDentedCan" => code!(|c| c.open_dented_can()),
        "openDentedCanKnife" => code!(|c| c.open_can().and_then(|()| c.open_dented_can())),
        "addToPack" => code!(|c| {
            let u = first(c.of(c.kept(), drainable)?)?;
            set_current_uses(c.s, &u, read_item(&u, |i| Ok(current_uses(i)))? + 1)
        }),
        "drawRandomCard" => code!(|c| {
            let card = text(c.s, &card(c.next(52)?), &[])?;
            c.halo(&card);
            Ok(())
        }),
        "rollDice" => code!(|c| {
            let dice = first(c.kept())?;
            let mut roll = 0;
            for (tag, sides) in [
                ("base:d4", 4),
                ("base:d6", 6),
                ("base:d8", 8),
                ("base:d10", 10),
                ("base:d12", 12),
                ("base:d20", 20),
                ("base:d00", 100),
            ] {
                if c.tag(&dice, tag)? {
                    roll = c.rand(|r| r.next_inclusive(1, sides))?;
                    break;
                }
            }
            c.halo(&roll.to_string());
            Ok(())
        }),
        "scratchTicket" => code!(|c| c.scratch_ticket()),
        "removeGasFilter" => code!(|c| c.remove_part(true)),
        "removeOxygenTank" => code!(|c| c.remove_part(false)),
        "assignRagFilterLife" => code!(|c| {
            let mask = first(c.d.created())?;
            let rag = first(c.d.applied(|i| i.is_destroy()))?;
            let life = mod_number(&rag, "filterLife")?.map_or(1.0, |v| v as f32);
            put_number(&mask, "filterLife", f64::from(life))?;
            c.set_clothing_uses(&mask, life)
        }),
        "addGasFilter" => code!(|c| c.attach_part(true)),
        "addOxygenTank" => code!(|c| c.attach_part(false)),
        "scrapJewellery" => code!(|c| c.scrap_jewellery()),
        "replaceSawBlade" => code!(|c| {
            let all = c.consumed();
            let [saw, blade, ..] = all.as_slice() else {
                return Err(npe());
            };
            let new = c.create(&full_type(blade)?)?;
            let condition = ops::conditions(saw)?.0;
            ops::set_condition(c.s, c.t, &new, condition, true)?;
            c.give(&new)
        }),
        "minorCondition" => code!(|c| c.minor_condition()),
        "sharpenBlade" => code!(|c| {
            let stone = first(c.tagged(c.kept(), &["base:whetstone", "base:file"])?)?;
            let chance = if c.tag(&stone, "base:file")? { 20 } else { 10 };
            let u = c.d.first_with_flag(in_flag!("IsSharpenable"));
            let u = u.or_else(|| c.d.first_with_flag(in_flag!("IsDamaged")));
            c.sharpen(&u.ok_or_else(npe)?, chance, Some(&stone))
        }),
        "sharpenBladeGrindstone" => code!(|c| {
            let u = c.d.first_with_flag(in_flag!("IsSharpenable"));
            c.sharpen(&u.ok_or_else(npe)?, 5, None)
        }),
        "genericFixing" => code!(|c| c.fix(1)),
        "genericBetterFixing" => code!(|c| c.fix(2)),
        "genericEvenBetterFixing" => code!(|c| c.fix(3)),
        "sliceAnimalHead" => code!(|c| {
            let head = food_of(&first(c.tagged(c.consumed(), &["base:animalhead"])?)?)?;
            if head.age < head.off_age_max as f32 {
                c.give_new("Base.Animal_Brain")?;
            }
            Ok(())
        }),
        "cutChicken" => code!(|c| c.cut_chicken()),
        "placeInBox" => code!(|c| {
            let made = first(c.d.created())?;
            for (i, u) in c.of(c.consumed(), drainable)?.iter().enumerate() {
                let left = f64::from(current_uses_float(c.s, u)?);
                put_number(&made, &format!("drainable{i}"), left)?;
            }
            Ok(())
        }),
        "unpackBox" => code!(|c| {
            let from = first(c.consumed())?;
            for (i, u) in c.of(c.d.created(), drainable)?.iter().enumerate() {
                if let Some(left) = mod_number(&from, &format!("drainable{i}"))? {
                    set_used_delta(c.s, u, left as f32)?;
                }
            }
            Ok(())
        }),
        "placeItemTypeInBox" => code!(|c| c.pack_types()),
        "unpackItemTypeFromBox" => code!(|c| c.unpack_types()),
        "knappFlake" => code!(|c| {
            if c.next(11)? < c.perk("FlintKnapping") {
                c.give_new("Base.SharpedStone")?;
            }
            Ok(())
        }),
        "slightlyMoreDurable" => code!(|c| {
            if !c
                .tagged(c.consumed(), &["base:inferiorbinding"])?
                .is_empty()
            {
                increment_condition(&first(c.d.created())?, 1)?;
            }
            Ok(())
        }),
        "untieHeadband" => code!(|c| {
            let u = first(c.consumed())?;
            let (dirt, blood) = grime(&u)?;
            if dirt > 15.0 || blood > 25.0 {
                c.take(&first(c.d.created())?)?;
                c.give_new("Base.LeatherStripsDirty")?;
            }
            Ok(())
        }),
        "smeltIronOrSteelSmall" => code!(|c| c.smelt(1)),
        "smeltIronOrSteelMedium" => code!(|c| c.smelt(2)),
        "smeltIronOrSteelMediumPlus" => code!(|c| c.smelt(3)),
        "smeltIronOrSteelLarge" => code!(|c| c.smelt(4)),
        "smeltIronOrSteelIngot" => code!(|c| c.smelt(12)),
        "sewHideJacket" => code!(|c| {
            let skill = c.perk("Tailoring");
            let v = i32::from(skill >= 6 && c.next(21)? < skill);
            ops::write(&first(c.d.created())?, |i| {
                if let Some(visual) = &mut i.visual {
                    (visual.base_texture, visual.texture_choice) = (v, v);
                }
            })
        }),
        "pickAramidThread" => code!(|c| c.pick_aramid_thread()),
        "openAndEat" => code!(|c| c.open_and_eat()),
        "copyKey" => code!(|c| {
            let key = first(c.tagged(c.d.all_input_items(), &["base:buildingkey"])?)?;
            let id = read_item(&key, |i| Ok(i.key_id))?;
            ops::write(&first(c.d.created())?, |i| i.key_id = id)
        }),
        "openMacAndCheese" => code!(|c| {
            let u = first(c.tagged(c.d.created(), &["base:pasta"])?)?;
            ops::copy_food_from_split(c.s, &u, &u, 6)
        }),
        _ => return None,
    })
}
