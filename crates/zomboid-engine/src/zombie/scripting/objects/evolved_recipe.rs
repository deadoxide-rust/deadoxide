//! zombie.scripting.objects.EvolvedRecipe (soups, sandwiches, teas: a base item and the ingredients put into it) and
//! ItemRecipe, how much of an item one of them takes.
use super::base_script_object::{BaseScriptObject, ScriptObject};
use crate::java;
use crate::zombie::core::translator::Translator;
use crate::zombie::scripting::item::Item;

/// zombie.scripting.objects.ItemRecipe
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRecipe {
    pub name: String,
    pub use_: i32,
    pub cooked: bool,
    pub module: String,
}

/// zombie.scripting.objects.EvolvedRecipe
#[derive(Clone, Debug, PartialEq)]
pub struct EvolvedRecipe {
    pub base: BaseScriptObject,
    /// `name`, the script's; `displayName` is `Name`'s translation and `originalname` its text
    pub name: String,
    pub display_name: String,
    pub original_name: String,
    pub max_items: i32,
    /// `itemsList` by the item's name, in the order of the `put`s (`java::hash_map_order` is the iteration's)
    pub items_list: Vec<(String, ItemRecipe)>,
    pub result_item: Option<String>,
    pub base_item: Option<String>,
    pub cookable: bool,
    pub add_ingredient_if_cooked: bool,
    pub can_add_spices_empty: bool,
    pub add_ingredient_sound: Option<String>,
    pub hidden: bool,
    pub allow_frozen_item: bool,
    pub template: Option<String>,
    pub minimum_water: f32,
}

fn number_format(s: &str) -> String {
    format!(
        "java.lang.NumberFormatException: {}",
        java::number_format_message(s)
    )
}

fn parse_int(s: &str) -> Result<i32, String> {
    s.parse().map_err(|_| number_format(s))
}

/// Boolean.parseBoolean
fn parse_boolean(s: &str) -> bool {
    s.eq_ignore_ascii_case("true")
}

/// `HashMap.put`: an existing key keeps its place
fn put<V>(map: &mut Vec<(String, V)>, key: &str, value: V) {
    match map.iter_mut().find(|(k, _)| k == key) {
        Some((_, v)) => *v = value,
        None => map.push((key.to_string(), value)),
    }
}

/// The entries in the order a java.util.HashMap iterates over them
fn iterated<V>(map: &[(String, V)]) -> Vec<&(String, V)> {
    let keys: Vec<&str> = map.iter().map(|(k, _)| k.as_str()).collect();
    java::hash_map_order(&keys)
        .into_iter()
        .map(|i| &map[i])
        .collect()
}

impl EvolvedRecipe {
    /// zombie.scripting.objects.EvolvedRecipe(String)
    pub fn new(module: Option<&str>) -> Self {
        EvolvedRecipe {
            base: BaseScriptObject::new(module),
            name: String::new(),
            display_name: String::new(),
            original_name: String::new(),
            max_items: 0,
            items_list: Vec::new(),
            result_item: None,
            base_item: None,
            cookable: false,
            add_ingredient_if_cooked: false,
            can_add_spices_empty: false,
            add_ingredient_sound: None,
            hidden: false,
            allow_frozen_item: false,
            template: None,
            minimum_water: 0.0,
        }
    }

    /// zombie.scripting.objects.EvolvedRecipe.Load(String, String[])
    fn load_values(&mut self, name: &str, values: &[&str], t: &Translator) -> Result<(), String> {
        self.name = name.to_string();
        self.display_name = t.get_recipe_name(name);
        self.original_name = name.to_string();
        for v in values {
            let Some((key, value)) = v.split_once('=') else {
                continue;
            };
            let value = java::trim(value);
            match java::trim(key) {
                "BaseItem" => self.base_item = Some(value.to_string()),
                "Name" => {
                    self.display_name = t.get_recipe_name(value);
                    self.original_name = value.to_string();
                }
                "ResultItem" => self.result_item = Some(value.to_string()),
                // whatever the value
                "Cookable" => self.cookable = true,
                "MaxItems" => self.max_items = parse_int(value)?,
                "AddIngredientIfCooked" => self.add_ingredient_if_cooked = parse_boolean(value),
                "AddIngredientSound" => {
                    self.add_ingredient_sound = Some(value)
                        .filter(|v| !v.trim().is_empty())
                        .map(str::to_string);
                }
                "CanAddSpicesEmpty" => self.can_add_spices_empty = parse_boolean(value),
                "IsHidden" => self.hidden = parse_boolean(value),
                "AllowFrozenItem" => self.allow_frozen_item = parse_boolean(value),
                "Template" => self.template = Some(value.to_string()),
                "MinimumWater" => {
                    self.minimum_water =
                        java::parse_float(value).ok_or_else(|| number_format(value))?;
                }
                _ => {}
            }
        }
        if self.template.is_none() {
            self.template = Some(name.to_string());
        }
        Ok(())
    }

    /// `itemsList.get(type)`
    pub fn item(&self, short_type: &str) -> Option<&ItemRecipe> {
        self.items_list
            .iter()
            .find(|(k, _)| k == short_type)
            .map(|(_, v)| v)
    }

    /// `itemsList`'s entries in the original's iteration order
    pub fn items_in_order(&self) -> Vec<&(String, ItemRecipe)> {
        iterated(&self.items_list)
    }

    /// zombie.scripting.objects.EvolvedRecipe.getResultItem: `ResultItem` without its module
    pub fn result_type(&self) -> &str {
        let full = self.result_item.as_deref().unwrap_or_default();
        full.split('.').nth(1).unwrap_or(full)
    }
}

impl ScriptObject for EvolvedRecipe {
    fn base(&self) -> &BaseScriptObject {
        &self.base
    }
    fn base_mut(&mut self) -> &mut BaseScriptObject {
        &mut self.base
    }
    /// zombie.scripting.objects.EvolvedRecipe.Load(String, String): `body.split("[{}]")[1].split(",")`
    fn load(&mut self, name: &str, body: &str, t: &Translator) -> Result<(), String> {
        let block = body
            .split(['{', '}'])
            .nth(1)
            .ok_or("ArrayIndexOutOfBoundsException")?;
        self.load_values(name, &java::split_char(block, ','), t)
    }
}

/// zombie.scripting.objects.Item.DoParam of `EvolvedRecipe`: `itemRecipeMap`, by recipe or template name
fn item_recipe_map(item: &Item) -> Result<Vec<(String, ItemRecipe)>, String> {
    let mut map = Vec::new();
    for (_, v) in item.unported.iter().filter(|(k, _)| k == "evolvedrecipe") {
        for recipe in java::split_char(v, ';') {
            let parts = java::split_char(recipe, ':');
            let (mut use_, mut cooked) = (0, false);
            let mut name = recipe;
            if recipe.contains(':') {
                name = parts.first().ok_or("ArrayIndexOutOfBoundsException")?;
                let value = parts.get(1).ok_or("ArrayIndexOutOfBoundsException")?;
                let pieces = java::split_char(value, '|');
                if value.contains('|') {
                    cooked = pieces.contains(&"Cooked");
                }
                use_ = parse_int(pieces.first().ok_or("ArrayIndexOutOfBoundsException")?)?;
            }
            let name = match name {
                "RicePot" | "RicePan" => "Rice",
                "PastaPot" | "PastaPan" => "Pasta",
                "Roasted Vegetables" => "Stir fry",
                v => v,
            };
            let recipe = ItemRecipe {
                name: item.name.clone(),
                use_,
                cooked,
                module: item.module.clone(),
            };
            put(&mut map, name, recipe);
        }
    }
    Ok(map)
}

/// The part of zombie.scripting.objects.Item.OnScriptsLoaded that fills `EvolvedRecipe.itemsList`: the recipe of that
/// name, then every one with that template. The errors are the items the original stops at.
pub fn link_items(recipes: &mut [EvolvedRecipe], items: &[Item]) -> Vec<(String, String)> {
    let mut errors = Vec::new();
    for item in items {
        let map = match item_recipe_map(item) {
            Ok(map) => map,
            Err(e) => {
                errors.push((item.full_name(), e));
                continue;
            }
        };
        for (key, recipe) in iterated(&map) {
            let mut found = false;
            // ScriptManager.getEvolvedRecipe(name): the first of that name
            if let Some(r) = recipes.iter_mut().find(|r| r.name == *key) {
                put(&mut r.items_list, &item.name, recipe.clone());
                found = true;
            }
            for r in recipes.iter_mut() {
                let template = r.template.as_deref().unwrap_or_default();
                if template.eq_ignore_ascii_case(key) {
                    put(&mut r.items_list, &item.name, recipe.clone());
                    found = true;
                }
            }
            if !found {
                let e = format!("Could not find evolved recipe or template: '{key}'");
                errors.push((item.full_name(), e));
                break;
            }
        }
    }
    errors
}

/// `DecimalFormat("#.##")` of a value that is not negative, parsed back: two decimals, rounded down or half to even
/// over the value's exact digits
pub fn two_decimals(v: f32, half_even: bool) -> f32 {
    // an f32 has at most 149 digits after the point
    let text = format!("{:.150}", v.abs());
    let Some((whole, fraction)) = text.split_once('.') else {
        return v.abs();
    };
    let (kept, rest) = fraction.split_at(2);
    let digits = format!("{whole}{kept}");
    let Ok(mut n) = digits.parse::<u128>() else {
        return v.abs();
    };
    if half_even {
        let half = format!("5{}", "0".repeat(rest.len() - 1));
        if rest > half.as_str() || (rest == half && n % 2 == 1) {
            n += 1;
        }
    }
    format!("{}.{:02}", n / 100, n % 100)
        .parse()
        .unwrap_or_else(|_| v.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipe_script() {
        let mut r = EvolvedRecipe::new(Some("Base"));
        let body = "BaseItem = Base.Pot, MaxItems = 6, ResultItem = Base.PotOfSoupRecipe, Cookable = true, \
                    Name = Prepare Soup, Template = Soup, MinimumWater = 0.9,";
        let t = Translator::default();
        r.load_values("SoupPot", &java::split_char(body, ','), &t)
            .expect("loads");
        assert_eq!(r.result_type(), "PotOfSoupRecipe");
        assert_eq!(r.original_name, "Prepare Soup");
        assert_eq!((r.max_items, r.cookable), (6, true));
        assert_eq!(r.minimum_water, 0.9);
        assert_eq!(r.template.as_deref(), Some("Soup"));
    }

    #[test]
    fn decimals() {
        // 0.125 is exact in binary: the tie goes to the even digit
        assert_eq!(two_decimals(0.125, true), 0.12);
        assert_eq!(two_decimals(0.375, true), 0.38);
        assert_eq!(two_decimals(0.129, false), 0.12);
        assert_eq!(two_decimals(-0.129, false), 0.12);
        assert_eq!(two_decimals(0.129, true), 0.13);
        assert_eq!(two_decimals(1.0, false), 1.0);
    }
}
