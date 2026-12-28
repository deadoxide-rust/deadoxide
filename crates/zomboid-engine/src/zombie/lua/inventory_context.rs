//! Inventory-session capability boundary for original context-menu Lua.
//!
//! Keep original option construction, filtering, labels and callbacks for
//! supported ordinary item transfers. The installed Lua is never changed.
//! Only unavailable feature-group callsites are guarded in a session-local
//! copy of the two original functions; original item/recipe predicates are
//! not changed to pretend the corresponding game data is absent.
use super::*;
use crate::se::krka::kahlua::luaj::compiler::lua_compiler::loadstring;

const SOURCE: &str = "media/lua/client/ISUI/ISInventoryPaneContextMenu.lua";

fn section<'a>(source: &'a str, start: &str, end: &str) -> R<&'a str> {
    let offset = source
        .find(start)
        .ok_or_else(|| unsupported("context menu source start"))?;
    let tail = &source[offset..];
    let end = tail
        .find(end)
        .ok_or_else(|| unsupported("context menu source end"))?;
    Ok(&tail[..end])
}

/// Each exact anchor must match once. Fail closed on source drift rather
/// than silently suppress the wrong code in another game version.
fn guard(source: &mut String, anchor: &str, capability: &str) -> R<()> {
    if !anchor.starts_with("if ") || source.matches(anchor).count() != 1 {
        return Err(unsupported(&format!("context capability anchor {anchor}")));
    }
    // A complete condition may contain an `or`: the capability must gate
    // the entire expression, not just its first operand.
    let replacement = if let Some(condition) = anchor[3..].strip_suffix(" then") {
        format!("if capabilities.{capability} and ({condition}) then")
    } else {
        format!("if capabilities.{capability} and {}", &anchor[3..])
    };
    *source = source.replacen(anchor, &replacement, 1);
    Ok(())
}

pub(super) fn install(manager: &mut LuaManager, state: &Rc<RefCell<State>>) -> R<()> {
    let client = manager
        .statics
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| unsupported("context menu client"))?;
    let bytes = std::fs::read(client.root.join(SOURCE))
        .map_err(|e| Throwable::runtime(format!("original context menu source: {e}")))?;
    let source = rstr(&crate::java::utf8_decode_jdk(&bytes));
    let mut create = section(
        &source,
        "ISInventoryPaneContextMenu.createMenu = function(",
        "ISInventoryPaneContextMenu.createMenuNoItems = function(",
    )?
    .to_owned();
    let mut more = section(
        &source,
        "ISInventoryPaneContextMenu.doMoreContextMenu = function(",
        "ISInventoryPaneContextMenu.doDebugContextMenu = function(",
    )?
    .to_owned();

    // These guards skip *queries/options*, not underlying game state.
    for (anchor, capability) in [
        ("if scriptItem:hasResearchableRecipes() then", "research"),
        ("if not testItem:isNoRecipes(playerObj) then tests.evorecipe", "evolved"),
        ("if #itemsCraft > 0 then", "crafting"),
        ("if instanceof(testItem, \"Food\") then -- Check if it's a recipe", "evolved"),
        ("if c == 1 and tests.researchableRecipes and", "research"),
        ("if c == 1 and tests.scriptChecks and tests.scriptChecks:getUsedInRecipes", "crafting"),
        ("if tests.canBeWrite then", "writing"),
        ("if tests.isPrintMedia then", "media"),
        ("if c == 1 and tests.mediaText then", "media"),
        ("if tests.map then", "maps"),
        ("if tests.brokenObject then", "repair"),
        ("if ((tests.clothing and not tests.clothing:isBroken())", "clothing"),
        ("if tests.clothingItemExtra and not", "clothing_extra"),
        ("if tests.clothing and tests.clothing:getCoveredParts():size() > 0 then","clothing_inspect"),
        ("if tests.clothing and tests.clothing:getWetness() > 15 then","clothing_wring"),
        ("if tests.isWeapon and instanceof(tests.isWeapon, \"HandWeapon\") then","weapon_upgrade"),
        ("if tests.isHandWeapon and tests.isHandWeapon:getExplosionTimer() > 0 then","weapon_upgrade"),
        ("if tests.isHandWeapon and tests.isHandWeapon:canBePlaced() then","weapon_upgrade"),
        ("if tests.isHandWeapon and instanceof(tests.isHandWeapon, \"HandWeapon\") and tests.isHandWeapon:getFireModePossibilities() and tests.isHandWeapon:getFireModePossibilities():size() > 1 then", "ammunition"),
        ("if tests.isHandWeapon and instanceof(tests.isHandWeapon, \"HandWeapon\") then","ammunition"),
        ("if tests.magazine and isInPlayerInventory then", "ammunition"),
        ("if tests.bullet and isInPlayerInventory then", "ammunition"),
        ("if tests.fishingRod ~= nil then", "fishing"),
        ("if tests.makeup then", "makeup"),
        ("if tests.componentOption then", "components"),
        ("if tests.fluidContainer or tests.waterContainer then", "fluid_management"),
    ] { guard(&mut create, anchor, capability)?; }
    guard(&mut more, "if tests.inventoryItem then", "crafting")?;
    guard(
        &mut more,
        "if c == 1 and tests.scriptChecks and tests.scriptChecks:isUsedInBuildRecipes",
        "building",
    )?;

    let weak = Rc::downgrade(state);
    let can_grab = function("InventorySession.canGrab", move |thread, cf, n| {
        if n != 1 {
            return Err(unsupported("context Grab target"));
        }
        let env = thread.get_environment();
        let pane = get(&env, "ISInventoryPane")?;
        let actual = thread.tableget(&pane, &Object::str("getActualItems"))?;
        let Object::Table(items) = thread.call_args(&actual, &[cf.get(0)])? else {
            return Err(unsupported("context Grab items"));
        };
        let state = weak
            .upgrade()
            .ok_or_else(|| unsupported("expired context session"))?;
        let s = state.borrow();
        let snapshot = s.snapshot()?;
        let count = Table::len(&items)?;
        let mut supported = count > 0 && snapshot.square.is_some();
        for index in 1..=count {
            let item = Table::rawget_int(&items, index)?;
            let Some(Kind::Item(id)) = proxy_kind(&item) else {
                return Err(unsupported("context Grab non-item"));
            };
            let owner = s.owner(id)?;
            // Same supported scope as inventory_timed::begin. This is
            // execution capability, not the Java isItemAllowed predicate.
            let c = s.container(owner)?;
            supported &= owner != snapshot.player
                && snapshot.accessible.contains(&owner)
                && !timed::heavy_item(s.item(id)?)
                && !matches!(
                    c.type_name.as_str(),
                    "floor"
                        | "TradeUI"
                        | "inventoryfemale"
                        | "inventorymale"
                        | "microwave"
                        | "stonefurnace"
                        | "trough"
                );
        }
        cf.push(Object::Boolean(supported))
    });
    let weak = Rc::downgrade(state);
    let can_eat = function("InventorySession.canEat", move |thread, cf, n| {
        if n != 1 {
            return Err(unsupported("context Eat target"));
        }
        let env = thread.get_environment();
        let pane = get(&env, "ISInventoryPane")?;
        let actual = thread.tableget(&pane, &Object::str("getActualItems"))?;
        let Object::Table(items) = thread.call_args(&actual, &[cf.get(0)])? else {
            return Err(unsupported("context Eat items"));
        };
        let state = weak
            .upgrade()
            .ok_or_else(|| unsupported("expired context session"))?;
        let s = state.borrow();
        let snapshot = s.snapshot()?;
        let allowed = if Table::len(&items)? > 0 {
            if let Some(Kind::Item(id)) = proxy_kind(&Table::rawget_int(&items, 1)?) {
                s.owner(id).ok() == Some(snapshot.player)
                    && s.item(id)?.food.as_ref().is_some_and(|f| f.eligible)
                    && snapshot.context.food_eaten < 3
                    && snapshot.square.is_some()
                    && s.timed.current.is_none()
            } else {
                false
            }
        } else {
            false
        };
        cf.push(Object::Boolean(allowed))
    });
    let weak = Rc::downgrade(state);
    let can_drink = function("InventorySession.canDrink", move |_, cf, n| {
        if n != 1 {
            return Err(unsupported("context Drink target"));
        }
        let state = weak
            .upgrade()
            .ok_or_else(|| unsupported("expired context session"))?;
        let s = state.borrow();
        let snap = s.snapshot()?;
        let allowed = match proxy_kind(&cf.get(0)) {
            Some(Kind::Item(id)) => {
                s.owner(id).ok() == Some(snap.player)
                    && s.item(id)?
                        .fluid
                        .as_ref()
                        .is_some_and(|f| f.eligible && f.amount > 0.0)
                    && snap.context.food_eaten < 3
                    && snap.square.is_some()
                    && s.timed.current.is_none()
            }
            _ => false,
        };
        cf.push(Object::Boolean(allowed))
    });
    let weak = Rc::downgrade(state);
    let can_equip = function("InventorySession.canEquip", move |thread, cf, n| {
        if n != 2 {
            return Err(unsupported("equipment menu args"));
        }
        let env = thread.get_environment();
        let pane = get(&env, "ISInventoryPane")?;
        let actual = thread.tableget(&pane, &Object::str("getActualItems"))?;
        let Object::Table(items) = thread.call_args(&actual, &[cf.get(0)])? else {
            return Err(unsupported("equipment selection"));
        };
        let mode = str_obj(&cf.get(1))?;
        let state = weak
            .upgrade()
            .ok_or_else(|| unsupported("expired equipment session"))?;
        let s = state.borrow();
        let snap = s.snapshot()?;
        let allowed = Table::len(&items)? == 1
            && if let Some(Kind::Item(id)) = proxy_kind(&Table::rawget_int(&items, 1)?) {
                let i = s.item(id)?;
                s.owner(id).ok() == Some(snap.player)
                    && s.timed.current.is_none()
                    && match mode.as_str() {
                        "wear" => i.wear_location.is_some() && i.condition > 0,
                        "unequip" => {
                            snap.context.primary_hand == Some(id)
                                || snap.context.secondary_hand == Some(id)
                                || snap.context.worn.iter().any(|(_, i)| *i == id)
                        }
                        _ => i.hand_equip_eligible,
                    }
            } else {
                false
            };
        cf.push(Object::Boolean(allowed))
    });
    let code = format!(
        r#"
local canGrab, canEat, canDrink, canEquip = ...
local capabilities = {{
    crafting=false, building=false, research=false, evolved=false,
    writing=false, media=false, maps=false, repair=false,
    reading=false, clothing=true, clothing_extra=false, clothing_inspect=false, clothing_wring=false, weapon_upgrade=false, ammunition=false, fishing=false,
    makeup=false, components=false, fluid_management=false,
}}
{create}
{more}

-- Keep the original context menu class and its option allocator. Only
-- during this inventory createMenu call do we disable unsupported actions.
-- An absent onSelect plus notAvailable prevents execution even through
-- a caller that does not check the disabled flag.
local constructing = false
local originalAlloc = ISContextMenu.allocOption
local originalCreate = ISInventoryPaneContextMenu.createMenu
local originalLiterature = ISInventoryPaneContextMenu.doLiteratureMenu
-- Keep the original onEatItems selection and ISEatFoodAction constructor.
-- Skip only transfer, masks and container-return branches for already
-- carried, validated food in the naked single-player scope.
ISInventoryPaneContextMenu.eatItem = function(item, percentage, player, openingRecipe, eatPercentage)
    if openingRecipe or not canEat({{item}}) then return end
    ISTimedActionQueue.add(ISEatFoodAction:new(getSpecificPlayer(player), item, percentage))
end
-- Same original carried/no-mask branch of onDrinkFluid, excluding
-- transfer, opening crafts, equipment and return-to-container actions.
ISInventoryPaneContextMenu.onDrinkFluid = function(item, percent, playerObj, openingRecipe, realItem)
    if openingRecipe or not canDrink(item) then return end
    ISTimedActionQueue.add(ISDrinkFluidAction:new(playerObj, item, percent))
end
-- Original Wear option/callback; omit the unported defense comparison
-- tooltip rather than supply fabricated insulation/protection values.
ISInventoryPaneContextMenu.doWearClothingMenu = function(player, clothing, items, context)
    if canEquip(items, "wear") then
        context:addOption(getText("ContextMenu_Wear"), items, ISInventoryPaneContextMenu.onWearItems, player)
    end
end
local function supportedAction(action, target)
    if action == ISInventoryPaneContextMenu.OnPrimaryWeapon or action == ISInventoryPaneContextMenu.OnSecondWeapon or action == ISInventoryPaneContextMenu.OnTwoHandsEquip then return canEquip(target,"hand") end
    if action == ISInventoryPaneContextMenu.onUnEquip then return canEquip(target,"unequip") end
    if action == ISInventoryPaneContextMenu.onWearItems then return canEquip(target,"wear") end
    if action == ISInventoryPaneContextMenu.onDrinkFluid then return canDrink(target) end
    if action == ISInventoryPaneContextMenu.onEatItems then return canEat(target) end
    local grab = action == ISInventoryPaneContextMenu.onGrabItems
        or action == ISInventoryPaneContextMenu.onGrabOneItems
        or action == ISInventoryPaneContextMenu.onGrabHalfItems
    return grab and canGrab(target)
end
local function disabledName(name)
    return name .. " (unavailable in this build)"
end
ISContextMenu.allocOption = function(self, name, target, onSelect, ...)
    if constructing and onSelect ~= nil and not supportedAction(onSelect, target) then
        local option = originalAlloc(self, disabledName(name), target, nil, ...)
        option.notAvailable = true
        return option
    end
    return originalAlloc(self, name, target, onSelect, ...)
end
ISInventoryPaneContextMenu.doLiteratureMenu = function(context, items, player)
    if not constructing or capabilities.reading then
        return originalLiterature(context, items, player)
    end
    -- Reading light and the read timed action are unavailable. Never
    -- call tooDarkToRead with a guessed light or present a usable Read.
    local option = context:addOption(disabledName(getText("ContextMenu_Read")))
    option.notAvailable = true
end
ISInventoryPaneContextMenu.createMenu = function(...)
    local previous = constructing
    constructing = true
    local ok, result = pcall(originalCreate, ...)
    constructing = previous
    if not ok then error(result) end
    return result
end
"#
    );
    let files = manager.platform.compile_files.borrow().clone();
    let closure = loadstring(
        &code.encode_utf16().collect::<Vec<_>>(),
        Some("InventorySessionContextCapabilities"),
        manager.env.clone(),
        &files,
    )?;
    let result = manager.thread.pcall_args(
        &Object::Closure(closure),
        &[can_grab, can_eat, can_drink, can_equip],
    )?;
    if !matches!(result.first(), Some(Object::Boolean(true))) {
        return Err(Throwable::runtime(format!(
            "context capability install: {}",
            result
                .get(1)
                .map(Object::java_to_string)
                .unwrap_or_default()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_gates_both_fluid_menu_branches() {
        let mut source =
            "if tests.fluidContainer or tests.waterContainer then\n    openMenu()\nend".to_owned();
        guard(
            &mut source,
            "if tests.fluidContainer or tests.waterContainer then",
            "fluid_management",
        )
        .unwrap();
        assert_eq!(source, "if capabilities.fluid_management and (tests.fluidContainer or tests.waterContainer) then\n    openMenu()\nend");
    }
}
