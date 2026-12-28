//! zombie.entity.components.fluids over the items of the session: the FluidContainer component (the bytes of the item's
//! component 2, read and written back by each call), Fluid, FluidFilter, SealedFluidProperties and PoisonEffect.
//! NOT PORTED: FluidConsume as an object (DrinkFluid reads one), FluidSample, Transfer, the DoTooltip of its own, a colour mixed by `mixColor`, and the
//! container of a world object. `getColor` and `getProperties` return a new object on each call.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::exposed_boot::ColorObject;
use super::exposed_inventory_item::{fluid_name, script_fluid_text, write_item};
use super::exposed_methods::{
    bool_arg, float_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, this,
    type_error, ud, want_args,
};
use super::exposed_player::MapObjectObject;
use super::exposer::class_named;
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::item_place::{item_of, not_ported, read_item};
use super::item_tooltip::{fluid_def, tainted_water_text, FluidDef};
use crate::java;
use crate::java_nio::{
    pack_float_unit_to_byte, read_string, unpack_byte_to_float_unit, write_string, BitHeaderRead,
    BitHeaderWrite, ByteBuffer, ByteBufferWriter, HeaderSize,
};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::color::Color;
use crate::zombie::core::math::pz_math::clamp;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemType};
use crate::zombie::inventory::item_picker_roll::has_tag;
use crate::zombie::scripting::item::FluidScript;
use crate::zombie::scripting::script_parser::Block;

const CONTAINER: &str = "zombie.entity.components.fluids.FluidContainer";
const FLUID: &str = "zombie.entity.components.fluids.Fluid";
const FLUID_CATEGORY: &str = "zombie.entity.components.fluids.FluidCategory";
const FLUID_TYPE: &str = "zombie.entity.components.fluids.FluidType";
const PROPERTIES: &str = "zombie.entity.components.fluids.SealedFluidProperties";
const POISON_EFFECT: &str = "zombie.entity.components.fluids.PoisonEffect";
/// `ComponentType.FluidContainer.GetID()`
const COMPONENT_ID: i16 = 2;
const MAX_FLUIDS: usize = 8;

/// zombie.entity.components.fluids.FluidType: the types with an id, without Modded and None
const FLUID_TYPES: [(i8, &str); 31] = [
    (1, "Water"),
    (2, "Petrol"),
    (3, "RubbingAlcohol"),
    (4, "TaintedWater"),
    (5, "Beer"),
    (6, "Whiskey"),
    (7, "SodaPop"),
    (8, "Coffee"),
    (9, "Tea"),
    (10, "Wine"),
    (11, "Bleach"),
    (12, "Blood"),
    (14, "Honey"),
    (15, "Mead"),
    (16, "Acid"),
    (17, "SpiffoJuice"),
    (18, "SecretFlavoring"),
    (19, "CarbonatedWater"),
    (20, "CowMilk"),
    (21, "SheepMilk"),
    (22, "CleaningLiquid"),
    (23, "AnimalBlood"),
    (24, "AnimalGrease"),
    (64, "Dye"),
    (65, "HairDye"),
    (66, "Paint"),
    (70, "PoisonWeak"),
    (71, "PoisonNormal"),
    (72, "PoisonStrong"),
    (73, "PoisonPotent"),
    (74, "AnimalMilk"),
];

/// zombie.entity.components.fluids.FluidCategory, in ordinal order (`getId()` is the ordinal + 1)
const FLUID_CATEGORIES: [&str; 12] = [
    "Beverage",
    "Alcoholic",
    "Hazardous",
    "Medical",
    "Industrial",
    "Colors",
    "Dyes",
    "HairDyes",
    "Paint",
    "Fuel",
    "Poisons",
    "Water",
];

/// zombie.entity.components.fluids.PoisonEffect.getLevel
pub(super) fn poison_level(effect: &str) -> i32 {
    match effect {
        "Mild" => 1,
        "Medium" => 2,
        "Severe" => 3,
        "Extreme" => 4,
        "Deadly" => 100,
        _ => 0,
    }
}

/// zombie.entity.components.fluids.FluidFilter, and the filter of a script's block
#[derive(Clone, Debug, PartialEq)]
pub struct FluidFilter {
    is_whitelist: bool,
    /// `fluidEnums` as they are saved (ids; an EnumSet: in the order of the enum)
    enums: Vec<String>,
    strings: Vec<String>,
    categories: Vec<String>,
}

impl FluidFilter {
    /// InputScript's `fluidFilter`: a whitelist of these fluids and categories, each once
    pub(super) fn whitelist(fluids: &[String], categories: &[String]) -> FluidFilter {
        let mut f = FluidFilter {
            is_whitelist: true,
            enums: Vec::new(),
            strings: Vec::new(),
            categories: Vec::new(),
        };
        for name in fluids {
            let list = match type_id(name) {
                Some(_) => &mut f.enums,
                None => &mut f.strings,
            };
            if !list.contains(name) {
                list.push(name.clone());
            }
        }
        for c in categories {
            if !f.categories.contains(c) {
                f.categories.push(c.clone());
            }
        }
        // EnumSets
        let fluid = |n: &String| FLUID_TYPES.iter().position(|(_, t)| t == n);
        f.enums.sort_by_key(fluid);
        let category = |c: &String| FLUID_CATEGORIES.iter().position(|x| x == c);
        f.categories.sort_by_key(category);
        f
    }

    /// The fluids of the filter (the types, then the others) and its categories
    pub(super) fn names(&self) -> (Vec<String>, Vec<String>) {
        let fluids = self.enums.iter().chain(&self.strings).cloned();
        (fluids.collect(), self.categories.clone())
    }

    /// FluidFilter.allows of a fluid by its name; false for one no script defines
    pub(super) fn allows_named(&self, s: &Rc<JavaStatics>, name: &str) -> Result<bool, Fail> {
        Ok(fluid_def(s, name)?.is_some_and(|def| self.allows(name, &def)))
    }

    /// zombie.scripting.objects.FluidFilterScript.readBlock and createFilter
    pub(super) fn of_block(block: &Block, whitelist: bool) -> FluidFilter {
        let mut f = FluidFilter {
            is_whitelist: whitelist,
            enums: Vec::new(),
            strings: Vec::new(),
            categories: Vec::new(),
        };
        // parseInputString
        let parse = |list: &mut Vec<String>, input: &str| {
            for s in input.split('/') {
                let s = java::trim(s).to_string();
                if !list.contains(&s) {
                    list.push(s);
                }
            }
        };
        let mut fluids = Vec::new();
        for v in &block.values {
            let (key, val) = (java::trim(v.get_key()), java::trim(v.get_value()));
            if key.is_empty() || val.is_empty() {
                continue;
            }
            match key.to_lowercase().as_str() {
                "fluid" => parse(&mut fluids, val),
                "category" => parse(&mut f.categories, val),
                "filtertype" => f.is_whitelist = val.eq_ignore_ascii_case("whitelist"),
                "whitelist" => f.is_whitelist = val.eq_ignore_ascii_case("true"),
                "blacklist" => f.is_whitelist = !val.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        for child in &block.children {
            let list = match child.r#type.to_lowercase().as_str() {
                "fluids" => &mut fluids,
                "categories" => &mut f.categories,
                _ => continue,
            };
            for v in &child.values {
                let s = java::trim(&v.string);
                if !s.is_empty() && !s.contains('=') {
                    parse(list, s);
                }
            }
        }
        for name in fluids {
            if type_id(&name).is_some() {
                f.enums.push(name);
            } else {
                f.strings.push(name);
            }
        }
        f
    }

    /// FluidFilter.load: a type or category the game does not know is dropped
    fn load(b: &mut ByteBuffer) -> Result<FluidFilter, String> {
        let is_whitelist = b.get()? != 0;
        let mut f = FluidFilter {
            is_whitelist,
            enums: Vec::new(),
            strings: Vec::new(),
            categories: Vec::new(),
        };
        for _ in 0..b.get()? {
            let name = type_name(b.get()?);
            f.enums.extend(name.map(str::to_string));
        }
        for _ in 0..b.get()? {
            f.strings.push(read_string(b)?);
        }
        for _ in 0..b.get()? {
            let id = b.get()?;
            let name = usize::try_from(i32::from(id) - 1).ok();
            let name = name.and_then(|i| FLUID_CATEGORIES.get(i));
            f.categories.extend(name.map(|s| s.to_string()));
        }
        Ok(f)
    }

    /// FluidFilter.save
    fn save(&self, w: &mut ByteBufferWriter) {
        w.put(i8::from(self.is_whitelist));
        w.put(self.enums.len() as i8);
        for name in &self.enums {
            w.put(type_id(name).unwrap_or(-1));
        }
        w.put(self.strings.len() as i8);
        for s in &self.strings {
            write_string(w, Some(s));
        }
        w.put(self.categories.len() as i8);
        for c in &self.categories {
            let i = FLUID_CATEGORIES.iter().position(|x| x == c);
            w.put(i.map_or(0, |i| i as i8 + 1));
        }
    }

    /// FluidFilter.allows(Fluid)
    fn allows(&self, name: &str, def: &FluidDef) -> bool {
        let mut type_match = self.enums.is_empty() && self.strings.is_empty();
        let mut category_match = self.categories.is_empty();
        let list = match type_id(name) {
            Some(_) => &self.enums,
            None => &self.strings,
        };
        if list.iter().any(|n| n == name) {
            type_match = true;
        }
        if self.categories.iter().any(|c| def.is(c)) {
            category_match = true;
        }
        (type_match && category_match) == self.is_whitelist
    }
}

/// zombie.entity.components.fluids.SealedFluidProperties
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FluidProperties {
    pub(super) fatigue_change: f32,
    pub(super) hunger_change: f32,
    pub(super) stress_change: f32,
    pub(super) thirst_change: f32,
    pub(super) unhappy_change: f32,
    pub(super) calories: f32,
    pub(super) carbohydrates: f32,
    pub(super) lipids: f32,
    pub(super) proteins: f32,
    pub(super) alcohol: f32,
    pub(super) poison: f32,
    pub(super) flu_reduction: f32,
    pub(super) pain_reduction: f32,
    pub(super) endurance_change: f32,
    food_sickness_change: i32,
}

impl FluidProperties {
    /// zombie.scripting.objects.FluidDefinitionScript.LoadProperties, with what the script's getters do to the value
    pub(super) fn set(&mut self, key: &str, v: f32) {
        match key.to_lowercase().as_str() {
            "fatiguechange" => self.fatigue_change = v / 100.0,
            "hungerchange" => self.hunger_change = v / 100.0,
            "stresschange" => self.stress_change = v / 100.0,
            "thirstchange" => self.thirst_change = v / 100.0,
            "unhappychange" => self.unhappy_change = v,
            "calories" => self.calories = v,
            "carbohydrates" => self.carbohydrates = v,
            "lipids" => self.lipids = v,
            "proteins" => self.proteins = v,
            "alcohol" => self.alcohol = v,
            "flureduction" => self.flu_reduction = v,
            "painreduction" => self.pain_reduction = v,
            "endurancechange" => self.endurance_change = v,
            "foodsicknesschange" => self.food_sickness_change = v as i32,
            _ => {}
        }
    }

    /// SealedFluidProperties.hasProperties
    pub(super) fn has_properties(&self) -> bool {
        *self != FluidProperties::default()
    }

    /// SealedFluidProperties.addFromMultiplied: the food sickness is not added
    fn add_from_multiplied(&mut self, o: &FluidProperties, multi: f32) {
        self.fatigue_change += o.fatigue_change * multi;
        self.hunger_change += o.hunger_change * multi;
        self.stress_change += o.stress_change * multi;
        self.thirst_change += o.thirst_change * multi;
        self.unhappy_change += o.unhappy_change * multi;
        self.calories += o.calories * multi;
        self.carbohydrates += o.carbohydrates * multi;
        self.lipids += o.lipids * multi;
        self.proteins += o.proteins * multi;
        self.alcohol += o.alcohol * multi;
        self.poison += o.poison * multi;
        self.flu_reduction += o.flu_reduction * multi;
        self.pain_reduction += o.pain_reduction * multi;
        self.endurance_change += o.endurance_change * multi;
    }
}

/// What zombie.entity.components.fluids.FluidContainer saves.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedFluid {
    pub container_name: String,
    pub can_player_empty: bool,
    /// (`FluidType` name, amount)
    pub fluids: Vec<(String, f32)>,
    /// The colour each fluid was saved with (None: the fluid's own)
    pub colors: Vec<Option<[f32; 3]>>,
    pub capacity: f32,
    pub whitelist: Option<FluidFilter>,
    pub blacklist: Option<FluidFilter>,
    pub input_locked: bool,
    pub hidden_amount: bool,
    /// 0 when it is not saved (the original keeps the script's then)
    pub rain_catcher: f32,
}

/// zombie.entity.components.fluids.FluidContainer.load of the item's saved component; None without one (or unreadable).
pub fn fluid_of(item: &InventoryItem) -> Option<LoadedFluid> {
    fluid_of_components(item.components.as_ref()?)
}

/// The same of any entity's saved components.
pub fn fluid_of_components(components: &[(i16, Vec<u8>)]) -> Option<LoadedFluid> {
    let of = |(id, _): &&(i16, Vec<u8>)| *id == COMPONENT_ID;
    let (_, bytes) = components.iter().find(of)?;
    LoadedFluid::load(&mut ByteBuffer::wrap(bytes)).ok()
}

impl LoadedFluid {
    /// FluidContainer.getFilledRatio of the saved amounts
    pub fn filled_ratio(&self) -> f32 {
        let amount: f32 = self.fluids.iter().map(|f| f.1).sum();
        if amount == 0.0 || self.capacity == 0.0 {
            0.0
        } else {
            (amount / self.capacity).min(1.0)
        }
    }

    fn load(b: &mut ByteBuffer) -> Result<LoadedFluid, String> {
        let header = BitHeaderRead::alloc_read(HeaderSize::Short, b)?;
        let capacity = if header.has_flags(1)? {
            b.get_float()?
        } else {
            1.0
        };
        let mut fluids = Vec::new();
        let mut colors = Vec::new();
        if header.has_flags(2)? {
            let count = if header.has_flags(4)? { 1 } else { b.get()? };
            for _ in 0..count {
                // FluidInstance.load
                let h = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
                let name = if h.has_flags(1)? {
                    type_name(b.get()?).map(str::to_string)
                } else if h.has_flags(2)? {
                    Some(read_string(b)?)
                } else {
                    None
                };
                let mut color = None;
                if h.has_flags(4)? {
                    // Color.loadCompactNoAlpha
                    let mut c = [0.0f32; 3];
                    for c in &mut c {
                        *c = unpack_byte_to_float_unit(b.get()?);
                    }
                    color = Some(c);
                }
                let amount = b.get_float()?;
                if let Some(name) = name {
                    fluids.push((name, amount));
                    colors.push(color);
                }
            }
        }
        let mut filter = |flag| {
            Ok::<_, String>(if header.has_flags(flag)? {
                Some(FluidFilter::load(b)?)
            } else {
                None
            })
        };
        let whitelist = filter(8)?;
        let blacklist = filter(16)?;
        let container_name = if header.has_flags(128)? {
            read_string(b)?
        } else {
            "FluidContainer".to_string()
        };
        let rain_catcher = if header.has_flags(512)? {
            b.get_float()?
        } else {
            0.0
        };
        Ok(LoadedFluid {
            container_name,
            can_player_empty: header.has_flags(64)?,
            fluids,
            colors,
            capacity,
            whitelist,
            blacklist,
            input_locked: header.has_flags(32)?,
            hidden_amount: header.has_flags(256)?,
            rain_catcher,
        })
    }

    /// FluidContainer.save
    pub fn save(&self) -> Result<Vec<u8>, String> {
        let mut w = ByteBufferWriter::new();
        let mut header = BitHeaderWrite::alloc_write(HeaderSize::Short, &mut w);
        if self.capacity != 1.0 {
            header.add_flags(1);
            w.put_float(self.capacity);
        }
        if !self.fluids.is_empty() {
            header.add_flags(2);
            if self.fluids.len() == 1 {
                header.add_flags(4);
            } else {
                w.put(self.fluids.len() as i8);
            }
            for ((name, amount), color) in self.fluids.iter().zip(&self.colors) {
                // FluidInstance.save
                let mut h = BitHeaderWrite::alloc_write(HeaderSize::Byte, &mut w);
                if let Some(id) = type_id(name) {
                    h.add_flags(1);
                    w.put(id);
                } else {
                    h.add_flags(2);
                    write_string(&mut w, Some(name));
                }
                if let Some(c) = color {
                    h.add_flags(4);
                    for c in c {
                        w.put(pack_float_unit_to_byte(*c));
                    }
                }
                w.put_float(*amount);
                h.write(&mut w)?;
            }
        }
        if let Some(f) = &self.whitelist {
            header.add_flags(8);
            f.save(&mut w);
        }
        if let Some(f) = &self.blacklist {
            header.add_flags(16);
            f.save(&mut w);
        }
        if self.input_locked {
            header.add_flags(32);
        }
        if self.can_player_empty {
            header.add_flags(64);
        }
        if self.container_name != "FluidContainer" {
            header.add_flags(128);
            write_string(&mut w, Some(&self.container_name));
        }
        if self.hidden_amount {
            header.add_flags(256);
        }
        if self.rain_catcher > 0.0 {
            header.add_flags(512);
            w.put_float(self.rain_catcher);
        }
        header.write(&mut w)?;
        Ok(w.bytes().to_vec())
    }
}

/// FluidType.FromId
fn type_name(id: i8) -> Option<&'static str> {
    (FLUID_TYPES.iter())
        .find(|(i, _)| *i == id)
        .map(|(_, name)| *name)
}

/// The id of a FluidType's name; None for a fluid that is Modded (known by its script's name)
fn type_id(name: &str) -> Option<i8> {
    FLUID_TYPES
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(i, _)| *i)
}

/// A FluidContainer with its fluids' definitions and what recalculateCaches keeps.
#[derive(Clone)]
pub(super) struct Live {
    c: LoadedFluid,
    defs: Vec<FluidDef>,
    /// `amountCache`
    amount: f32,
    /// Each FluidInstance's `percentage`
    percentage: Vec<f32>,
}

impl Live {
    pub(super) fn amount(&self) -> f32 {
        self.amount
    }

    /// getCapacity
    pub(super) fn capacity(&self) -> f32 {
        self.c.capacity
    }

    /// getRainCatcher
    pub(super) fn rain_catcher(&self) -> f32 {
        self.c.rain_catcher
    }

    /// getPrimaryFluid's name
    pub(super) fn primary_name(&self) -> Option<&str> {
        self.primary().map(|(name, _)| name.as_str())
    }

    pub(super) fn fluid_names(&self) -> Vec<String> {
        self.c.fluids.iter().map(|(name, _)| name.clone()).collect()
    }

    /// FluidContainer.load's end: a fluid the game does not know is dropped; recalculateCaches(true)
    fn new(s: &Rc<JavaStatics>, mut c: LoadedFluid) -> Result<Live, Fail> {
        let mut defs = Vec::new();
        for i in (0..c.fluids.len()).rev() {
            match fluid_def(s, &c.fluids[i].0)? {
                Some(def) => defs.insert(0, def),
                None => {
                    c.fluids.remove(i);
                    c.colors.remove(i);
                }
            }
        }
        let mut live = Live {
            c,
            defs,
            amount: 0.0,
            percentage: Vec::new(),
        };
        live.recalculate();
        Ok(live)
    }

    /// FluidContainer.recalculateCaches: the amounts summed from the last fluid; within 0.001 of the capacity it is full
    fn recalculate(&mut self) {
        let sum = self.sum();
        self.percentage = (self.c.fluids.iter())
            .map(|(_, a)| if sum > 0.0 { a / sum } else { 0.0 })
            .collect();
        self.amount = if self.c.capacity - sum < 0.001 {
            self.c.capacity
        } else {
            sum
        };
    }

    fn sum(&self) -> f32 {
        self.c.fluids.iter().rev().fold(0.0f32, |sum, f| sum + f.1)
    }

    pub(super) fn properties(&self) -> FluidProperties {
        let sum = self.sum();
        let mut p = FluidProperties::default();
        if sum > 0.0 {
            for (def, percentage) in self.defs.iter().zip(&self.percentage) {
                if let Some(of) = &def.properties {
                    p.add_from_multiplied(of, sum * percentage);
                }
            }
        }
        p
    }

    fn color(&self) -> [f32; 3] {
        if self.sum() <= 0.0 {
            return [1.0; 3];
        }
        let mut color = [0.0f32; 3];
        for (i, def) in self.defs.iter().enumerate() {
            let of = self.c.colors[i].unwrap_or(def.color);
            for (c, of) in color.iter_mut().zip(of) {
                *c += of * self.percentage[i];
            }
        }
        color
    }

    pub(super) fn is_empty(&self) -> bool {
        self.amount == 0.0
    }

    pub(super) fn is_full(&self) -> bool {
        equal(self.amount, self.c.capacity)
    }

    fn index(&self, fluid: &str) -> Option<usize> {
        self.c.fluids.iter().position(|(n, _)| n == fluid)
    }

    pub(super) fn contains(&self, fluid: &str) -> bool {
        self.index(fluid).is_some()
    }

    fn is_poisonous(&self) -> bool {
        self.defs.iter().any(|d| d.poisonous)
    }

    /// FluidContainer.getPrimaryFluid / getPrimaryFluidAmount: the largest one, the first of equals
    fn primary(&self) -> Option<&(String, f32)> {
        if self.is_empty() {
            return None;
        }
        let mut primary = self.c.fluids.first()?;
        for test in &self.c.fluids {
            if test.1 > primary.1 {
                primary = test;
            }
        }
        Some(primary)
    }

    /// FluidContainer.getPoisonEffect
    fn poison_effect(&self) -> &str {
        let mut effect = "None";
        for d in &self.defs {
            if poison_level(&d.poison_effect) > poison_level(effect) {
                effect = &d.poison_effect;
            }
        }
        effect
    }

    /// FluidContainer.getPoisonRatio
    fn poison_ratio(&self) -> f32 {
        let mut poison = 0.0f32;
        for (d, (_, amount)) in self.defs.iter().zip(&self.c.fluids) {
            if d.poisonous {
                poison += amount;
            }
        }
        if poison <= 0.0 {
            0.0
        } else if self.amount > 0.0 && self.amount >= poison {
            poison / self.amount
        } else {
            1.0
        }
    }

    /// Sets the amount of fluid `i`, which goes when it is as good as nothing (removeFluidInstanceIfEmpty).
    fn set_amount(&mut self, i: usize, amount: f32) {
        self.c.fluids[i].1 = amount;
        if equal(amount, 0.0) {
            self.c.fluids.remove(i);
            self.c.colors.remove(i);
            self.defs.remove(i);
            self.percentage.remove(i);
        }
    }

    /// FluidContainer.adjustAmount
    fn adjust_amount(&mut self, new_amount: f32) {
        if self.is_empty() {
            return;
        }
        let ratio = clamp(new_amount, 0.0, self.c.capacity) / self.amount;
        for i in (0..self.c.fluids.len()).rev() {
            self.set_amount(i, self.c.fluids[i].1 * ratio);
        }
        self.recalculate();
    }

    /// FluidContainer.adjustSpecificFluidAmount
    fn adjust_specific(&mut self, fluid: &str, new_amount: f32) {
        if self.is_empty() {
            return;
        }
        let new_amount = clamp(new_amount, 0.0, self.c.capacity);
        if let Some(i) = self.index(fluid) {
            self.set_amount(i, new_amount);
        }
        self.recalculate();
    }

    /// FluidContainer.removeFluid(float, true): what the FluidConsume holds (without its poison effect)
    pub(super) fn remove(&mut self, remove: f32) -> FluidProperties {
        let mut consume = FluidProperties::default();
        let remove = java::math_max_f32(0.0, remove);
        if remove <= 0.0 || self.is_empty() {
            return consume;
        }
        let remove = java::math_min_f32(remove, self.amount);
        for i in (0..self.c.fluids.len()).rev() {
            let less = remove * self.percentage[i];
            if let Some(of) = &self.defs[i].properties {
                consume.add_from_multiplied(of, less);
            }
            self.set_amount(i, self.c.fluids[i].1 - less);
        }
        self.recalculate();
        consume
    }

    /// FluidContainer.Empty
    fn empty(&mut self) {
        self.c.fluids.clear();
        self.c.colors.clear();
        self.defs.clear();
        self.recalculate();
    }

    /// FluidContainer.canAddFluid
    fn can_add(&self, fluid: &str, def: &FluidDef) -> bool {
        if (self.c.fluids.len() >= MAX_FLUIDS && !self.contains(fluid))
            || self.c.input_locked
            || !self.c.can_player_empty
        {
            return false;
        }
        for ((name, _), of) in self.c.fluids.iter().zip(&self.defs) {
            if !can_blend(name, of, fluid, def) || !can_blend(fluid, def, name, of) {
                return false;
            }
        }
        let allows = |f: &Option<FluidFilter>| f.as_ref().is_none_or(|f| f.allows(fluid, def));
        allows(&self.c.whitelist) && allows(&self.c.blacklist)
    }

    /// FluidContainer.addFluid(FluidInstance, float). NOT PORTED: FluidInstance.mixColor (ColorMixer.LerpLCH), for a
    /// dye added to the same dye of another colour.
    fn add(
        &mut self,
        fluid: &str,
        def: &FluidDef,
        color: Option<[f32; 3]>,
        add: f32,
    ) -> Result<(), Fail> {
        let add = java::math_max_f32(0.0, add);
        if add <= 0.0 || self.is_full() || !self.can_add(fluid, def) {
            return Ok(());
        }
        let add = java::math_min_f32(add, self.c.capacity - self.amount);
        match self.index(fluid) {
            Some(i) => {
                if def.is("Colors") && self.c.colors[i] != color {
                    return Err(not_ported("FluidInstance.mixColor"));
                }
                self.c.fluids[i].1 += add;
            }
            None => {
                self.c.fluids.push((fluid.to_string(), 0.0 + add));
                self.c.colors.push(color);
                self.defs.push(def.clone());
            }
        }
        self.recalculate();
        Ok(())
    }
}

/// zombie.core.math.PZMath.equal(a, b, 1.0E-4F)
fn equal(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0e-4
}

/// Fluid.canBlendWith
fn can_blend(name: &str, def: &FluidDef, other: &str, other_def: &FluidDef) -> bool {
    let allows = |f: &Option<FluidFilter>| f.as_ref().is_none_or(|f| f.allows(other, other_def));
    name == other || (allows(&def.blend_whitelist) && allows(&def.blend_blacklist))
}

/// The FluidContainer of an item, or of an object of the world, as a Lua value.
pub struct FluidContainerObject {
    /// a LoadedItemObject or a MapObjectObject
    pub item: Rc<dyn Userdata>,
}

/// Who `FluidContainer.copy()` belongs to: nobody (`getOwner` is null). The copy's bytes, as `save` writes them.
pub(super) struct LooseFluid(RefCell<Vec<u8>>);

/// A Fluid as a Lua value: one per fluid (`Fluid.Get`, the static fields).
struct FluidObject {
    name: String,
}

struct PropertiesObject(FluidProperties);

macro_rules! userdata {
    ($t:ty, $class:expr, $text:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                let f: fn(&$t) -> String = $text;
                f(self)
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(LooseFluid, CONTAINER, |f| identity(CONTAINER, f));

fn identity<T>(class: &str, o: &T) -> String {
    format!("{class}@{:x}", std::ptr::from_ref(o) as usize as u32)
}
userdata!(FluidContainerObject, CONTAINER, |o| identity(CONTAINER, o));
userdata!(FluidObject, FLUID, |o| o.name.clone());
userdata!(PropertiesObject, PROPERTIES, |o| identity(PROPERTIES, o));

/// The Fluid objects made so far, by `getFluidTypeString`.
#[derive(Default)]
pub struct Fluids(RefCell<HashMap<String, Object>>);

pub(super) fn fluid_object(s: &JavaStatics, name: &str) -> Object {
    let mut all = s.state.fluids.0.borrow_mut();
    all.entry(name.to_string())
        .or_insert_with(|| {
            ud(Rc::new(FluidObject {
                name: name.to_string(),
            }))
        })
        .clone()
}

/// Fluid's static fields: each is the fluid of that type (`Alcohol` is RubbingAlcohol)
pub(super) fn static_field(s: &JavaStatics, field: &str) -> Object {
    let name = if field == "Alcohol" {
        "RubbingAlcohol"
    } else {
        field
    };
    fluid_object(s, name)
}

/// Fluid.Get(String | FluidType): null for one no script defines
pub(super) fn get_fluid(s: &Rc<JavaStatics>, name: &str) -> Result<Object, Fail> {
    Ok(match fluid_def(s, name)? {
        Some(_) => fluid_object(s, name),
        None => Object::Nil,
    })
}

/// A Fluid argument's name; None for null
fn fluid_arg(cf: &FrameRef, i: i32) -> Result<Option<String>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<FluidObject>() => {
            let f = u.as_any().downcast_ref::<FluidObject>();
            Ok(f.map(|f| f.name.clone()))
        }
        o => Err(type_error("Fluid", &o)),
    }
}

/// An enum argument's constant name; None for null
fn enum_arg(cf: &FrameRef, i: i32, class: &str) -> Result<Option<&'static str>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.class().name == class => {
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            Ok(Some(e.name))
        }
        o => Err(type_error("Enum", &o)),
    }
}

/// zombie.entity.ComponentType.GetID, by ordinal
const COMPONENT_IDS: [i16; 24] = [
    1, 2, 3, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 0,
];

/// The id of a ComponentType argument; None for null
pub(super) fn component_id(cf: &FrameRef, i: i32) -> Result<Option<i16>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.class().name == "zombie.entity.ComponentType" => {
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            Ok(COMPONENT_IDS.get(e.ordinal as usize).copied())
        }
        o => Err(type_error("ComponentType", &o)),
    }
}

/// The name an `addFluid` or `Fluid.Get` argument gives: a Fluid, a FluidType or a String
fn any_fluid_arg(cf: &FrameRef, i: i32) -> Result<Option<String>, Fail> {
    match cf.get(i) {
        Object::String(_) => string_arg(cf, i),
        Object::Userdata(u) if u.class().name == FLUID_TYPE => {
            Ok(enum_arg(cf, i, FLUID_TYPE)?.map(str::to_string))
        }
        _ => fluid_arg(cf, i),
    }
}

/// Runs `f` on the FluidContainer of the item of argument `i`.
fn read<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    i: i32,
    f: impl FnOnce(&mut Live, &Rc<dyn Userdata>) -> Result<R, Fail>,
) -> Result<R, Fail> {
    read_object(s, &cf.get(i), f)
}

fn read_object<R>(
    s: &Rc<JavaStatics>,
    o: &Object,
    f: impl FnOnce(&mut Live, &Rc<dyn Userdata>) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let item = match o {
        Object::Userdata(u) if u.as_any().is::<FluidContainerObject>() => {
            let c = u.as_any().downcast_ref::<FluidContainerObject>();
            c.ok_or_else(npe)?.item.clone()
        }
        Object::Nil => return Err(npe()),
        o => return Err(type_error("FluidContainer", o)),
    };
    let c = saved_fluid(s, &item)?.ok_or_else(npe)?;
    f(&mut Live::new(s, c)?, &item)
}

/// Changes the receiver, and writes its item's component back.
fn write(s: &Rc<JavaStatics>, cf: &FrameRef, f: impl FnOnce(&mut Live) -> Result<(), Fail>) -> Ret {
    read(s, cf, 0, |live, item| {
        f(live)?;
        store(s, live, item)
    })?;
    Ok(0)
}

/// The FluidContainer component of an item or of an object of the world
fn saved_fluid(s: &Rc<JavaStatics>, of: &Rc<dyn Userdata>) -> Result<Option<LoadedFluid>, Fail> {
    if let Some(loose) = of.as_any().downcast_ref::<LooseFluid>() {
        let c = LoadedFluid::load(&mut ByteBuffer::wrap(&loose.0.borrow()));
        return c.map(Some).map_err(|e| not_ported(&e));
    }
    let Some(o) = of.as_any().downcast_ref::<MapObjectObject>() else {
        return read_item(of, |i| Ok(fluid_of(i)));
    };
    let bytes = o.fluid_bytes(s)?;
    let load = |b: Vec<u8>| LoadedFluid::load(&mut ByteBuffer::wrap(&b));
    bytes.map(load).transpose().map_err(|e| not_ported(&e))
}

pub(super) fn store(s: &Rc<JavaStatics>, live: &Live, item: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let bytes = live.c.save().map_err(|e| not_ported(&e))?;
    if let Some(loose) = item.as_any().downcast_ref::<LooseFluid>() {
        *loose.0.borrow_mut() = bytes;
        return Ok(());
    }
    if let Some(o) = item.as_any().downcast_ref::<MapObjectObject>() {
        return o.set_component_bytes(s, 2, bytes);
    }
    write_item(&item_of(item)?.place(), |i| {
        let components = i.components.iter_mut().flatten();
        for (id, old) in components {
            if *id == COMPONENT_ID {
                old.clone_from(&bytes);
            }
        }
    })
}

/// FluidContainer.CanTransfer(source, target). The full inventory of the player who holds the target is not looked at:
/// NOT PORTED.
pub(super) fn can_transfer(
    s: &Rc<JavaStatics>,
    source: &Object,
    target: &Object,
) -> Result<bool, Fail> {
    let of = |o: &Object| match o {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<FluidContainerObject>()
            .map(|f| f.item.clone()),
        _ => None,
    };
    let (Some(a), Some(b)) = (of(source), of(target)) else {
        return Ok(false);
    };
    if Rc::ptr_eq(&a, &b) {
        return Ok(false);
    }
    let (Some(a), Some(b)) = (live_of(s, &a)?, live_of(s, &b)?) else {
        return Ok(false);
    };
    if a.is_empty() || b.is_full() || b.c.input_locked {
        return Ok(false);
    }
    let mut equal = 0;
    for ((name, _), def) in a.c.fluids.iter().zip(&a.defs) {
        if !b.can_add(name, def) {
            return Ok(false);
        }
        equal += usize::from(b.contains(name));
    }
    Ok(a.c.fluids.len() + b.c.fluids.len() - equal <= MAX_FLUIDS)
}

/// zombie.entity.components.fluids.FluidContainer.Transfer(source, target, amount, keepSource); None: the whole amount
pub(super) fn transfer(
    s: &Rc<JavaStatics>,
    source: &Object,
    target: &Object,
    amount: Option<f32>,
    keep_source: bool,
) -> Result<(), Fail> {
    if amount.is_none() && source.is_nil() {
        return Err(npe());
    }
    if !can_transfer(s, source, target)? {
        return Ok(());
    }
    let (from, mut source) = read_object(s, source, |c, u| Ok((u.clone(), c.clone())))?;
    let (to, mut target) = read_object(s, target, |c, u| Ok((u.clone(), c.clone())))?;
    let transfer = java::math_min_f32(amount.unwrap_or(source.amount), source.amount);
    let available = target.c.capacity - target.amount;
    let transfer = java::math_min_f32(transfer, available);
    for i in (0..source.c.fluids.len()).rev() {
        let fluid_transfer = transfer * source.percentage[i];
        let (name, now) = source.c.fluids[i].clone();
        target.add(&name, &source.defs[i], source.c.colors[i], fluid_transfer)?;
        if !keep_source {
            source.set_amount(i, now - fluid_transfer);
        }
    }
    if !keep_source {
        source.recalculate();
        store(s, &source, &from)?;
    }
    target.recalculate();
    store(s, &target, &to)
}

/// zombie.entity.components.fluids.FluidContainer.GetTransferReason: the key of the text
fn transfer_reason(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    test_first: bool,
) -> Result<&'static str, Fail> {
    if test_first && can_transfer(s, &cf.get(0), &cf.get(1))? {
        return Ok("Fluid_Reason_Allowed");
    }
    if cf.get(0).is_nil() {
        return Ok("Fluid_Reason_Source_Null");
    }
    if cf.get(1).is_nil() {
        return Ok("Fluid_Reason_Target_Null");
    }
    let (from, source) = read(s, cf, 0, |c, u| Ok((u.clone(), c.clone())))?;
    let (to, target) = read(s, cf, 1, |c, u| Ok((u.clone(), c.clone())))?;
    if Rc::ptr_eq(&from, &to) {
        return Ok("Fluid_Reason_Equal");
    }
    if source.is_empty() {
        return Ok("Fluid_Reason_Source_Empty");
    }
    if target.is_full() {
        return Ok("Fluid_Reason_Target_Full");
    }
    if target.c.input_locked {
        return Ok("Fluid_Reason_Target_Locked");
    }
    for ((name, _), def) in source.c.fluids.iter().zip(&source.defs) {
        let allows = |f: &Option<FluidFilter>| f.as_ref().is_none_or(|f| f.allows(name, def));
        if !allows(&target.c.whitelist) || !allows(&target.c.blacklist) {
            return Ok("Fluid_Reason_Target_Filter");
        }
    }
    Ok("Fluid_Reason_Mixing_Locked")
}

/// zombie.entity.components.fluids.FluidContainer.copy: the capacity, the fluids added one by one, the filters, the
/// name. The copy keeps CreateContainer's other fields (`inputLocked` false, `canPlayerEmpty` true).
fn copy(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<Object, Fail> {
    let from = read(s, cf, 0, |c, _| Ok(c.clone()))?;
    let mut to = new_live(s, from.c.capacity)?;
    for (((name, amount), color), def) in from.c.fluids.iter().zip(&from.c.colors).zip(&from.defs) {
        to.add(name, def, *color, *amount)?;
    }
    to.c.whitelist.clone_from(&from.c.whitelist);
    to.c.blacklist.clone_from(&from.c.blacklist);
    to.c.container_name.clone_from(&from.c.container_name);
    to.recalculate();
    loose(s, &to)
}

/// `FluidContainer.CreateContainer()` with a capacity: no owner, no filter
fn new_live(s: &Rc<JavaStatics>, capacity: f32) -> Result<Live, Fail> {
    let bytes = empty_container(capacity, 0.0, &[]).map_err(|e| not_ported(&e))?;
    let c = LoadedFluid::load(&mut ByteBuffer::wrap(&bytes)).map_err(|e| not_ported(&e))?;
    let mut to = Live::new(s, c)?;
    to.c.whitelist = None;
    to.c.blacklist = None;
    Ok(to)
}

fn loose(s: &Rc<JavaStatics>, c: &Live) -> Result<Object, Fail> {
    let item: Rc<dyn Userdata> = Rc::new(LooseFluid(RefCell::default()));
    store(s, c, &item)?;
    Ok(Object::Userdata(Rc::new(FluidContainerObject { item })))
}

/// `FluidContainer.CreateContainer()` and `setCapacity`
pub(super) fn create_container(s: &Rc<JavaStatics>, capacity: f32) -> Result<Object, Fail> {
    // setCapacity: at least 0.05
    loose(s, &new_live(s, java::math_max_f32(capacity, 0.05))?)
}

/// zombie.iso.IsoObject.createSampleAndPurifyWater: `amount` of the source's mixture, its tainted water made clean, in
/// a container of the default capacity (1.0). The sample is the mixture scaled to 1.
pub(super) fn purified_sample(
    s: &Rc<JavaStatics>,
    source: &Object,
    amount: f32,
) -> Result<Object, Fail> {
    let from = read_object(s, source, |c, _| Ok(c.clone()))?;
    let mut to = new_live(s, 1.0)?;
    let amount = clamp(amount, 0.0, from.amount);
    for ((name, held), part) in from.c.fluids.iter().zip(&from.percentage) {
        // FluidSample.scaleToAmount(1.0)
        let held = if from.amount == 1.0 { held } else { part };
        // `addFluid(FluidType, float)`: Modded is no fluid's type
        if type_id(name).is_none() {
            continue;
        }
        let name = if name == "TaintedWater" {
            "Water"
        } else {
            name
        };
        if let Some(def) = fluid_def(s, name)? {
            to.add(name, &def, None, amount * held)?;
        }
    }
    to.recalculate();
    loose(s, &to)
}

/// The item (or object of the world) a FluidContainer belongs to; None for anything else
pub(super) fn item_of_container(u: &Rc<dyn Userdata>) -> Option<Rc<dyn Userdata>> {
    let c = u.as_any().downcast_ref::<FluidContainerObject>()?;
    Some(c.item.clone())
}

/// The FluidContainer of an item; None without one
pub(super) fn live_of(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<Option<Live>, Fail> {
    let c = saved_fluid(s, item)?;
    c.map(|c| Live::new(s, c)).transpose()
}

/// `getFluidContainer().getAmount()` of a saved item: recalculateCaches' sum; None without a container
pub(super) fn container_amount(item: &InventoryItem) -> Option<f32> {
    let c = fluid_of(item)?;
    let sum = c.fluids.iter().rev().fold(0.0f32, |sum, f| sum + f.1);
    Some(if c.capacity - sum < 0.001 {
        c.capacity
    } else {
        sum
    })
}

/// FluidContainer.isEmpty and isFull; None without a container
pub(super) fn is_empty_or_full(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
) -> Result<Option<(bool, bool)>, Fail> {
    Ok(live_of(s, item)?.map(|c| (c.is_empty(), c.is_full())))
}

/// Runs `f` on an item's container and keeps what it changed.
fn change(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    f: impl FnOnce(&mut Live) -> Result<(), Fail>,
) -> Result<(), Fail> {
    let mut c = live_of(s, item)?.ok_or_else(npe)?;
    f(&mut c)?;
    store(s, &c, item)
}

/// FluidContainer.getAmount
pub(super) fn amount(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    Ok(live_of(s, item)?.ok_or_else(npe)?.amount)
}

/// FluidContainer.contains and getSpecificFluidAmount: None without a container, Some(None) without the fluid
pub(super) fn amount_of(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    fluid: &str,
) -> Result<Option<Option<f32>>, Fail> {
    let c = live_of(s, item)?;
    Ok(c.map(|c| c.index(fluid).map(|i| c.c.fluids[i].1)))
}

/// FluidContainer.adjustSpecificFluidAmount
pub(super) fn adjust_specific(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    fluid: &str,
    v: f32,
) -> Result<(), Fail> {
    change(s, item, |c| {
        c.adjust_specific(fluid, v);
        Ok(())
    })
}

/// FluidContainer.adjustAmount
pub(super) fn adjust_amount(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    v: f32,
) -> Result<(), Fail> {
    change(s, item, |c| {
        c.adjust_amount(v);
        Ok(())
    })
}

/// FluidContainer.addFluid; None: the whole capacity
pub(super) fn add_fluid(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    fluid: &str,
    v: Option<f32>,
) -> Result<(), Fail> {
    let def = fluid_def(s, fluid)?.ok_or_else(npe)?;
    change(s, item, |c| {
        let v = v.unwrap_or(c.c.capacity);
        c.add(fluid, &def, None, v)
    })
}

/// The saved form of a new FluidContainer with setCapacity, setRainCatcher and setWhitelist of these fluids
pub(super) fn empty_container(
    capacity: f32,
    rain_catcher: f32,
    fluids: &[String],
) -> Result<Vec<u8>, String> {
    LoadedFluid {
        container_name: "FluidContainer".to_string(),
        can_player_empty: true,
        fluids: Vec::new(),
        colors: Vec::new(),
        capacity,
        whitelist: Some(FluidFilter::whitelist(fluids, &[])),
        blacklist: None,
        input_locked: false,
        hidden_amount: false,
        rain_catcher,
    }
    .save()
}

/// FluidContainer.getFreeCapacity
pub(super) fn free_capacity(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    let c = live_of(s, item)?.ok_or_else(npe)?;
    Ok(c.c.capacity - c.amount)
}

/// FluidContainer.getPrimaryFluid; None without a container or in an empty one
pub(super) fn primary_fluid(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
) -> Result<Option<Object>, Fail> {
    let c = live_of(s, item)?;
    let name = c.as_ref().and_then(Live::primary_name);
    Ok(name.map(|name| fluid_object(s, name)))
}

/// FluidContainer.getPrimaryFluid's type and getColor
pub(super) fn fluid_and_color(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
) -> Result<(Option<String>, [f32; 3]), Fail> {
    let c = live_of(s, item)?.ok_or_else(npe)?;
    Ok((c.primary_name().map(str::to_string), c.color()))
}

/// `getPrimaryFluid().getColor()`: the colour of the fluid itself
pub(super) fn primary_fluid_color(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
) -> Result<[f32; 3], Fail> {
    let c = live_of(s, item)?.ok_or_else(npe)?;
    let name = c.primary_name().ok_or_else(npe)?;
    let i = c.c.fluids.iter().position(|(n, _)| n == name);
    Ok(c.defs[i.ok_or_else(npe)?].color)
}

/// FluidContainer.unseal: the player can empty it (copyFluidsFrom its own copy changes nothing)
pub(super) fn unseal(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<(), Fail> {
    if let Some(mut c) = live_of(s, item)? {
        c.c.can_player_empty = true;
        store(s, &c, item)?;
    }
    Ok(())
}

/// Takes what `f` says of an item's container: the amount, and whether it really goes (removeFluid).
pub(super) fn take_from(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    f: impl FnOnce(&Live) -> Result<Option<(f32, bool)>, Fail>,
) -> Result<Option<f32>, Fail> {
    let Some(mut c) = live_of(s, item)? else {
        return Ok(None);
    };
    let Some((take, remove)) = f(&c)? else {
        return Ok(None);
    };
    if remove {
        c.remove(take);
        store(s, &c, item)?;
    }
    Ok(Some(take))
}

/// The OutputFlags CraftRecipeManager.createOutputFluidInternal reads
pub(super) struct CreateFlags {
    pub force_empty: bool,
    pub is_empty: bool,
    pub always_fill: bool,
    pub respect_capacity: bool,
}

/// CraftRecipeManager.createOutputFluidInternal; the amount created is None when the chance failed.
#[allow(clippy::too_many_arguments)]
pub(super) fn create_into(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    fluid: &str,
    amount: f32,
    flags: &CreateFlags,
    queued: f32,
    test_only: bool,
    chance: impl FnOnce() -> Result<bool, Fail>,
) -> Result<bool, Fail> {
    let Some(mut c) = live_of(s, item)?.filter(|c| !c.is_full()) else {
        return Ok(false);
    };
    let def = fluid_def(s, fluid)?.ok_or_else(npe)?;
    let mut stored = java::math_max_f32(c.amount - queued, 0.0);
    let mut emptied = false;
    if stored > 0.0 && flags.force_empty {
        stored = 0.0;
        if !test_only {
            c.empty();
            emptied = true;
        }
    }
    let free = c.c.capacity - stored;
    let add = if flags.always_fill || free < amount {
        free
    } else {
        amount
    };
    let refused = stored > 0.0 && flags.is_empty
        || add <= 0.0
        || add < amount && flags.respect_capacity
        || !c.can_add(fluid, &def);
    if !refused && !test_only && chance()? {
        c.add(fluid, &def, None, add)?;
        emptied = true;
    }
    if emptied {
        store(s, &c, item)?;
    }
    Ok(!refused)
}

/// Fluid.getAllFluids: the scripts' order
pub(super) fn all_fluids(s: &Rc<JavaStatics>) -> Result<Vec<String>, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let of = shared.scripts.bucket_scripts("fluid");
    Ok(of.into_iter().map(|(name, _)| name.to_string()).collect())
}

/// FluidType.containsNameLowercase
pub(super) fn is_fluid_type_lower(name: &str) -> bool {
    let name = name.to_lowercase();
    name == "none" || name == "modded" || FLUID_TYPES.iter().any(|(_, t)| t.to_lowercase() == name)
}

/// What the container reads of its item's script.
fn with_script<R>(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    f: impl FnOnce(&FluidScript) -> R,
) -> Result<Option<R>, Fail> {
    if item.as_any().is::<LooseFluid>() {
        return Ok(None);
    }
    if let Some(o) = item.as_any().downcast_ref::<MapObjectObject>() {
        if o.floor_item.borrow().is_none() {
            // an entity of the map: its script's component
            let name = o.property(
                s,
                crate::zombie::core::properties::iso_property_type::ENTITY_SCRIPT_NAME,
            )?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let mut all = shared.scripts.entities.iter();
            let e = all.find(|e| Some(&e.name) == name.as_ref());
            return Ok(e.and_then(|e| e.fluid.as_ref()).map(f));
        }
    }
    super::container_items::with_script_and_all(s, item, |_, script, _| {
        script.fluid.as_ref().map(f)
    })
}

/// FluidContainer.isMultiTileMoveable: `mov.getSpriteGrid() != null` for a Moveable (its sprite's grid: NOT PORTED)
fn is_multi_tile_moveable(s: &Rc<JavaStatics>, owner: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    let item = match owner.as_any().downcast_ref::<MapObjectObject>() {
        // on the ground: its item; another object of the world is no Moveable
        Some(o) => super::exposed_player::floor_item(s, o)?,
        None => Some(owner.clone()),
    };
    let Some(item) = item else {
        return Ok(false);
    };
    if read_item(&item, |i| Ok(i.item_type == ItemType::Moveable))? {
        return Err(not_ported(
            "FluidContainer.isMultiTileMoveable of a Moveable",
        ));
    }
    Ok(false)
}

macro_rules! get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let f: fn(&Live) -> _ = $f;
            let v = read(s, cf, 0, |live, _| Ok(f(live)))?;
            $ret(cf, v)
        }
    };
}

/// `$f` of the receiver and a Fluid argument (null is no fluid the container holds)
macro_rules! of_fluid {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 1)?;
            let fluid = fluid_arg(cf, 1)?;
            let f: fn(&Live, Option<&str>) -> _ = $f;
            let v = read(s, cf, 0, |live, _| Ok(f(live, fluid.as_deref())))?;
            $ret(cf, v)
        }
    };
}

/// A question about the category argument to the receiver's fluids
fn category(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, f: fn(&Live, &str) -> bool) -> Ret {
    want_args(n, true, 1)?;
    let c = enum_arg(cf, 1, FLUID_CATEGORY)?.unwrap_or_default();
    let v = read(s, cf, 0, |live, _| Ok(f(live, c)))?;
    ret_bool(cf, v)
}

fn color_object([r, g, b]: [f32; 3]) -> Object {
    ud(Rc::new(ColorObject(RefCell::new(Color {
        r,
        g,
        b,
        a: 1.0,
    }))))
}

fn container_method(name: &str) -> Option<Imp> {
    Some(match name {
        "copy" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, copy(s, cf)?)
        },
        // Component.getOwner: its item or object
        "getOwner" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let item = item_of_container(&u).ok_or_else(npe)?;
            let loose = item.as_any().is::<LooseFluid>();
            ret(
                cf,
                if loose {
                    Object::Nil
                } else {
                    Object::Userdata(item)
                },
            )
        },
        "setCapacity" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let capacity = float_arg(cf, 1)?;
            write(s, cf, |c| {
                let old = c.c.capacity;
                c.c.capacity = java::math_max_f32(capacity, 0.05);
                // getAmount() of the caches, which the new capacity does not renew
                if c.amount > c.c.capacity {
                    for i in (0..c.c.fluids.len()).rev() {
                        let ratio = c.c.fluids[i].1 / old;
                        c.set_amount(i, c.c.capacity * ratio);
                    }
                }
                c.recalculate();
                Ok(())
            })
        },
        "getAmount" => get!(ret_float, |c| c.amount),
        "getCapacity" => get!(ret_float, |c| c.c.capacity),
        "getFreeCapacity" => get!(ret_float, |c| {
            let free = c.c.capacity - c.amount;
            if equal(free, 0.0) {
                0.0
            } else {
                free
            }
        }),
        "getFilledRatio" => get!(ret_float, |c| {
            if c.is_full() {
                1.0
            } else if c.is_empty() || c.c.capacity == 0.0 {
                0.0
            } else {
                c.amount / c.c.capacity
            }
        }),
        "isEmpty" => get!(ret_bool, Live::is_empty),
        "isFull" => get!(ret_bool, Live::is_full),
        "isMixture" => get!(ret_bool, |c| c.c.fluids.len() > 1),
        "isInputLocked" => get!(ret_bool, |c| c.c.input_locked),
        "isHiddenAmount" => get!(ret_bool, |c| c.c.hidden_amount),
        "isPoisonous" => get!(ret_bool, Live::is_poisonous),
        "isTainted" => get!(ret_bool, |c| c.contains("TaintedWater")),
        "getPoisonRatio" => get!(ret_float, Live::poison_ratio),
        "getPrimaryFluidAmount" => get!(ret_float, |c| c.primary().map_or(0.0, |p| p.1)),
        "isWaterSource" => get!(ret_bool, |c| c.primary().is_some_and(|p| {
            matches!(p.0.as_str(), "Water" | "TaintedWater" | "CarbonatedWater")
        })),
        "isWaterOnlySource" => {
            get!(ret_bool, |c| !c.is_empty()
                && c.defs.iter().all(|d| d.is("Water")))
        }
        "contains" => of_fluid!(ret_bool, |c, f| f.is_some_and(|f| c.contains(f))),
        "isPureFluid" => of_fluid!(ret_bool, |c, f| {
            c.c.fluids.len() == 1 && Some(c.c.fluids[0].0.as_str()) == f
        }),
        "isPrimaryFluid" => {
            of_fluid!(ret_bool, |c, f| c.primary().map(|p| p.0.as_str()) == f)
        }
        "getSpecificFluidAmount" => of_fluid!(ret_float, |c, f| {
            let i = f.filter(|_| !c.is_empty()).and_then(|f| c.index(f));
            i.map_or(0.0, |i| c.c.fluids[i].1)
        }),
        "getRatioForFluid" => of_fluid!(ret_float, |c, f| {
            f.and_then(|f| c.index(f)).map_or(0.0, |i| c.percentage[i])
        }),
        "isCategory" => |s, _, cf, n| category(s, cf, n, |c, k| c.defs.iter().any(|d| d.is(k))),
        "isAllCategory" => |s, _, cf, n| category(s, cf, n, |c, k| c.defs.iter().all(|d| d.is(k))),
        "canAddFluid" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let fluid = fluid_arg(cf, 1)?.ok_or_else(npe)?;
            let def = fluid_def(s, &fluid)?.ok_or_else(npe)?;
            let v = read(s, cf, 0, |c, _| Ok(c.can_add(&fluid, &def)))?;
            ret_bool(cf, v)
        },
        "getPrimaryFluid" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| Ok(c.primary().map(|p| p.0.clone())))?;
            ret(cf, v.map_or(Object::Nil, |f| fluid_object(s, &f)))
        },
        "getPoisonEffect" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| {
                Ok(s.field(POISON_EFFECT, c.poison_effect()))
            })?;
            ret(cf, v)
        },
        "isTaintedStatusKnown" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| {
                Ok(c.primary().is_some_and(|p| p.0 == "Bleach")
                    || (tainted_water_text(s)
                        && (c.contains("TaintedWater") || c.contains("Bleach"))
                        && c.poison_effect() != "None"))
            })?;
            ret_bool(cf, v)
        },
        "getContainerName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| Ok(c.c.container_name.clone()))?;
            ret_str(cf, Some(&v))
        },
        "getTranslatedContainerName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| Ok(c.c.container_name.clone()))?;
            let v = script_fluid_text(s, &format!("Fluid_Container_{v}"))?;
            ret_str(cf, Some(&v))
        },
        "getUiName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, item| {
                let omit = super::container_items::with_script_and_all(s, item, |_, script, _| {
                    has_tag(script, "base:omitemptyfromname")
                })?;
                fluid_name(s, &c.c, omit)
            })?;
            ret_str(cf, Some(&v))
        },
        "canPlayerEmpty" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, item| {
                Ok(!is_multi_tile_moveable(s, item)? && c.c.can_player_empty)
            })?;
            ret_bool(cf, v)
        },
        "isMultiTileMoveable" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |_, item| is_multi_tile_moveable(s, item))?;
            ret_bool(cf, v)
        },
        "getRainCatcher" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, item| {
                let of = if item.as_any().is::<MapObjectObject>() {
                    0.0
                } else {
                    with_script(s, item, |f| f.rain_catcher)?.unwrap_or(0.0)
                };
                Ok(if c.c.rain_catcher > 0.0 {
                    c.c.rain_catcher
                } else {
                    of
                })
            })?;
            ret_float(cf, v)
        },
        "isFilledWithCleanWater" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |_, i| {
                with_script(s, i, |f| f.fills_with_clean_water)
            })?;
            ret_bool(cf, v.unwrap_or(false))
        },
        "getTransferRate" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |_, i| with_script(s, i, |f| f.transfer_rate))?;
            ret_float(cf, v.unwrap_or(1.0))
        },
        "getCustomDrinkSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |_, i| {
                with_script(s, i, |f| f.custom_drink_sound.clone())
            })?;
            // the field's own value in the script
            let v = v.map(|v| v.unwrap_or_else(|| "DrinkingFromGeneric".into()));
            ret_str(cf, v.as_deref())
        },
        "getProperties" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| Ok(c.properties()))?;
            ret(cf, ud(Rc::new(PropertiesObject(v))))
        },
        "getColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read(s, cf, 0, |c, _| Ok(c.color()))?;
            ret(cf, color_object(v))
        },
        "adjustAmount" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            write(s, cf, |c| {
                c.adjust_amount(v);
                Ok(())
            })
        },
        "adjustSpecificFluidAmount" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (fluid, v) = (fluid_arg(cf, 1)?, float_arg(cf, 2)?);
            write(s, cf, |c| {
                c.adjust_specific(fluid.as_deref().unwrap_or_default(), v);
                Ok(())
            })
        },
        // FluidContainer.removeFluid([float]) and (float, false)
        "removeFluid" => |s, _, cf, n| {
            let consume = match (n, cf.get(1)) {
                (2, Object::Boolean(b)) => b,
                (3, _) => bool_arg(cf, 2)?,
                (1 | 2, _) => false,
                _ => return Err(not_ported("FluidContainer.removeFluid of a FluidConsume")),
            };
            if consume {
                return Err(not_ported("FluidContainer.removeFluid: FluidConsume"));
            }
            let amount = match cf.get(1) {
                Object::Number(_) if n > 1 => Some(float_arg(cf, 1)?),
                _ => None,
            };
            write(s, cf, |c| {
                c.remove(amount.unwrap_or(c.amount));
                Ok(())
            })
        },
        "Empty" => |s, _, cf, n| {
            if n != 2 {
                want_args(n, true, 0)?;
            }
            write(s, cf, |c| {
                c.empty();
                Ok(())
            })
        },
        // FluidContainer.addFluid(Fluid | FluidType | String, float): nothing for a fluid the game does not know
        "addFluid" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (fluid, amount) = (any_fluid_arg(cf, 1)?, float_arg(cf, 2)?);
            let Some(fluid) = fluid else { return Ok(0) };
            let Some(def) = fluid_def(s, &fluid)? else {
                return Ok(0);
            };
            write(s, cf, |c| c.add(&fluid, &def, None, amount))
        },
        "copyFluidsFrom" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let other = read(s, cf, 1, |c, _| {
                let of = c.c.fluids.iter().cloned().zip(c.c.colors.clone());
                Ok(of.zip(c.defs.clone()).collect::<Vec<_>>())
            })?;
            write(s, cf, |c| {
                c.empty();
                for (((fluid, amount), color), def) in &other {
                    c.add(fluid, def, *color, *amount)?;
                }
                Ok(())
            })
        },
        "setInputLocked" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            write(s, cf, |c| {
                c.c.input_locked = v;
                Ok(())
            })
        },
        "setCanPlayerEmpty" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            write(s, cf, |c| {
                c.c.can_player_empty = v;
                Ok(())
            })
        },
        _ => return None,
    })
}

/// The receiver Fluid and its definition.
fn fluid(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<(String, FluidDef), Fail> {
    let u = this::<FluidObject>(cf)?;
    let f = u.as_any().downcast_ref::<FluidObject>().ok_or_else(npe)?;
    let def = fluid_def(s, &f.name)?.ok_or_else(npe)?;
    Ok((f.name.clone(), def))
}

fn fluid_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getFluidTypeString" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (name, _) = fluid(s, cf)?;
            ret_str(cf, Some(&name))
        },
        // Fluid.getFluidType: Modded for one known by its name alone
        "getFluidType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (name, _) = fluid(s, cf)?;
            let of = type_id(&name).map_or("Modded", |_| name.as_str());
            ret(cf, s.field(FLUID_TYPE, of))
        },
        "getTranslatedName" | "getDisplayName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, def) = fluid(s, cf)?;
            ret_str(cf, Some(&def.display_name))
        },
        "getTranslatedNameLower" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, def) = fluid(s, cf)?;
            ret_str(cf, Some(&def.display_name.to_lowercase()))
        },
        "isPoisonous" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, def) = fluid(s, cf)?;
            ret_bool(cf, def.poisonous)
        },
        "getColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, def) = fluid(s, cf)?;
            ret(cf, color_object(def.color))
        },
        "getProperties" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, def) = fluid(s, cf)?;
            let v = def.properties;
            ret(
                cf,
                v.map_or(Object::Nil, |p| ud(Rc::new(PropertiesObject(p)))),
            )
        },
        "isCategory" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let c = enum_arg(cf, 1, FLUID_CATEGORY)?;
            let (_, def) = fluid(s, cf)?;
            ret_bool(cf, c.is_some_and(|c| def.is(c)))
        },
        "canBlendWith" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let other = fluid_arg(cf, 1)?;
            let (name, def) = fluid(s, cf)?;
            let v = match other {
                Some(o) => can_blend(&name, &def, &o, &fluid_def(s, &o)?.ok_or_else(npe)?),
                // FluidFilter.allows(null) is false
                None => def.blend_whitelist.is_none() && def.blend_blacklist.is_none(),
            };
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

macro_rules! property {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<PropertiesObject>(cf)?;
            let p = u.as_any().downcast_ref::<PropertiesObject>();
            let f: fn(&FluidProperties) -> _ = $f;
            $ret(cf, f(&p.ok_or_else(npe)?.0))
        }
    };
}

fn properties_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getFatigueChange" => property!(ret_float, |p| p.fatigue_change),
        "getHungerChange" => property!(ret_float, |p| p.hunger_change),
        "getStressChange" => property!(ret_float, |p| p.stress_change),
        "getThirstChange" => property!(ret_float, |p| p.thirst_change),
        "getUnhappyChange" => property!(ret_float, |p| p.unhappy_change),
        "getCalories" => property!(ret_float, |p| p.calories),
        "getCarbohydrates" => property!(ret_float, |p| p.carbohydrates),
        "getLipids" => property!(ret_float, |p| p.lipids),
        "getProteins" => property!(ret_float, |p| p.proteins),
        "getAlcohol" => property!(ret_float, |p| p.alcohol),
        "getPoison" => property!(ret_float, |p| p.poison),
        "getFluReduction" => property!(ret_float, |p| p.flu_reduction),
        "getPainReduction" => property!(ret_float, |p| p.pain_reduction),
        "getEnduranceChange" => property!(ret_float, |p| p.endurance_change),
        "getFoodSicknessChange" => property!(ret_int, |p| p.food_sickness_change),
        "hasProperties" => property!(ret_bool, FluidProperties::has_properties),
        _ => return None,
    })
}

fn poison_effect_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getLevel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = enum_arg(cf, 0, POISON_EFFECT)?.ok_or_else(npe)?;
            ret_int(cf, poison_level(v))
        },
        "getPlayerEffect" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = enum_arg(cf, 0, POISON_EFFECT)?.ok_or_else(npe)?;
            ret_int(cf, poison_level(v) * 7)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        CONTAINER => container_method(name),
        FLUID => fluid_method(name),
        PROPERTIES => properties_method(name),
        POISON_EFFECT => poison_effect_method(name),
        _ => None,
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (FLUID, "Get") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = match any_fluid_arg(cf, 0)? {
                Some(name) => get_fluid(s, &name)?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        (CONTAINER, "CanTransfer") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let v = can_transfer(s, &cf.get(0), &cf.get(1))?;
            ret_bool(cf, v)
        },
        // (source, target[, amount[, keepSource]])
        (CONTAINER, "Transfer") => |s, _, cf, n| {
            let amount = if n > 2 { Some(float_arg(cf, 2)?) } else { None };
            let keep = if n == 4 {
                bool_arg(cf, 3)?
            } else {
                if n != 3 {
                    want_args(n, false, 2)?;
                }
                false
            };
            transfer(s, &cf.get(0), &cf.get(1), amount, keep)?;
            Ok(0)
        },
        // (source, target[, testFirst])
        (CONTAINER, "GetTransferReason") => |s, _, cf, n| {
            let test_first = if n == 3 {
                bool_arg(cf, 2)?
            } else {
                want_args(n, false, 2)?;
                false
            };
            let key = transfer_reason(s, cf, test_first)?;
            let text = super::exposed_inventory_item::script_fluid_text(s, key)?;
            ret_str(cf, Some(&text))
        },
        // ComponentType.ReleaseComponent: back to the pool, emptied. Scripts give it only the containers `copy` and
        // moveFluidToTemporaryContainer made.
        (CONTAINER, "DisposeContainer") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            if cf.get(0).is_nil() {
                return Err(npe());
            }
            Ok(0)
        },
        // FluidType.fluidNames: every constant's name in lower case, sorted
        (FLUID_TYPE, "getAllFluidName") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            let names = FLUID_TYPES.iter().map(|t| t.1).chain(["Modded", "None"]);
            let mut names: Vec<String> = names.map(str::to_lowercase).collect();
            names.sort();
            let list = super::exposed_methods::ArrayListObject::default();
            *list.0.borrow_mut() = names.iter().map(|n| Object::str(n)).collect();
            ret(cf, ud(Rc::new(list)))
        },
        // FluidType.fluidNameMap: the names of the types, by their lower case
        (FLUID_TYPE, "FromNameLower") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?.ok_or_else(npe)?;
            let of = |t: &&(i8, &'static str)| t.1.eq_ignore_ascii_case(&name);
            let others = [(127, "Modded"), (-1, "None")];
            let v = FLUID_TYPES.iter().chain(&others).find(of);
            ret(cf, v.map_or(Object::Nil, |t| s.field(FLUID_TYPE, t.1)))
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes FluidContainer.save writes are the ones load read: two fluids, one of its own colour, both filters.
    #[test]
    fn saves_what_it_loads() {
        let filter = |is_whitelist| FluidFilter {
            is_whitelist,
            enums: vec!["Water".into(), "Bleach".into()],
            strings: vec!["Cola".into()],
            categories: vec!["Beverage".into(), "Water".into()],
        };
        let c = LoadedFluid {
            container_name: "Bottle".into(),
            can_player_empty: true,
            fluids: vec![("Whiskey".into(), 0.25), ("Cola".into(), 0.5)],
            colors: vec![None, Some([1.0, 0.0, 1.0])],
            capacity: 0.75,
            whitelist: Some(filter(true)),
            blacklist: Some(filter(false)),
            input_locked: true,
            hidden_amount: false,
            rain_catcher: 0.5,
        };
        let bytes = c.save().unwrap();
        assert_eq!(LoadedFluid::load(&mut ByteBuffer::wrap(&bytes)), Ok(c));
    }
}
