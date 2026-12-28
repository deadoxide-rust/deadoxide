//! zombie.inventory.InventoryItem.DoTooltip for the items of the session: DoTooltipEmbedded, the rows each item class
//! adds (Clothing, Food, HandWeapon, Literature, WeaponPart, AlarmClock, InventoryContainer) and those of the item's
//! components (FluidContainer, Durability; every attribute the game registers for items is hidden).
//!
//! The rows of `Core.debug`, of an admin and of `UnstableScriptNameSpam` are left out (the port has none of the three
//! on). What a row writes into the item's modData (the fishing defaults, `learnedRecipe`, `usedDelta` 0) is read as
//! written and not kept: the same rows come out of the next call.
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::container_items::outermost_container;
use super::exposed_inventory_item::{
    fluid_of, item_name, item_tex, question_texture, script_fluid_text, try_get_texture,
    LoadedFluid,
};
use super::exposed_methods::{npe, translator_get_text};
use super::exposed_player::{
    actual_weight, contents_weight, has_trait, mod_data, unequipped_weight, IsoPlayerObject,
};
use super::exposer::{Fail, JavaStatics};
use super::fluid_container::{poison_level, FluidFilter, FluidProperties};
use super::instance_item::{instance_item, InstancedItemObject};
use super::item_place::{character_of, container_of, item_of, not_ported, read_item};
use super::object_tooltip::{highlights, measure, tooltip, LayoutObject, Rgba, Tooltip};
use crate::java;
use crate::java_formatter::FormatArg;
use crate::java_nio::{BitHeaderRead, ByteBuffer, HeaderSize};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTableImpl, LuaValue};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::math::pz_math::ceil as pz_ceil;
use crate::zombie::core::textures::color_info::ColorInfo;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::game_window::Shared;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::firearm::ammo_item_key;
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_bool, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::runtime::clothing::{covered_parts, parse_blood_location};
use crate::zombie::inventory::types::alarm_clock::AlarmClockSave;
use crate::zombie::inventory::types::clothing::ClothingSave;
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::inventory::types::hand_weapon::HandWeaponSave;
use crate::zombie::inventory::types::literature::LiteratureSave;
use crate::zombie::scripting::entity::components::crafting::craft_recipe::{CraftRecipe, IoScript};
use crate::zombie::scripting::entity::components::crafting::output_script::MapperRef;
use crate::zombie::scripting::item::Item as ScriptItem;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::scripting::script_manager::ScriptManager;

type Value = Rc<dyn Userdata>;
const LABEL: Rgba = [1.0, 1.0, 0.8, 1.0];
const WHITE: Rgba = [1.0; 4];
const TOO_DARK: bool = false;

/// The researchable recipes (indexes of `craft_recipes`) of each item's full type.
type ResearchLists = HashMap<String, Vec<usize>>;

#[derive(Default)]
pub struct ResearchIndex {
    /// `researchableRecipes` as the scripts leave them
    own: ResearchLists,
    /// With the lists of the item's ClothingItemExtra and ItemAfterCleaning, which getResearchableRecipes adds
    all: ResearchLists,
    /// The items whose getResearchableRecipes ran (`isResearchableRecipesCheckedExtra`)
    checked: std::cell::RefCell<std::collections::HashSet<String>>,
}

/// The highlight colours, and what the gradients between them give.
struct Colors {
    good: Rc<ColorInfo>,
    bad: Rc<ColorInfo>,
}

fn rgb(c: &ColorInfo) -> Rgba {
    [c.r.get(), c.g.get(), c.b.get(), 1.0]
}

impl Colors {
    fn good(&self) -> Rgba {
        rgb(&self.good)
    }
    fn bad(&self) -> Rgba {
        rgb(&self.bad)
    }
    /// `bad.interp(good, f, g2Bgrad)`
    fn better(&self, f: f32) -> Rgba {
        let dest = ColorInfo::default();
        self.bad.interp(&self.good, f, &dest);
        rgb(&dest)
    }
    /// `good.interp(bad, f, b2Ggrad)`
    fn worse(&self, f: f32) -> Rgba {
        let dest = ColorInfo::default();
        self.good.interp(&self.bad, f, &dest);
        rgb(&dest)
    }
}

/// zombie.entity.components.attributes.AttributeContainer.load of an item's saved component (id 1): the numbers of the
/// attributes 0 to 7 (Sharpness, HeadCondition, HeadConditionMax, Quality, TimesHeadRepaired and the origin). Another
/// attribute (none of the game's scripts has one) ends the reading.
#[derive(Default)]
pub(super) struct Attributes {
    pub sharpness: Option<f32>,
    pub head_condition: Option<i32>,
    pub head_condition_max: Option<i32>,
    pub times_head_repaired: Option<i32>,
    /// OriginX, OriginY, OriginZ
    pub origin: [i32; 3],
}

fn component(item: &InventoryItem, id: i16) -> Option<ByteBuffer<'_>> {
    let (_, bytes) = (item.components.as_ref()?.iter()).find(|(i, _)| *i == id)?;
    Some(ByteBuffer::wrap(bytes))
}

impl Attributes {
    pub fn of(item: &InventoryItem) -> Attributes {
        let mut a = Attributes::default();
        if let Some(mut b) = component(item, 1) {
            // unreadable bytes: what was read before them
            let _ = a.load(&mut b);
        }
        a
    }

    fn load(&mut self, b: &mut ByteBuffer) -> Result<(), String> {
        let mode = b.get()?;
        let mut ids = Vec::new();
        match mode {
            0 => {}
            1 => {
                // one storage: every id the game's items use is below 64
                let storages = b.get()?;
                if storages == 1 {
                    let header = b.get_long()?;
                    ids.extend((0..64i16).filter(|i| header >> i & 1 == 1));
                } else if storages != 0 {
                    return Err("attribute ids above 63".to_string());
                }
                for id in ids {
                    self.read(b, id)?;
                }
            }
            _ => {
                let count = b.get_short()?;
                for _ in 0..count {
                    let id = if mode == 8 {
                        i16::from(b.get()?)
                    } else {
                        b.get_short()?
                    };
                    self.read(b, id)?;
                }
            }
        }
        Ok(())
    }

    fn read(&mut self, b: &mut ByteBuffer, id: i16) -> Result<(), String> {
        match id {
            0 => self.sharpness = Some(b.get_float()?),
            1 => self.head_condition = Some(b.get_int()?),
            2 => self.head_condition_max = Some(b.get_int()?),
            4 => self.times_head_repaired = Some(b.get_int()?),
            3 => {
                b.get_int()?;
            }
            5..=7 => self.origin[id as usize - 5] = b.get_int()?,
            _ => return Err(format!("attribute {id}")),
        }
        Ok(())
    }

    /// InventoryItem.getHeadConditionMax
    pub fn head_condition_max(&self, item: &InventoryItem) -> i32 {
        match self.head_condition {
            None => 0,
            Some(_) => self.head_condition_max.unwrap_or(item.condition_max),
        }
    }

    /// InventoryItem.getSharpness: capped at getMaxSharpness
    pub fn sharpness(&self, item: &InventoryItem) -> f32 {
        let Some(v) = self.sharpness else {
            return 0.0;
        };
        let max = match self.head_condition {
            Some(head) => head as f32 / self.head_condition_max(item) as f32,
            None => item.condition as f32 / item.condition_max as f32,
        };
        let max = crate::zombie::core::math::pz_math::clamp(max, 0.0, 1.0);
        if v > max {
            max
        } else {
            v
        }
    }
}

/// zombie.entity.components.fluids.Fluid: what the tooltip and the icon ask of one.
#[derive(Clone)]
pub struct FluidDef {
    pub color: [f32; 3],
    pub(super) display_name: String,
    /// `poisonInfo != null`: its `maxEffect` is not None
    pub(super) poisonous: bool,
    /// The `maxEffect` of `poisonInfo` (PoisonInfo.getPoisonEffect returns it), "None" without one
    pub(super) poison_effect: String,
    categories: Vec<String>,
    /// `properties`: None when the script sets none
    pub(super) properties: Option<FluidProperties>,
    pub(super) blend_whitelist: Option<FluidFilter>,
    pub(super) blend_blacklist: Option<FluidFilter>,
}

impl FluidDef {
    pub(super) fn is(&self, category: &str) -> bool {
        self.categories.iter().any(|c| c == category)
    }
}

/// zombie.scripting.objects.FluidDefinitionScript.Load of the fluid's body, then Fluid's colour: the colour
/// `ColorReference` names (Colors.GetColorByName), else the script's own. None for an unknown fluid.
pub(super) fn fluid_def(s: &Rc<JavaStatics>, name: &str) -> Result<Option<FluidDef>, Fail> {
    if let Some(d) = s.state.tooltip.borrow().fluids.get(name) {
        return Ok(d.clone());
    }
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let key = ("fluid".to_string(), name.to_string());
    let bodies = (shared.scripts.module_list.iter()).find_map(|m| m.bodies.get(&key));
    let def = match bodies.and_then(|b| b.last()) {
        None => None,
        Some(body) => {
            let parsed = crate::zombie::scripting::script_parser::parse(body);
            let block = parsed.children.first().ok_or_else(npe)?;
            let mut d = FluidDef {
                color: [0.0, 0.0, 1.0],
                display_name: String::new(),
                poisonous: false,
                poison_effect: "None".into(),
                categories: Vec::new(),
                properties: None,
                blend_whitelist: None,
                blend_blacklist: None,
            };
            let number = |v: &str| java::parse_float(v).ok_or_else(npe);
            let mut reference = None;
            for v in &block.values {
                let (k, val) = (java::trim(v.get_key()), java::trim(v.get_value()));
                match k.to_lowercase().as_str() {
                    "displayname" => {
                        d.display_name = client.translator.borrow().get_fluid_text(val);
                    }
                    "colorreference" => reference = Some(val.to_string()),
                    "r" => d.color[0] = number(val)?,
                    "g" => d.color[1] = number(val)?,
                    "b" => d.color[2] = number(val)?,
                    "color" => {
                        let opt = java::split_char(val, ':');
                        if let [r, g, b] = opt.as_slice() {
                            d.color = [number(r)?, number(g)?, number(b)?];
                        }
                    }
                    _ => {}
                }
            }
            let listed = (block.children.iter())
                .filter(|c| c.r#type.eq_ignore_ascii_case("categories"))
                .flat_map(|c| &c.values)
                .map(|v| java::trim(&v.string).to_string());
            d.categories = listed.filter(|c| !c.is_empty()).collect();
            let mut properties = FluidProperties::default();
            for child in &block.children {
                let kind = child.r#type.to_lowercase();
                match kind.as_str() {
                    "blendwhitelist" => {
                        d.blend_whitelist = Some(FluidFilter::of_block(child, true));
                    }
                    "blendblacklist" => {
                        d.blend_blacklist = Some(FluidFilter::of_block(child, false));
                    }
                    "properties" | "poison" => {
                        for v in &child.values {
                            let (k, val) = (java::trim(v.get_key()), java::trim(v.get_value()));
                            if k.is_empty() || val.is_empty() {
                                continue;
                            }
                            if kind == "properties" {
                                properties.set(k, number(val)?);
                            } else if k.eq_ignore_ascii_case("maxEffect") {
                                d.poison_effect = val.to_string();
                            }
                        }
                    }
                    _ => {}
                }
            }
            d.poisonous = d.poison_effect != "None";
            if properties.has_properties() {
                properties.poison = poison_level(&d.poison_effect) as f32 * 7.0;
                d.properties = Some(properties);
            }
            if let Some(c) =
                reference.and_then(|r| super::exposed_colors::state(s).colors.get_color_by_name(&r))
            {
                d.color = [c.r, c.g, c.b];
            }
            Some(d)
        }
    };
    let mut st = s.state.tooltip.borrow_mut();
    st.fluids.insert(name.to_string(), def.clone());
    Ok(def)
}

/// zombie.entity.components.fluids.FluidContainer.recalculateCaches: the amount (summed from the last fluid, taken as
/// the capacity within 0.001 of it) and the mixed colour. A fluid no script defines was left out by the load.
pub(super) struct FluidState {
    capacity: f32,
    amount: f32,
    color: [f32; 3],
    /// (type, amount, the instance's colour, its Fluid)
    fluids: Vec<(String, f32, [f32; 3], FluidDef)>,
}

pub(super) fn fluid_state(s: &Rc<JavaStatics>, f: &LoadedFluid) -> Result<FluidState, Fail> {
    let mut fluids = Vec::new();
    for ((name, amount), color) in f.fluids.iter().zip(&f.colors) {
        if let Some(def) = fluid_def(s, name)? {
            fluids.push((name.clone(), *amount, color.unwrap_or(def.color), def));
        }
    }
    let mut amount = fluids.iter().rev().fold(0.0f32, |sum, f| sum + f.1);
    // `colorDef`: Color.white
    let mut color = [1.0f32; 3];
    if amount > 0.0 {
        color = [0.0; 3];
        for (_, a, c, _) in &fluids {
            let percentage = a / amount;
            for k in 0..3 {
                color[k] += c[k] * percentage;
            }
        }
    }
    if f.capacity - amount < 0.001f32 {
        amount = f.capacity;
    }
    Ok(FluidState {
        capacity: f.capacity,
        amount,
        color,
        fluids,
    })
}

/// The fluid container an item's icon and tooltip show: its own, else its world item's (a world item keeps it as an
/// object component: NOT PORTED).
pub(super) fn icon_fluid(
    s: &Rc<JavaStatics>,
    item: &InventoryItem,
) -> Result<Option<(f32, [f32; 3])>, Fail> {
    let Some(f) = fluid_of(item) else {
        return Ok(None);
    };
    let f = fluid_state(s, &f)?;
    Ok(Some((f.amount / f.capacity, f.color)))
}

/// java.text.DecimalFormat("#.##"/"#.#"/"#").format: at most `digits` decimals, half to even on the double's exact
/// value, no trailing zeros.
fn decimal(v: f32, digits: usize) -> String {
    let text = format!("{:.*}", digits, f64::from(v));
    match text.split_once('.') {
        Some(_) => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        None => text,
    }
}

/// `SandboxOptions.instance.enableTaintedWaterText.getValue()`
pub(super) fn tainted_water_text(s: &JavaStatics) -> bool {
    use crate::zombie::sandbox_options::Value as Option_;
    let options = s.state.sandbox_options.borrow().clone();
    options.is_none_or(|o| {
        !matches!(
            o.0.borrow().get("EnableTaintedWaterText"),
            Some(Option_::Boolean(false))
        )
    })
}

/// zombie.scripting.objects.Item.getDiscomfortModifier: the script's times the sandbox's factor
pub(super) fn discomfort_modifier(s: &JavaStatics, script: &ScriptItem) -> f32 {
    use crate::zombie::sandbox_options::Value as Option_;
    let options = s.state.sandbox_options.borrow().clone();
    let factor = options.map_or(1.0, |o| match o.0.borrow().get("DiscomfortFactor") {
        Some(Option_::Double(v)) => *v,
        _ => 1.0,
    });
    if factor <= 0.0 {
        return 0.0;
    }
    (f64::from(script_float(script, "discomfortModifier")) * factor) as f32
}

struct Tip<'a> {
    s: &'a Rc<JavaStatics>,
    ui: &'a Tooltip<'a>,
    shared: &'a Shared,
    u: &'a Value,
    item: &'a InventoryItem,
    script: &'a ScriptItem,
    player: Option<Rc<IsoPlayerObject>>,
    c: Colors,
    layout: Rc<LayoutObject>,
    attributes: Attributes,
}

impl Tip<'_> {
    fn text(&self, key: &str) -> Result<String, Fail> {
        translator_get_text(self.s, key, &[])
    }
    fn tag(&self, tag: &str) -> bool {
        has_tag(self.script, tag)
    }
    fn scripts(&self) -> &ScriptManager {
        &self.shared.scripts
    }

    fn label(&self, text: String, c: Rgba) {
        self.layout.add_item().set_label(text, c);
    }
    /// A row of the label alone, translated.
    fn note(&self, key: &str, c: Rgba) -> Result<(), Fail> {
        self.label(self.text(key)?, c);
        Ok(())
    }
    /// A row: `getText(key) + end`, then the progress bar.
    fn bar(&self, key: &str, end: &str, f: f32, c: Rgba) -> Result<(), Fail> {
        let row = self.layout.add_item();
        row.set_label(self.text(key)? + end, LABEL);
        row.set_progress(f, c);
        Ok(())
    }
    /// A row whose value is `v > 0 ? good : bad` by `-v`.
    fn signed_bar(&self, key: &str, end: &str, v: f32) -> Result<(), Fail> {
        if v > 0.0 {
            self.bar(key, end, v, self.c.good())
        } else {
            self.bar(key, end, -v, self.c.bad())
        }
    }
    fn value(&self, key: &str, end: &str, value: String) -> Result<(), Fail> {
        let row = self.layout.add_item();
        row.set_label(self.text(key)? + end, LABEL);
        row.set_value(value, WHITE);
        Ok(())
    }
    fn float(&self, key: &str, v: f32) -> Result<(), Fail> {
        let row = self.layout.add_item();
        row.set_label(self.text(key)? + ":", LABEL);
        row.set_float(v);
        Ok(())
    }
    fn int(&self, key: &str, v: i32) -> Result<(), Fail> {
        let row = self.layout.add_item();
        row.set_label(self.text(key)? + ":", LABEL);
        row.set_int(v);
        Ok(())
    }

    /// `getModData().rawget(key)`: the saved table (the Lua gets a copy of it, see getModData).
    fn mod_data(&self, key: &str) -> Option<&LuaValue> {
        mod_data_of(self.item, key)
    }
    fn mod_text(&self, key: &str) -> Option<&str> {
        mod_text_of(self.item, key)
    }

    /// `ScriptManager.instance.getItem(type).getDisplayName()`
    fn display_name(&self, full_type: &str) -> Option<String> {
        self.scripts().item(full_type).map(script_display_name)
    }
    fn find_item(&self, name: &str) -> Option<&ScriptItem> {
        let index = &self.shared.item_index;
        let full = self.scripts().find_item(index, name)?;
        self.scripts().item(&full)
    }

    fn perk(&self, name: &str) -> i32 {
        self.player.as_ref().map_or(0, |p| perk_level(p, name))
    }

    /// InventoryItem.getCurrentUsesFloat of a drainable or a weapon part
    fn uses(&self) -> f32 {
        self.item.uses as f32 * script_float(self.script, "useDelta")
    }

    /// zombie.inventory.InventoryItem.DoTooltipEmbedded between the item's own rows: up to `this.DoTooltip(layout)`.
    fn first_rows(&self) -> Result<(), Fail> {
        if let Some(p) = &self.player {
            let research = researchable(self.s, self.shared, self.script, p).len();
            if research > 0 {
                self.note(
                    if research == 1 {
                        "Tooltip_item_CanResearch"
                    } else {
                        "Tooltip_item_CanResearchPlural"
                    },
                    self.c.good(),
                )?;
            }
            // NOT PORTED: Item.isFavouriteRecipeInput (`usedInRecipes`, which the recipes' inputs fill)
            if is_no_recipes(self.item, p) {
                self.note("Tooltip_NoRecipes_More", self.c.bad())?;
            }
            if is_unwanted(self.item, p)? {
                self.note("Tooltip_Unwanted_More", self.c.bad())?;
            }
        }
        self.weight_row()?;
        let stack = self.ui.weight_of_stack();
        if stack > 0.0 {
            let stack = if stack < 0.01 { 0.01 } else { stack };
            self.float("Tooltip_item_StackWeight", stack)?;
        }
        let weapon = matches!(self.item.kind, ItemKind::Weapon(_));
        let max_ammo = script_int(self.script, "maxAmmo");
        if max_ammo > 0 && !weapon {
            let v = format!("{} / {max_ammo}", self.item.current_ammo_count);
            self.value("Tooltip_weapon_AmmoCount", ":", v)?;
        }
        Ok(())
    }

    fn after_ammo_rows(&self) -> Result<(), Fail> {
        // InventoryItem.setGunType, getGunTypeString
        if let Some(v) = script_complex(self.script, "guntype") {
            let names = self.display_names(v);
            self.value("ContextMenu_GunType", ":", names)?;
        }
        if self.item.item_type == ItemType::Drainable && !self.tag("base:hideremaining") {
            self.bar(
                "IGUI_invpanel_Remaining",
                ": ",
                self.uses(),
                self.c.better(self.uses()),
            )?;
        }
        // Food.isTainted is not saved: false after a load. NOT PORTED: setTainted
        self.forage_rows()?;
        let fatigue = match &self.item.kind {
            ItemKind::Food(f) => f.fatigue_change,
            _ => script_float(self.script, "fatigueChange") / 100.0f32,
        };
        if fatigue != 0.0 {
            if fatigue < 0.0 {
                self.bar("Tooltip_item_Fatigue", ": ", -fatigue, self.c.good())?;
            } else {
                self.bar("Tooltip_item_Fatigue", ": ", fatigue, self.c.bad())?;
            }
        }
        Ok(())
    }

    /// The display names of a `;` list of items: `list.toString()` without its brackets.
    fn display_names(&self, list: &str) -> String {
        let names = java::split_char(list, ';').into_iter().filter_map(|t| {
            let t = java::trim(t);
            if t.contains('.') {
                self.display_name(t)
            } else {
                self.display_name(&format!("{}.{t}", self.script.module))
            }
        });
        names.collect::<Vec<_>>().join(", ").replace(['[', ']'], "")
    }

    /// The `getForageFocusCategories()` rows.
    fn forage_rows(&self) -> Result<(), Fail> {
        let Some(at) = self.shared.item_by_full_type.get(&self.item.full_type) else {
            return Ok(());
        };
        let categories: Vec<String> = match self.s.state.forage_items.borrow().get(at) {
            Some((_, c)) => c.iter().cloned().collect(),
            None => return Ok(()),
        };
        for c in categories {
            let v = self.text(&format!("IGUI_SearchMode_Categories_{c}"))?;
            self.value("UI_search_mode_item_focus", ":", v)?;
        }
        Ok(())
    }

    fn is_key_ring(&self) -> bool {
        self.item.item_type == ItemType::KeyRing
            || self.tag("base:keyring") && matches!(self.item.kind, ItemKind::Container(_))
    }

    fn in_player_inventory(&self) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
        match outermost_container(self.u)? {
            Some(c) => character_of(&c),
            None => Ok(None),
        }
    }

    /// InventoryItem.isFakeEquipped()
    fn is_fake_equipped(&self) -> Result<bool, Fail> {
        if self.in_player_inventory()?.is_none() || !self.is_key_ring() {
            return Ok(false);
        }
        let (Some(outer), Some(own)) = (
            outermost_container(self.u)?,
            container_of(item_of(self.u)?)?,
        ) else {
            return Ok(false);
        };
        Ok(crate::zombie::ui::ui_element::same(&outer, &own))
    }

    /// The weight row.
    fn weight_row(&self) -> Result<(), Fail> {
        let e = |m: String| not_ported(&m);
        let scripts = self.scripts();
        let actual = actual_weight(scripts, self.item).map_err(e)?;
        let contents = contents_weight(scripts, self.item).map_err(e)?;
        let unequipped = unequipped_weight(scripts, self.item).map_err(e)?;
        let mult = (self.s.state.zomboid_globals.borrow())
            .field("equippedOrWornEncumbranceMultiplier") as f32;
        let equipped = if let ItemKind::Container(_) = self.item.kind {
            // InventoryContainer.getEquippedWeight
            let reduction = script_int(self.script, "weightReduction");
            let kept = if reduction > 0 {
                1.0f32 - reduction as f32 / 100.0f32
            } else {
                1.0
            };
            actual * mult + contents * kept
        } else {
            (actual + contents) * mult
        };
        let hotbar = if self.tag("base:lightwhenattached") {
            (actual + contents) * mult
        } else {
            (actual + contents) * 0.7f32
        };
        let two = |a: f32, b: f32, key: &str| -> Result<(), Fail> {
            let v = format!(
                "{}    ({} {})",
                clean_string(a),
                clean_string(b),
                self.text(key)?
            );
            self.value("Tooltip_item_Weight", ":", v)
        };
        let attached = self.item.attached_slot > -1;
        let shows_equipped = matches!(self.item.kind, ItemKind::Weapon(_) | ItemKind::Clothing(..))
            || self.item.item_type == ItemType::Drainable
            || self.item.full_type.contains("Walkie")
            || self.is_key_ring();
        if !shows_equipped {
            if attached {
                return two(hotbar, unequipped, "Tooltip_item_Unattached");
            }
            let small = unequipped > 0.0 && unequipped < 0.01;
            return self.float("Tooltip_item_Weight", if small { 0.01 } else { unequipped });
        }
        if super::item_state::equipped_by(self.u)?.is_some() || self.is_fake_equipped()? {
            two(equipped, unequipped, "Tooltip_item_Unequipped")
        } else if attached {
            two(hotbar, unequipped, "Tooltip_item_Unattached")
        } else {
            two(unequipped, equipped, "Tooltip_item_Equipped")
        }
    }

    /// The rows of the item's class: its DoTooltip(ObjectTooltip, Layout).
    fn class_rows(&self, t: &mut KahluaThread) -> Result<(), Fail> {
        match &self.item.kind {
            ItemKind::AlarmClock(a) | ItemKind::Clothing(_, Some(a)) => self.alarm_rows(a),
            ItemKind::Clothing(c, None) => self.clothing_rows(c),
            ItemKind::Food(f) => self.food_rows(f),
            ItemKind::Weapon(w) => self.weapon_rows(t, w),
            ItemKind::Literature(l) => self.literature_rows(l),
            ItemKind::Container(_) => self.container_rows(),
            _ if self.item.item_type == ItemType::WeaponPart => self.weapon_part_rows(),
            _ => Ok(()),
        }
    }

    /// zombie.inventory.types.AlarmClock.DoTooltip, and AlarmClockClothing's
    fn alarm_rows(&self, a: &AlarmClockSave) -> Result<(), Fail> {
        let mut now = (0, 0);
        super::exposed_game_time::with_game_time(self.s, |g| {
            now = (g.get_hour(), g.get_minutes());
        });
        let time = |h: i32, m: i32| match m {
            0 => format!("{h}:00"),
            _ => format!("{h}:{m}"),
        };
        let row = self.layout.add_item();
        row.set_label(self.text("IGUI_CurrentTime")?, LABEL);
        row.set_value(time(now.0, now.1 / 10 * 10), LABEL);
        if a.alarm_set {
            let row = self.layout.add_item();
            row.set_label(self.text("IGUI_AlarmIsSetFor")?, LABEL);
            row.set_value(time(a.alarm_hour, a.alarm_minutes), LABEL);
        }
        Ok(())
    }

    fn condition(&self) -> f32 {
        self.item.condition as f32 / self.item.condition_max as f32
    }

    /// BloodClothingType.calcTotalBloodLevel and calcTotalDirtLevel (InventoryItem.synchWithVisual, at the end of
    /// Clothing.load): the visual's mean over the covered parts in percent; an item without a visual or a blood
    /// location keeps the saved value.
    fn blood_and_dirt(&self, c: &ClothingSave) -> Result<(f32, f32), Fail> {
        let saved = (c.blood_level.unwrap_or(0.0), c.dirtyness.unwrap_or(0.0));
        let (Some(v), Some(l)) = (
            &self.item.visual,
            script_complex(self.script, "bloodlocation"),
        ) else {
            return Ok(saved);
        };
        let parts = covered_parts(&parse_blood_location(l)).map_err(|e| not_ported(&e))?;
        if parts.is_empty() {
            return Ok((0.0, 0.0));
        }
        let mean = |of: &Option<[i8; _]>| {
            let of = |p: &usize| of.as_ref().map_or(0.0, |b| b[*p] as u8 as f32 / 255.0f32);
            let total = parts.iter().fold(0.0f32, |sum, p| sum + of(p) * 100.0f32);
            total / parts.len() as f32
        };
        Ok((mean(&v.blood), mean(&v.dirt)))
    }

    /// zombie.inventory.types.Clothing.DoTooltip(ObjectTooltip, Layout)
    fn clothing_rows(&self, c: &ClothingSave) -> Result<(), Fail> {
        let field = |name| script_float(self.script, name);
        if !script_bool(self.script, "cosmetic") {
            let f = self.condition();
            self.bar("Tooltip_weapon_Condition", ":", f, self.c.better(f))?;
            let f = field("insulation");
            self.bar("Tooltip_item_Insulation", ": ", f, self.c.better(f))?;
            for (key, name) in [
                ("Tooltip_item_Windresist", "windresist"),
                ("Tooltip_item_Waterresist", "waterresist"),
            ] {
                let f = field(name);
                if f > 0.0 {
                    self.bar(key, ": ", f, self.c.better(f))?;
                }
            }
        }
        let (blood, dirt) = self.blood_and_dirt(c)?;
        if blood != 0.0 {
            let f = blood / 100.0f32;
            self.bar("Tooltip_clothing_bloody", ":", f, self.c.worse(f))?;
        }
        if dirt >= 1.0 {
            let f = dirt / 100.0f32;
            self.bar("Tooltip_clothing_dirty", ":", f, self.c.worse(f))?;
        }
        if c.wetness != 0.0 {
            let f = c.wetness / 100.0f32;
            self.bar("Tooltip_clothing_wet", ":", f, self.c.worse(f))?;
        }
        let visual = self.item.visual.as_ref().ok_or_else(npe)?;
        let holes = (visual.holes.iter().flatten()).filter(|h| **h != 0).count();
        if holes > 0 {
            self.int("Tooltip_clothing_holes", holes as i32)?;
        }
        self.defence_rows()?;

        if self.tag("base:gasmask")
            || self.tag("base:respirator")
            || self.tag("base:improvisedgasmask")
        {
            self.filter_row("filterType", "Tooltip_NoFilter")?;
        } else if self.tag("base:gasmasknofilter") || self.tag("base:respiratornofilter") {
            self.note("Tooltip_NoFilter", LABEL)?;
        }
        if self.tag("base:scba") {
            self.filter_row("tankType", "Tooltip_NoTank")?;
        } else if self.tag("base:scbanotank") {
            self.note("Tooltip_NoTank", LABEL)?;
        }
        let (run, combat) = (field("runSpeedModifier"), field("combatSpeedModifier"));
        let faster = |v: f32| (v - 1.0, self.c.good());
        let slower = |v: f32| (1.0 - v, self.c.bad());
        if run != 1.0 {
            let (f, c) = if run > 1.0 { faster(run) } else { slower(run) };
            self.bar("Tooltip_RunSpeedModifier", ":", f, c)?;
        }
        if combat != 1.0 {
            // the original asks the run speed here too
            let (f, c) = if run > 1.0 {
                faster(combat)
            } else {
                slower(combat)
            };
            self.bar("Tooltip_CombatSpeedModifier", ":", f, c)?;
        }
        Ok(())
    }

    /// Clothing.hasFilter/hasTank, getFilterType/getTankType and getUsedDelta. `!= "none"` compares references: a
    /// string of the save is never that one.
    fn filter_row(&self, key: &str, none: &str) -> Result<(), Fail> {
        let Some(kind) = self.mod_text(key) else {
            return self.note(none, LABEL);
        };
        let name = self.display_name(kind).ok_or_else(npe)?;
        let used = match self.mod_data("usedDelta") {
            Some(LuaValue::Number(v)) => *v as f32,
            _ => 0.0,
        };
        self.bar(&name, ":", used, self.c.better(used))
    }

    /// The bite, scratch and bullet defences, against those of the worn clothes the item would replace.
    fn defence_rows(&self) -> Result<(), Fail> {
        const KINDS: [(&str, &str); 3] = [
            ("Tooltip_BiteDefense", "bitedefense"),
            ("Tooltip_ScratchDefense", "scratchdefense"),
            ("Tooltip_BulletDefense", "bulletdefense"),
        ];
        let own = KINDS.map(|(_, k)| defence(self.item, self.script, k));
        let chr = self.ui.character();
        let equipped = super::item_state::equipped_by(self.u)?.is_some();
        let Some(chr) = chr.filter(|_| !equipped) else {
            for ((key, _), v) in KINDS.iter().zip(own) {
                if v != 0.0 {
                    self.int(key, v as i32)?;
                }
            }
            return Ok(());
        };
        let location = script_complex(self.script, "bodylocation")
            .and_then(|l| ResourceLocation::of(&java::trim(l).to_lowercase()).ok());
        let mut previous = [0.0f32; 3];
        for (at, worn) in super::item_wear::worn_values(&chr)? {
            // `getBodyLocation().equals(...)`: an item without a body location throws
            let location = location.as_ref().ok_or_else(npe)?;
            let of = read_item(&worn, |i| {
                let script = (self.scripts().item(&i.full_type)).ok_or_else(npe)?;
                Ok(matches!(i.kind, ItemKind::Clothing(..))
                    .then(|| KINDS.map(|(_, k)| defence(i, script, k))))
            })?;
            if let Some(of) = of {
                if *location == at || super::item_wear::is_exclusive(self.s, location, &at)? {
                    for k in 0..3 {
                        previous[k] += of[k];
                    }
                }
            }
        }
        for (k, (key, _)) in KINDS.iter().enumerate() {
            let (new, old) = (own[k], previous[k]);
            if new != old {
                let row = self.layout.add_item();
                if new > 0.0 || old > 0.0 {
                    row.set_label(self.text(key)? + ":", LABEL);
                    if new > old {
                        let v = format!("{} (+{})", new as i32, (new - old) as i32);
                        row.set_value(v, self.c.good());
                    } else {
                        let v = format!("{} (-{})", new as i32, (old - new) as i32);
                        row.set_value(v, self.c.bad());
                    }
                }
            } else if new != 0.0 {
                self.int(key, new as i32)?;
            }
        }
        Ok(())
    }

    /// zombie.inventory.types.Food.DoTooltip(ObjectTooltip, Layout). NOT PORTED: a fertilized egg's row.
    fn food_rows(&self, f: &FoodSave) -> Result<(), Fail> {
        use super::item_state as state;
        let hunger = state::hunger_change(f);
        if hunger != 0.0 && !self.tag("base:hidehungerchange") {
            let row = self.layout.add_item();
            row.set_label(self.text("Tooltip_food_Hunger")? + ":", LABEL);
            row.set_value_right(self.s, (hunger * 100.0f32) as i32, false)?;
        }
        let thirst = state::thirst_change(f);
        if thirst != 0.0 {
            self.signed_bar("Tooltip_food_Thirst", ":", thirst * -2.0f32)?;
        }
        let endurance = state::endurance_change(f);
        if endurance != 0.0 {
            let v = (endurance * 100.0f32) as i32;
            if v > 0 {
                self.bar(
                    "Tooltip_food_Endurance",
                    ":",
                    v as f32 / 10.0f32,
                    self.c.good(),
                )?;
            } else {
                self.bar(
                    "Tooltip_food_Endurance",
                    ":",
                    -v as f32 / 10.0f32,
                    self.c.bad(),
                )?;
            }
        }
        let stress = state::stress_change(self.item)?;
        if stress != 0.0 {
            let v = stress * 2.0f32;
            if stress < 0.0 {
                self.bar("Tooltip_food_Stress", ":", -v, self.c.good())?;
            } else {
                self.bar("Tooltip_food_Stress", ":", v, self.c.bad())?;
            }
        }
        let boredom = state::boredom_change(self.item, self.script)?;
        if boredom != 0.0 {
            self.signed_bar("Tooltip_food_Boredom", ":", boredom * -0.02f32)?;
        }
        let unhappy = state::unhappy_change(self.item, self.script)?;
        if unhappy != 0.0 {
            self.signed_bar("Tooltip_food_Unhappiness", ":", unhappy * -0.02f32)?;
        }
        let to_cook = script_int(self.script, "minutesToCook") as f32;
        if f.is_cookable && !f.frozen && !f.burnt && f64::from(f.heat) > 1.6 {
            let to_burn = script_int(self.script, "minutesToBurn") as f32;
            let row = self.layout.add_item();
            if f.cooking_time > to_cook {
                row.set_label(self.text("IGUI_invpanel_Burning")? + ": ", self.c.bad());
                let v = (f.cooking_time - to_cook) / (to_burn - to_cook);
                row.set_progress(v, self.c.bad());
            } else {
                row.set_label(self.text("IGUI_invpanel_Cooking")? + ": ", self.c.good());
                row.set_progress(f.cooking_time / to_cook, self.c.good());
            }
        }
        if f.freezing_time < 100.0 && f.freezing_time > 0.0 {
            let v = f.freezing_time / 100.0f32;
            self.bar("IGUI_invpanel_FreezingTime", ": ", v, [0.0, 0.6, 0.0, 0.7])?;
        }
        // `character != null & character.getPerkLevel(..)`: no character throws
        let chr = self.player.as_ref().ok_or_else(npe)?;
        let illiterate = has_trait(chr, &["base:illiterate"]);
        let packaged = script_bool(self.script, "packaged");
        let can_read = packaged && !illiterate && !TOO_DARK && self.mod_data("NoLabel").is_none();
        if self.perk("Cooking") > 4 && f.is_cookable {
            self.float("Tooltip_food_MinutesToCook", to_cook)?;
        }
        if !can_read && !knows(chr, "Nutritionist") {
            if packaged && illiterate {
                self.label(self.text("Tooltip_food_Nutrition")? + ":", LABEL);
                self.note("ContextMenu_Illiterate", LABEL)?;
            }
        } else {
            self.label(self.text("Tooltip_food_Nutrition")? + ":", LABEL);
            self.float("Tooltip_food_Calories", f.calories)?;
            self.float("Tooltip_food_Carbs", f.carbohydrates)?;
            self.float("Tooltip_food_Prots", f.proteins)?;
            self.float("Tooltip_food_Fat", f.lipids)?;
        }
        if f.dangerous_uncooked && !f.cooked && !f.burnt {
            if self.tag("base:egg") {
                self.note("Tooltip_food_SlightDanger_uncooked", [1.0, 0.0, 0.0, 1.0])?;
            } else {
                self.note("Tooltip_food_Dangerous_uncooked", self.c.bad())?;
            }
        }
        if script_bool(self.script, "removeUnhappinessWhenCooked") && !f.cooked && !f.burnt {
            self.note("Tooltip_food_CookToRemoveUnhappiness", self.c.bad())?;
        }
        const PALE: Rgba = [1.0, 0.9, 0.9, 1.0];
        let hot = script_bool(self.script, "goodHot") || script_bool(self.script, "badCold");
        if hot && f.heat < 1.3f32 {
            self.note("Tooltip_food_BetterHot", PALE)?;
        }
        if f.cooked_in_microwave {
            self.note("Tooltip_food_CookedInMicrowave", PALE)?;
        }
        if let Some((_, milk)) = f.milk.as_ref().filter(|(_, m)| !m.is_empty()) {
            let row = self.layout.add_item();
            row.set_label(self.text("Tooltip_food_MilkType")? + ": ", PALE);
            row.set_value(self.text(&format!("Tooltip_food_{milk}"))?, PALE);
        }
        Ok(())
    }

    fn sharpness_row(&self) -> Result<(), Fail> {
        let f = self.attributes.sharpness(self.item);
        self.bar("Tooltip_weapon_Sharpness", ":", f, self.c.better(f))
    }

    fn condition_row(&self) -> Result<(), Fail> {
        let key = if self.attributes.head_condition.is_some() {
            "Tooltip_weapon_HandleCondition"
        } else {
            "Tooltip_weapon_Condition"
        };
        let f = self.condition();
        self.bar(key, ":", f, self.c.better(f))
    }

    /// zombie.inventory.types.HandWeapon.DoTooltip(ObjectTooltip, Layout). NOT PORTED: spent rounds (not read from the
    /// save), and the charge of an attached part, taken as full.
    fn weapon_rows(&self, t: &mut KahluaThread, w: &HandWeaponSave) -> Result<(), Fail> {
        let sharp = self.attributes.sharpness.is_some();
        if sharp {
            self.sharpness_row()?;
        }
        self.condition_row()?;
        if let Some(head) = self.attributes.head_condition {
            let f = head as f32 / self.attributes.head_condition_max(self.item) as f32;
            self.bar("Tooltip_weapon_HeadCondition", ":", f, self.c.better(f))?;
        }
        // HandWeapon.getMaxDamage, getSharpnessMultiplier (the attribute after getSharpness capped it above)
        let mut max = w.max_damage;
        if sharp && max > w.min_damage {
            let multiplier = (self.attributes.sharpness(self.item) + 1.0f32) / 2.0f32;
            max = (max - w.min_damage) * multiplier + w.min_damage;
        }
        if max > 0.0 {
            let f = (max + w.min_damage) / 5.0f32;
            self.bar("Tooltip_weapon_Damage", ":", f, self.c.better(f))?;
        }
        if w.blood_level != 0.0 {
            let f = w.blood_level;
            self.bar("Tooltip_clothing_bloody", ":", f, self.c.worse(f))?;
        }
        if self.tag("base:fishingrod") {
            self.fishing_rows()?;
        }
        if script_bool(self.script, "ranged") {
            let aiming = self.perk("Aiming") as f32 / 2.0f32;
            let range = w.max_range + script_float(self.script, "aimingPerkRangeModifier") * aiming;
            let f = range / 40.0f32;
            self.bar("Tooltip_weapon_Range", ":", f, self.c.better(f))?;
        }
        if script_bool(self.script, "twoHandWeapon")
            && !script_bool(self.script, "requiresEquippedBothHands")
        {
            self.note("Tooltip_item_TwoHandWeapon", LABEL)?;
        }
        if let Some(mode) = w.fire_mode.as_ref().filter(|m| !m.is_empty()) {
            let v = self.text(&format!("ContextMenu_FireMode_{mode}"))?;
            self.value("Tooltip_item_FireMode", ":", v)?;
        }
        if script_bool(self.script, "cantAttackWithLowestEndurance") {
            self.note("Tooltip_weapon_Unusable_at_max_exertion", self.c.bad())?;
        }
        let magazine = script_str(self.script, "magazineType").filter(|m| !m.is_empty());
        let chamber = script_bool(self.script, "haveChamber");
        let chambered = w.round_chambered && chamber;
        let max_ammo = script_int(self.script, "maxAmmo");
        let rounds = self.item.current_ammo_count;
        if max_ammo > 0 {
            let name = self.bullet_name(t, magazine)?;
            let row = self.layout.add_item();
            row.set_label(name + ":", LABEL);
            let one = if chambered { "+1" } else { "" };
            row.set_value(format!("{rounds}{one} / {max_ammo}"), WHITE);
        }
        if w.is_jammed {
            self.note("Tooltip_weapon_Jammed", self.c.bad())?;
        } else if chamber && !chambered && rounds > 0 {
            self.note("Tooltip_weapon_NoRoundChambered", self.c.bad())?;
        }
        if magazine.is_some() {
            self.note(
                if w.contains_clip {
                    "Tooltip_weapon_ContainsClip"
                } else {
                    "Tooltip_weapon_NoClip"
                },
                LABEL,
            )?;
        }
        for part in &w.parts {
            let script = self.scripts().item(part).ok_or_else(npe)?;
            let kind = script_str(script, "partType").unwrap_or("null");
            let v = script_display_name(script);
            self.value(&format!("Tooltip_weapon_{kind}"), ":", v)?;
            if has_tag(script, "base:usesbattery") && !has_tag(script, "base:hideremaining") {
                // NOT PORTED: a part's own uses (the saved part is not kept): full, as CreateItem makes it
                let delta = script_float(script, "useDelta");
                let f = (1.0f32 / delta) as i32 as f32 * delta;
                self.bar("IGUI_invpanel_Remaining", ": ", f, self.c.better(f))?;
            }
        }
        if self.tag("base:nomaintenancexp") {
            self.note("Tooltip_weapon_NoMaintenanceXp", LABEL)?;
        }
        Ok(())
    }

    /// HandWeapon.bulletName: the display name of a magazine or a round made for it, once per weapon.
    fn bullet_name(&self, t: &mut KahluaThread, magazine: Option<&str>) -> Result<String, Fail> {
        let known = (self
            .s
            .state
            .tooltip
            .borrow()
            .bullet_names
            .get(&self.item.id))
        .cloned();
        if let Some(n) = known {
            return Ok(n);
        }
        let ammo = script_complex(self.script, "ammotype").and_then(ammo_item_key);
        let made = magazine.or(ammo).ok_or_else(npe)?;
        let name = self.created_display_name(t, made)?;
        let mut st = self.s.state.tooltip.borrow_mut();
        st.bullet_names.insert(self.item.id, name.clone());
        Ok(name)
    }

    /// `InventoryItemFactory.CreateItem(type).getDisplayName()`: the item is made for the numbers it draws.
    fn created_display_name(&self, t: &mut KahluaThread, item_type: &str) -> Result<String, Fail> {
        create(self.s, t, item_type);
        self.display_name(item_type).ok_or_else(npe)
    }

    fn fishing_rows(&self) -> Result<(), Fail> {
        let f = match self.mod_data("fishing_LineCondition") {
            Some(LuaValue::Number(v)) => *v as f32,
            _ => 1.0,
        };
        self.bar("Tooltip_fishing_line_Condition", ":", f, self.c.better(f))?;
        let translated = |i: &ScriptItem| self.text(&script_display_name(i));
        for (key, field, default) in [
            ("Tooltip_fishing_line", "fishing_LineType", "FishingLine"),
            ("Tooltip_fishing_hook", "fishing_HookType", "FishingHook"),
        ] {
            let kind = self.mod_text(field).unwrap_or(default);
            let v = match self.find_item(kind) {
                Some(i) => translated(i)?,
                None => self.text(key)?,
            };
            self.value(key, ":", v)?;
        }
        let key = "Tooltip_fishing_bait";
        match self.mod_text("fishing_Lure") {
            None => {
                let row = self.layout.add_item();
                row.set_label(self.text(key)? + ":", LABEL);
                row.set_value(self.text("UI_None")?, [1.0, 0.0, 0.0, 1.0]);
                Ok(())
            }
            Some(lure) => {
                let v = match self.find_item(lure) {
                    Some(i) => translated(i)?,
                    None => self.text(key)?,
                };
                self.value(key, ":", v)
            }
        }
    }

    /// zombie.inventory.types.WeaponPart.DoTooltip(ObjectTooltip, Layout) and DoBatteryTooltip
    fn weapon_part_rows(&self) -> Result<(), Fail> {
        let kind = script_str(self.script, "partType").unwrap_or("null");
        let row = self.layout.add_item();
        row.set_label(self.text("Tooltip_weapon_Type")? + ": ", LABEL);
        row.set_value(self.text(&format!("Tooltip_weapon_{kind}"))?, LABEL);
        let on = self.display_names(script_complex(self.script, "mounton").unwrap_or(""));
        self.label(
            self.text("Tooltip_weapon_CanBeMountOn")? + ": " + &on,
            LABEL,
        );
        if self.tag("base:usesbattery") && !self.tag("base:hideremaining") {
            let f = self.uses();
            self.bar("IGUI_invpanel_Remaining", ": ", f, self.c.better(f))?;
        }
        Ok(())
    }

    /// zombie.inventory.types.Literature.DoTooltip(ObjectTooltip, Layout)
    fn literature_rows(&self, l: &LiteratureSave) -> Result<(), Fail> {
        let Some(chr) = self.ui.character() else {
            return Ok(());
        };
        let title = self.mod_text("literatureTitle");
        let recently_read = match title {
            Some(t) => is_literature_read(self.s, &chr, t)?,
            None => false,
        };
        if !recently_read {
            let boredom = script_float(self.script, "boredomChange");
            if boredom != 0.0 {
                self.signed_bar("Tooltip_food_Boredom", ":", boredom * -0.02f32)?;
            }
            let stress = script_float(self.script, "stressChange") / 100.0f32;
            if stress != 0.0 {
                let stress = (stress * 100.0f32) as i32;
                let v = stress as f32 * -0.02f32;
                self.signed_bar("Tooltip_literature_Stress_Reduction", ":", v)?;
            }
            let unhappy = script_float(self.script, "unhappyChange");
            if unhappy != 0.0 {
                self.signed_bar("Tooltip_food_Unhappiness", ":", unhappy * -0.02f32)?;
            }
        }
        if l.number_of_pages != -1 {
            let read = {
                let p = chr.player.borrow();
                let books = &p.character.read_books;
                (books.iter().find(|(t, _)| *t == self.item.full_type)).map_or(0, |(_, n)| *n)
            };
            let v = format!("{read} / {}", l.number_of_pages);
            self.value("Tooltip_literature_Number_of_Pages", ":", v)?;
        }
        let illiterate = has_trait(&chr, &["base:illiterate"]);
        let level = script_int(self.script, "lvlSkillTrained");
        if level != -1 {
            let max = level + script_int(self.script, "numLevelsTrained") - 1;
            let levels = if level == max {
                level.to_string()
            } else {
                format!("{level}-{max}")
            };
            self.label_with("Tooltip_Literature_XpMultiplier", levels)?;
        }
        let learned = learned_recipes(self.item, l, self.script);
        if let Some(learned) = learned {
            if illiterate {
                let v = self.text("ContextMenu_Illiterate")?;
                self.label_with("Tooltip_Literature_LearnedRecipes", v)?;
            } else {
                for r in &learned {
                    let v = self.recipe_name(r)?;
                    self.label_with("Tooltip_Literature_LearnedRecipes", v)?;
                }
                let known = learned.iter().all(|r| knows(&chr, r));
                self.note(
                    if known {
                        "Tooltip_literature_HasBeenRead"
                    } else {
                        "Tooltip_literature_NotBeenRead"
                    },
                    LABEL,
                )?;
                if known && learned.iter().any(|r| self.is_granted(&chr, r)) {
                    self.note("Tooltip_literature_AlreadyKnown", [0.0, 1.0, 0.8, 1.0])?;
                }
            }
        }
        if recently_read {
            self.note(
                if self.tag("base:picture") {
                    "ContextMenu_RecentlySeen"
                } else {
                    "ContextMenu_RecentlyRead"
                },
                LABEL,
            )?;
        }
        Ok(())
    }

    fn label_with(&self, key: &str, arg: String) -> Result<(), Fail> {
        let text = translator_get_text(self.s, key, &[FormatArg::Str(arg)])?;
        self.label(text, LABEL);
        Ok(())
    }

    fn recipe_name(&self, name: &str) -> Result<String, Fail> {
        let client = self.s.state.client.borrow().clone().ok_or_else(npe)?;
        let v = client.translator.borrow().get_recipe_name(name);
        Ok(v)
    }

    /// IsoGameCharacter.isLiteratureRead: read less than `LiteratureCooldown` nights ago
    /// Whether the character's profession or one of its traits grants the recipe.
    fn is_granted(&self, chr: &IsoPlayerObject, recipe: &str) -> bool {
        let p = chr.player.borrow();
        let grants = |list: &[String]| list.iter().any(|r| r == recipe);
        let profession = (p.character.descriptor.as_ref())
            .and_then(|d| ResourceLocation::of(&d.profession).ok());
        let by_profession = (self.shared.professions.definitions.iter()).any(|d| {
            Some(&d.character_profession_type) == profession.as_ref() && grants(&d.granted_recipes)
        });
        let traits = &self.shared.traits.definitions;
        by_profession
            || (traits.iter()).any(|t| {
                p.character.traits.get(&t.character_trait_type) && grants(&t.granted_recipes)
            })
    }

    /// zombie.inventory.types.InventoryContainer.DoTooltip(ObjectTooltip, Layout)
    fn container_rows(&self) -> Result<(), Fail> {
        let bag = item_of(self.u)?.bag_container(self.u);
        let bag: Value = bag;
        let chr = self.ui.character();
        let chr = chr.map(|c| -> Value { c });
        let mut capacity = super::exposed_item_container::effective_capacity(&bag, chr.as_ref())?;
        // `actualWeight`, the field
        let own = crate::zombie::inventory::item_picker_roll::script_actual_weight(self.script);
        let room = 50.0f32 - self.item.custom_weight.unwrap_or(own);
        if capacity as f32 > room {
            capacity = room as i32;
        }
        let row = |key: &str| -> Result<_, Fail> {
            let row = self.layout.add_item();
            row.set_label(self.text(key)? + ":", WHITE);
            Ok(row)
        };
        if capacity != 0 {
            row("Tooltip_container_Capacity")?.set_int(capacity);
        }
        let reduction = script_int(self.script, "weightReduction");
        if reduction != 0 {
            row("Tooltip_container_Weight_Reduction")?.set_int(reduction);
        }
        let size = script_float(self.script, "maxItemSize");
        if size != 0.0 {
            row("Tooltip_container_Max_Item_Size")?.set_float(size);
        }
        // InventoryContainer.getBloodLevel: the sum over the parts it covers
        if let Some(l) = script_complex(self.script, "bloodlocation") {
            let parts = covered_parts(&parse_blood_location(l)).map_err(|e| not_ported(&e))?;
            let blood = self.item.visual.as_ref().and_then(|v| v.blood);
            let total = blood.map_or(0.0, |b| {
                (parts.iter()).fold(0.0f32, |sum, p| sum + b[*p] as u8 as f32 / 255.0f32)
            });
            if total != 0.0 {
                self.bar("Tooltip_clothing_bloody", ":", total, [0.0, 0.6, 0.0, 0.7])?;
            }
        }
        Ok(())
    }

    /// zombie.inventory.InventoryItem.DoTooltipEmbedded after `this.DoTooltip(layout)`.
    fn last_rows(&self) -> Result<(), Fail> {
        let (i, script) = (self.item, self.script);
        if i.remote_control_id != -1 {
            let row = self.layout.add_item();
            row.set_label(self.text("Tooltip_TrapControllerID")?, LABEL);
            row.set_value(i.remote_control_id.to_string(), LABEL);
        }
        let head_repaired = self.attributes.times_head_repaired;
        if i.have_been_repaired > 0 {
            let key = match head_repaired {
                Some(_) => "Tooltip_handle_Repaired",
                None => "Tooltip_weapon_Repaired",
            };
            self.value(key, ":", format!("{}x", i.have_been_repaired))?;
        }
        if let Some(n) = head_repaired.filter(|n| *n > 0) {
            self.value("Tooltip_head_Repaired", ":", format!("{n}x"))?;
        }
        if script_bool(script, "equippedNoSprint") {
            self.note("Tooltip_CantSprintEquipped", [1.0, 0.1, 0.1, 1.0])?;
        }
        // NOT PORTED: setWet (a towel dried by its own time or a dryer is another item): the script's `isWet`
        if script_bool(script, "isWet") {
            let f = i.wet_cooldown / 10000.0f32;
            self.bar("Tooltip_Wetness", ": ", f, self.c.worse(f))?;
        }
        if i.max_capacity > 0 {
            let mut capacity = i.max_capacity as f32;
            if script_bool(script, "conditionAffectsCapacity") {
                capacity = number_by_condition(capacity, i.condition as f32, 5.0);
            }
            let row = self.layout.add_item();
            row.set_label(self.text("Tooltip_container_Capacity")? + ":", LABEL);
            let held = if i.item_capacity > -1.0 {
                java::float_to_string(i.item_capacity)
            } else {
                "0".to_string()
            };
            row.set_value(
                format!("{held} / {}", java::float_to_string(capacity)),
                LABEL,
            );
        }
        let weapon = matches!(i.kind, ItemKind::Weapon(_));
        if !weapon && self.attributes.sharpness.is_some() {
            self.sharpness_row()?;
        }
        if !weapon
            && !matches!(i.kind, ItemKind::Clothing(..))
            && i.condition_max > 0
            && (script_int(script, "vehicleType") > 0
                || self.tag("base:showcondition")
                || i.condition_max > i.condition)
        {
            self.condition_row()?;
        }
        if let (Some(p), ItemKind::Map(m)) = (&self.player, &i.kind) {
            if has_read_map(p, i, m) {
                self.note("Tooltip_literature_HasBeenRead", LABEL)?;
            }
        }
        if i.recorded_media_index >= 0 {
            self.media_rows()?;
        }
        if self.tag("base:compass") {
            if let Some(p) = self.in_player_inventory()? {
                // COMPASS_TOOLTIP by IsoDirections: N, NW, W, SW, S, SE, E, NE
                const KEYS: [i32; 8] = [9, 8, 7, 4, 1, 2, 3, 6];
                let dir = p.player.borrow().character.moving.dir;
                let key = usize::try_from(dir).ok().and_then(|d| KEYS.get(d));
                let key = key.ok_or_else(npe)?;
                self.note(&format!("Tooltip_compass_{key}"), LABEL)?;
            }
        }
        if script_bool(script, "fishingLure") {
            self.note("Tooltip_IsFishingLure", LABEL)?;
        }
        if let Some(f) = fluid_of(i) {
            self.fluid_rows(&fluid_state(self.s, &f)?)?;
        }
        // NOT PORTED: the fluid container of the item's world object
        self.durability_rows()?;
        let part = |key, v: f32, less: Rgba, more: Rgba| {
            if v < 1.0 {
                self.bar(key, ": ", 1.0 - v, less)
            } else {
                self.bar(key, ": ", v - 1.0, more)
            }
        };
        let (good, bad) = (self.c.good(), self.c.bad());
        let vision = script_float(script, "visionModifier");
        if vision != 1.0 {
            part("Tooltip_item_VisionImpariment", vision, bad, good)?;
        }
        let hearing = script_float(script, "hearingModifier");
        if hearing != 1.0 {
            part("Tooltip_item_HearingImpariment", hearing, bad, good)?;
        }
        let discomfort = discomfort_modifier(self.s, script);
        if discomfort != 0.0 {
            if discomfort > 0.0 {
                self.bar("Tooltip_item_Discomfort", ": ", discomfort, bad)?;
            } else {
                self.bar("Tooltip_item_Discomfort", ": ", -discomfort, good)?;
            }
        }
        // `!isVanilla()`: no mod is loaded
        if let Some(t) = (self.mod_text("Tooltip")).or_else(|| script_str(script, "tooltip")) {
            self.note(t, LABEL)?;
        }
        Ok(())
    }

    /// The recorded media's rows, from the Lua table RecMedia that ISRecordedMedia.init registers it from.
    fn media_rows(&self) -> Result<(), Fail> {
        let Some(id) = &self.item.recorded_media_id else {
            return Ok(());
        };
        let media = media_data(self.s, id)?;
        let text = |k: &str| -> Result<Option<String>, Fail> {
            match field(&media, k)? {
                Object::Nil => Ok(None),
                v => Ok(Some(self.text(&v.java_to_string())?)),
            }
        };
        if let Some(title) = text("title")? {
            self.value("Tooltip_media_title", ":", title)?;
            if let Some(subtitle) = text("subtitle")? {
                let row = self.layout.add_item();
                row.set_label(String::new(), LABEL);
                row.set_value(subtitle, WHITE);
            }
        }
        if let Some(author) = text("author")? {
            self.value("Tooltip_media_author", ":", author)?;
        }
        // hasBeenSeen of a tape, hasBeenHeard of the others: RecordedMedia.hasListenedToAll
        let (Some(p), Some(kind)) = (&self.player, script_str(self.script, "recordedMediaCat"))
        else {
            return Ok(());
        };
        if has_listened_to_all(p, &field(&media, "lines")?)? {
            let tape = matches!(kind, "Retail-VHS" | "Home-VHS");
            self.note(
                if tape {
                    "ContextMenu_Watched"
                } else {
                    "ContextMenu_Heard"
                },
                LABEL,
            )?;
        }
        Ok(())
    }

    /// zombie.entity.components.combat.Durability.load and DoTooltip
    fn durability_rows(&self) -> Result<(), Fail> {
        let Some(mut b) = component(self.item, 21) else {
            return Ok(());
        };
        let read = |b: &mut ByteBuffer| -> Result<(f32, String), String> {
            let header = BitHeaderRead::alloc_read(HeaderSize::Short, b)?;
            let points = if header.has_flags(1)? {
                b.get_float()?
            } else {
                1.0
            };
            if header.has_flags(2)? {
                b.get_float()?;
            }
            let material = if header.has_flags(4)? {
                crate::java_nio::read_string(b)?
            } else {
                "Default".to_string()
            };
            Ok((points, material))
        };
        let (points, material) = read(&mut b).map_err(|e| not_ported(&e))?;
        for (label, value) in [
            ("Material:", material),
            ("Hit Points:", java::float_to_string(points)),
        ] {
            let row = self.layout.add_item();
            row.set_label(label.to_string(), LABEL);
            row.set_value(value, WHITE);
        }
        Ok(())
    }

    /// zombie.entity.components.fluids.FluidContainer.DoTooltip
    fn fluid_rows(&self, f: &FluidState) -> Result<(), Fail> {
        let fluid_text = |k: &str| script_fluid_text(self.s, k);
        let row = self.layout.add_item();
        row.set_label(fluid_text("Fluid_Amount")? + ":", LABEL);
        row.set_value(self.fraction(f.amount, f.capacity)?, WHITE);
        if f.amount == 0.0 {
            return Ok(());
        }
        let bar = |label: String, c: Rgba, v: f32, of: [f32; 3]| {
            let row = self.layout.add_item();
            row.set_label(label + ":", c);
            row.set_progress(v, [of[0], of[1], of[2], 1.0]);
        };
        let show_tainted = tainted_water_text(self.s);
        match f.fluids.as_slice() {
            [(_, amount, color, def)] => {
                bar(def.display_name.clone(), LABEL, amount / f.capacity, *color);
            }
            [(_, a, color, one), (_, b, _, two)] if one.display_name == two.display_name => {
                bar(
                    one.display_name.clone(),
                    LABEL,
                    (a + b) / f.capacity,
                    *color,
                );
            }
            fluids => {
                bar(
                    fluid_text("Fluid_Mixture")?,
                    LABEL,
                    f.amount / f.capacity,
                    f.color,
                );
                self.label(fluid_text("Fluid_Fluids")? + ":", LABEL);
                let mut sorted: Vec<_> = fluids.iter().collect();
                sorted.sort_by(|a, b| {
                    (a.3.display_name.encode_utf16()).cmp(b.3.display_name.encode_utf16())
                });
                let mut i = 0;
                while i < sorted.len() {
                    let (name, amount, color, def) = sorted[i];
                    let mut combined = *amount;
                    while sorted.get(i + 1).is_some_and(|n| {
                        if show_tainted {
                            n.0 == *name
                        } else {
                            n.3.display_name == def.display_name
                        }
                    }) {
                        i += 1;
                        combined += sorted[i].1;
                    }
                    bar(
                        def.display_name.clone(),
                        [0.7, 0.7, 0.4, 1.0],
                        combined / f.amount,
                        *color,
                    );
                    i += 1;
                }
            }
        }
        // isPoisonous() and getPoisonEffect() != None: a script's Poison block always names an effect
        let tainted = |n: &str| n == "TaintedWater";
        let other = f.fluids.iter().any(|x| !tainted(&x.0) && x.3.poisonous);
        let any_tainted = f.fluids.iter().any(|x| tainted(&x.0));
        if f.fluids.iter().any(|x| x.3.poisonous) && (other || !any_tainted || show_tainted) {
            self.note("Tooltip_tainted", self.c.bad())?;
        }
        Ok(())
    }

    /// zombie.entity.components.fluids.FluidUtil.getFractionFormatted
    fn fraction(&self, a: f32, b: f32) -> Result<String, Fail> {
        let amount = if a >= b { a } else { b };
        let digits = if amount >= 1000.0 {
            0
        } else if amount >= 10.0 {
            1
        } else if amount >= 1.0 {
            2
        } else {
            return Ok(format!(
                "{} / {}{}",
                java::math_round_f32(a * 1000.0f32),
                java::math_round_f32(b * 1000.0f32),
                self.text("IGUI_Milliliter")?
            ));
        };
        let unit = self.text("IGUI_Liter")?;
        Ok(format!(
            "{} / {}{unit}",
            decimal(a, digits),
            decimal(b, digits)
        ))
    }
}

/// `Item.getDisplayName()`
pub(super) fn script_display_name(script: &ScriptItem) -> String {
    script_str(script, "displayName").map_or_else(|| script.full_name(), str::to_string)
}

fn perk_level(p: &IsoPlayerObject, name: &str) -> i32 {
    let player = p.player.borrow();
    let list = &player.character.xp.perk_list;
    list.iter()
        .find(|(id, _)| id == name)
        .map_or(0, |(_, l)| *l)
}

/// `getKnownRecipes().contains(name)`
/// `getModData().rawget(key)` of the saved table
fn mod_data_of<'i>(item: &'i InventoryItem, key: &str) -> Option<&'i LuaValue> {
    let entries = &item.table.as_ref()?.entries;
    let of = |(k, _): &&(LuaValue, LuaValue)| matches!(k, LuaValue::String(k) if k == key);
    entries.iter().find(of).map(|(_, v)| v)
}

pub(super) fn mod_text_of<'i>(item: &'i InventoryItem, key: &str) -> Option<&'i str> {
    match mod_data_of(item, key)? {
        LuaValue::String(v) => Some(v),
        _ => None,
    }
}

/// zombie.inventory.InventoryItem.isNoRecipes: modData "itemNoRecipes" is the player's full name
pub(super) fn is_no_recipes(item: &InventoryItem, p: &IsoPlayerObject) -> bool {
    let player = p.player.borrow();
    let Some(d) = &player.character.descriptor else {
        return false;
    };
    mod_text_of(item, "itemNoRecipes") == Some(&format!("{} {}", d.forename, d.surname))
}

/// zombie.inventory.InventoryItem.isUnwanted: the player's modData "itemUnwanted:" + the recorded media's id, the
/// literature title, print media or collectible key of the item, else its type
pub(super) fn is_unwanted(item: &InventoryItem, p: &IsoPlayerObject) -> Result<bool, Fail> {
    let v = KahluaTableImpl::rawget(&mod_data(p), &Object::str(&unwanted_key(item)));
    Ok(matches!(v.map_err(Fail::Lua)?, Object::Boolean(true)))
}

/// The player's modData key of `isUnwanted` and `setUnwanted`
pub(super) fn unwanted_key(item: &InventoryItem) -> String {
    let key = (item.recorded_media_id.as_deref())
        .or_else(|| mod_text_of(item, "literatureTitle"))
        .or_else(|| mod_text_of(item, "printMedia"))
        .or_else(|| mod_text_of(item, "collectibleKey"))
        .unwrap_or(&item.full_type);
    format!("itemUnwanted:{key}")
}

/// InventoryItem.getGunTypeString: `gunTypeDisplayName`, the names setGunType found, without the list's brackets
pub(super) fn gun_type_string(s: &Rc<JavaStatics>, item: &Value) -> Result<String, Fail> {
    super::container_items::with_script_and_all(s, item, |_, script, scripts| {
        let names = script_complex(script, "guntype").map_or(vec![], |v| java::split_char(v, ';'));
        let names = names.into_iter().filter_map(|t| {
            let t = java::trim(t);
            let full = if t.contains('.') {
                t.to_string()
            } else {
                format!("{}.{t}", script.module)
            };
            scripts.item(&full).map(script_display_name)
        });
        names.collect::<Vec<_>>().join(", ").replace(['[', ']'], "")
    })
}

/// zombie.characters.IsoGameCharacter.isLiteratureRead: read less than `LiteratureCooldown` days ago
pub(super) fn is_literature_read(
    s: &Rc<JavaStatics>,
    chr: &IsoPlayerObject,
    title: &str,
) -> Result<bool, Fail> {
    let day = (chr.player.borrow().character.read_literature.get(title)).copied();
    let Some(day) = day else {
        return Ok(false);
    };
    let mut now = 0;
    super::exposed_game_time::with_game_time(s, |g| now = g.nights_survived);
    let options = s.state.sandbox_options.borrow().clone();
    let cooldown = options.and_then(|o| o.0.borrow().get_int("LiteratureCooldown"));
    Ok(now < day + cooldown.ok_or_else(npe)?)
}

/// zombie.inventory.types.Literature.getLearnedRecipes: modData "learnedRecipe", which moves into the field (here it is
/// read each time), else the saved ones, else the script's
pub(super) fn learned_recipes(
    item: &InventoryItem,
    l: &LiteratureSave,
    script: &ScriptItem,
) -> Option<Vec<String>> {
    if let Some(r) = mod_text_of(item, "learnedRecipe") {
        return Some(vec![r.to_string()]);
    }
    l.learned_recipes.clone().or_else(|| {
        let v = script_complex(script, "learnedrecipes")?;
        let names = java::split_char(v, ';').into_iter();
        Some(names.map(|n| java::trim(n).to_string()).collect())
    })
}

/// zombie.characters.IsoGameCharacter.hasReadMap of a MapItem: its getMediaId (the stash map, else the map) is read
pub(super) fn has_read_map(
    p: &IsoPlayerObject,
    item: &InventoryItem,
    m: &crate::zombie::inventory::types::MapItemSave,
) -> bool {
    let id = item.stash_map.as_ref().unwrap_or(&m.map_id);
    p.player.borrow().character.read_print_media.contains(id)
}

fn field(t: &Object, k: &str) -> Result<Object, Fail> {
    match t {
        Object::Table(t) => KahluaTableImpl::rawget(t, &Object::str(k)).map_err(Fail::Lua),
        _ => Ok(Object::Nil),
    }
}

/// The recorded media `id` in the Lua table RecMedia, which ISRecordedMedia.init registers it from.
fn media_data(s: &Rc<JavaStatics>, id: &str) -> Result<Object, Fail> {
    field(&field(&Object::Table(s.env()?), "RecMedia")?, id)
}

/// zombie.radio.media.RecordedMedia.hasListenedToAll
fn has_listened_to_all(p: &IsoPlayerObject, lines: &Object) -> Result<bool, Fail> {
    let player = p.player.borrow();
    let mut n = 0;
    loop {
        let line = match lines {
            Object::Table(t) => {
                KahluaTableImpl::rawget(t, &Object::Number(f64::from(n + 1))).map_err(Fail::Lua)?
            }
            _ => Object::Nil,
        };
        if matches!(line, Object::Nil) {
            return Ok(n > 0);
        }
        let guid = field(&line, "text")?.java_to_string();
        if !player.known_media_lines.contains(&guid) {
            return Ok(false);
        }
        n += 1;
    }
}

/// zombie.inventory.InventoryItem.hasBeenSeen (`tape`) and hasBeenHeard
pub(super) fn has_been_played(
    s: &Rc<JavaStatics>,
    item: &InventoryItem,
    script: &ScriptItem,
    p: &IsoPlayerObject,
    tape: bool,
) -> Result<bool, Fail> {
    let (Some(id), Some(kind)) = (
        &item.recorded_media_id,
        script_str(script, "recordedMediaCat"),
    ) else {
        return Ok(false);
    };
    if matches!(kind, "Retail-VHS" | "Home-VHS") != tape {
        return Ok(false);
    }
    has_listened_to_all(p, &field(&media_data(s, id)?, "lines")?)
}

fn knows(p: &IsoPlayerObject, name: &str) -> bool {
    p.player
        .borrow()
        .character
        .known_recipes
        .iter()
        .any(|r| r == name)
}

/// Clothing.getBiteDefense, getScratchDefense, getBulletDefense: 0 for a broken item, else the script's (100 at most)
pub(super) fn defence(i: &InventoryItem, script: &ScriptItem, key: &str) -> f32 {
    if i.condition <= 0 {
        return 0.0;
    }
    let v = script_complex(script, key).and_then(|v| java::parse_float(java::trim(v)));
    v.unwrap_or(0.0f32).min(100.0)
}

/// zombie.inventory.InventoryItem.getCleanString
fn clean_string(weight: f32) -> String {
    let v = ((f64::from(weight) + 0.005) * 100.0) as i32 as f32 / 100.0f32;
    java::float_to_string(v)
}

/// zombie.vehicles.VehiclePart.getNumberByCondition
fn number_by_condition(number: f32, mut condition: f32, min: f32) -> f32 {
    condition += 20.0f32 * (100.0f32 - condition) / 100.0f32;
    let v = min.max(number * (condition / 100.0f32));
    java::math_round_f32(v * 100.0f32) as f32 / 100.0f32
}

/// `InventoryItemFactory.CreateItem(type)`: the made item, for the numbers it draws and its texture. None where the
/// port cannot make that item (its draws are then missing).
fn create(s: &Rc<JavaStatics>, t: &mut KahluaThread, item_type: &str) -> Option<Value> {
    match instance_item(s, t, item_type) {
        Ok(Object::Userdata(u)) => Some(u),
        _ => None,
    }
}

fn research_of(s: &Rc<JavaStatics>, shared: &Shared) -> Rc<ResearchIndex> {
    let index = s.state.tooltip.borrow().research.clone();
    index.unwrap_or_else(|| {
        let made = Rc::new(research_index(shared));
        s.state.tooltip.borrow_mut().research = Some(made.clone());
        made
    })
}

/// Item.hasResearchableRecipes: `researchableRecipes` is not empty, as it is now
pub(super) fn has_researchable(s: &Rc<JavaStatics>, shared: &Shared, script: &ScriptItem) -> bool {
    let index = research_of(s, shared);
    let name = script.full_name();
    let lists = match index.checked.borrow().contains(&name) {
        true => &index.all,
        false => &index.own,
    };
    lists.get(&name).is_some_and(|l| !l.is_empty())
}

/// `scriptItem.getResearchableRecipes(player).size()`
pub(super) fn researchable(
    s: &Rc<JavaStatics>,
    shared: &Shared,
    script: &ScriptItem,
    p: &IsoPlayerObject,
) -> Vec<usize> {
    let index = research_of(s, shared);
    let name = script.full_name();
    index.checked.borrow_mut().insert(name.clone());
    let recipes = &shared.scripts.craft_recipes;
    (index.all.get(&name).into_iter().flatten())
        .filter(|i| can_research(&recipes[**i], p, true))
        .copied()
        .collect()
}

/// Item.getResearchableRecipes(character, true)
pub(super) fn researchable_recipes(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    p: &IsoPlayerObject,
) -> Result<Vec<usize>, Fail> {
    super::container_items::with_script_and_all(s, item, |_, script, _| {
        let client = s.state.client.borrow().clone();
        let shared = client.as_ref().and_then(|c| c.shared.get());
        shared.map_or_else(Vec::new, |shared| researchable(s, shared, script, p))
    })
}

/// Sets attribute `id` of an item's AttributeContainer (component 1): the value's bytes where they are saved.
pub(super) fn set_attribute(item: &mut InventoryItem, id: i16, value: [u8; 4]) {
    let components = item.components.iter_mut().flatten();
    for (_, bytes) in components.filter(|(i, _)| *i == 1) {
        let mode = bytes.first().copied().unwrap_or(0);
        // every value of the ids 0 to 7 takes 4 bytes
        let at = match mode {
            1 => {
                let header = bytes.get(2..10).and_then(|h| h.try_into().ok());
                let header = header.map_or(0, i64::from_be_bytes);
                (header >> id & 1 == 1)
                    .then(|| 10 + 4 * (header & ((1 << id) - 1)).count_ones() as usize)
            }
            8 | 16 => {
                let id_size = usize::from(mode / 8);
                let of = |at: &usize| {
                    let id_bytes = bytes.get(*at..at + id_size).unwrap_or_default();
                    id_bytes.iter().fold(0, |v, b| v << 8 | i16::from(*b)) == id
                };
                let found = (3..bytes.len()).step_by(id_size + 4).find(of);
                found.map(|at| at + id_size)
            }
            _ => None,
        };
        if let Some(to) = at.and_then(|at| bytes.get_mut(at..at + 4)) {
            to.copy_from_slice(&value);
        }
    }
}

/// zombie.scripting.objects.Item.getResearchableRecipes for every item: the script's list, the recipes that make the
/// item (OutputMapper.getItem) and those of its ClothingItemExtra and ItemAfterCleaning items. Names no recipe has
/// are left out here (getResearchableRecipes(chr) drops them).
fn research_index(shared: &Shared) -> ResearchIndex {
    let scripts = &shared.scripts;
    let index = scripts.craft_recipe_index();
    let researchable = |r: &CraftRecipe| r.clone().can_be_researched();
    let by_full: HashMap<String, usize> = (scripts.craft_recipes.iter().enumerate())
        .map(|(i, r)| (r.get_script_object_full_type(), i))
        .collect();
    let mut out = ResearchLists::new();
    let mut add = |item: &str, recipe: usize| {
        let list = out.entry(item.to_string()).or_default();
        if !list.contains(&recipe) {
            list.push(recipe);
        }
    };
    for item in &scripts.items {
        for (_, v) in (item.unported.iter()).filter(|(k, _)| k == "researchablerecipes") {
            for name in java::split_char(v, ';') {
                let full = scripts.get_script(&index, java::trim(name));
                if let Some(&i) = full.and_then(|f| by_full.get(&f)) {
                    if researchable(&scripts.craft_recipes[i]) {
                        add(&item.full_name(), i);
                    }
                }
            }
        }
    }
    for (i, r) in scripts.craft_recipes.iter().enumerate() {
        if !researchable(r) {
            continue;
        }
        let own = r.io_lines.iter().filter_map(|l| match l {
            IoScript::Output(o) => match &o.output_mapper {
                Some(MapperRef::Own(m)) => Some(m),
                _ => None,
            },
            _ => None,
        });
        for m in r.output_mappers.iter().map(|(_, m)| m).chain(own) {
            for item in &m.result_items {
                add(item, i);
            }
        }
    }
    let own = out.clone();
    for item in &scripts.items {
        for key in ["clothingitemextra", "itemaftercleaning"] {
            for extra in script_complex(item, key).map_or(vec![], |v| java::split_char(v, ';')) {
                let extra = java::trim(extra);
                let full = if extra.contains('.') {
                    extra.to_string()
                } else {
                    format!("{}.{extra}", item.module)
                };
                for r in own.get(&full).into_iter().flatten() {
                    let list = out.entry(item.full_name()).or_default();
                    if !list.contains(r) {
                        list.push(*r);
                    }
                }
            }
        }
    }
    ResearchIndex {
        own,
        all: out,
        checked: Default::default(),
    }
}

/// zombie.scripting.entity.components.crafting.CraftRecipe.getResearchSkillLevel(chr): two less for an inventive one
pub(super) fn research_skill_level(r: &mut CraftRecipe, p: Option<&IsoPlayerObject>) -> i32 {
    let level = r.get_research_skill_level();
    let Some(p) = p else {
        return level;
    };
    let inventive = has_trait(p, &["base:inventive", "base:inventive_prof"]);
    (level - if inventive { 2 } else { 0 }).clamp(0, 10)
}

/// zombie.scripting.entity.components.crafting.CraftRecipe.canResearch(chr, blacklistKnown)
pub(super) fn can_research(
    recipe: &CraftRecipe,
    p: &IsoPlayerObject,
    blacklist_known: bool,
) -> bool {
    let known = |n: &Option<String>| n.as_ref().is_some_and(|n| knows(p, n));
    if blacklist_known
        && (!recipe.need_to_be_learn
            || known(&recipe.name)
            || known(&recipe.meta_recipe)
            || known(&recipe.translation_name))
    {
        return false;
    }
    let mut r = recipe.clone();
    if !r.can_be_researched() {
        return false;
    }
    if r.can_always_be_researched() {
        return true;
    }
    let level = research_skill_level(&mut r, Some(p));
    if level < 1 {
        return true;
    }
    let can = |perk: &str| perk_level(p, perk) >= level;
    if !r.research_all.is_empty() {
        return r.research_all.iter().all(|k| can(k));
    }
    if r.research_any.iter().any(|k| can(k)) {
        return true;
    }
    let required = r.skill_required.as_deref().unwrap_or_default();
    if required.iter().any(|k| can(k.perk)) {
        return true;
    }
    if r.research_any.is_empty() && required.is_empty() {
        let any = r.auto_learn_any.as_deref().unwrap_or_default();
        if any.iter().any(|k| can(k.perk)) {
            return true;
        }
        // the original asks getAutoLearnAnySkill(i) for the AutoLearnAll count
        let all = r.auto_learn_all.as_ref().map_or(0, Vec::len);
        return all > 0 && any.len() >= all && any[..all].iter().all(|k| can(k.perk));
    }
    false
}

/// zombie.inventory.InventoryItem.drawTooltipItemTexture: draws the texture in a square box and returns its width
fn draw_item_texture(
    ui: &Tooltip,
    tex: Option<TextureRef>,
    x: f32,
    y: f32,
    size: f32,
) -> Result<f32, Fail> {
    let rect = [x, y, size, size].map(f64::from);
    ui.draw_texture_scaled_aspect(tex.clone(), rect, WHITE)?;
    let Some(t) = tex else {
        return Ok(size);
    };
    let [w, h, wo, ho] = super::exposed_ui::texture_sizes(ui.s, &t)?.map(|v| v as f32);
    if w > 0.0 && h > 0.0 {
        let ratio = java::math_min_f32(size / wo, size / ho);
        return Ok(pz_ceil(w * ratio));
    }
    Ok(size)
}

/// The "Contains" and "Spices" rows: the label, then the icon of an item made of each type.
fn icon_row(
    ui: &Tooltip,
    t: &mut KahluaThread,
    key: &str,
    y: i32,
    types: &[String],
    cooked: &dyn Fn(&ScriptItem) -> bool,
    shared: &Shared,
) -> Result<(), Fail> {
    let text = translator_get_text(ui.s, key, &[])?;
    let at = (f64::from(ui.pad_left()), f64::from(y));
    ui.draw_text(&text, at, LABEL)?;
    let mut x = ui.pad_left() + measure(ui.s, ui.font(), &text)? + 4;
    for full_type in types {
        let made = create(ui.s, t, full_type);
        let mut tex = made
            .as_ref()
            .and_then(|m| m.as_any().downcast_ref::<InstancedItemObject>())
            .and_then(InstancedItemObject::texture);
        // Food.getTex of the item setCooked(true) made cooked
        if let Some(script) = shared.scripts.item(full_type).filter(|i| cooked(i)) {
            let icon = script_complex(script, "icon").unwrap_or_default();
            if let Some(c) = try_get_texture(ui.s, &format!("Item_{icon}Cooked"))? {
                tex = Some(c);
            }
        }
        let size = ui.line_spacing() as f32;
        let dx = draw_item_texture(ui, tex, x as f32, y as f32, size)?;
        // PZMath.ceil adds 0.9999999: a whole number of this size goes up by one
        x = x + pz_ceil(dx) as i32 + 2;
    }
    Ok(())
}

/// zombie.inventory.InventoryItem.DoTooltip(ObjectTooltip), InventoryContainer's
pub(super) fn do_tooltip(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Value,
    ui_value: &Value,
) -> Result<(), Fail> {
    let ui = tooltip(s, ui_value)?;
    let item = read_item(u, |i| Ok(i.clone()))?;
    let bag = matches!(item.kind, ItemKind::Container(_));
    if bag {
        ui.render()?;
    }
    do_tooltip_embedded(s, t, u, &item, &ui, None)?;
    if bag {
        container_icons(s, u, &ui)?;
    }
    Ok(())
}

/// `item.DoTooltipEmbedded(tooltipUI, layoutOverride, offsetY)` of a Lua value: its rows go to that layout, which the
/// caller draws. Returns the layout's `offsetY`.
pub(super) fn do_tooltip_in(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Value,
    ui: &Tooltip,
    layout: &Rc<LayoutObject>,
    offset_y: i32,
) -> Result<i32, Fail> {
    let item = read_item(u, |i| Ok(i.clone()))?;
    do_tooltip_embedded(s, t, u, &item, ui, Some((layout, offset_y)))
}

/// zombie.inventory.InventoryItem.DoTooltipEmbedded(tooltipUI, layoutOverride, offsetY): `y` where the rows start
fn do_tooltip_embedded(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Value,
    item: &InventoryItem,
    ui: &Tooltip,
    embedded: Option<(&Rc<LayoutObject>, i32)>,
) -> Result<i32, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let script = (shared.scripts.item(&item.full_type)).ok_or_else(npe)?;
    ui.render()?;
    let spacing = ui.line_spacing();
    let mut y = ui.pad_top() + embedded.map_or(0, |(_, offset)| offset);
    let name = item_name(s, item)?;
    let left = ui.pad_left();
    ui.draw_text(&name, (f64::from(left), f64::from(y)), LABEL)?;
    ui.adjust_width(left, &name)?;
    let [good, bad] = highlights(s)?;
    y += spacing + 5;
    let food = match &item.kind {
        ItemKind::Food(f) => Some(f),
        _ => None,
    };
    if !item.extra_items.is_empty() {
        let types = &item.extra_item_types;
        let own_cookable = food.map_or(script_bool(script, "isCookable"), |f| f.is_cookable);
        let own_cooked = food.is_some_and(|f| f.cooked);
        let cooked = |i: &ScriptItem| script_bool(i, "isCookable") && (!own_cookable || own_cooked);
        icon_row(ui, t, "Tooltip_item_Contains", y, types, &cooked, shared)?;
        y = y + spacing + 5;
    }
    if let Some(spices) = (food.and_then(|f| f.spices.as_ref())).filter(|s| !s.is_empty()) {
        icon_row(ui, t, "Tooltip_item_Spices", y, spices, &|_| false, shared)?;
        y = y + spacing + 5;
    }
    let layout = match embedded {
        Some((layout, _)) => layout.clone(),
        None => {
            let layout = ui.begin_layout();
            layout.set_min_widths(80, 80);
            layout
        }
    };
    let tip = Tip {
        s,
        ui,
        shared,
        u,
        item,
        script,
        player: ui.character(),
        c: Colors { good, bad },
        layout,
        attributes: Attributes::of(item),
    };
    tip.first_rows()?;
    // `!(this instanceof HandWeapon) && getAmmoType() != null`
    let ammo = script_complex(script, "ammotype").and_then(ammo_item_key);
    if let Some(ammo) = ammo.filter(|_| !matches!(item.kind, ItemKind::Weapon(_))) {
        let display = tip.created_display_name(t, ammo)?;
        let v = tip.text(&display)?;
        tip.value("ContextMenu_AmmoType", ":", v)?;
    }
    tip.after_ammo_rows()?;
    tip.class_rows(t)?;
    tip.last_rows()?;
    if embedded.is_some() {
        return Ok(y);
    }
    // the paddings as beginLayout set them; `y` still starts from the old ones
    let y = tip.layout.render(ui.pad_left(), y, ui)? + ui.pad_bottom();
    ui.set_height(f64::from(y));
    if ui.width() < 150.0 {
        ui.set_width(150.0);
    }
    Ok(y)
}

/// The rest of zombie.inventory.types.InventoryContainer.DoTooltip(ObjectTooltip): the icons of what the bag holds,
/// one per name, from the last item back.
fn container_icons(s: &Rc<JavaStatics>, u: &Value, ui: &Tooltip) -> Result<(), Fail> {
    let mut y = ui.height() as i32 - ui.pad_bottom();
    if ui.width() < 160.0 {
        ui.set_width(160.0);
    }
    let bag: Value = item_of(u)?.bag_container(u);
    let items = super::item_place::values_of(&bag)?;
    if !items.is_empty() {
        let mut x = ui.pad_left();
        y += 4;
        let size = 16.max(super::object_tooltip::line_height(s, ui.font())?);
        let mut names: BTreeMap<String, ()> = BTreeMap::new();
        for i in items.iter().rev() {
            let name = read_item(i, |i| item_name(s, i))?;
            if names.insert(name, ()).is_some() {
                continue;
            }
            let rect = [x, y, size, size].map(f64::from);
            ui.draw_texture_scaled_aspect(item_tex(s, i)?, rect, WHITE)?;
            x += size + 1;
            if (x + size) as f32 > ui.width() - ui.pad_right() as f32 {
                break;
            }
        }
        y += size;
    }
    ui.set_height(f64::from(y + ui.pad_bottom()));
    Ok(())
}

pub(super) fn method(name: &str) -> Option<super::exposer::Imp> {
    Some(match name {
        "DoTooltip" => |s, t, cf, n| {
            super::exposed_methods::want_args(n, true, 1)?;
            let u = super::exposed_inventory_item::item_arg(cf, 0)?;
            match cf.get(1) {
                Object::Userdata(ui) => do_tooltip(s, t, &u, &ui)?,
                Object::Nil => return Err(npe()),
                o => {
                    return Err(super::exposed_methods::type_error(
                        "zombie.ui.ObjectTooltip",
                        &o,
                    ))
                }
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// The mask textures of an item's icon (Item.iconColorMask, iconFluidMask): `Item_<value>`, else the question mark.
pub(super) fn mask_texture(
    s: &Rc<JavaStatics>,
    icon: Option<&str>,
) -> Result<Option<TextureRef>, Fail> {
    let Some(v) = icon else {
        return Ok(None);
    };
    match try_get_texture(s, &format!("Item_{}", java::trim(v)))? {
        Some(t) => Ok(Some(t)),
        None => question_texture(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // what a JDK's DecimalFormat prints for the same floats
    #[test]
    fn decimal_format_as_the_jdk() {
        let v = [
            0.0, 0.5, 0.05, 1.005, 1.125, 2.345, 10.0, 0.004, 0.25, 12.25, 0.96, 1000.5,
        ];
        for (digits, want) in [
            (2, "0 0.5 0.05 1 1.12 2.35 10 0 0.25 12.25 0.96 1000.5"),
            (1, "0 0.5 0.1 1 1.1 2.3 10 0 0.2 12.2 1 1000.5"),
            (0, "0 0 0 1 1 2 10 0 0 12 1 1000"),
        ] {
            assert_eq!(v.map(|v| decimal(v, digits)).join(" "), want);
        }
    }
}
