-- luaforaging: the search mode (zones, the finds put in them, the vision of a find, spotting, picking up, experience, markers
-- and the search window) through the game's own foraging Lua. The same text runs in the original's window (a mod) and in the
-- port (`pz-dump luaticks`): only `emit`. The random draws come from a fixed sequence here; ids are never printed.
local seed = 1
local function draw()
    seed = (seed * 16807) % 2147483647
    return seed
end
function ZombRand(a, b)
    if b then return a + draw() % (b - a) end
    return draw() % a
end
function ZombRandFloat(a, b) return a + (draw() % 100000) / 100000 * (b - a) end
local p = getSpecificPlayer(0)
local inv = p:getInventory()
local function name(o)
    if o == nil then return "nil" end
    if type(o) == "number" then return string.format("%.4f", o) end
    return tostring(o)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
    if not ok then print("ERR " .. label .. ": " .. tostring(v)) end
    return ok and v or nil
end
emit("== loaded")

local at = p:getCurrentSquare()
local ax, ay = at:getX(), at:getY()
local function count(t)
    local n = 0
    for _ in pairs(t) do n = n + 1 end
    return n
end
try("definitions", function()
    return count(forageSystem.itemDefs) .. " items " .. count(forageSystem.catDefs) .. " categories "
        .. count(forageSystem.zoneDefs) .. " zones " .. count(forageSystem.lootTable) .. " loot"
end)
try("times", function()
    return name(getGameTime():isDay()) .. " " .. name(getGameTime():isNight()) .. " " .. name(forageSystem.getTimeOfDay())
        .. " " .. name(forageSystem.getWeatherType())
end)

-- every zone type: a zone of 20 x 20 far from the player's own, filled and with its finds drawn
local types = {}
for k in pairs(forageSystem.zoneDefs) do table.insert(types, k) end
table.sort(types)
local grid = getWorld():getMetaGrid()
for i, kind in ipairs(types) do
    try("zone " .. kind, function()
        local x, y = ax + 40 * i, ay + 400
        getWorld():registerZone(kind, kind, x, y, 0, 20, 20)
        local z = forageSystem.getForageZoneAt(x + 5, y + 5)
        if not z then return "none" end
        z.itemsLeft = 6
        local icons = forageSystem.createForageIcons(z, true, 6)
        local inside, known = 0, 0
        for _, icon in ipairs(icons) do
            if forageSystem.zoneContains(z, icon.x, icon.y, 0) then inside = inside + 1 end
            if forageSystem.itemDefs[icon.itemType] then known = known + 1 end
        end
        return z.name .. " size " .. name(z.size) .. " total " .. name(z.itemsTotal) .. " finds " .. #icons .. " inside " .. inside
            .. " known " .. known .. " meets " .. name(forageSystem.zoneIntersects(z, x - 5, y - 5, 0, 6, 6)) .. " "
            .. name(forageSystem.zoneIntersects(z, x - 50, y - 50, 0, 6, 6)) .. " above "
            .. name(grid:isZoneAbove(z.metaZone, z.metaZone, x, y, 0))
    end)
end
try("refill", function()
    local z = forageSystem.getForageZoneAt(ax + 45, ay + 405)
    forageSystem.takeItem(z, 3)
    z.lastRefill = z.lastRefill - 24 * 20
    forageSystem.checkRefillZone(z)
    return name(z.itemsLeft) .. " of " .. name(z.itemsTotal)
end)

-- where the player stands: a forest, unless the map has a zone there
try("own zone", function()
    if not forageSystem.getDefinedZoneAt(ax, ay) then
        getWorld():registerZone("Forest", "Forest", ax - 20, ay - 20, 0, 40, 40)
    end
    return forageSystem.getForageZoneAt(ax, ay).name
end)
try("vision", function()
    local s = {}
    for _, f in ipairs({ "getAimVisionBonus", "getSneakVisionBonus", "getMovementVisionPenalty", "getBodyPenalty",
        "getClothingPenalty", "getPanicPenalty", "getExhaustionPenalty", "getProfessionVisionBonus", "getTraitVisionBonus",
        "getWeatherEffectReduction", "getDarknessEffectReduction" }) do
        table.insert(s, name(forageSystem[f](p)))
    end
    return table.concat(s, " ")
end)
try("weather penalty", function() return type(forageSystem.getWeatherPenalty(p, at)) end)
try("light penalty", function() return type(forageSystem.getLightLevelPenalty(p, at, true)) end)
try("floor", function()
    local good = {}
    for cat, def in pairs(forageSystem.catDefs) do
        for _, item in pairs(forageSystem.itemDefs) do
            if item.categories[1] == cat then
                if forageSystem.isValidSquare(at, item, def) then table.insert(good, cat) end
                break
            end
        end
    end
    table.sort(good)
    return table.concat(good, ",")
end)

-- the search mode of the player
local manager = try("manager", function() return ISSearchManager.getManager(p) end)
manager = ISSearchManager.getManager(p)
if not manager then
    ISSearchManager.createUI(0)
    ISSearchWindow.createUI(0)
    manager = ISSearchManager.getManager(p)
end
try("search on", function()
    manager:toggleSearchMode(true)
    return name(manager.isSearchMode) .. " " .. name(getSearchMode():isEnabled(0))
end)
try("search radius", function() return type(getSearchMode():getRadius(0)) end)
for i = 1, 120 do
    local ok, e = pcall(function() manager:update() end)
    if not ok then
        emit("update ERR")
        print("ERR update " .. i .. ": " .. tostring(e))
        break
    end
end
try("loaded finds", function() return manager:isFinishedLoadingIcons() end)
try("current zone", function() return manager.currentZone and manager.currentZone.name end)

-- one find of each kind next to the player: made, seen, its items, its marks, picked up
local perk = Perks.PlantScavenging
local function round(kind, dx)
    local def = forageSystem.itemDefs[kind]
    if not def then
        emit("find " .. kind .. " no definition")
        return
    end
    local zone = forageSystem.getForageZoneAt(ax, ay)
    local data = { id = getRandomUUID(), zoneid = zone.id, x = ax + dx, y = ay, z = 0, catName = def.categories[1], itemType = kind,
        isBonusIcon = false }
    zone.forageIcons[data.id] = data
    zone.itemsLeft = zone.itemsLeft + 1
    local icon
    try(kind .. " icon", function()
        icon = ISForageIcon:new(manager, data, zone)
        manager.forageIcons[data.id] = icon
        icon:update()
        return "size " .. name(icon.itemSize) .. " square " .. name(icon.square ~= nil)
    end)
    if not icon then return end
    try(kind .. " view", function() return type(icon:doVisionCheck()) .. " " .. type(icon:getCanSeeThisUpdate()) end)
    try(kind .. " spot", function()
        local before = p:getXp():getXP(perk)
        icon:spotIcon()
        local list = icon.itemList
        local s = "items " .. list:size() .. " " .. list:get(0):getFullType() .. " seen " .. name(icon:getIsSeen())
        return s .. " experience " .. name(p:getXp():getXP(perk) - before)
    end)
    try(kind .. " marks", function()
        icon:update()
        manager:checkMarkers()
        icon:addWorldMarker()
        icon:updateWorldMarker()
        local m, w = icon.isoMarker, icon.worldMarker
        return "iso " .. (m and (name(m:getX() - ax) .. " " .. name(m:getY() - ay) .. " " .. name(m:getA()) .. " "
            .. name(m:isRemoved())) or "none") .. " arrow " .. (w and (name(w:getX() - ax) .. " " .. name(w:getY() - ay) .. " "
            .. name(w:isActive())) or "none")
    end)
    try(kind .. " take", function()
        local before = inv:getItemCountFromTypeRecurse(kind)
        local action = ISForageAction:new(p, data.id, icon.itemList, inv, kind)
        local valid = action:isValid()
        local size = icon.itemList:size()
        action:complete()
        forageSystem.actionComplete(p, data.id)
        return "valid " .. name(valid) .. " time " .. name(action.maxTime) .. " took " .. size .. " has "
            .. name(inv:getItemCountFromTypeRecurse(kind) - before) .. " icon " .. name(manager.forageIcons[data.id] ~= nil)
    end)
end
-- a berry, a mushroom, an insect, a stone, wood, a medicinal plant, rubbish
for i, kind in ipairs({ "Base.BerryBlack", "Base.MushroomGeneric1", "Base.Worm", "Base.Stone2", "Base.TreeBranch2", "Base.Plantain",
    "Base.WildGarlic2", "Base.Twigs", "Base.Violets", "Base.Acorn" }) do
    round(kind, i % 3)
end
try("found", function()
    local before = p:getXp():getXP(perk)
    sendIconFound(p, "Base.BerryBlack", 100)
    return p:getXp():getXP(perk) - before
end)
try("poison", function()
    local food = instanceItem("Base.BerryBlack")
    local list = ArrayList.new()
    list:add(food)
    p:setPerkLevelDebug(perk, 5)
    forageSystem.doPoisonItemSpawn(p, inv, forageSystem.itemDefs["Base.BerryBlack"], list)
    return name(food:getPoisonDetectionLevel()) .. " " .. name(food:getPoisonPower())
end)

-- the markers by themselves
try("iso marker", function()
    local m = getIsoMarkers():addIsoMarker("media/ui/foraging/eyeconOn.png", at, 1, 0.5, 0.25, 0.75)
    m:setPos(ax + 1, ay + 2, 0)
    m:setColor(0.5, 0.5, 0.5, 1)
    m:setCircleSize(2)
    local s = name(m:getX() - ax) .. " " .. name(m:getY() - ay) .. " " .. name(m:getZ()) .. " " .. name(m:getR()) .. " "
        .. name(m:isActive()) .. " " .. name(m:getCircleSize())
    m:remove()
    return s .. " " .. name(m:isRemoved())
end)
try("arrow", function()
    local w = getWorldMarkers():addPlayerHomingPoint(p, ax + 3, ay - 3, 1, 1, 1, 0)
    w:setHomeOnOffsetX(4)
    w:setHomeOnOffsetY(5)
    w:setActive(true)
    w:setA(0.5)
    w:setX(ax + 7)
    local s = name(w:getX() - ax) .. " " .. name(w:getY() - ay) .. " " .. name(w:getA()) .. " " .. name(w:getHomeOnOffsetY())
    w:remove()
    return s .. " " .. name(w:isRemoved())
end)

-- the search window
try("window", function()
    ISSearchWindow.showWindow(p)
    local w = ISSearchWindow.players[p]
    for _ = 1, 5 do
        w:prerender()
        w:render()
        w:update()
        w.zoneDisplay:update()
        w.zoneDisplay:updateData()
        w.zoneDisplay:updateLocation()
        w.zoneDisplay:updateTooltip()
    end
    return w:getIsVisible()
end)
try("window tips", function() return type(ISSearchWindow.players[p].zoneDisplay:getVisionTooltipText()) end)
try("window zone", function() return type(ISSearchWindow.players[p].zoneDisplay:getZoneTooltipText()) end)
try("window focus", function()
    local w = ISSearchWindow.players[p]
    w:nextSearchFocus()
    w:updateSearchFocusCategories()
    return type(w.searchFocusCategory)
end)
try("window hidden", function()
    ISSearchWindow.toggleWindow(p)
    return ISSearchWindow.players[p]:getIsVisible()
end)
-- pz-dump has no world scene, so no camera to answer
local toX, toY = isoToScreenX, isoToScreenY
isoToScreenX = function(...) return toX(...) or 0 end
isoToScreenY = function(...) return toY(...) or 0 end
try("eye", function()
    manager:prerender()
    manager:render()
    for _, icon in pairs(manager.forageIcons) do icon:render() end
    return "ok"
end)
try("search off", function()
    manager:toggleSearchMode(false)
    return name(manager.isSearchMode) .. " " .. count(manager.activeZones)
end)
luaticksDone = true
