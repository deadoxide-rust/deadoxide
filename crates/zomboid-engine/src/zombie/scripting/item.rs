//! zombie.scripting.objects.Item: an `item` script. So far the parameters whose handling in `DoParam` is a plain typed
//! assignment (table generated from the original, `item_params_table.rs`); the other parameters are kept as text.
use super::item_params_table::{COMPLEX, FIELDS, PARAMS};
use super::objects::resource_location::ResourceLocation;
use super::script_parser::{self, BlockElement};
use crate::java;
use crate::zombie::util::string_utils;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    F32(f32),
    I32(i32),
    Bool(bool),
    Str(Option<&'static str>),
}

/// How a `DoParam` branch assigns the (trimmed) value to its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `Float.parseFloat(val)`, `Integer.parseInt(val)`, `val`, `val.equalsIgnoreCase("true")` or
    /// `Boolean.parseBoolean(val)`, by the field's type.
    Set,
    /// `!val.equalsIgnoreCase("true")`
    Not,
    /// `StringUtils.discardNullOrWhitespace(val)`
    Discard,
    /// `Integer.parseInt(val)` into a float field.
    IntToFloat,
}

/// A field of the original class with its declared default.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldDef {
    pub name: &'static str,
    pub default: FieldValue,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    F32(f32),
    I32(i32),
    Bool(bool),
    Str(Option<String>),
}

/// zombie.scripting.objects.Item
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub module: String,
    pub name: String,
    pub enabled: bool,
    pub debug_only: bool,
    /// The `FIELDS` whose value is not the declared default, as (index, value) by index (`get` answers for all): the
    /// 345 of each of the game's 4700 items took 40 MB.
    values: Vec<(u16, Value)>,
    /// Parameters with non-trivial handling in the original (`COMPLEX`), as (lower-case name, value text), in script order.
    pub unported: Vec<(String, String)>,
    /// Parameters the original has no branch for at all, as (name, value): `Item.DoParam` puts them into `defaultModData`.
    pub unknown: Vec<(String, String)>,
    /// zombie.scripting.objects.Item `soundParameterMap` (`SoundParameter <name> <value>`: `val.split("\\s+")`, the first two
    /// tokens as key and value; a later line with the same key replaces the value), in first-insertion order. It never reaches
    /// `defaultModData`.
    pub sound_parameters: Vec<(String, String)>,
    /// `itemTags`: the locations of the `Tags` entries (`ItemTag.get(ResourceLocation.of(tag))`, a null for a
    /// location the ItemTag registry does not hold), in script order.
    pub tags: Vec<ResourceLocation>,
    /// The `component <Id> { ... }` blocks: the ids that are `ComponentType` names (GameEntityScript.LoadComponentBlock
    /// makes a component script for each; only which components the item has is kept), in script order.
    pub components: Vec<String>,
    /// zombie.scripting.entity.components.contextmenuconfig.ContextMenuConfigScript.entries
    pub context_entries: Vec<ContextEntry>,
    /// The `component FluidContainer` blocks seen (a second one is not modelled: `fluid` holds the last).
    pub fluid_blocks: usize,
    /// What `FluidContainerScript` keeps of the last `component FluidContainer` block.
    pub fluid: Option<FluidScript>,
    /// zombie.entity.components.combat.DurabilityScript: `maxHitPoints` and `material` (None: the original's null)
    pub durability: Option<(f32, Option<String>)>,
}

/// zombie.scripting.entity.components.contextmenuconfig.ContextMenuConfigScript.EntryScript
#[derive(Clone, Debug, PartialEq)]
pub struct ContextEntry {
    pub menu: Option<String>,
    pub icon: Option<String>,
    pub timed_action: Option<String>,
    pub open_window: Option<String>,
    pub custom_submenu: Option<String>,
    pub custom_function: Option<String>,
    pub extra_param: Option<String>,
    pub allow_distance: bool,
    pub time: i32,
}

impl ContextEntry {
    /// zombie.scripting.entity.components.contextmenuconfig.ContextMenuConfigScript.LoadEntry
    pub fn load(block: &script_parser::Block) -> Result<ContextEntry, String> {
        let mut e = ContextEntry {
            menu: None,
            icon: None,
            timed_action: None,
            open_window: None,
            custom_submenu: None,
            custom_function: None,
            extra_param: None,
            allow_distance: false,
            time: 5,
        };
        for value in &block.values {
            let (k, v) = (java::trim(value.get_key()), java::trim(value.get_value()));
            let text = Some(v.to_string());
            match k.to_ascii_lowercase().as_str() {
                "menu" => e.menu = text,
                "icon" => e.icon = text,
                "customsubmenu" => e.custom_submenu = text,
                "customfunction" => e.custom_function = text,
                "openwindow" => e.open_window = text,
                "timedaction" => e.timed_action = text,
                "extraparam" => e.extra_param = text,
                "allowdistance" => e.allow_distance = java::equals_ignore_case(v, "true"),
                "time" => {
                    e.time = java::parse_int(v).ok_or_else(|| {
                        format!("java.lang.NumberFormatException: For input string: \"{v}\"")
                    })?;
                }
                _ => {}
            }
        }
        Ok(e)
    }
}

/// zombie.scripting.entity.components.fluids.FluidContainerScript: the fields that decide how a fresh item's
/// `FluidContainer.readFromScript` draws random numbers and how much it holds (after `OnScriptsLoaded`).
#[derive(Clone, Debug, PartialEq)]
pub struct FluidScript {
    /// `capacity`, at least `FluidUtil.getMinContainerCapacity()` (0.05).
    pub capacity: f32,
    pub initial_amount_set: bool,
    /// `initialAmountMin`/`Max`: swapped when out of order, clamped to 0..1 and scaled by `capacity`.
    pub initial_amount_min: f32,
    pub initial_amount_max: f32,
    pub initial_fluids_is_random: bool,
    /// `initialFluids.size()`: the `Fluid` values and `fluid` blocks of the `fluids` block.
    pub initial_fluids: usize,
    /// `FluidScript.percentage` of each initial fluid, in order (normalised to sum 1 unless the pick is random).
    pub initial_percentages: Vec<f32>,
    /// Fluid type names in the same order as initial_percentages.
    pub initial_types: Vec<String>,
    pub has_custom_color: bool,
    /// `FluidScript.customColor` of each initial fluid
    pub initial_colors: Vec<Option<[f32; 3]>>,
    pub input_locked: bool,
    pub can_empty: bool,
    pub hidden_amount: bool,
    pub container_name: Option<String>,
    pub custom_drink_sound: Option<String>,
    pub fills_with_clean_water: bool,
    pub rain_catcher: f32,
    pub transfer_rate: f32,
    /// A `whitelist` or `blacklist` block is present.
    pub has_filter: bool,
}

impl FluidScript {
    /// FluidContainerScript's field defaults (`PreReload`).
    fn new() -> Self {
        FluidScript {
            capacity: 1.0,
            initial_amount_set: false,
            initial_amount_min: 0.0,
            initial_amount_max: 1.0,
            initial_fluids_is_random: false,
            initial_fluids: 0,
            initial_percentages: Vec::new(),
            initial_types: Vec::new(),
            has_custom_color: false,
            initial_colors: Vec::new(),
            input_locked: false,
            can_empty: true,
            hidden_amount: false,
            container_name: None,
            custom_drink_sound: None,
            fills_with_clean_water: false,
            rain_catcher: 0.0,
            transfer_rate: 1.0,
            has_filter: false,
        }
    }

    /// FluidContainerScript.load for the keys that matter here, then `OnScriptsLoaded`.
    pub(crate) fn load(block: &script_parser::Block) -> Result<Self, String> {
        let mut f = FluidScript::new();
        let float = |v: &str| {
            parse_float(v).ok_or_else(|| {
                format!("java.lang.NumberFormatException: For input string: \"{v}\"")
            })
        };
        for element in &block.elements {
            match element {
                BlockElement::Value(v) => {
                    if !java::trim(&v.string).is_empty() && v.string.contains('=') {
                        let (k, val) = (java::trim(v.get_key()), java::trim(v.get_value()));
                        if java::equals_ignore_case(k, "Capacity") {
                            f.capacity = float(val)?;
                        } else if java::equals_ignore_case(k, "InitialPercent") {
                            f.initial_amount_min = float(val)?;
                            f.initial_amount_max = f.initial_amount_min;
                            f.initial_amount_set = true;
                        } else if java::equals_ignore_case(k, "InitialPercentMin") {
                            f.initial_amount_min = float(val)?;
                            f.initial_amount_set = true;
                        } else if java::equals_ignore_case(k, "InitialPercentMax") {
                            f.initial_amount_max = float(val)?;
                            f.initial_amount_set = true;
                        } else if java::equals_ignore_case(k, "PickRandomFluid") {
                            f.initial_fluids_is_random = java::equals_ignore_case(val, "true");
                        } else if java::equals_ignore_case(k, "InputLocked") {
                            f.input_locked = java::equals_ignore_case(val, "true");
                        } else if java::equals_ignore_case(k, "Opened") {
                            f.can_empty = java::equals_ignore_case(val, "true");
                        } else if java::equals_ignore_case(k, "HiddenAmount") {
                            f.hidden_amount = java::equals_ignore_case(val, "true");
                        } else if java::equals_ignore_case(k, "ContainerName") {
                            f.container_name =
                                Some(val.chars().filter(|c| !c.is_whitespace()).collect());
                        } else if java::equals_ignore_case(k, "CustomDrinkSound") {
                            f.custom_drink_sound = Some(val.to_owned());
                        } else if java::equals_ignore_case(k, "FillsWithCleanWater") {
                            f.fills_with_clean_water = java::equals_ignore_case(val, "true");
                        } else if java::equals_ignore_case(k, "RainFactor") {
                            f.rain_catcher = float(val)?;
                        } else if java::equals_ignore_case(k, "TransferRate") {
                            f.transfer_rate = float(val)?;
                        }
                    }
                }
                BlockElement::Block(i) => {
                    let child = &block.children[*i];
                    if java::equals_ignore_case(&child.r#type, "fluids") {
                        // loadBlockFluids: each `Fluid` value, then each `fluid` block that has a `type`
                        for value in &child.values {
                            if java::equals_ignore_case(java::trim(value.get_key()), "Fluid") {
                                f.initial_fluids += 1;
                                // readFluid: `Type:percentage[:r:g:b]`
                                let parts = java::split_char(java::trim(value.get_value()), ':');
                                f.initial_types
                                    .push(parts.first().copied().unwrap_or("").to_owned());
                                f.has_custom_color |= parts.len() == 5;
                                f.initial_colors.push(if parts.len() == 5 {
                                    Some([float(parts[2])?, float(parts[3])?, float(parts[4])?])
                                } else {
                                    None
                                });
                                f.initial_percentages.push(if parts.len() > 1 {
                                    float(parts[1])?
                                } else {
                                    1.0
                                });
                            }
                        }
                        for fb in &child.children {
                            if java::equals_ignore_case(&fb.r#type, "Fluid")
                                && fb.values.iter().any(|v| {
                                    java::equals_ignore_case(java::trim(v.get_key()), "type")
                                })
                            {
                                f.initial_fluids += 1;
                                // readFluidAsBlock: the last `percentage` value
                                let mut pct = 1.0f32;
                                let mut fluid_type = "";
                                let mut color: Option<[f32; 3]> = None;
                                for v in &fb.values {
                                    if java::equals_ignore_case(
                                        java::trim(v.get_key()),
                                        "percentage",
                                    ) {
                                        pct = float(java::trim(v.get_value()))?;
                                    } else if java::equals_ignore_case(
                                        java::trim(v.get_key()),
                                        "type",
                                    ) {
                                        fluid_type = java::trim(v.get_value());
                                    } else if let Some(k) = ["r", "g", "b"].iter().position(|k| {
                                        java::equals_ignore_case(java::trim(v.get_key()), k)
                                    }) {
                                        f.has_custom_color = true;
                                        color.get_or_insert([1.0; 3])[k] =
                                            float(java::trim(v.get_value()))?;
                                    }
                                }
                                f.initial_types.push(fluid_type.to_owned());
                                f.initial_percentages.push(pct);
                                f.initial_colors.push(color);
                            }
                        }
                    } else if java::equals_ignore_case(&child.r#type, "whitelist")
                        || java::equals_ignore_case(&child.r#type, "blacklist")
                    {
                        f.has_filter = true;
                    }
                }
            }
        }
        // OnScriptsLoaded
        if !f.initial_fluids_is_random && !f.initial_percentages.is_empty() {
            // PZMath.normalize: the total summed from the last to the first, then each divided by it
            let mut total = 0.0f32;
            for p in f.initial_percentages.iter().rev() {
                total += *p;
            }
            if total != 0.0 {
                for p in f.initial_percentages.iter_mut().rev() {
                    *p /= total;
                }
            }
        }
        f.capacity = f.capacity.max(0.05);
        if f.initial_amount_min > f.initial_amount_max {
            std::mem::swap(&mut f.initial_amount_min, &mut f.initial_amount_max);
        }
        f.initial_amount_min = f.initial_amount_min.clamp(0.0, 1.0) * f.capacity;
        f.initial_amount_max = f.initial_amount_max.clamp(0.0, 1.0) * f.capacity;
        Ok(f)
    }
}

/// zombie.entity.ComponentType: the names `ComponentType.valueOf` accepts, without `Undefined` (a component block
/// of that type is warned about and skipped).
const COMPONENT_TYPES: [&str; 23] = [
    "Attributes",
    "FluidContainer",
    "SpriteConfig",
    "Lua",
    "Parts",
    "Signals",
    "Script",
    "UiConfig",
    "CraftLogic",
    "FurnaceLogic",
    "TestComponent",
    "MashingLogic",
    "DryingLogic",
    "MetaTag",
    "Resources",
    "CraftBench",
    "CraftRecipe",
    "Durability",
    "DryingCraftLogic",
    "ContextMenuConfig",
    "SpriteOverlayConfig",
    "CraftBenchSounds",
    "WallCoveringConfig",
];

/// java.lang.Float.parseFloat for decimal text (surrounding blanks and an f/d suffix allowed).
pub(crate) fn parse_float(s: &str) -> Option<f32> {
    let t = java::trim(s);
    let t = t.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(t);
    if t.is_empty()
        || !t
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
    {
        return None;
    }
    t.parse::<f32>().ok()
}

/// Attribute names (`zombie.entity.components.attributes.Attribute`), which `DoParam` routes to the attribute
/// component before anything else. Lower case.
const ATTRIBUTES: [&str; 17] = [
    "testquality",
    "testuses",
    "testcondition",
    "testbool",
    "teststring",
    "teststring2",
    "testitemtype",
    "testcategories",
    "testtags",
    "sharpness",
    "headcondition",
    "headconditionmax",
    "timesheadrepaired",
    "quality",
    "originx",
    "originy",
    "originz",
];

/// The declared defaults of `FIELDS`, same order.
static DEFAULTS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    FIELDS
        .iter()
        .map(|f| match &f.default {
            FieldValue::F32(v) => Value::F32(*v),
            FieldValue::I32(v) => Value::I32(*v),
            FieldValue::Bool(v) => Value::Bool(*v),
            FieldValue::Str(v) => Value::Str(v.map(str::to_string)),
        })
        .collect()
});

/// The index in `FIELDS` of each name (the first of equal ones).
static FIELD_INDEX: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| {
    let mut index = HashMap::new();
    for (i, f) in FIELDS.iter().enumerate() {
        index.entry(f.name).or_insert(i);
    }
    index
});

impl Item {
    pub fn new(module: &str, name: &str) -> Self {
        Item {
            module: module.to_string(),
            name: name.to_string(),
            enabled: true,
            debug_only: false,
            values: Vec::new(),
            unported: Vec::new(),
            unknown: Vec::new(),
            sound_parameters: Vec::new(),
            tags: Vec::new(),
            components: Vec::new(),
            context_entries: Vec::new(),
            fluid_blocks: 0,
            fluid: None,
            durability: None,
        }
    }

    /// zombie.scripting.entity.GameEntityScript.containsComponent for the component named `id`.
    pub fn contains_component(&self, id: &str) -> bool {
        self.components.iter().any(|c| c == id)
    }

    /// zombie.scripting.entity.GameEntityScript.hasComponents: a `component` block, or an attribute parameter (`Sharpness`,
    /// `HeadCondition`, ...), which `DoParam` routes to `LoadAttribute` and so to an Attributes component script.
    pub fn has_components(&self) -> bool {
        !self.components.is_empty()
            || self
                .unported
                .iter()
                .any(|(k, _)| ATTRIBUTES.contains(&k.as_str()))
    }

    /// Attribute parameters are implicit Attributes component members.
    pub fn attribute_params(&self) -> impl Iterator<Item = (&str, &str)> {
        self.unported
            .iter()
            .filter(|(k, _)| ATTRIBUTES.contains(&k.as_str()))
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// `module.name`, the original's `moduleDotType`.
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.module, self.name)
    }

    pub fn get(&self, field: &str) -> Option<&Value> {
        let i = *FIELD_INDEX.get(field)?;
        match self.values.binary_search_by_key(&(i as u16), |v| v.0) {
            Ok(at) => Some(&self.values[at].1),
            Err(_) => DEFAULTS.get(i),
        }
    }

    fn set_index(&mut self, i: usize, value: Value) {
        let at = self.values.binary_search_by_key(&(i as u16), |v| v.0);
        // a float by its bits: `-0.0` is not the default `0.0`
        let default = match (&value, &DEFAULTS[i]) {
            (Value::F32(a), Value::F32(b)) => a.to_bits() == b.to_bits(),
            (a, b) => a == b,
        };
        match (at, default) {
            (Ok(at), true) => drop(self.values.remove(at)),
            (Ok(at), false) => self.values[at].1 = value,
            (Err(_), true) => {}
            (Err(at), false) => self.values.insert(at, (i as u16, value)),
        }
    }

    pub fn set(&mut self, field: &str, value: Value) {
        if let Some(&i) = FIELD_INDEX.get(field) {
            self.set_index(i, value);
        }
    }

    /// zombie.scripting.objects.Item.Load: every `param = value,` of the script body goes through `do_param`.
    /// `Err` is the exception that makes the original drop the whole item (a value without `=`, an unparsable number).
    pub fn load(&mut self, body: &str) -> Result<(), String> {
        let parsed = script_parser::parse(body);
        let block = parsed
            .children
            .first()
            .ok_or("java.lang.IndexOutOfBoundsException: no item block")?;
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if !key.is_empty() && !val.is_empty() {
                if java::equals_ignore_case(key, "enabled") {
                    self.enabled = java::equals_ignore_case(val, "true");
                } else if java::equals_ignore_case(key, "debugOnly") {
                    self.debug_only = java::equals_ignore_case(val, "true");
                }
            }
        }
        for element in &block.elements {
            let v = match element {
                BlockElement::Value(v) => v,
                // Item.Load: `child.type.equalsIgnoreCase("component")` -> LoadComponentBlock(child)
                BlockElement::Block(i) => {
                    let child = &block.children[*i];
                    if java::equals_ignore_case(&child.r#type, "component") {
                        if let Some(id) = child.id.as_deref() {
                            if COMPONENT_TYPES.contains(&id) {
                                self.components.push(id.to_string());
                                if id == "FluidContainer" {
                                    self.fluid_blocks += 1;
                                    self.fluid = Some(FluidScript::load(child)?);
                                } else if id == "ContextMenuConfig" {
                                    let entries = child.children.iter().filter(|c| {
                                        java::equals_ignore_case(&c.r#type, "contextEntry")
                                    });
                                    for entry in entries {
                                        self.context_entries.push(ContextEntry::load(entry)?);
                                    }
                                } else if id == "Durability" {
                                    // DurabilityScript.load: a `currentHitPoints` is the script's maximum
                                    let d = self.durability.get_or_insert((0.0, None));
                                    for v in &child.values {
                                        let (k, v) =
                                            (java::trim(v.get_key()), java::trim(v.get_value()));
                                        if java::equals_ignore_case(k, "MaxHitPoints") {
                                            d.0 = parse_float(v).ok_or_else(|| {
                                                format!("java.lang.NumberFormatException: For input string: \"{v}\"")
                                            })?;
                                        } else if java::equals_ignore_case(k, "Material") {
                                            d.1 = Some(v.to_string());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
            };
            if java::trim(&v.string).is_empty() {
                continue;
            }
            // java.lang.String.split("="): pieces between '=' signs, trailing empty pieces dropped.
            let mut p: Vec<&str> = v.string.split('=').collect();
            while p.last().is_some_and(|x| x.is_empty()) {
                p.pop();
            }
            if p.len() < 2 {
                return Err(format!(
                    "java.lang.ArrayIndexOutOfBoundsException: \"{}\"",
                    java::trim(&v.string)
                ));
            }
            self.do_param(java::trim(p[0]), java::trim(p[1]))?;
        }
        Ok(())
    }

    /// zombie.scripting.objects.Item.DoParam (String, String) for the tabulated parameters.
    pub fn do_param(&mut self, param: &str, val: &str) -> Result<(), String> {
        let lower = param.to_lowercase();
        if ATTRIBUTES.contains(&lower.as_str()) {
            self.unported.push((lower, val.to_string()));
            return Ok(());
        }
        if lower == "gameentityscript" {
            // `else if (!param.trim().equalsIgnoreCase("GameEntityScript"))`: nothing happens
            return Ok(());
        }
        if lower == "tags" {
            // `val.split(";")`, each trimmed: a bad location throws (the item fails to load)
            for t in java::split_char(val, ';') {
                self.tags.push(ResourceLocation::of(java::trim(t))?);
            }
        }
        if lower == "soundparameter" {
            // `String[] ss = val.split("\\s+"); soundParameterMap.put(ss[0].trim(), ss[1].trim())`: a value with one token
            // throws ArrayIndexOutOfBoundsException in the original
            let ss = java::split_whitespace_regex(val);
            let (Some(k), Some(v)) = (ss.first(), ss.get(1)) else {
                return Err(format!(
                    "java.lang.ArrayIndexOutOfBoundsException: SoundParameter {val}"
                ));
            };
            let (k, v) = (java::trim(k).to_string(), java::trim(v).to_string());
            match self.sound_parameters.iter_mut().find(|e| e.0 == k) {
                Some(e) => e.1 = v,
                None => self.sound_parameters.push((k, v)),
            }
            return Ok(());
        }
        let Some(&(_, i, op)) = PARAMS.iter().find(|p| p.0 == lower) else {
            if COMPLEX.contains(&lower.as_str()) {
                self.unported.push((lower, val.to_string()));
            } else {
                self.unknown.push((param.to_string(), val.to_string()));
            }
            return Ok(());
        };
        let nfe =
            || format!("java.lang.NumberFormatException: For input string: \"{val}\" ({param})");
        let value = match (&FIELDS[i].default, op) {
            (FieldValue::F32(_), Op::IntToFloat) => {
                Value::F32(java::parse_int(val).ok_or_else(nfe)? as f32)
            }
            (FieldValue::F32(_), _) => Value::F32(parse_float(val).ok_or_else(nfe)?),
            (FieldValue::I32(_), _) => Value::I32(java::parse_int(val).ok_or_else(nfe)?),
            (FieldValue::Bool(_), Op::Not) => Value::Bool(!java::equals_ignore_case(val, "true")),
            (FieldValue::Bool(_), _) => Value::Bool(java::equals_ignore_case(val, "true")),
            (FieldValue::Str(_), Op::Discard) if string_utils::is_null_or_whitespace(Some(val)) => {
                Value::Str(None)
            }
            (FieldValue::Str(_), _) => Value::Str(Some(val.to_string())),
        };
        self.set_index(i, value);
        Ok(())
    }
}
