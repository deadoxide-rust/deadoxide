-- luacraft: the crafting screen (HandcraftLogic, CraftRecipeManager, ISHandcraftAction and the window itself), run by
-- the original game and by the port on the same saved player (LuaItemsProbe). Every line goes through emit(); a call
-- that fails prints ERR on both sides (its message is not compared).
local p = getSpecificPlayer(0)
local inv = p:getInventory()

local function name(o)
    if o == nil then return "nil" end
    if instanceof(o, "InventoryItem") then return o:getFullType() end
    if instanceof(o, "CraftRecipe") or instanceof(o, "Item") then return o:getName() end
    if type(o) == "number" then return string.format("%.4f", o) end
    return tostring(o)
end
local failures = false
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
    if not ok and failures then print("ERR " .. label .. ": " .. tostring(v)) end
    return ok and v or nil
end
local function names(list, limit)
    if not list then return "nil" end
    local out, n = "", list:size()
    for i = 0, math.min(n, limit or 1000) - 1 do out = out .. (i > 0 and "," or "") .. name(list:get(i)) end
    return "[" .. n .. "] " .. out
end
local function state(it)
    local out = it:getFullType() .. "/" .. it:getCurrentUses() .. "/" .. it:getCondition() .. "/" .. it:getName()
    if it:hasSharpness() then out = out .. "/s" .. name(it:getSharpness()) end
    if it:getFluidContainer() then out = out .. "/f" .. name(it:getFluidContainer():getAmount()) end
    if instanceof(it, "Food") then out = out .. "/h" .. name(it:getHungerChange()) .. "/a" .. name(it:getAge()) end
    if it:isFavorite() then out = out .. "/fav" end
    return out
end
local function containers()
    local c = ArrayList.new()
    c:add(inv)
    for i = 0, inv:getItems():size() - 1 do
        local it = inv:getItems():get(i)
        if instanceof(it, "InventoryContainer") then c:add(it:getInventory()) end
    end
    return c
end
-- what the player carries, one count per state
local function things()
    local count = {}
    local all = containers()
    for k = 0, all:size() - 1 do
        local items = all:get(k):getItems()
        for i = 0, items:size() - 1 do
            local s = k .. ":" .. state(items:get(i))
            count[s] = (count[s] or 0) + 1
        end
    end
    return count
end
local function changes(before, after)
    local keys, seen = {}, {}
    for k in pairs(before) do if not seen[k] then seen[k] = true table.insert(keys, k) end end
    for k in pairs(after) do if not seen[k] then seen[k] = true table.insert(keys, k) end end
    table.sort(keys)
    local out = ""
    for _, k in ipairs(keys) do
        local d = (after[k] or 0) - (before[k] or 0)
        if d ~= 0 then out = out .. " " .. (d > 0 and "+" or "") .. d .. "x" .. k end
    end
    return out
end
local QUERY = "InHandCraft;AnySurfaceCraft"

emit("== loaded")
reseed()
try("dark", function() return p:tooDarkToRead() end)
local l = HandcraftLogic.new(p, nil, nil)
try("containers", function() return l:setContainers(containers()) end)
try("containers again", function() return l:setContainers(containers()) end)
l:setRecipes(CraftRecipeManager.queryRecipes(QUERY))
local function list(title, logic)
    local all = logic:getRecipeList():getAllRecipes()
    emit(title .. " recipes " .. all:size() .. " nodes " .. logic:getRecipeList():getNodes():size() .. " first "
        .. name(logic:getRecipeList():getFirstRecipe()) .. " selected " .. name(logic:getRecipe()))
    return all
end
local function info(logic, r)
    local ci = logic:getCachedRecipeInfo(r)
    return tostring(ci:isValid()) .. " " .. tostring(ci:isCanPerform()) .. " " .. tostring(ci:isAvailable())
end
local all = list("dark", l)
for i = 0, all:size() - 1 do
    local r = all:get(i)
    emit(i .. " " .. r:getName() .. " [" .. r:getTranslationName() .. "] " .. r:getCategory() .. " " .. info(l, r))
end

emit("== lit")
local torch = inv:AddItem("Base.HandTorch")
try("torch on", function() torch:setActivated(true) p:setSecondaryHandItem(torch) return p:tooDarkToRead() end)
l = HandcraftLogic.new(p, nil, nil)
l:setContainers(containers())
l:setRecipes(CraftRecipeManager.queryRecipes(QUERY))
all = list("lit", l)
for i = 0, all:size() - 1 do
    local r = all:get(i)
    emit(i .. " " .. r:getName() .. " " .. info(l, r))
end

emit("== every recipe, its lines and what the player's things satisfy")
local inputFlags = { "allowDestroyedItem", "allowFrozenItem", "allowRottenItem", "dontAllowFrozenItem", "hasConsumeFromItem",
    "hasCreateToItem", "isAcceptsAnyItem", "isAutomationOnly", "isCanBeDoneFromFloor", "isCookedFoodItem", "isDamaged", "isEmpty",
    "isEmptyContainer", "isFull", "isHeadPart", "isItemCount", "isKeep", "isNotDull", "isNotWorn", "isSharpenable", "isTool",
    "isUncookedFoodItem", "isUndamaged", "isVariableAmount", "isWholeFoodItem", "isWorn", "mayDegrade", "mayDegradeLight",
    "mayDegradeVeryLight", "mayDegradeHeavy", "notEmpty", "notFull", "sharpnessCheck", "isExclusive", "isDestroy" }
local recipeFlags = { "canBeDoneInDark", "isAllowBatchCraft", "isAnySurfaceCraft", "isCanBeDoneFromFloor", "isCanWalk",
    "isInHandCraftCraft", "isUsesTools", "needToBeLearn", "requiresSpecificWorkstation" }
local function bits(o, list)
    local out = ""
    for i, f in ipairs(list) do if o[f](o) then out = out .. "," .. f end end
    return out
end
local function input(logic, r, s, prefix)
    local out = prefix .. r:getIndexForIO(s) .. " " .. tostring(s:getResourceType()) .. " " .. name(s:getAmount()) .. " "
        .. name(s:getMaxAmount()) .. " " .. s:getIntAmount() .. " " .. s:getIntMaxAmount() .. " " .. bits(s, inputFlags) .. " items "
        .. names(s:getPossibleInputItems(), 4) .. " fluids " .. names(s:getPossibleInputFluids(), 6) .. " energies "
        .. names(s:getPossibleInputEnergies()) .. " satisfied " .. tostring(logic:isInputSatisfied(s)) .. " count " .. logic:getInputCount(s)
        .. " uses " .. name(logic:getInputUses(s)) .. " items " .. names(logic:getSatisfiedInputItems(s))
    emit(out)
end
local function describe(logic, r)
    local out = r:getName() .. " time " .. r:getTime() .. "/" .. r:getTime(p) .. " inputs " .. r:getInputCount() .. " skills "
        .. r:getRequiredSkillCount() .. " " .. bits(r, recipeFlags) .. " tags " .. names(r:getTags()) .. " tooltip " .. name(r:getTooltip())
        .. " menu " .. name(r:getOnAddToMenu()) .. " icon " .. (r:getIconTexture() and r:getIconTexture():getName() or "nil")
    for i = 0, r:getRequiredSkillCount() - 1 do
        local k = r:getRequiredSkill(i)
        out = out .. " " .. tostring(k:getPerk()) .. ":" .. k:getLevel() .. tostring(CraftRecipeManager.hasPlayerRequiredSkill(k, p))
    end
    emit(out .. " " .. tostring(r:characterHasRequiredSkills(p)) .. " " .. tostring(CraftRecipeManager.hasPlayerLearnedRecipe(r, p)) .. " "
        .. tostring(r:couldBenefitFromRecipeAtHand(p)))
    local a = r:getTimedActionScript()
    if a then
        emit("  action " .. a:getFullType() .. " " .. a:getName() .. " " .. a:getTime() .. " " .. name(a:getActionAnim()) .. " "
            .. name(a:getAnimVarKey()) .. " " .. name(a:getAnimVarVal()) .. " " .. name(a:getSound()) .. " " .. name(a:getCompletionSound())
            .. " " .. tostring(a:getSoundTime()) .. " " .. tostring(a:getMetabolics()) .. " " .. tostring(a:isFaceObject())
            .. tostring(a:isCantSit()) .. tostring(a:hasMuscleStrain()))
    end
    for i = 0, r:getInputs():size() - 1 do
        local s = r:getInputs():get(i)
        input(logic, r, s, "  input ")
        if s:hasConsumeFromItem() then
            input(logic, r, s:getConsumeFromItemScript(), "    minus ")
            emit("    fluids " .. names(logic:getSatisfiedInputFluids(s:getConsumeFromItemScript())) .. " residual "
                .. name(logic:getResidualFluidFromInput(s:getConsumeFromItemScript())))
        end
        if s:getCreateToItemScript() then
            local o = s:getCreateToItemScript()
            emit("    plus " .. tostring(o:getResourceType()) .. " " .. name(o:getAmount()) .. " " .. names(o:getPossibleResultFluids()))
        end
    end
    for i = 0, r:getOutputs():size() - 1 do
        local o = r:getOutputs():get(i)
        emit("  output " .. r:getIndexForIO(o) .. " " .. tostring(o:getResourceType()) .. " " .. name(o:getAmount()) .. " "
            .. name(o:getMaxAmount()) .. " " .. o:getIntAmount() .. " " .. o:getIntMaxAmount() .. " " .. tostring(o:isVariableAmount())
            .. tostring(o:isAutomationOnly()) .. " items " .. names(o:getPossibleResultItems()) .. " fluids "
            .. names(o:getPossibleResultFluids()) .. " result " .. name(o:getOutputMapper() and o:getOutputMapper():getOutputItem(logic:getRecipeData(), true)))
    end
    out = "  perform " .. tostring(logic:canPerformCurrentRecipe()) .. " " .. tostring(logic:cachedCanPerformCurrentRecipe()) .. " all "
        .. tostring(logic:areAllInputItemsSatisfied()) .. " workstation " .. tostring(logic:hasRequiredWorkstation()) .. " count "
        .. logic:getPossibleCraftCount(true) .. " ratio " .. name(logic:getVariableInputRatio()) .. " hands " .. name(logic:getModelHandOne())
        .. " " .. name(logic:getModelHandTwo()) .. " inputs " .. names(logic:getRecipeData():getAllInputItems())
    emit(out)
    local nodes = logic:getInputItemNodes()
    out = "  nodes"
    for i = 0, nodes:size() - 1 do
        local n = nodes:get(i)
        out = out .. " " .. n:getName() .. "@" .. r:getIndexForIO(n:getFirstMatchedInputScript()) .. "x" .. n:getItems():size()
            .. (n:isTool() and "T" or "") .. (n:isKeep() and "K" or "") .. (n:isItemCount() and "C" or "")
    end
    emit(out)
end
for i = 0, all:size() - 1 do
    local r = all:get(i)
    local ok = pcall(function() l:setRecipe(r) describe(l, r) end)
    if not ok then emit(r:getName() .. " ERR") if failures then print("ERR " .. r:getName()) end end
end

emit("== filters and sorting")
local cats = l:getCategoryList()
emit("categories " .. names(cats))
local events = {}
local e = HandcraftLogic.new(p, nil, nil)
for _, k in ipairs({ "onRecipeChanged", "onStartCraft", "onStopCraft", "onShowManualSelectChanged", "onRebuildInputItemNodes",
    "onManualSelectChanged", "onInputsChanged", "onUpdateRecipeList", "onSetRecipeList", "onUpdateContainers", "onNothing" }) do
    e:addEventListener(k, function(target, a) table.insert(events, k .. ":" .. tostring(target.id) .. ":" .. (instanceof(a, "CraftRecipe") and name(a) or type(a))) end,
        { id = 7 })
end
e:addEventListener("onInputsChanged", function(a) table.insert(events, "plain:" .. type(a)) end)
local function fired(title)
    emit(title .. " events " .. table.concat(events, " "))
    events = {}
end
e:setContainers(containers())
fired("setContainers")
e:setRecipes(CraftRecipeManager.queryRecipes(QUERY))
fired("setRecipes")
local function filter(f, c)
    local ok = pcall(function() e:filterRecipeList(f, c) end)
    emit("filter " .. tostring(f) .. " | " .. tostring(c) .. " " .. (ok and names(e:getRecipeList():getAllRecipes(), 25) or "ERR"))
    fired("filter")
end
for i = 0, cats:size() - 1 do filter(nil, cats:get(i)) end
for _, f in ipairs({ "saw", "cut", "open box", "nails box", "make a", "s", "zzz", "Water", "!base.plank-@-InputName", "plank-@-InputName",
    "water-@-InputName", "nails-@-OutputName", "!base.nails-@-OutputName", "bleach-@-OutputName", "@project", "@nothing", "$inhand", "$zzz",
    "", " ", "carve long stick", "stick long" }) do
    filter(f)
    filter(f, "Miscellaneous")
end
p:getModData()["recipeFavourite:SawLogs"] = true
p:getModData()["recipeFavourite:RipClothing"] = true
filter(nil, "*")
filter(nil, nil)
for _, m in ipairs({ "LastUsed", "MostUsed", "RecipeName", "Other" }) do
    e:setRecipeSortMode(m)
    e:sortRecipeList()
    emit("sort " .. m .. " " .. e:getRecipeSortMode() .. " " .. names(e:getRecipeList():getAllRecipes(), 12))
    fired("sort")
end
local copy = ArrayList.new()
for _, f in ipairs({ "saw", "$inhand", "$any", "@project", "", "@x" }) do
    try("manager filter " .. f, function() return names(CraftRecipeManager.filterRecipeList(f, copy), 12) end)
end
for _, q in ipairs({ "*", "InHandCraft", "AnySurfaceCraft", "anysurfacecraft;inhandcraft", "InHandCraft-Cooking", "-InHandCraft", "Outdoors", "NoSuchTag" }) do
    try("query " .. q, function() return names(CraftRecipeManager.queryRecipes(q), 6) end)
end
for i = 0, e:getRecipeList():getNodes():size() - 1 do
    local n = e:getRecipeList():getNodes():get(i)
    if n:getType() == CraftRecipeListNodeType.GROUP then
        emit("group " .. n:getTitle() .. " " .. tostring(n:getGroup()) .. " " .. n:getGroup():getTranslationName() .. " " .. tostring(n:getExpandedState())
            .. " " .. n:getChildren():size()) -- its icon is a loose PNG: no texture without OpenGL
        for k = 1, 4 do n:toggleExpandedState() emit("toggle " .. tostring(n:getExpandedState())) end
        n:setExpandedState(CraftRecipeListNodeExpandedState.CLOSED)
        emit("state " .. tostring(n:getExpandedState()) .. " parent " .. tostring(n:getChildren():get(0):getParent() == n) .. " " .. n:getChildren():get(0):getTitle())
    end
end

emit("== inputs by hand")
local function recipe(k) return ScriptManager.instance:getCraftRecipe(k) end
try("manual", function() e:setManualSelectInputs(true) return e:isManualSelectInputs() end)
fired("manual")
try("show", function() e:setShowManualSelectInputs(true) return e:shouldShowManualSelectInputs() end)
fired("show")
for i = 0, all:size() - 1 do
    local r = all:get(i)
    local ok = pcall(function()
        e:setRecipe(r)
        if not e:areAllInputItemsSatisfied() then return end
        local out = r:getName() .. " count " .. e:getPossibleCraftCount(false)
        for k = 0, r:getInputs():size() - 1 do
            local s = r:getInputs():get(k)
            local mine = e:getManualInputsFor(s, ArrayList.new())
            out = out .. " | " .. names(mine)
            if s:getResourceType() == ResourceType.Item then
                out = out .. " multi " .. names(e:getMulticraftConsumedItemsFor(s, ArrayList.new()))
            end
            if mine:size() > 0 then
                local it = mine:get(0)
                out = out .. " remove " .. tostring(e:removeInputItem(it)) .. tostring(e:areAllInputItemsSatisfied()) .. tostring(e:canPerformCurrentRecipe())
                    .. " offer " .. tostring(e:offerInputItem(it)) .. tostring(e:offerInputItem(it)) .. tostring(e:areAllInputItemsSatisfied())
                    .. " set " .. tostring(e:setManualInputsFor(s, mine)) .. names(e:getManualInputsFor(s, ArrayList.new()))
                    .. " first " .. name(e:getRecipeData():getFirstManualInputFor(s))
            end
        end
        for _, ratio in ipairs({ 1, 2, 5 }) do
            e:setTargetVariableInputRatio(ratio)
            e:autoPopulateInputs()
            out = out .. " ratio " .. ratio .. " " .. tostring(e:canPerformCurrentRecipe()) .. name(e:getVariableInputRatio()) .. "x"
                .. e:getRecipeData():getAllInputItems():size()
        end
        emit(out .. " can " .. tostring(e:canPerformCurrentRecipe()))
        e:clearManualInputs()
        emit("  cleared " .. tostring(e:canPerformCurrentRecipe()) .. " " .. names(e:getRecipeData():getAllInputItems()))
    end)
    if not ok then emit(r:getName() .. " ERR") if failures then print("ERR manual " .. r:getName()) end end
end
events = {}
e:refresh()
fired("refresh")
try("filter script", function() local s = recipe("SawLogs"):getInputs():get(0) e:setManualSelectInputScriptFilter(s) return e:getManualSelectInputScriptFilter() == s end)
fired("filter script")
e:setSelectedRecipeStyle("grid")
e:setLastManualInputMode(true)
local again = HandcraftLogic.new(p, nil, nil)
emit("kept " .. name(again:getSelectedRecipeStyle()) .. " " .. again:getRecipeSortMode() .. " " .. tostring(again:isManualSelectInputs()) .. " "
    .. tostring(p:getModData().handcraftLastRecipe) .. " " .. HandcraftLogic.getFavouriteModDataString(recipe("SawLogs")))
e:setLastManualInputMode(false)

emit("== crafting")
local function learn(r)
    if r:needToBeLearn() then p:learnRecipe(r:getName()) end
    for i = 0, r:getRequiredSkillCount() - 1 do
        local k = r:getRequiredSkill(i)
        while p:getPerkLevel(k:getPerk()) < k:getLevel() do p:LevelPerk(k:getPerk()) end
    end
end
-- the pack is over its weight: without this the results go to a square of the map, which this save has not loaded
Actions.addOrDropItem = function(chr, item) chr:getInventory():AddItem(item) end
local function craft(r, ratio)
    local before = things()
    local logic = HandcraftLogic.new(p, nil, nil)
    logic:setManualSelectInputs(true)
    logic:setContainers(containers())
    logic:setRecipe(r)
    if ratio then logic:setTargetVariableInputRatio(ratio) logic:autoPopulateInputs() end
    if not logic:canPerformCurrentRecipe() then return false end
    reseed()
    local data = logic:getRecipeData()
    local a = ISHandcraftAction.FromLogic(logic)
    a.action = { setActionAnim = function() end, setOverrideHandModels = function() end, setOverrideHandModelsString = function() end,
        getJobDelta = function() return 0.5 end, setTime = function() end, forceComplete = function() end, forceStop = function() end }
    a.setActionAnim = function(_, k) emit("  anim " .. tostring(k)) end
    a.setAnimVariable = function(_, k, v) emit("  variable " .. tostring(k) .. " " .. tostring(v)) end
    a.setOverrideHandModels = function(_, one, two) emit("  models " .. name(one) .. " " .. name(two)) end
    emit("craft " .. r:getName() .. " valid " .. tostring(a:isValid()) .. " time " .. name(a.maxTime) .. " walk " .. tostring(a.stopOnWalk))
    logic:startCraftAction(a)
    a:start()
    a:performRecipe()
    logic:stopCraftAction()
    local d = a.logic:getRecipeData()
    local made = ArrayList.new()
    a.logic:getCreatedOutputItems(made)
    emit("  made " .. names(made, 5) .. " consumed " .. names(d:getAllConsumedItems()) .. " put back " .. names(d:getAllPutBackInputItems()))
    local last, same = nil, 0
    for i = 0, made:size() do
        local line = i < made:size() and state(made:get(i)) .. " weight " .. name(made:get(i):getActualWeight()) or nil
        if line == last then same = same + 1
        else
            if last then emit("  " .. same .. "x " .. last) end
            last, same = line, 1
        end
    end
    local ok, after = pcall(things)
    emit("  changes" .. (ok and changes(before, after) or " ERR"))
    emit("  hands " .. name(p:getPrimaryHandItem()) .. " " .. name(p:getSecondaryHandItem()))
    return true
end
for i = 0, all:size() - 1 do
    local r = all:get(i)
    local ok, v = pcall(function() learn(r) return craft(r, i % 3 == 1 and 2 or nil) end)
    if not ok then
        emit(r:getName() .. " ERR")
        if failures then print("ERR craft " .. r:getName() .. ": " .. tostring(v)) end
    end
    if not p:getSecondaryHandItem() then p:setSecondaryHandItem(torch) end
end

emit("== muscle strain")
for _, r in ipairs({ "SawLogs", "KnitBalaclavaFace", "MakeBarbedWire", "MakeBucketOfClayCement" }) do
    try(r, function()
        local a = recipe(r):getTimedActionScript()
        local parts, out = p:getBodyDamage():getBodyParts(), {}
        -- a skill over 2 takes stiffness away
        for i = 0, parts:size() - 1 do parts:get(i):setStiffness(50) end
        for _ = 1, 30 do a:applyMuscleStrain(p) end
        for i = 0, parts:size() - 1 do table.insert(out, string.format("%.5f", parts:get(i):getStiffness())) end
        return tostring(a:hasMuscleStrain()) .. " " .. table.concat(out, " ")
    end)
end
emit("== history")
local h = HandcraftLogic.new(p, nil, nil)
h:setContainers(containers())
for _, m in ipairs({ "LastUsed", "MostUsed", "RecipeName" }) do
    h:setRecipeSortMode(m)
    h:setRecipes(CraftRecipeManager.queryRecipes(QUERY))
    emit("sort " .. m .. " " .. names(h:getRecipeList():getAllRecipes(), 40))
end

emit("== the window")
ISInventoryPaneContextMenu.getContainers = function() return containers() end
local function walk(o, depth)
    local text = o.title or o.name or o.text
    emit(string.rep(" ", depth) .. tostring(o.Type) .. " " .. name(o:getX()) .. " " .. name(o:getY()) .. " " .. name(o:getWidth()) .. " "
        .. name(o:getHeight()) .. " " .. tostring(o:getIsVisible()) .. " " .. (type(text) == "string" and text or ""))
    local kids = {}
    for _, k in pairs(o:getChildren() or {}) do table.insert(kids, k) end
    table.sort(kids, function(a, b) return a.ID < b.ID end)
    for _, k in ipairs(kids) do walk(k, depth + 1) end
end
try("open", function() ISEntityUI.OpenHandcraftWindow(p, nil) return ISEntityUI.IsWindowOpen(0, "HandcraftWindow") ~= nil end)
local w = try("window", function() return ISEntityUI.GetWindowInstance(0, "HandcraftWindow"):getWidth() end) and ISEntityUI.GetWindowInstance(0, "HandcraftWindow")
if w then
    pcall(function() walk(w, 0) end)
    local panel = w.handCraftPanel
    for _, k in ipairs({ "SawLogs", "RipClothing", "OpenCannedFood", "MakeCampfireKit" }) do
        try("select " .. k, function() panel.logic:setRecipe(recipe(k)) return panel.logic:getRecipe() end)
        pcall(function() walk(panel.recipePanel, 1) end)
    end
    try("manual", function() panel.logic:setShowManualSelectInputs(true) return panel.logic:shouldShowManualSelectInputs() end)
    pcall(function() walk(w, 0) end)
    try("grid", function() panel:setRecipeListMode(false) return true end)
    try("filter", function() panel:setRecipeFilter("saw", nil) return names(panel.logic:getRecipeList():getAllRecipes()) end)
    try("update", function() w:update() panel:update() return true end)
    try("prerender", function() w:prerender() return true end)
    try("close", function() w:close() return true end)
end

-- What a new item is made with: colours, names, uses, parts, fluids and the script's OnCreate, each from fresh generators.
emit("== new items")
-- the fresh generators would give the ids of things already there
for i = inv:getItems():size() - 1, 0, -1 do inv:Remove(inv:getItems():get(i)) end
emit("left " .. inv:getItems():size())
local function num(v) return string.format("%.4f", v) end
local function made(name)
    reseed()
    local i = inv:AddItem(name)
    if not i then return "nil" end
    local out = { i:getID(), i:getName(), i:getCondition(), i:getCurrentUses(), i:getActualWeight(), i:getR(), i:getG(), i:getB() }
    if i:hasSharpness() then table.insert(out, "sharp " .. num(i:getSharpness())) end
    if i:hasHeadCondition() then table.insert(out, "head " .. num(i:getHeadCondition())) end
    local c = i:getFluidContainer()
    if c then
        local p = c:getPrimaryFluid()
        table.insert(out, "fluid " .. num(c:getAmount()) .. " " .. (p and p:getFluidTypeString() or "-"))
    end
    inv:Remove(i)
    for k, v in ipairs(out) do out[k] = type(v) == "number" and num(v) or tostring(v) end
    return table.concat(out, " | ")
end
for name in string.gmatch([[Base.Dress_Normal Base.Tshirt_EMD Base.Shirt_FormalTINT Base.Bag_DuffelBagTINT Base.Hat_ImprovisedGasMask
    Base.Lipstick Base.FabricRoll_Cotton Base.PopBottleRare Base.PopBottle Base.Pop Base.Pop2 Base.WaterBottle Base.Bag_HydrationBackpack
    Base.IDcard_Male Base.IDcard_Female Base.Necklace_DogTag Base.Ring_Left_MiddleFinger_Signet Base.RedearSunfish Base.Bass
    Base.CraftedFishingRod Base.Chum Base.Axe Base.HuntingKnife Base.Screwdriver Base.Thread Base.Pistol Base.Pocketwatch
    Base.Toolbox Base.KeyRing Base.Plank Base.Hammer Base.Battery Base.Lighter Base.Apple Base.TinnedBeans]], "%S+") do
    try(name, function() return made(name) end)
end
