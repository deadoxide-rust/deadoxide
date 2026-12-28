-- luabuild: the building window (BuildLogic, SpriteConfigManager, the entities' recipes and the window itself), run by the
-- original game and by the port on the same saved player (LuaItemsProbe). Every line goes through emit(); a call that
-- fails prints ERR on both sides (its message is not compared).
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
local function bool(o, list)
    local out = ""
    for _, f in ipairs(list) do if o[f](o) then out = out .. "," .. f end end
    return out
end

emit("== loaded")
reseed()
local torch = inv:AddItem("Base.HandTorch")
torch:setActivated(true)
p:setSecondaryHandItem(torch)

emit("== what the scripts can build")
local infos = SpriteConfigManager.GetObjectInfoList()
emit("objects " .. infos:size())
local function face(f)
    local out = f:getFaceName() .. " " .. f:getWidth() .. "x" .. f:getHeight() .. "x" .. f:getzLayers() .. " master " .. f:getMasterX() .. ","
        .. f:getMasterY() .. "," .. f:getMasterZ() .. bool(f, { "isMasterSet", "isMultiSquare" }) .. " " .. name(f:getMasterTileInfo():getSpriteName())
    for z = 0, f:getzLayers() - 1 do
        for x = 0, f:getWidth() - 1 do
            for y = 0, f:getHeight() - 1 do
                local t = f:getTileInfo(x, y, z)
                out = out .. " | " .. t:getX() .. t:getY() .. t:getZ() .. " " .. name(t:getSpriteName()) .. bool(t, { "isMaster", "isEmpty", "isBlocking" })
                    .. " " .. t:getMasterOffsetX() .. "," .. t:getMasterOffsetY() .. "," .. t:getMasterOffsetZ()
                if t:getSpriteName() then
                    out = out .. tostring(f:getTileInfoForSprite(t:getSpriteName()) == t)
                end
            end
        end
    end
    return out
end
for i = 0, infos:size() - 1 do
    local o = infos:get(i)
    local s = o:getScript()
    emit(i .. " " .. o:getName() .. " " .. tostring(o:getRecipe() ~= nil) .. bool(o, { "isSingleFace", "canRotate" }) .. " same "
        .. tostring(SpriteConfigManager.GetObjectInfo(o:getName()) == o) .. " tiles " .. names(s:getAllTileNames()))
    emit("  script " .. s:getName() .. " " .. name(s:getParent():getName()) .. " health " .. s:getHealth() .. " " .. s:getSkillBaseHealth() .. " bonus "
        .. s:getBonusHealth() .. " corner " .. name(s:getCornerSprite()) .. " break " .. name(s:getBreakSound()) .. " light " .. s:getLightRadius() .. " "
        .. name(s:getLightsourceItem()) .. " " .. name(s:getLightsourceFuel()) .. " " .. names(s:getLightsourceTagItem()) .. " stages "
        .. names(s:getPreviousStages()) .. " create " .. name(s:getOnCreate()) .. " valid " .. name(s:getOnIsValid()) .. " "
        .. bool(s, { "isProp", "getIsThumpable", "getCanBePadlocked", "getDontNeedFrame", "getNeedWindowFrame", "getNeedToBeAgainstWall", "isPole", "isMultiTile", "isValid" }))
    for _, k in ipairs({ "n", "w", "s", "e", "n_open", "w_open", "single", "zzz" }) do
        local f = o:getFace(k)
        if f then try("  face " .. k, function() return face(f) end) end
    end
end
for _, k in ipairs({ "carpentry_01_24", "zzz" }) do
    try("sprite " .. k, function() local o = SpriteConfigManager.getObjectInfoFromSprite(k) return o and o:getName() end)
end
try("no object", function() return SpriteConfigManager.GetObjectInfo("NoSuchThing") end)

emit("== recipes")
local l = BuildLogic.new(p, nil, nil)
local every = l:getAllBuildableRecipes()
emit("recipes " .. every:size())
for i = 0, every:size() - 1 do
    local r = every:get(i)
    emit(i .. " " .. r:getName() .. " [" .. r:getTranslationName() .. "] " .. name(r:getCategory()) .. " tags " .. names(r:getTags()) .. " time " .. r:getTime()
        .. " inputs " .. r:getInputCount() .. " skills " .. r:getRequiredSkillCount() .. bool(r, { "needToBeLearn", "canBeDoneInDark", "isWallLike" })
        .. " tooltip " .. name(r:getTooltip()) .. " action " .. name(r:getTimedActionScript() and r:getTimedActionScript():getName())
        .. " same " .. tostring(ScriptManager.instance:getCraftRecipe(r:getName()) == r))
end
-- what the recipes ask, a few of each
for _, k in ipairs({ "Hammer", "Saw", "Screwdriver", "BlowTorch", "WeldingMask", "Paintbrush", "PaintBlue", "PaintRed", "Wallpaper_BeigeStripe", "Scissors",
    "PlasterTrowel", "BucketPlasterFull" }) do inv:AddItem("Base." .. k) end
for _, k in ipairs({ "Plank", "Nails", "Doorknob", "Hinge", "SheetMetal", "SmallSheetMetal", "MetalPipe", "MetalBar", "WeldingRods", "Screws", "Log", "Rope",
    "Sheet", "Stone2", "Twigs", "UnusableWood" }) do for _ = 1, 12 do inv:AddItem("Base." .. k) end end
for _ = 1, 4 do p:LevelPerk(Perks.Woodwork) p:LevelPerk(Perks.MetalWelding) end
local events = {}
for _, k in ipairs({ "onRecipeChanged", "onStartCraft", "onStopCraft", "onShowManualSelectChanged", "onManualSelectChanged", "onInputsChanged",
    "onUpdateRecipeList", "onSetRecipeList", "onUpdateContainers" }) do
    l:addEventListener(k, function(target, a) table.insert(events, k .. ":" .. (instanceof(a, "CraftRecipe") and name(a) or type(a))) end, {})
end
local function fired(title)
    emit(title .. " events " .. table.concat(events, " "))
    events = {}
end
try("containers", function() return l:setContainers(containers()) end)
fired("containers")
l:setRecipes(every)
fired("recipes")
emit("selected " .. name(l:getRecipe()) .. " last " .. name(l:getLastSelectedRecipe()) .. " categories " .. names(l:getCategoryList()))
local all = l:getRecipeList():getAllRecipes()
for i = 0, all:size() - 1 do
    local r = all:get(i)
    local ok = pcall(function()
        l:setRecipe(r)
        local ci = l:getCachedRecipeInfo(r)
        local o = l:getSelectedBuildObject()
        local out = i .. " " .. r:getName() .. " " .. tostring(ci:isValid()) .. " " .. tostring(ci:isCanPerform()) .. " object " .. name(o and o:getName())
            .. " all " .. tostring(l:areAllInputItemsSatisfied()) .. " can " .. tostring(l:canPerformCurrentRecipe()) .. " "
            .. tostring(l:cachedCanPerformCurrentRecipe()) .. " count " .. l:getPossibleCraftCount(true)
        for k = 0, r:getInputs():size() - 1 do
            local s = r:getInputs():get(k)
            out = out .. " | " .. name(s:getAmount()) .. " " .. tostring(l:isInputSatisfied(s)) .. " " .. l:getInputCount(s) .. " "
                .. names(l:getSatisfiedInputItems(s), 3) .. " hammer " .. tostring(s:canUseItem("Base.Hammer"))
        end
        emit(out)
        local w = l:getWallCoveringParams()
        if w then
            emit("  covers " .. tostring(w.actionType) .. " " .. tostring(w.actionType == WallCoveringType.WALLPAPER) .. " " .. name(w.sign) .. " "
                .. name(w.paintType) .. " " .. (w.r and name(ColorInfo.new(w.r, w.g, w.b, 1):getR()) .. " " .. name(ColorInfo.new(w.r, w.g, w.b, 1):getB()) or "nil") .. " " .. name(w.wallpaperType))
        end
    end)
    if not ok then emit(r:getName() .. " ERR") if failures then print("ERR " .. r:getName()) end end
end
events = {}

emit("== filters and sorting")
for _, f in ipairs({ "wall", "wood", "zzz", "plank-@-InputName", "$entityrecipe", "" }) do
    l:filterRecipeList(f, nil)
    emit("filter " .. f .. " " .. names(l:getRecipeList():getAllRecipes(), 20))
end
l:filterRecipeList(nil, "Carpentry")
emit("carpentry " .. names(l:getRecipeList():getAllRecipes(), 20))
l:filterRecipeList(nil, nil)
events = {}
for _, m in ipairs({ "LastUsed", "MostUsed", "RecipeName" }) do
    l:setRecipeSortMode(m)
    l:sortRecipeList()
    emit("sort " .. l:getRecipeSortMode() .. " " .. names(l:getRecipeList():getAllRecipes(), 12))
end
fired("sort")
l:setSelectedRecipeStyle("grid")
emit("kept " .. tostring(p:getModData().buildRecipeSort) .. " " .. tostring(p:getModData().buildRecipeView) .. " " .. tostring(p:getModData().buildLastRecipe))
l:setSelectedRecipeStyle("list")

emit("== building")
local done = 0
for i = 0, all:size() - 1 do
    local r = all:get(i)
    local ok = pcall(function()
        l:setRecipe(r)
        if done >= 12 or not l:canPerformCurrentRecipe() then return end
        done = done + 1
        local manual = done % 2 == 0
        l:setManualSelectInputs(manual)
        l:autoPopulateInputs()
        local other = BuildLogic.new(p, nil, nil)
        other:setContainers(containers())
        other:setRecipe(r)
        other:copyManualInputsFrom(l)
        emit("build " .. r:getName() .. " manual " .. tostring(manual) .. " copy " .. tostring(other:isManualSelectInputs()) .. " "
            .. tostring(other:canPerformCurrentRecipe()) .. " would use " .. names(l:getAllConsumedItems()))
        events = {}
        local before = things()
        reseed()
        local a = { character = p }
        l:startCraftAction(a)
        emit("  doing " .. tostring(l:isCraftActionInProgress()) .. " " .. name(l:getRecipeDataInProgress():getRecipe()))
        local made = l:performCurrentRecipe()
        local d = l:getRecipeDataInProgress()
        emit("  made " .. tostring(made) .. " consumed " .. names(d:getAllConsumedItems()) .. " kept " .. names(d:getAllKeepInputItems()))
        d:processDestroyAndUsedItems(p)
        l:stopCraftAction()
        emit("  changes" .. changes(before, things()))
        emit("  after " .. tostring(l:isCraftActionInProgress()) .. " " .. name(l:getRecipeDataInProgress():getRecipe()))
        fired("  ")
        l:setContainers(containers())
    end)
    if not ok then emit(r:getName() .. " ERR") if failures then print("ERR build " .. r:getName()) end end
end
l:setManualSelectInputs(false)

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
try("open", function() ISEntityUI.OpenBuildWindow(p, nil, "*") return ISEntityUI.IsWindowOpen(0, "BuildWindow") ~= nil end)
local w = try("window", function() return ISEntityUI.GetWindowInstance(0, "BuildWindow"):getWidth() end) and ISEntityUI.GetWindowInstance(0, "BuildWindow")
if w then
    pcall(function() walk(w, 0) end)
    local panel = w.BuildPanel
    for i = 0, 40, 8 do
        local r = every:get(i)
        try("select " .. r:getName(), function() panel.logic:setRecipe(r) return panel.logic:getRecipe() end)
        pcall(function() walk(panel.craftRecipePanel, 1) end)
        local b = panel.buildEntity
        emit("  entity " .. (b and name(b.name) .. " " .. tostring(b.isThumpable) .. tostring(b.noNeedHammer) .. tostring(b.blockBuild) .. " " .. name(b.maxTime) .. " "
            .. name(b.craftingBank) .. " " .. name(b.completionSound) .. " " .. name(b.corner) or "nil"))
    end
    try("filter", function() panel:setRecipeFilter("wall", nil) return names(panel.logic:getRecipeList():getAllRecipes()) end)
    try("grid", function() panel:setRecipeListMode(false) return true end)
    try("update", function() w:update() panel:update() return true end)
    try("prerender", function() w:prerender() return true end)
    try("close", function() w:close() return true end)
end
