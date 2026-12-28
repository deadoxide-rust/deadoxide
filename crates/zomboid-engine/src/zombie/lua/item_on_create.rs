//! zombie.inventory.InventoryItem.initialiseItem for an item of the session: the script's OnCreate, a function of
//! zombie.scripting.logic.ItemCodeOnCreate or of the game's Lua.
//!
//! NOT PORTED: what the ItemCodeOnCreate functions not listed in `native` write (titles, authors, learned
//! recipes, the mannequin of a scarecrow); their draws are made, so what comes after them stays the original's.
use std::rc::Rc;

use super::container_items::function_object;
use super::crafting::item_ops::{script, set_mod_data, write};
use super::exposed_boot::survivor_factory;
use super::exposed_ui::call_void;
use super::exposer::{Fail, JavaStatics};
use super::fluid_container::fluid_and_color;
use super::item_place::{loose_item, not_ported, read_item};
use super::new_game_player::client;
use crate::java;
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::color::Color;
use crate::zombie::core::colors::Colors;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{has_tag, script_str};
use crate::zombie::scripting::item::Item;
use crate::zombie::scripting::logic::item_code_on_create::{
    on_create, subjects, OnCreateItem, PrintMedia,
};

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;

/// `COLOR_LIPSTICK` of zombie.inventory.ItemGenerationConstants (the fabric rolls take it too), with the weights
const LIPSTICK: [(&str, i64); 6] = [
    ("Red", 30),
    ("Purple", 30),
    ("Green", 10),
    ("Blue", 10),
    ("Cyan", 10),
    ("DarkGray", 10),
];
/// `COLOR_SPRAY_PAINT`
const SPRAY_PAINT: [(&str, i64); 5] = [
    ("DarkGray", 10),
    ("White", 10),
    ("Red", 10),
    ("Blue", 10),
    ("Green", 10),
];
/// `COLOR_TOY_PLANE`
const TOY_PLANE: [(&str, i64); 7] = [
    ("DarkGray", 10),
    ("White", 10),
    ("Red", 10),
    ("Blue", 10),
    ("Green", 10),
    ("LightYellow", 10),
    ("YellowGreen", 10),
];

/// InventoryItem.initialiseItem
pub(super) fn initialise_item(
    s: &Js,
    t: &mut KahluaThread,
    item: InventoryItem,
) -> Result<InventoryItem, Fail> {
    let u = loose_item(item)?;
    let name = script(s, &u, |_, script| {
        script_str(script, "luaCreate").map(|n| java::trim(n).to_string())
    })?;
    let Some(name) = name else {
        return read_item(&u, |i| Ok(i.clone()));
    };
    match name.strip_prefix("ItemCodeOnCreate.") {
        Some(function) => {
            if !native(s, function, &u)? {
                draws_only(s, t, &name, &u)?;
            }
        }
        None => {
            if let Some(f) = function_object(s, &name)? {
                call_void(t, &f, &[Object::Userdata(u.clone())])?;
                super::exposed_inventory_item::flush_mod_data(s)?;
            }
        }
    }
    read_item(&u, |i| Ok(i.clone()))
}

/// WeightedList.getRandom of a colour list
fn weighted(s: &Js, list: &[(&str, i64)]) -> Result<Color, Fail> {
    let total = list.iter().map(|(_, w)| w).sum();
    let roll = client(s)?.rand_standard.borrow_mut().next_long(total);
    let mut sum = 0;
    let found = list.iter().find(|(_, w)| {
        sum += w;
        roll < sum
    });
    let color = found.and_then(|(name, _)| Colors::new().get_color_by_name(name));
    color.ok_or_else(|| not_ported("an empty WeightedList"))
}

/// ItemCodeOnCreate.setCustomColor
fn set_custom_color(u: &Value, c: Color) -> Result<(), Fail> {
    write(u, |i| {
        i.col = [c.r, c.g, c.b, c.a];
        [i.color_red, i.color_green, i.color_blue] = [c.r, c.g, c.b];
        i.custom_color = true;
    })
}

/// The functions ported whole; false for another.
fn native(s: &Js, function: &str, u: &Value) -> Result<bool, Fail> {
    match function {
        "onCreateLipstick" | "onCreateFabricRoll" => set_custom_color(u, weighted(s, &LIPSTICK)?)?,
        "onCreateSprayPaint" => set_custom_color(u, weighted(s, &SPRAY_PAINT)?)?,
        "onCreateToyPlane" => set_custom_color(u, weighted(s, &TOY_PLANE)?)?,
        // Color.random: Colors.GetRandomColor
        "onCreateRandomColor" => {
            let colors = Colors::new();
            let last = colors.get_colors_count() as i32 - 1;
            let pick = client(s)?.rand_standard.borrow_mut().next_range(0, last);
            let color = colors.get_color_from_index(pick);
            let color = color.ok_or_else(|| not_ported("a colour out of range"))?;
            set_custom_color(u, colors.color_at(color))?;
        }
        "onCreateMonogram" | "onCreateIDCard" => {
            let female = client(s)?.rand_standard.borrow_mut().next_bool(2);
            name_after_someone(s, u, female, function == "onCreateIDCard")?;
        }
        "onCreateIDCardFemale" => name_after_someone(s, u, true, true)?,
        "onCreateIDCardMale" => name_after_someone(s, u, false, true)?,
        "onCreateGasMask" => gas_mask(s, u)?,
        "onCreateHairDyeBottle" => {
            if let (Some(_), [r, g, b]) = fluid_and_color(s, u)? {
                write(u, |i| {
                    [i.color_red, i.color_green, i.color_blue] = [r, g, b]
                })?;
            }
        }
        // getColorForFluid; NOT PORTED: setModelIndex picks the texture again (none of the bottles has IconsForTexture)
        "onCreatePopBottle" => {
            let (fluid, own) = fluid_and_color(s, u)?;
            let fluid = fluid.ok_or_else(super::exposed_methods::npe)?;
            write(u, |i| i.model_index = i32::from(fluid == "SodaPop"))?;
            let [r, g, b] = match fluid.as_str() {
                "Cola" => [1.0, 0.0, 0.0],
                "GingerAle" => [0.0, 0.0, 1.0],
                "SodaLime" => [0.0, 1.0, 0.0],
                "SodaPop" => [1.0, 0.8, 0.0],
                _ => own,
            };
            set_custom_color(u, Color { r, g, b, a: 1.0 })?;
        }
        "onCreateSodaCan" => {
            let [r, g, b] = super::fluid_container::primary_fluid_color(s, u)?;
            set_custom_color(u, Color { r, g, b, a: 1.0 })?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// onCreateMonogram, onCreateIDCard(item, female): the name of someone; a Literature card is also locked by a number.
fn name_after_someone(s: &Js, u: &Value, female: bool, card: bool) -> Result<(), Fail> {
    let client = client(s)?;
    let survivors = survivor_factory(s);
    let rand = &mut *client.rand_standard.borrow_mut();
    let bad = |e: String| not_ported(&e);
    let forename = survivors.get_random_forename(female, rand).map_err(bad)?;
    let surname = survivors.get_random_surname(rand).map_err(bad)?;
    let display = script(s, u, super::exposed_inventory_item::display_name)?;
    let args = [display, format!("{forename} {surname}")].map(FormatArg::Str);
    let name = client
        .translator
        .borrow_mut()
        .get_text("IGUI_ItemWithDisplayName", &args)
        .map_err(bad)?;
    write(u, |i| {
        i.name = Some(name.chars().take(256).collect());
        if let (true, ItemKind::Literature(l)) = (card, &mut i.kind) {
            l.locked_by = Some(rand.next(1_000_000).to_string());
        }
    })
}

/// onCreateGasMask, createFilterForMask
fn gas_mask(s: &Js, u: &Value) -> Result<(), Fail> {
    const FILTERS: [(&str, &str, &str); 4] = [
        ("GasMask", "filterType", "Base.GasmaskFilter"),
        ("Respirator", "filterType", "Base.RespiratorFilters"),
        ("ImprovisedGasMask", "filterType", "Base.RagFilter"),
        ("SCBA", "tankType", "Base.Oxygen_Tank"),
    ];
    let mut found: Option<(&str, &str, &str)> = None;
    for f in FILTERS {
        if super::crafting::item_ops::item_has_tag(s, u, f.0)? {
            found = Some(f);
            break;
        }
    }
    let Some((_, key, filter)) = found else {
        return Ok(());
    };
    let value = client(s)?.rand_standard.borrow_mut().next(1000) as f32 / 1000.0;
    write(u, |i| {
        let text = |t: &str| LuaValue::String(t.to_string());
        set_mod_data(i, text(key), text(filter));
        // Clothing.setUsedDelta writes the same key again
        set_mod_data(i, text("usedDelta"), LuaValue::Number(f64::from(value)));
    })
}

/// A function whose names and titles are not ported but for print media: its draws and what it gives the item.
fn draws_only(s: &Js, t: &mut KahluaThread, name: &str, u: &Value) -> Result<(), Fail> {
    let options = super::exposed_methods::sandbox_options_instance(s, t)?;
    let start_year = options.0.borrow().get_int("StartYear").unwrap_or(1);
    let names = survivor_factory(s);
    let client = client(s)?;
    let drawn = script(s, u, |i, script| {
        let item = OnCreateItem {
            has_tag: &|tag| has_tag(script, tag),
            literature: matches!(i.kind, ItemKind::Literature(..)),
            book_subjects: subjects(script, "book_subject"),
            magazine_subjects: subjects(script, "magazine_subject"),
            names: [
                &names.female_forenames,
                &names.male_forenames,
                &names.surnames,
            ]
            .map(|l| l.len() as i32),
            year: 1993 + start_year - 1,
        };
        on_create(name, &item, &mut client.rand_standard.borrow_mut())
    })?;
    let written = drawn.map_err(|e| not_ported(&e))?;
    if let Some(print) = &written.print {
        write_print(s, u, print)?;
    }
    let Some(texture) = written.texture else {
        return Ok(());
    };
    let texture = script(s, u, |_, i| own_texture(i, texture))?;
    write(u, |i| i.texture = texture)
}

/// What there is to read in a newspaper, a flier or a brochure, and its name.
pub(super) fn write_print(s: &Js, u: &Value, print: &PrintMedia) -> Result<(), Fail> {
    let display = script(s, u, super::exposed_inventory_item::display_name)?;
    let name = print.name(&display, &mut client(s)?.translator.borrow_mut());
    let name = name.map_err(|e| not_ported(&e))?;
    write(u, |i| {
        i.name = Some(name);
        for (key, value) in print.mod_data() {
            set_mod_data(i, key, value);
        }
    })
}

/// The texture as the item keeps it: the script's own icon is what an item without one shows, and is not saved.
pub(super) fn own_texture(script: &Item, texture: String) -> Option<String> {
    let icon = script_str(script, "icon");
    (!icon.is_some_and(|icon| texture == format!("Item_{icon}"))).then_some(texture)
}
