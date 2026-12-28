//! Scoped single-player Take All action host. The installed Lua owns the
//! queue, filtering, constructor, isValid and checkQueueList. The host ports
//! the ordinary branch of begin/start/update/perform because Java's animation,
//! audio and network action subsystems are not yet available in this runtime.
//! No inventory mutation happens until a timed batch completes.
use super::*;

#[derive(Default)]
pub(super) struct State {
    pub(super) current: Option<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquipmentAction {
    Primary,
    Secondary,
    Both,
    Wear,
    Unequip,
}

#[derive(Clone, Copy, Debug)]
pub enum TimedInventoryRequest {
    Transfer(TransferRequest),
    Consume {
        item: usize,
        portion: f32,
    },
    Drink {
        item: usize,
        portion: f32,
    },
    Equipment {
        item: usize,
        action: EquipmentAction,
    },
}

pub(super) struct Action {
    pub(super) equipment: Option<EquipmentAction>,
    stop_on_walk: bool,
    consume_portion: Option<f64>,
    drink_ratios: Option<(f64, f64)>,
    lua: Object,
    source: usize,
    dest: usize,
    square: (i32, i32, i32),
    pub(super) item: usize,
    pub(super) delta: f32,
    pub(super) job_type: String,
    current_time: f32,
    max_time: i32,
    started: bool,
}

fn item_type(item: &InventoryItem) -> &str {
    item.full_type
        .split_once('.')
        .map_or(item.full_type.as_str(), |(_, t)| t)
}
pub(super) fn human_corpse(item: &InventoryItem) -> bool {
    let t = item_type(item);
    t.eq_ignore_ascii_case("CorpseMale") || t.eq_ignore_ascii_case("CorpseFemale")
}
fn has_tag(item: &InventoryItem, tag: &str) -> bool {
    item.tags.iter().any(|t| {
        t.strip_prefix("base:")
            .unwrap_or(t)
            .eq_ignore_ascii_case(tag)
    })
}
/// zombie.inventory.InventoryItem.isForceDropHeavyItem:534.
pub(super) fn heavy_item(item: &InventoryItem) -> bool {
    let t = item_type(item);
    human_corpse(item)
        || t.eq_ignore_ascii_case("Generator")
        || has_tag(item, "heavyitem")
        || t.eq_ignore_ascii_case("Animal")
        || t.eq_ignore_ascii_case("CorpseAnimal")
}
/// zombie.inventory.ItemContainer.isItemAllowed:284, admitted ordinary parent.
pub(super) fn item_allowed(c: &InventoryContainer, i: &InventoryItem) -> bool {
    c.only_accept_category
        .as_ref()
        .is_none_or(|cat| cat.eq_ignore_ascii_case(&i.category))
        && (c.type_name != "clothingrack" || has_tag(i, "fitsclothingrack"))
}

fn field(thread: &mut KahluaThread, o: &Object, name: &str) -> R<Object> {
    thread.tableget(o, &Object::str(name))
}
fn set(thread: &mut KahluaThread, o: &Object, name: &str, value: Object) -> R<()> {
    thread.table_set(o, &Object::str(name), &value)
}
fn queue(thread: &mut KahluaThread, env: &TableRef, character: Object) -> R<Object> {
    let class = get(env, "ISTimedActionQueue")?;
    let method = field(thread, &class, "getTimedActionQueue")?;
    thread.call_args(&method, &[character])
}
fn handle(value: &Object, item: bool) -> R<usize> {
    match proxy_kind(value) {
        Some(Kind::Item(i)) if item => Ok(i),
        Some(Kind::Container(i)) if !item && i != FLOOR => Ok(i),
        _ => Err(unsupported("timed action handle")),
    }
}
fn valid(thread: &mut KahluaThread, action: &Object) -> R<bool> {
    boolean(&invoke(thread, action, "isValid", &[])?)
}

/// ISBaseTimedAction:adjustMaxTime, using projected live character fields.
fn adjust_time(t: f64, input: InventoryTiming) -> R<f64> {
    input.adjust_max_time(t).map_err(|e| unsupported(&e))
}

pub(super) fn install(ui: &InventoryUi, manager: &mut LuaManager) -> R<()> {
    let action_class = get(&manager.env, "ISInventoryTransferAction")?;
    let Object::Table(action_table) = &action_class else {
        return Err(unsupported(
            "original ISInventoryTransferAction unavailable",
        ));
    };
    if get(&manager.env, "ISTimedActionQueue")?.is_nil() {
        return Err(unsupported("original ISTimedActionQueue unavailable"));
    }
    // getTimestampMs is the wall-clock UI service (also used for menu
    // animation). Action progress remains exclusively fixed-tick; the
    // constructor's timestamp is only used by the excluded MP wait branch.
    // ISBaseTimedAction:begin -> create -> LuaTimedActionNew -> StartAction.
    // The installed queue still calls begin for exactly its real current
    // action. Only this particular transfer subclass gets a native host.
    let weak = Rc::downgrade(&ui.state);
    put(
        action_table,
        "begin",
        function("ISInventoryTransferAction.begin", move |thread, cf, n| {
            if n != 1 {
                return Err(unsupported("timed begin arguments"));
            }
            let state = weak
                .upgrade()
                .ok_or_else(|| unsupported("expired timed session"))?;
            let lua = cf.get(0);
            let item = handle(&field(thread, &lua, "item")?, true)?;
            let source = handle(&field(thread, &lua, "srcContainer")?, false)?;
            let dest = handle(&field(thread, &lua, "destContainer")?, false)?;
            let (square, input) = {
                let s = state.borrow();
                let snap = s.snapshot()?;
                if s.timed.current.is_some()
                    || dest != snap.player
                    || source == dest
                    || !snap.accessible.contains(&source)
                    || heavy_item(s.item(item)?)
                {
                    return Err(unsupported(
                        "timed action outside ordinary same-square Take All",
                    ));
                }
                let c = s.container(source)?;
                if matches!(
                    c.type_name.as_str(),
                    "floor"
                        | "TradeUI"
                        | "inventoryfemale"
                        | "inventorymale"
                        | "microwave"
                        | "stonefurnace"
                        | "trough"
                ) {
                    return Err(unsupported("special timed source container"));
                }
                (
                    snap.square
                        .ok_or_else(|| unsupported("timed action missing player square"))?,
                    snap.timed,
                )
            };
            if proxy_kind(&field(thread, &lua, "character")?) != Some(Kind::Player) {
                return Err(unsupported("timed nonlocal character"));
            }
            let duration = adjust_time(num_obj(&field(thread, &lua, "maxTime")?)?, input)?;
            set(thread, &lua, "maxTime", number(duration))?;
            let started = valid(thread, &lua)?;
            let env = thread.get_environment();
            let get_text = get(&env, "getText")?;
            let job_type =
                str_obj(&thread.call_args(&get_text, &[Object::str("IGUI_TakingFromContainer")])?)?;
            // LuaTimedActionNew.start: currentTime=0; TransferAction.start's
            // already transferred / dontAdd branches finish with time=0.
            let dont_add = matches!(field(thread, &lua, "dontAdd")?, Object::Boolean(true));
            let already = state.borrow().container(dest)?.items.contains(&item);
            let max_time = if already || dont_add {
                0
            } else {
                duration as i32
            };
            if started && !already && !dont_add {
                let source_proxy = state.borrow().proxy(Kind::Container(source))?;
                let item_name = state.borrow().item(item)?.name.clone();
                set(thread, &lua, "selectedContainer", source_proxy)?;
                set(
                    thread,
                    &lua,
                    "jobType",
                    Object::str(&format!("{job_type}: {item_name}")),
                )?;
            }
            set(thread, &lua, "started", Object::Boolean(started))?;
            state.borrow_mut().timed.current = Some(Action {
                equipment: None,
                stop_on_walk: false,
                consume_portion: None,
                drink_ratios: None,
                lua,
                source,
                dest,
                square,
                item,
                delta: 0.0,
                job_type,
                current_time: if started { 0.0 } else { -2.0 },
                max_time,
                started,
            });
            Ok(0)
        }),
    );
    // ISBaseTimedAction:isStarted reads its Java action. The scoped host
    // keeps the same start flag in the transfer table, including for
    // original queue.cancelQueue's distinction between active/pending.
    put(
        action_table,
        "isStarted",
        function("ISInventoryTransferAction.isStarted", |thread, cf, n| {
            if n != 1 {
                return Err(unsupported("timed isStarted arguments"));
            }
            let started = matches!(field(thread, &cf.get(0), "started")?, Object::Boolean(true));
            cf.push(Object::Boolean(started))
        }),
    );
    let eat = get(&manager.env, "ISEatFoodAction")?;
    let Object::Table(eat_table) = &eat else {
        return Err(unsupported("original ISEatFoodAction unavailable"));
    };
    let weak = Rc::downgrade(&ui.state);
    put(
        eat_table,
        "begin",
        function("ISEatFoodAction.begin", move |thread, cf, n| {
            if n != 1 {
                return Err(unsupported("eat begin arguments"));
            }
            let state = weak
                .upgrade()
                .ok_or_else(|| unsupported("expired food session"))?;
            let lua = cf.get(0);
            let item = handle(&field(thread, &lua, "item")?, true)?;
            let portion = num_obj(&field(thread, &lua, "percentage")?)?;
            if !portion.is_finite()
                || portion <= 0.0
                || portion > 1.0
                || proxy_kind(&field(thread, &lua, "character")?) != Some(Kind::Player)
                || matches!(field(thread, &lua, "useUtensil")?, Object::Boolean(true))
            {
                return Err(unsupported(
                    "food action outside scoped ordinary consumption",
                ));
            }
            let (root, square, input) = {
                let s = state.borrow();
                let snap = s.snapshot()?;
                if s.timed.current.is_some()
                    || s.owner(item)? != snap.player
                    || !s.item(item)?.food.as_ref().is_some_and(|f| f.eligible)
                {
                    return Err(unsupported("food action requires an eligible carried item"));
                }
                (
                    snap.player,
                    snap.square
                        .ok_or_else(|| unsupported("food action missing player square"))?,
                    InventoryTiming {
                        hand_pain: 0.0,
                        ..snap.timed
                    },
                )
            };
            let duration = adjust_time(num_obj(&field(thread, &lua, "maxTime")?)?, input)?;
            set(thread, &lua, "maxTime", number(duration))?;
            let started =
                boolean(&invoke(thread, &lua, "isValidStart", &[])?)? && valid(thread, &lua)?;
            let item_proxy = state.borrow().proxy(Kind::Item(item))?;
            let custom = invoke(thread, &item_proxy, "getCustomMenuOption", &[])?;
            let job_type = if custom.is_nil() {
                let env = thread.get_environment();
                let get_text = get(&env, "getText")?;
                str_obj(&thread.call_args(&get_text, &[Object::str("ContextMenu_Eat")])?)?
            } else {
                str_obj(&custom)?
            };
            set(thread, &lua, "started", Object::Boolean(started))?;
            state.borrow_mut().timed.current = Some(Action {
                equipment: None,
                stop_on_walk: false,
                consume_portion: Some(portion),
                drink_ratios: None,
                lua,
                source: root,
                dest: root,
                square,
                item,
                delta: 0.0,
                job_type,
                current_time: if started { 0.0 } else { -2.0 },
                max_time: duration as i32,
                started,
            });
            Ok(0)
        }),
    );
    put(
        eat_table,
        "isStarted",
        function("ISEatFoodAction.isStarted", |thread, cf, n| {
            if n != 1 {
                return Err(unsupported("eat isStarted arguments"));
            }
            cf.push(Object::Boolean(matches!(
                field(thread, &cf.get(0), "started")?,
                Object::Boolean(true)
            )))
        }),
    );
    let drink = get(&manager.env, "ISDrinkFluidAction")?;
    let Object::Table(drink_table) = &drink else {
        return Err(unsupported("original ISDrinkFluidAction unavailable"));
    };
    let weak = Rc::downgrade(&ui.state);
    put(
        drink_table,
        "begin",
        function("ISDrinkFluidAction.begin", move |thread, cf, n| {
            if n != 1 {
                return Err(unsupported("drink begin arguments"));
            }
            let state = weak
                .upgrade()
                .ok_or_else(|| unsupported("expired drink session"))?;
            let lua = cf.get(0);
            let item = handle(&field(thread, &lua, "item")?, true)?;
            let portion = num_obj(&field(thread, &lua, "percentage")?)?;
            let start_ratio = num_obj(&field(thread, &lua, "startRatio")?)?;
            let target_ratio = num_obj(&field(thread, &lua, "targetConsumedRatio")?)?;
            if !portion.is_finite()
                || portion <= 0.0
                || portion > 1.0
                || !start_ratio.is_finite()
                || start_ratio <= 0.0
                || start_ratio > 1.0
                || !target_ratio.is_finite()
                || target_ratio <= 0.0
                || target_ratio > start_ratio
                || proxy_kind(&field(thread, &lua, "character")?) != Some(Kind::Player)
            {
                return Err(unsupported("invalid scoped drink action"));
            }
            let (root, square, input) = {
                let s = state.borrow();
                let snap = s.snapshot()?;
                if s.timed.current.is_some()
                    || s.owner(item)? != snap.player
                    || !s
                        .item(item)?
                        .fluid
                        .as_ref()
                        .is_some_and(|f| f.eligible && f.amount > 0.0)
                {
                    return Err(unsupported("drink action requires carried clean water"));
                }
                (
                    snap.player,
                    snap.square
                        .ok_or_else(|| unsupported("drink missing square"))?,
                    InventoryTiming {
                        hand_pain: 0.0,
                        ..snap.timed
                    },
                )
            };
            let duration = adjust_time(num_obj(&field(thread, &lua, "maxTime")?)?, input)?;
            set(thread, &lua, "maxTime", number(duration))?;
            let started =
                boolean(&invoke(thread, &lua, "isValidStart", &[])?)? && valid(thread, &lua)?;
            let item_proxy = state.borrow().proxy(Kind::Item(item))?;
            let custom = invoke(thread, &item_proxy, "getCustomMenuOption", &[])?;
            let job_type = if custom.is_nil() {
                let env = thread.get_environment();
                str_obj(
                    &thread
                        .call_args(&get(&env, "getText")?, &[Object::str("ContextMenu_Drink")])?,
                )?
            } else {
                str_obj(&custom)?
            };
            set(thread, &lua, "started", Object::Boolean(started))?;
            state.borrow_mut().timed.current = Some(Action {
                equipment: None,
                stop_on_walk: false,
                consume_portion: None,
                drink_ratios: Some((start_ratio, target_ratio)),
                lua,
                source: root,
                dest: root,
                square,
                item,
                delta: 0.0,
                job_type,
                current_time: if started { 0.0 } else { -2.0 },
                max_time: duration as i32,
                started,
            });
            Ok(0)
        }),
    );
    put(
        drink_table,
        "isStarted",
        function("ISDrinkFluidAction.isStarted", |thread, cf, n| {
            if n != 1 {
                return Err(unsupported("drink isStarted arguments"));
            }
            cf.push(Object::Boolean(matches!(
                field(thread, &cf.get(0), "started")?,
                Object::Boolean(true)
            )))
        }),
    );
    // Keep original constructors and isValid methods; the scoped host owns
    // BaseAction's time and native inventory commit. Hotbar and activation
    // are outside the admitted item slice.
    for (name, mode) in [
        ("ISEquipWeaponAction", EquipmentAction::Primary),
        ("ISUnequipAction", EquipmentAction::Unequip),
        ("ISWearClothing", EquipmentAction::Wear),
    ] {
        let class = get(&manager.env, name)?;
        let Object::Table(table) = class else {
            return Err(unsupported(name));
        };
        let weak = Rc::downgrade(&ui.state);
        put(
            &table,
            "begin",
            function("equipment.begin", move |thread, cf, n| {
                if n != 1 {
                    return Err(unsupported("equipment begin args"));
                }
                let state = weak
                    .upgrade()
                    .ok_or_else(|| unsupported("expired equipment session"))?;
                let lua = cf.get(0);
                let item = handle(&field(thread, &lua, "item")?, true)?;
                if proxy_kind(&field(thread, &lua, "character")?) != Some(Kind::Player) {
                    return Err(unsupported("nonlocal equipment action"));
                }
                let action = if mode == EquipmentAction::Primary {
                    if matches!(field(thread, &lua, "twoHands")?, Object::Boolean(true)) {
                        EquipmentAction::Both
                    } else if matches!(field(thread, &lua, "primary")?, Object::Boolean(true)) {
                        EquipmentAction::Primary
                    } else {
                        EquipmentAction::Secondary
                    }
                } else {
                    mode
                };
                let (root, square, input, name) = {
                    let s = state.borrow();
                    let snap = s.snapshot()?;
                    let i = s.item(item)?;
                    let eq = snap.context.primary_hand == Some(item)
                        || snap.context.secondary_hand == Some(item)
                        || snap.context.worn.iter().any(|(_, id)| *id == item);
                    let eligible = match action {
                        EquipmentAction::Wear => i.wear_location.is_some() && i.condition > 0,
                        EquipmentAction::Unequip => eq,
                        _ => i.hand_equip_eligible,
                    };
                    if s.timed.current.is_some() || s.owner(item)? != snap.player || !eligible {
                        return Err(unsupported("equipment action not admitted"));
                    }
                    (
                        snap.player,
                        snap.square.ok_or_else(|| unsupported("equipment square"))?,
                        snap.timed,
                        i.name.clone(),
                    )
                };
                let ignore = matches!(
                    field(thread, &lua, "ignoreHandsWounds")?,
                    Object::Boolean(true)
                );
                let input = if ignore {
                    InventoryTiming {
                        hand_pain: 0.0,
                        ..input
                    }
                } else {
                    input
                };
                let duration = adjust_time(num_obj(&field(thread, &lua, "maxTime")?)?, input)?;
                set(thread, &lua, "maxTime", number(duration))?;
                let started = valid(thread, &lua)?;
                let stop_on_walk =
                    matches!(field(thread, &lua, "stopOnWalk")?, Object::Boolean(true));
                let key = match action {
                    EquipmentAction::Primary => "ContextMenu_Equip_Primary",
                    EquipmentAction::Secondary => "ContextMenu_Equip_Secondary",
                    EquipmentAction::Both => "ContextMenu_Equip_Two_Hands",
                    EquipmentAction::Wear => "ContextMenu_Wear",
                    EquipmentAction::Unequip => "ContextMenu_Unequip",
                };
                let env = thread.get_environment();
                let text =
                    str_obj(&thread.call_args(&get(&env, "getText")?, &[Object::str(key)])?)?;
                set(thread, &lua, "started", Object::Boolean(started))?;
                state.borrow_mut().timed.current = Some(Action {
                    equipment: Some(action),
                    stop_on_walk,
                    consume_portion: None,
                    drink_ratios: None,
                    lua,
                    source: root,
                    dest: root,
                    square,
                    item,
                    delta: 0.0,
                    job_type: format!("{text} {name}"),
                    current_time: if started { 0.0 } else { -2.0 },
                    max_time: duration as i32,
                    started,
                });
                Ok(0)
            }),
        );
        put(
            &table,
            "isStarted",
            function("equipment.isStarted", |thread, cf, n| {
                if n != 1 {
                    return Err(unsupported("equipment isStarted"));
                }
                cf.push(Object::Boolean(matches!(
                    field(thread, &cf.get(0), "started")?,
                    Object::Boolean(true)
                )))
            }),
        );
    }
    Ok(())
}

fn reset(ui: &InventoryUi, manager: &mut LuaManager, action: &Object) -> R<()> {
    ui.state.borrow_mut().timed.current = None;
    let character = ui.state.borrow().proxy(Kind::Player)?;
    let q = queue(&mut manager.thread, &manager.env, character)?;
    invoke(&mut manager.thread, &q, "resetQueue", &[])?;
    set(
        &mut manager.thread,
        action,
        "started",
        Object::Boolean(false),
    )?;
    Ok(())
}

pub(super) fn cancel_equipment(ui: &InventoryUi, manager: &mut LuaManager) -> R<()> {
    let lua = {
        let s = ui.state.borrow();
        s.timed
            .current
            .as_ref()
            .filter(|a| a.equipment.is_some())
            .map(|a| a.lua.clone())
    };
    if let Some(lua) = lua {
        reset(ui, manager, &lua)?;
    }
    Ok(())
}

pub(super) fn cancel_transfer(
    ui: &InventoryUi,
    manager: &mut LuaManager,
    item: usize,
    source: usize,
) -> R<()> {
    let lua = {
        let s = ui.state.borrow();
        s.timed
            .current
            .as_ref()
            .filter(|a| {
                a.equipment.is_none()
                    && a.consume_portion.is_none()
                    && a.drink_ratios.is_none()
                    && a.item == item
                    && a.source == source
            })
            .map(|a| a.lua.clone())
    };
    if let Some(lua) = lua {
        reset(ui, manager, &lua)?;
    }
    Ok(())
}

fn array(value: Object) -> R<TableRef> {
    if let Object::Table(t) = value {
        Ok(t)
    } else {
        Err(unsupported("timed queue list"))
    }
}

/// BaseAction.update and IsoGameCharacter's single-player action update.
/// Completion uses original Lua checkQueueList and isValid for each item,
/// and the real host transfer callback, synchronously refreshing ownership.
pub(super) fn tick(
    ui: &InventoryUi,
    manager: &mut LuaManager,
    multiplier: f32,
    moving: bool,
    running: bool,
    apply: impl FnMut(TimedInventoryRequest) -> Result<InventorySnapshot, String>,
) -> Result<(), String> {
    let err = |e: Throwable| format!("original timed inventory: {e:?}");
    if !multiplier.is_finite() || multiplier < 0.0 {
        return Err("invalid timed multiplier".into());
    }
    let action = {
        let mut s = ui.state.borrow_mut();
        s.timed.current.take()
    };
    let Some(a) = action else {
        return Ok(());
    };
    let lua = a.lua.clone();
    let result = if a.equipment.is_some() {
        tick_equipment(ui, manager, multiplier, moving, running, apply, a)
    } else if a.drink_ratios.is_some() {
        tick_drink(ui, manager, multiplier, running, apply, a)
    } else if a.consume_portion.is_some() {
        tick_eat(ui, manager, multiplier, running, apply, a)
    } else {
        tick_current(ui, manager, multiplier, moving, apply, a)
    };
    if let Err(e) = result {
        if let Err(cleanup) = reset(ui, manager, &lua) {
            return Err(format!("{e}; timed queue cleanup: {}", err(cleanup)));
        }
        return Err(e);
    }
    Ok(())
}

fn tick_current(
    ui: &InventoryUi,
    manager: &mut LuaManager,
    multiplier: f32,
    moving: bool,
    mut apply: impl FnMut(TimedInventoryRequest) -> Result<InventorySnapshot, String>,
    mut a: Action,
) -> Result<(), String> {
    let err = |e: Throwable| format!("original timed inventory: {e:?}");
    let accessible = {
        let s = ui.state.borrow();
        let snap = s.snapshot().map_err(err)?;
        snap.square == Some(a.square) && snap.accessible.contains(&a.source)
    };
    if moving || !accessible || !a.started || !valid(&mut manager.thread, &a.lua).map_err(err)? {
        reset(ui, manager, &a.lua).map_err(err)?;
        return Ok(());
    }
    // Java updates before testing completion, unless already finished.
    if a.current_time < a.max_time as f32 {
        a.current_time = (a.current_time + multiplier).max(0.0);
        a.delta = if a.max_time == 0 {
            0.0
        } else {
            (a.current_time / a.max_time as f32).min(1.0)
        };
        // TransferAction.update reselects the original source container.
        // The original selectButtonForContainer returns immediately when
        // that container is already active.
        if !field(&mut manager.thread, &a.lua, "selectedContainer")
            .map_err(err)?
            .is_nil()
        {
            ui.select_container(manager, a.source).map_err(err)?;
        }
    }
    if a.current_time < a.max_time as f32 {
        ui.state.borrow_mut().timed.current = Some(a);
        return Ok(());
    }
    // ISInventoryTransferAction:perform merges adjacent actions in the
    // original Lua queue, using the original light-item <=0.1 / 20 limit.
    invoke(&mut manager.thread, &a.lua, "checkQueueList", &[]).map_err(err)?;
    let list = array(field(&mut manager.thread, &a.lua, "queueList").map_err(err)?).map_err(err)?;
    let count = Table::len(&list).map_err(err)?;
    if count < 1 {
        return Err("original timed queue has no batch".into());
    }
    let batch = Table::rawget_int(&list, 1).map_err(err)?;
    for index in 1..count {
        let next = Table::rawget_int(&list, index + 1).map_err(err)?;
        Table::rawset_int(&list, index, next);
    }
    Table::rawset_int(&list, count, Object::Nil);
    let items = array(field(&mut manager.thread, &batch, "items").map_err(err)?).map_err(err)?;
    let mut failed = false;
    for index in 1..=Table::len(&items).map_err(err)? {
        let item = Table::rawget_int(&items, index).map_err(err)?;
        let id = handle(&item, true).map_err(err)?;
        set(&mut manager.thread, &a.lua, "item", item).map_err(err)?;
        if !valid(&mut manager.thread, &a.lua).map_err(err)? {
            failed = true;
            break;
        }
        let dont_add = matches!(
            field(&mut manager.thread, &a.lua, "dontAdd").map_err(err)?,
            Object::Boolean(true)
        );
        let already = ui
            .state
            .borrow()
            .container(a.dest)
            .map_err(err)?
            .items
            .contains(&id);
        if !dont_add && !already {
            let snapshot = apply(TimedInventoryRequest::Transfer(TransferRequest {
                item: id,
                source: a.source,
                destination: a.dest,
            }))?;
            let owns = |owner| {
                snapshot
                    .containers
                    .iter()
                    .any(|c| c.handle == owner && c.items.contains(&id))
            };
            if !owns(a.dest) || owns(a.source) {
                // Do not advance a successful Lua action if the live host
                // rejected the mutation. Refresh the real result first.
                ui.set_snapshot(snapshot)?;
                ui.refresh(manager).map_err(err)?;
                return Err(format!("timed transfer {id} did not change live ownership"));
            }
            ui.set_snapshot(snapshot)?;
            ui.refresh(manager).map_err(err)?;
        }
    }
    if failed {
        // Original perform discards the remaining merged list on capacity
        // failure, then completes this queue action normally.
        for index in 1..=Table::len(&list).map_err(err)? {
            Table::rawset_int(&list, index, Object::Nil);
        }
    }
    if Table::len(&list).map_err(err)? > 0 {
        let next = Table::rawget_int(&list, 1).map_err(err)?;
        let items = array(field(&mut manager.thread, &next, "items").map_err(err)?).map_err(err)?;
        let item = Table::rawget_int(&items, 1).map_err(err)?;
        a.item = handle(&item, true).map_err(err)?;
        set(&mut manager.thread, &a.lua, "item", item).map_err(err)?;
        let time =
            num_obj(&field(&mut manager.thread, &next, "time").map_err(err)?).map_err(err)?;
        let already = ui
            .state
            .borrow()
            .container(a.dest)
            .map_err(err)?
            .items
            .contains(&a.item);
        a.max_time = if already { 0 } else { time as i32 };
        set(&mut manager.thread, &a.lua, "maxTime", number(time)).map_err(err)?;
        let item_name = ui.state.borrow().item(a.item).map_err(err)?.name.clone();
        set(
            &mut manager.thread,
            &a.lua,
            "jobType",
            Object::str(&format!("{}: {item_name}", a.job_type)),
        )
        .map_err(err)?;
        a.delta = 0.0;
        a.current_time = 0.0;
        ui.state.borrow_mut().timed.current = Some(a);
    } else {
        // ISBaseTimedAction.perform invokes the original queue onCompleted,
        // which starts its next action via the native begin above.
        let character = ui.state.borrow().proxy(Kind::Player).map_err(err)?;
        let q = queue(&mut manager.thread, &manager.env, character).map_err(err)?;
        invoke(&mut manager.thread, &q, "onCompleted", &[a.lua.clone()]).map_err(err)?;
        set(
            &mut manager.thread,
            &a.lua,
            "started",
            Object::Boolean(false),
        )
        .map_err(err)?;
    }
    Ok(())
}

/// ISEatFoodAction: walking does not interrupt, running does. The original
/// serverStop consumes the completed fraction unless hunger is <= one point.
fn tick_eat(
    ui: &InventoryUi,
    manager: &mut LuaManager,
    multiplier: f32,
    running: bool,
    mut apply: impl FnMut(TimedInventoryRequest) -> Result<InventorySnapshot, String>,
    mut a: Action,
) -> Result<(), String> {
    let err = |e: Throwable| format!("original timed food: {e:?}");
    let food = {
        let s = ui.state.borrow();
        let snap = s.snapshot().map_err(err)?;
        if s.owner(a.item).ok() == Some(snap.player) {
            s.item(a.item)
                .ok()
                .and_then(|i| i.food.clone())
                .filter(|f| f.eligible)
        } else {
            None
        }
    };
    if !a.started || food.is_none() || !valid(&mut manager.thread, &a.lua).map_err(err)? {
        return reset(ui, manager, &a.lua).map_err(err);
    }
    let requested = a.consume_portion.expect("eat action");
    if running {
        let hunger = food.expect("checked").hunger_change;
        reset(ui, manager, &a.lua).map_err(err)?;
        if f64::from(hunger).abs() * 100.0 > 1.0 && a.delta > 0.0 {
            let fraction = if a.delta > 0.95 {
                1.0
            } else {
                f64::from(a.delta)
            };
            let snapshot = apply(TimedInventoryRequest::Consume {
                item: a.item,
                portion: (requested * fraction) as f32,
            })?;
            ui.set_snapshot(snapshot)?;
            ui.refresh(manager).map_err(err)?;
        }
        return Ok(());
    }
    if a.current_time < a.max_time as f32 {
        a.current_time = (a.current_time + multiplier).max(0.0);
        a.delta = (a.current_time / a.max_time as f32).min(1.0);
    }
    if a.current_time < a.max_time as f32 {
        ui.state.borrow_mut().timed.current = Some(a);
        return Ok(());
    }
    // Java perform advances the original queue before complete consumes.
    let character = ui.state.borrow().proxy(Kind::Player).map_err(err)?;
    let q = queue(&mut manager.thread, &manager.env, character).map_err(err)?;
    invoke(&mut manager.thread, &q, "onCompleted", &[a.lua.clone()]).map_err(err)?;
    set(
        &mut manager.thread,
        &a.lua,
        "started",
        Object::Boolean(false),
    )
    .map_err(err)?;
    let snapshot = apply(TimedInventoryRequest::Consume {
        item: a.item,
        portion: requested as f32,
    })?;
    ui.set_snapshot(snapshot)?;
    ui.refresh(manager).map_err(err)?;
    Ok(())
}

/// Original ISDrinkFluidAction.updateEat: the target ratio is relative to
/// the capacity at construction, while DrinkFluid consumes a fraction of
/// CURRENT amount. Use Lua double arithmetic, then cast to Java float.
fn tick_drink(
    ui: &InventoryUi,
    manager: &mut LuaManager,
    multiplier: f32,
    running: bool,
    mut apply: impl FnMut(TimedInventoryRequest) -> Result<InventorySnapshot, String>,
    mut a: Action,
) -> Result<(), String> {
    let err = |e: Throwable| format!("original timed drink: {e:?}");
    let ratio = {
        let s = ui.state.borrow();
        let snap = s.snapshot().map_err(err)?;
        if s.owner(a.item).ok() == Some(snap.player) {
            s.item(a.item)
                .ok()
                .and_then(|i| i.fluid.as_ref())
                .filter(|f| f.eligible && f.amount > 0.0)
                .map(|f| f.filled_ratio)
        } else {
            None
        }
    };
    if running
        || !a.started
        || ratio.is_none()
        || !valid(&mut manager.thread, &a.lua).map_err(err)?
    {
        // Unlike ISEatFoodAction, drinking consumes live on every update.
        // The original stop does not apply an additional fraction.
        return reset(ui, manager, &a.lua).map_err(err);
    }
    a.current_time = (a.current_time + multiplier).max(0.0);
    a.delta = if a.max_time <= 0 {
        1.0
    } else {
        (a.current_time / a.max_time as f32).min(1.0)
    };
    let (start, target) = a.drink_ratios.expect("drink action");
    let filled = f64::from(ratio.expect("validated"));
    let progress = f64::from(a.delta);
    let portion = ((progress * target - (start - filled)) / filled) as f32;
    // Concurrent autoDrink may already have reached the action target.
    // Zero/nonpositive removal cannot restore liquid to the container.
    if portion > 0.0 {
        let snapshot = apply(TimedInventoryRequest::Drink {
            item: a.item,
            portion: portion.min(1.0),
        })?;
        ui.set_snapshot(snapshot)?;
    }
    if a.current_time < a.max_time as f32 {
        ui.state.borrow_mut().timed.current = Some(a);
        return Ok(());
    }
    let character = ui.state.borrow().proxy(Kind::Player).map_err(err)?;
    let q = queue(&mut manager.thread, &manager.env, character).map_err(err)?;
    invoke(&mut manager.thread, &q, "onCompleted", &[a.lua.clone()]).map_err(err)?;
    set(
        &mut manager.thread,
        &a.lua,
        "started",
        Object::Boolean(false),
    )
    .map_err(err)?;
    ui.refresh(manager).map_err(err)?;
    Ok(())
}

fn tick_equipment(
    ui: &InventoryUi,
    manager: &mut LuaManager,
    multiplier: f32,
    moving: bool,
    running: bool,
    mut apply: impl FnMut(TimedInventoryRequest) -> Result<InventorySnapshot, String>,
    mut a: Action,
) -> Result<(), String> {
    let err = |e: Throwable| format!("original equipment action: {e:?}");
    let owned = {
        let s = ui.state.borrow();
        s.owner(a.item).ok() == Some(a.source)
    };
    if !a.started
        || !owned
        || running
        || (moving && a.stop_on_walk)
        || !valid(&mut manager.thread, &a.lua).map_err(err)?
    {
        return reset(ui, manager, &a.lua).map_err(err);
    }
    a.current_time = (a.current_time + multiplier).max(0.0);
    a.delta = if a.max_time <= 0 {
        1.0
    } else {
        (a.current_time / a.max_time as f32).min(1.0)
    };
    if a.current_time < a.max_time as f32 {
        ui.state.borrow_mut().timed.current = Some(a);
        return Ok(());
    }
    let snapshot = apply(TimedInventoryRequest::Equipment {
        item: a.item,
        action: a.equipment.expect("equipment mode"),
    })?;
    ui.set_snapshot(snapshot)?;
    ui.refresh(manager).map_err(err)?;
    let character = ui.state.borrow().proxy(Kind::Player).map_err(err)?;
    let q = queue(&mut manager.thread, &manager.env, character).map_err(err)?;
    invoke(&mut manager.thread, &q, "onCompleted", &[a.lua.clone()]).map_err(err)?;
    set(
        &mut manager.thread,
        &a.lua,
        "started",
        Object::Boolean(false),
    )
    .map_err(err)?;
    Ok(())
}
