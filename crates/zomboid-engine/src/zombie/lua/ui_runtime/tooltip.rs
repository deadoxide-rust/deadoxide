//! ObjectTooltip / InventoryItem.DoTooltipEmbedded, ordinary unattached
//! Normal and skill-book slice. ISToolTipInv.lua performs both measure and
//! render calls, clamping, background and border exactly as in the original.
use super::super::{exposed_methods::core, inventory_ui::InventoryItem};
use super::*;
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::{
    kahlua_util::get_class_metatables,
    object::{classes, JavaClass, JavaFunction, R},
};
use crate::zombie::{
    scripting::item::{Item, Value},
    ui::ui_font::UIFont,
};
use std::cell::RefCell;

static CLASS: JavaClass = JavaClass {
    name: "zombie.ui.ObjectTooltip",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};

struct Tooltip {
    x: f64,
    y: f64,
    width: f32,
    height: f32,
    measure_only: bool,
    weight_of_stack: f32,
    character: Object,
    pad: [i32; 4], // left, top, right, bottom
}
impl Default for Tooltip {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 130.0,
            height: 130.0,
            measure_only: false,
            weight_of_stack: 0.0,
            character: Object::Nil,
            pad: [5; 4],
        }
    }
}
struct TooltipObject(RefCell<Tooltip>);
impl Userdata for TooltipObject {
    fn class(&self) -> &'static JavaClass {
        &CLASS
    }
    fn java_to_string(&self) -> String {
        CLASS.name.into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
fn unsupported(reason: impl std::fmt::Display) -> Throwable {
    Throwable::runtime(format!("not ported: ObjectTooltip {reason}"))
}
type Callback = dyn Fn(&FrameRef, i32) -> R<i32>;
struct Method(&'static str, Box<Callback>);
impl JavaFunction for Method {
    fn class(&self) -> &'static JavaClass {
        &classes::OBJECT
    }
    fn java_to_string(&self) -> String {
        self.0.into()
    }
    fn call(&self, _: &mut KahluaThread, frame: &FrameRef, n: i32) -> R<i32> {
        (self.1)(frame, n)
    }
}
fn method(name: &'static str, cb: impl Fn(&FrameRef, i32) -> R<i32> + 'static) -> Object {
    Object::Function(Rc::new(Method(name, Box::new(cb))))
}
fn object(value: &Object) -> R<&TooltipObject> {
    if let Object::Userdata(u) = value {
        if let Some(t) = u.as_any().downcast_ref::<TooltipObject>() {
            return Ok(t);
        }
    }
    Err(unsupported("invalid receiver"))
}
fn num(frame: &FrameRef, i: i32) -> R<f64> {
    match frame.get(i) {
        Object::Number(v) if v.is_finite() => Ok(v),
        _ => Err(unsupported("expected finite number")),
    }
}

/// Session-only registration: the measured pre-game exposer is unchanged.
pub fn install_tooltip(manager: &mut LuaManager) -> R<()> {
    let platform = &manager.platform;
    let meta = platform.new_table();
    let index = platform.new_table();
    for name in [
        "setX",
        "setY",
        "setWidth",
        "setHeight",
        "getX",
        "getY",
        "getWidth",
        "getHeight",
        "setMeasureOnly",
        "isMeasureOnly",
        "setWeightOfStack",
        "getWeightOfStack",
        "setCharacter",
        "getCharacter",
    ] {
        KahluaTableImpl::rawset(
            &index,
            Object::str(name),
            method(name, move |frame, n| {
                let value = frame.get(0);
                let mut t = object(&value)?.0.borrow_mut();
                let expected = if name.starts_with("set") { 2 } else { 1 };
                if n != expected {
                    return Err(unsupported(format!("{name} arguments")));
                }
                let result = match name {
                    "setX" => {
                        t.x = num(frame, 1)?;
                        None
                    }
                    "setY" => {
                        t.y = num(frame, 1)?;
                        None
                    }
                    "setWidth" => {
                        t.width = num(frame, 1)? as f32;
                        None
                    }
                    "setHeight" => {
                        t.height = num(frame, 1)? as f32;
                        None
                    }
                    "getX" => Some(Object::Number(t.x)),
                    "getY" => Some(Object::Number(t.y)),
                    "getWidth" => Some(Object::Number(t.width as f64)),
                    "getHeight" => Some(Object::Number(t.height as f64)),
                    "setMeasureOnly" => {
                        let Object::Boolean(v) = frame.get(1) else {
                            return Err(unsupported("measureOnly boolean"));
                        };
                        t.measure_only = v;
                        None
                    }
                    "isMeasureOnly" => Some(Object::Boolean(t.measure_only)),
                    "setWeightOfStack" => {
                        t.weight_of_stack = num(frame, 1)? as f32;
                        None
                    }
                    "getWeightOfStack" => Some(Object::Number(t.weight_of_stack as f64)),
                    "setCharacter" => {
                        t.character = frame.get(1);
                        None
                    }
                    "getCharacter" => Some(t.character.clone()),
                    _ => unreachable!(),
                };
                if let Some(v) = result {
                    frame.push(v)
                } else {
                    Ok(0)
                }
            }),
        );
    }
    KahluaTableImpl::rawset(&meta, Object::str("__index"), Object::Table(index));
    let metas = get_class_metatables(&manager.env)?;
    KahluaTableImpl::rawset(&metas, platform.class_object(&CLASS), Object::Table(meta));
    let class = platform.new_table();
    KahluaTableImpl::rawset(
        &class,
        Object::str("new"),
        method("ObjectTooltip.new", |frame, n| {
            if n != 0 {
                return Err(unsupported("constructor arguments"));
            }
            frame.push(Object::Userdata(Rc::new(TooltipObject(RefCell::new(
                Tooltip::default(),
            )))))
        }),
    );
    KahluaTableImpl::rawset(
        &manager.env,
        Object::str("ObjectTooltip"),
        Object::Table(class),
    );
    Ok(())
}

const LABEL: [f32; 4] = [1.0, 1.0, 0.8, 1.0];
const WHITE: [f32; 4] = [1.0; 4];
enum ValueRow {
    Text(String, [f32; 4]),
    Progress(f32, [f32; 4]),
}
struct Row {
    label: String,
    value: Option<ValueRow>,
}
impl Row {
    fn label(text: String) -> Self {
        Self {
            label: text,
            value: None,
        }
    }
    fn value(label: String, value: String) -> Self {
        Self {
            label,
            value: Some(ValueRow::Text(value, WHITE)),
        }
    }
    fn colored_value(label: String, value: String, color: [f32; 4]) -> Self {
        Self {
            label,
            value: Some(ValueRow::Text(value, color)),
        }
    }
    fn progress(label: String, value: f32, color: [f32; 4]) -> Self {
        Self {
            label,
            value: Some(ValueRow::Progress(value, color)),
        }
    }
}

fn weight_text(value: f32) -> String {
    // InventoryItem.DoTooltipEmbedded: tiny positive weights display 0.01;
    // ObjectTooltip.LayoutItem.setValueRightNoPlus(float) uses Java float math.
    let v = if value > 0.0 && value < 0.01 {
        0.01
    } else {
        value
    };
    crate::java::float_to_string(((v + 0.005) * 100.0) as i32 as f32 / 100.0)
}
fn translated(s: &Rc<JavaStatics>, key: &str, args: &[FormatArg]) -> R<String> {
    let client = s
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| unsupported("client translator unavailable"))?;
    let result = client
        .translator
        .borrow_mut()
        .get_text(key, args)
        .map_err(Throwable::runtime);
    result
}
fn label(s: &Rc<JavaStatics>, key: &str) -> R<String> {
    Ok(format!("{}:", translated(s, key, &[])?))
}
fn color(s: &Rc<JavaStatics>, good: bool) -> [f32; 4] {
    let core = core(s);
    let (field, c) = if good {
        ("optionGoodHighlightColor", &core.good_highlited_color)
    } else {
        ("optionBadHighlightColor", &core.bad_highlited_color)
    };
    core.options
        .borrow()
        .get(field)
        .array_value()
        .value_as_color_info(c);
    [c.r.get(), c.g.get(), c.b.get(), 1.0]
}
fn font(s: &Rc<JavaStatics>) -> R<(FontRef, i32)> {
    let core = core(s);
    let choice = core
        .options
        .borrow()
        .get("optionTooltipFont")
        .value_as_string();
    let (id, bar_height) = match choice.as_str() {
        "Large" => (UIFont::Large, 7),
        "Medium" => (UIFont::Medium, 6),
        _ => (UIFont::Small, 5),
    };
    let o = singleton(s, class_named("zombie.ui.TextManager"));
    let Object::Userdata(u) = o else {
        return Err(unsupported("TextManager unavailable"));
    };
    let tm = u
        .as_any()
        .downcast_ref::<TextManagerObject>()
        .ok_or_else(|| unsupported("TextManager unavailable"))?;
    let f =
        tm.0.borrow()
            .get_font_from_enum(Some(id))
            .ok_or_else(|| unsupported("font unavailable"))?;
    Ok((f, bar_height))
}
fn width(font: &FontRef, text: &str) -> i32 {
    font.borrow().get_width_str(text)
}
fn line_count(text: &str) -> i32 {
    1 + text.bytes().filter(|&b| b == b'\n').count() as i32
}

fn property(script: &Item, name: &str, default: Value) -> R<()> {
    if let Some(value) = script.get(name) {
        if *value != default {
            return Err(unsupported(format!("{}.{name}={value:?}", script.name)));
        }
    }
    Ok(())
}

/// Exact constrained branch of InventoryItem.DoTooltipEmbedded. The runtime
/// snapshot admits only unequipped ordinary items with no extra serialized
/// state; craft-research/known-recipe, mod-data and equipment branches are not
/// modeled by this session. Do not generalize this to arbitrary saved items.
fn rows(
    s: &Rc<JavaStatics>,
    item: &InventoryItem,
    tooltip: &Tooltip,
    read_pages: Option<i32>,
) -> R<Vec<Row>> {
    let client = s
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| unsupported("client unavailable"))?;
    let shared = client
        .shared
        .get()
        .ok_or_else(|| unsupported("scripts unavailable"))?;
    let index = shared
        .item_by_full_type
        .get(&item.full_type)
        .ok_or_else(|| unsupported(format!("missing script {}", item.full_type)))?;
    let script = &shared.scripts.items[*index];
    if script.module != "Base"
        || (!script.components.is_empty() && item.fluid.is_none())
        || (script.fluid_blocks != 0 && item.fluid.is_none())
        || script.debug_only
        || item.full_type.contains("Walkie")
    {
        return Err(unsupported(format!("complex item {}", item.full_type)));
    }
    for (field, default) in [
        ("maxAmmo", Value::I32(0)),
        ("mechanicsItem", Value::Bool(false)),
        ("maxCapacity", Value::I32(-1)),
        ("isWet", Value::Bool(false)),
        ("fishingLure", Value::Bool(false)),
        ("canBeRemote", Value::Bool(false)),
        ("remoteController", Value::Bool(false)),
        ("recordedMediaCat", Value::Str(None)),
        ("fatigueChange", Value::F32(0.0)),
        ("visionModifier", Value::F32(1.0)),
        ("hearingModifier", Value::F32(1.0)),
        ("discomfortModifier", Value::F32(0.0)),
    ] {
        if field == "fatigueChange" && item.food.is_some() {
            continue;
        }
        property(script, field, default)?;
    }
    // The script parser retains these complex parameters as text. Reject
    // nontrivial values rather than silently dropping their tooltip rows.
    for (field, value) in &script.unported {
        if matches!(
            field.to_ascii_lowercase().as_str(),
            "ammotype"
                | "guntype"
                | "foragefocuscategories"
                | "sharpness"
                | "headcondition"
                | "remotecontrolid"
                | "mechanictype"
                | "researchablerecipes"
        ) && !value.is_empty()
            && value != "0"
            && value != "-1"
            && value != "false"
        {
            return Err(unsupported(format!("{}.{field}", item.full_type)));
        }
    }
    if item
        .tags
        .iter()
        .any(|t| matches!(t.as_str(), "base:compass" | "compass"))
    {
        return Err(unsupported("compass direction"));
    }
    let mut rows = vec![Row::value(
        label(s, "Tooltip_item_Weight")?,
        weight_text(item.weight),
    )];
    if tooltip.weight_of_stack > 0.0 {
        rows.push(Row::value(
            label(s, "Tooltip_item_StackWeight")?,
            weight_text(tooltip.weight_of_stack),
        ));
    }
    if let Some(food) = &item.food {
        if !food.ordinary {
            return Err(unsupported("food outside scoped consumption"));
        }
        // InventoryItem.DoTooltipEmbedded draws fatigue before its subclass
        // DoTooltip; Food.java:1420-1479 draws these six ordinary rows.
        let bar = |key, value: f32, good: bool| -> R<Row> {
            Ok(Row::progress(label(s, key)?, value.abs(), color(s, good)))
        };
        if food.fatigue_change != 0.0 {
            rows.push(bar(
                "Tooltip_item_Fatigue",
                food.fatigue_change,
                food.fatigue_change < 0.0,
            )?);
        }
        if food.hunger_change != 0.0
            && !item.tags.iter().any(|t| {
                t.trim_start_matches("base:")
                    .eq_ignore_ascii_case("hidehungerchange")
            })
        {
            let v = (food.hunger_change * 100.0) as i32;
            rows.push(Row::colored_value(
                label(s, "Tooltip_food_Hunger")?,
                if v > 0 {
                    format!("+{v}")
                } else {
                    v.to_string()
                },
                color(s, v <= 0),
            ));
        }
        if food.thirst_change != 0.0 {
            let v = food.thirst_change * -2.0;
            rows.push(bar("Tooltip_food_Thirst", v, v > 0.0)?);
        }
        if food.endurance_change != 0.0 {
            let v = (food.endurance_change * 100.0) as i32;
            rows.push(bar("Tooltip_food_Endurance", v as f32 / 10.0, v > 0)?);
        }
        if food.stress_change != 0.0 {
            rows.push(bar(
                "Tooltip_food_Stress",
                food.stress_change * 2.0,
                food.stress_change < 0.0,
            )?);
        }
        if food.boredom_change != 0.0 {
            let v = food.boredom_change * -0.02;
            rows.push(bar("Tooltip_food_Boredom", v, v > 0.0)?);
        }
        if food.unhappy_change != 0.0 {
            let v = food.unhappy_change * -0.02;
            rows.push(bar("Tooltip_food_Unhappiness", v, v > 0.0)?);
        }
        // Reading light is not projected by the current scene. Only show
        // nutrition rows when the original predicate is known (nutritionist
        // or readable package); don't invent tooDarkToRead. Unknown light
        // omits the whole nutrition-label capability in this build.
        let has_character = !tooltip.character.is_nil();
        let read_package = has_character
            && food.packaged
            && !food.label_illiterate
            && food.label_too_dark == Some(false);
        if has_character && (food.nutritionist || read_package) {
            rows.push(Row::label(label(s, "Tooltip_food_Nutrition")?));
            for (key, value) in [
                ("Tooltip_food_Calories", food.calories),
                ("Tooltip_food_Carbs", food.carbohydrates),
                ("Tooltip_food_Prots", food.proteins),
                ("Tooltip_food_Fat", food.lipids),
            ] {
                rows.push(Row::value(
                    label(s, key)?,
                    crate::java::float_to_string(((value + 0.005) * 100.0) as i32 as f32 / 100.0),
                ));
            }
        } else if has_character
            && food.packaged
            && (food.label_illiterate || food.label_too_dark == Some(true))
        {
            rows.push(Row::label(label(s, "Tooltip_food_Nutrition")?));
            rows.push(Row::label(translated(
                s,
                if food.label_illiterate {
                    "ContextMenu_Illiterate"
                } else {
                    "ContextMenu_TooDark"
                },
                &[],
            )?));
        }
        // Other Food tooltip rows require special/cooked/fertilized state,
        // which is rejected by validate_food_item.
    }
    if item.literature && !tooltip.character.is_nil() {
        let l = item
            .literature_data
            .as_ref()
            .ok_or_else(|| unsupported("missing literature data"))?;
        if l.learned_recipes.is_some() {
            return Err(unsupported("literature recipe knowledge"));
        }
        // Literature.java:99–133. The effect getters depend on the item's
        // alreadyRead state and serialized effect values, not just its script.
        // Until those live values are projected, admit only effect-free books.
        for field in ["boredomChange", "stressChange", "unhappyChange"] {
            let v = match script.get(field) {
                Some(Value::F32(v)) => *v,
                _ => 0.0,
            };
            if v != 0.0 {
                return Err(unsupported(format!(
                    "live literature {field} not projected"
                )));
            }
        }
        if l.number_of_pages != -1 {
            let read = read_pages.ok_or_else(|| unsupported("character read-pages unavailable"))?;
            rows.push(Row::value(
                label(s, "Tooltip_literature_Number_of_Pages")?,
                format!("{read} / {}", l.number_of_pages),
            ));
        }
        if l.lvl_skill_trained != -1 {
            let max = l.lvl_skill_trained + l.num_levels_trained - 1;
            let levels = if max == l.lvl_skill_trained {
                max.to_string()
            } else {
                format!("{}-{max}", l.lvl_skill_trained)
            };
            rows.push(Row::label(translated(
                s,
                "Tooltip_Literature_XpMultiplier",
                &[FormatArg::Str(levels)],
            )?));
        }
    }
    if item.condition_max > 0
        && (item.condition < item.condition_max
            || item
                .tags
                .iter()
                .any(|tag| matches!(tag.as_str(), "base:showcondition" | "showcondition")))
    {
        let f = item.condition as f32 / item.condition_max as f32;
        let a = color(s, false);
        let b = color(s, true);
        let mixed = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f);
        rows.push(Row::progress(
            label(s, "Tooltip_weapon_Condition")?,
            f,
            mixed,
        ));
    }
    if let Some(f) = &item.fluid {
        // FluidContainer.DoTooltip: a capacity fraction, then the single
        // original fluid's colour/progress. No debug-only property rows.
        let amount = if f.capacity >= 1.0 {
            let fmt = |v: f32| {
                format!("{:.2}", f64::from(v))
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            };
            format!(
                "{} / {}{}",
                fmt(f.amount),
                fmt(f.capacity),
                translated(s, "IGUI_Liter", &[])?
            )
        } else {
            format!(
                "{} / {}{}",
                (f.amount * 1000.0 + 0.5).floor() as i32,
                (f.capacity * 1000.0 + 0.5).floor() as i32,
                translated(s, "IGUI_Milliliter", &[])?
            )
        };
        rows.push(Row::value(label(s, "Fluid_Amount")?, amount));
        if let Some(kind) = f.fluid_type.as_ref().filter(|_| f.amount != 0.0) {
            rows.push(Row::progress(
                label(s, &format!("Fluid_Name_{kind}"))?,
                f.raw_amount / f.capacity,
                [0.529, 0.808, 0.98, 1.0],
            ));
        }
    }
    if let Some(Value::Str(Some(key))) = script.get("tooltip") {
        rows.push(Row::label(translated(s, key, &[])?));
    }
    Ok(rows)
}

fn text_command(
    state: &mut RuntimeState,
    font: &FontRef,
    t: &Tooltip,
    x: i32,
    y: i32,
    text: &str,
    color: [f32; 4],
) {
    let clip = state.clip();
    state.commands.push(DrawCommand::Text {
        position: [(t.x + x as f64) as f32, (t.y + y as f64) as f32],
        text: text.encode_utf16().collect(),
        font: font.clone(),
        color,
        scale: 1.0,
        clip,
    });
}
fn solid(state: &mut RuntimeState, t: &Tooltip, rect: [i32; 4], color: [f32; 4]) {
    if rect[2] <= 0 || rect[3] <= 0 {
        return;
    }
    let clip = state.clip();
    state.commands.push(DrawCommand::Rect {
        rect: [
            (t.x + rect[0] as f64) as f32,
            (t.y + rect[1] as f64) as f32,
            rect[2] as f32,
            rect[3] as f32,
        ],
        color,
        clip,
    });
}

pub fn do_item_tooltip(s: &Rc<JavaStatics>, tooltip: &Object, item: &InventoryItem) -> R<()> {
    do_item_tooltip_with_read_pages(
        s,
        tooltip,
        item,
        item.literature_data
            .as_ref()
            .and_then(|l| l.tooltip_read_pages),
    )
}

/// `read_pages` is IsoGameCharacter.getAlreadyReadPages(fullType) supplied by
/// the live character projection. It is not Literature.alreadyReadPages.
pub fn do_item_tooltip_with_read_pages(
    s: &Rc<JavaStatics>,
    tooltip: &Object,
    item: &InventoryItem,
    read_pages: Option<i32>,
) -> R<()> {
    if s.state.ui_runtime.borrow().viewport.is_none() {
        return Err(unsupported("inactive session"));
    }
    let mut t = object(tooltip)?.0.borrow_mut();
    let (font, bar_height) = font(s)?;
    let rows = rows(s, item, &t, read_pages).map_err(|e| {
        // Only explicit unsupported item branches may be quarantined by
        // ISToolTipInv's render boundary; actual Lua/bridge errors propagate.
        let message = e.get_message().unwrap_or_default();
        if message.starts_with("not ported: ObjectTooltip ") {
            Throwable::runtime(format!(
                "unsupported item tooltip: {}: {message}",
                item.full_type
            ))
        } else {
            e
        }
    })?;
    let title = if !t.character.is_nil()
        && (item.condition <= 0 || (item.condition as f32) < item.condition_max as f32 / 3.0)
    {
        let prefix = translated(
            s,
            if item.condition <= 0 {
                "Tooltip_broken"
            } else {
                "IGUI_Name_Worn"
            },
            &[],
        )?;
        translated(
            s,
            "IGUI_ClothingNaming",
            &[FormatArg::Str(prefix), FormatArg::Str(item.name.clone())],
        )?
    } else if item.fluid.is_some() {
        super::super::inventory_ui::fluid_item_name(s, item)?
    } else {
        item.name.clone()
    };
    let spacing = font.borrow().get_line_height();
    let [title_x, title_y, title_right, _] = t.pad;
    let mut y = title_y + spacing + 5;
    // The original title uses the old pad, then beginLayout resets padding
    // from MeasureStringX("0"). Preserve this even across measure/render.
    t.width = t
        .width
        .max((title_x + width(&font, &title) + title_right) as f32);
    let zero = width(&font, "0");
    t.pad = [zero, zero / 2, zero, zero / 2];
    let [left, _, right, bottom] = t.pad;
    let pad_x = width(&font, "W").max(8);
    let mut width_label = 80;
    let mut width_right = 80;
    let mut width_total = 0;
    let mut mid = 0;
    let mut heights = Vec::with_capacity(rows.len());
    for row in &rows {
        let label_width = width(&font, &row.label);
        let mut lines = line_count(&row.label);
        if let Some(v) = &row.value {
            width_label = width_label.max(label_width);
            mid = mid.max(label_width.max(80) + pad_x);
            if let ValueRow::Text(v, _) = v {
                width_right = width_right.max(width(&font, v));
                lines = lines.max(line_count(v));
            }
            width_total = width_total.max(width_label + pad_x + width_right);
        } else {
            width_total = width_total.max(label_width);
        }
        heights.push(lines * spacing);
    }
    t.width = t.width.max((left + width_total + right) as f32).max(150.0);
    let mut state = s.state.ui_runtime.borrow_mut();
    if !t.measure_only {
        if !state.rendering {
            return Err(unsupported("draw outside frame"));
        }
        text_command(&mut state, &font, &t, title_x, title_y, &title, LABEL);
    }
    for (row, h) in rows.iter().zip(heights) {
        if !t.measure_only {
            text_command(&mut state, &font, &t, left, y, &row.label, LABEL);
            match &row.value {
                Some(ValueRow::Text(value, c)) => text_command(
                    &mut state,
                    &font,
                    &t,
                    left + mid + width_right - width(&font, value),
                    y,
                    value,
                    *c,
                ),
                Some(ValueRow::Progress(f, c)) => {
                    // ObjectTooltip.DrawProgressBar, same dimensions/colors.
                    let f = f.clamp(0.0, 1.0);
                    let x = left + mid;
                    let top = y + spacing / 2 - 1;
                    let done = (width_right as f32 * f).floor() as i32;
                    solid(
                        &mut state,
                        &t,
                        [x - 1, top - 1, width_right + 2, bar_height],
                        [0.25, 0.25, 0.25, 1.0],
                    );
                    if f != 0.0 && f != 1.0 {
                        solid(
                            &mut state,
                            &t,
                            [x + done, top, width_right - done, bar_height - 2],
                            [0.5, 0.5, 0.5, 1.0],
                        );
                    }
                    solid(&mut state, &t, [x, top, done, bar_height - 2], *c);
                }
                None => {}
            }
        }
        y += h;
    }
    t.height = (y + bottom) as f32;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn java_weight_display() {
        assert_eq!(weight_text(0.001), "0.01");
        assert_eq!(weight_text(1.0), "1.0");
        assert_eq!(weight_text(3.125), "3.13");
    }
}
