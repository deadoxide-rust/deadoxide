-- luafishing: the rod's whole round (aim, cast, wait, nibble, strike, reel, tension, pick up), lures, hooks and lines, the fish
-- made for every bait and level, the net and the chum, through the game's own fishing Lua. The same text runs in the original's
-- window (a mod) and in the port (`pz-dump luaticks`): only `emit`. The random draws and the shoals come from fixed sequences here.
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
local function fish(item)
    if not item then return "nothing" end
    local s = item:getFullType() .. " '" .. item:getName() .. "' weight " .. name(item:getActualWeight())
    if instanceof(item, "Food") then
        s = s .. " hunger " .. name(item:getBaseHunger()) .. " " .. name(item:getHungChange()) .. " cal " .. name(item:getCalories())
            .. " prot " .. name(item:getProteins()) .. " lip " .. name(item:getLipids()) .. " carb " .. name(item:getCarbohydrates())
    end
    return s .. " tip " .. name(item:getTooltip()) .. " size "
        .. name(item:getModData().fishing_FishSize) .. " hand " .. name(item:getModData().fishing_FishHandItem)
end
emit("== loaded")

-- a pond in front of the player: the tiles of the river's floor
local at = p:getCurrentSquare()
local ax, ay = at:getX(), at:getY()
local pond = 0
for dy = -9, -3 do
    for dx = -4, 4 do
        local sq = getCell():getGridSquare(ax + dx, ay + dy, 0)
        if sq then
            sq:addFloor("blends_natural_02_0")
            sq:RecalcProperties()
            if sq:getProperties():has(IsoFlagType.water) then pond = pond + 1 end
        end
    end
end
emit("pond " .. pond)
local wet, dry = getCell():getGridSquare(ax, ay - 6, 0), at
try("water has", function() return Fishing.Utils.isWaterCoords(ax + 0.5, ay - 5.5) end)
try("land has", function() return Fishing.Utils.isWaterCoords(p:getX(), p:getY()) end)
try("water geometry", function()
    local w = wet:getWater()
    return name(w:isShore()) .. " " .. name(w:isActualShore()) .. " " .. name(w:hasWater()) .. " " .. name(w:isValid())
end)
try("land geometry", function()
    local w = dry:getWater()
    return name(w:isShore()) .. " " .. name(w:isActualShore()) .. " " .. name(w:hasWater()) .. " " .. name(w:isValid())
end)
-- the original keeps each square's water geometry from the first look: its banks of this new pond may be the old ones
function Fishing.Utils.isNearShore() return false end

-- the shoals: the real ones (their seed is the save's), then a fixed one
local real = FishSchoolManager.getInstance()
try("real fish", function() return type(real:getFishAbundance(ax, ay - 6)) end)
try("real trash", function() return type(real:getTrashAbundance(ax, ay - 6)) end)
try("chum", function()
    real:addChum(ax, ay - 6, 120)
    addSound(p, ax, ay, 0, 60, 1)
    return real:getFishAbundance(ax, ay - 6) >= 0
end)
try("catch", function() for i = 1, 3 do real:catchFish(ax, ay - 6) end return "ok" end)
try("new seed", function() real:updateSeed() return "ok" end)
try("zone", function()
    local z = getWorld():getMetaGrid():getZoneAt(ax, ay - 6, 0)
    return z and (tostring(z:getType()) .. " " .. tostring(z:getName()))
end)
local shoal, trash, caught = 20, 0.2, 0
local fake = {}
function fake:getFishAbundance() return shoal end
function fake:getTrashAbundance() return trash end
function fake:catchFish() caught = caught + 1 end
function fake:updateSeed() end
function fake:addChum() end
FishSchoolManager = { getInstance = function() return fake end }

try("conditions", function()
    local t, w = Fishing.Utils.getTemperatureParams(p), Fishing.Utils.getWeatherParams()
    return "temperature " .. type(t.temperature) .. " " .. name(t.coeff) .. " weather " .. name(w.coeff) .. " hour "
        .. name(Fishing.Utils.getTimeParams().coeff)
end)
try("distances", function()
    return name(IsoUtils.DistanceTo(1, 2, 4, 6)) .. " " .. name(IsoUtils.DistanceTo(1, 2, 3, 4, 6, 3)) .. " "
        .. name(IsoUtils.DistanceManhatten(1, 2, 4, 6))
end)

-- every size of the fish of every level, near the shore and with each bait
local lures = {}
for k in pairs(Fishing.lure.All) do table.insert(lures, k) end
table.sort(lures)
emit("lures " .. #lures .. " fishes " .. #Fishing.fishes)
for level = 0, 10, 2 do
    for i = 1, #lures, 7 do
        try("level " .. level .. " " .. lures[i], function()
            local f = Fishing.Fish:new(p, lures[i], i % 2 == 0, ax, ay - 6)
            f.fishingLvl = level
            f:getFish()
            return fish(f.fishItem) .. (f.isTrash and " trash" or "")
        end)
    end
end
emit("caught " .. caught)

-- the rod: hook, line and lure put on by their actions
local function act(label, make)
    try(label, function()
        local a = make()
        a.action = a.action or { getJobDelta = function() return 0.5 end }
        if not a:isValid() then return "not valid" end
        return a:complete()
    end)
end
local rod = try("rod", function() return inv:AddItem("Base.FishingRod") end)
local function look(title)
    try(title, function()
        local m = rod:getModData()
        return "'" .. rod:getName() .. "' lure " .. name(m.fishing_Lure) .. " hook " .. name(m.fishing_HookType) .. " line "
            .. name(m.fishing_LineType) .. " " .. name(m.fishing_LineCondition) .. " sprite " .. name(rod:getWeaponSprite())
    end)
end
look("bare rod")
act("line", function() return ISChangeFishingRodEquip:new(p, rod, inv:AddItem("Base.FishingLine")) end)
act("hook", function() return ISChangeFishingRodEquip:new(p, rod, inv:AddItem("Base.FishingHook")) end)
act("lure", function() return AIAttachLureAction:new(p, rod, inv:AddItem("Base.Worm")) end)
look("ready")
act("lure off", function() return AIRemoveLureAction:new(p, rod) end)
act("artificial lure", function() return AIAttachLureAction:new(p, rod, inv:AddItem("Base.JigLure")) end)
look("jig")
act("jig off", function() return AIRemoveLureAction:new(p, rod) end)
act("worm", function() return AIAttachLureAction:new(p, rod, inv:AddItem("Base.Worm")) end)

-- the manager: the buttons and the aim are given here, the ticks too (85 game ticks for the cast, 1.6 each)
local aiming, left, right = true, false, false
local tx, ty = ax + 0.5, ay - 5.5
Fishing.Utils.getAimCoords = function() return tx, ty end
Fishing.Utils.isStopFishingButtonPressed = function() return false end
isMouseButtonDown = function(b) if b == 0 then return left end return right end
Fishing.Utils.isPlayerAimOnWater = function() return aiming end
local m
try("in hand", function() p:setPrimaryHandItem(rod) return p:getPrimaryHandItem() == rod end)
try("manager", function()
    m = Fishing.ManagerInstances[0]
    return m and m.state == m.states["None"]
end)
if not m then
    try("own manager", function()
        m = Fishing.FishingManager:new(p, -1)
        Fishing.ManagerInstances[0] = m
        return m ~= nil
    end)
end
local function state()
    for k, v in pairs(m.states) do if v == m.state then return k end end
    return "?"
end
local function rodLine(label)
    try(label, function()
        local r = m.fishingRod
        local b = r and r.bobber
        local s = state() .. " stage " .. name(p:getVariableString("FishingStage"))
        if not b then return s .. " no bobber" end
        return s .. " bobber " .. name(b:getX() - ax) .. " " .. name(b:getY() - ay) .. " line " .. name(r.lineLen) .. " tension "
            .. name(r:getTension()) .. " fish " .. name(b.fish ~= nil) .. " attract " .. name(b.attractTimer) .. " nibble "
            .. name(b.nibbleTimer)
    end)
end
-- the state machine without the player's own state: that one is the simulated player's
local fishing = FishingState.instance()
local function step(n, stop)
    for i = 1, n do
        local ok, e = pcall(function()
            m.joypad = -1
            m.state:update()
        end)
        if not ok then
            emit("tick ERR")
            print("ERR tick: " .. tostring(e))
            return
        end
        if stop and stop() then emit(" after " .. i) return end
    end
    if stop then emit(" not in " .. n) end
end
if m then
    step(1)
    rodLine("aimed")
    left = true
    step(1)
    left = false
    rodLine("cast")
    step(400, function() return state() == "Wait" end)
    rodLine("waiting")
    try("nibble time", function() return m.fishingRod.bobber:getNibbleTime() end)
    step(6000, function() return m.fishingRod.bobber.fish ~= nil end)
    rodLine("bite")
    left = true
    for i = 1, 4 do step(60) rodLine("reeling " .. i) end
    left, right = false, true
    step(80)
    rodLine("releasing")
    left, right = true, false
    step(8000, function() return state() == "PickupFish" or state() == "None" end)
    rodLine("end of the line")
    try("caught", function() return m.fishingRod and m.fishingRod.bobber and fish(m.fishingRod.bobber:grabFish()) end)
    try("pick up", function()
        local a = m.states["PickupFish"].action
        if not a then return "no action" end
        -- the queue has started it on its own when the bobber is gone
        if m.fishingRod.bobber then a:start() end
        a.getJobDelta = function() return 0.9 end
        a:PickupFishUpdate()
        a:perform()
        return tostring(a.fishInInv) .. " " .. a.item:getFullType()
    end)
    left = false
    step(2)
    look("after")
    try("done", function()
        m:changeState("None")
        return name(p:getVariableBoolean("FishingFinished"))
    end)
end
try("experience", function() return p:getXp():getXP(Perks.Fishing) > 0 end)

-- the net: placed, baited, checked by the hour, taken back
local net
try("net", function()
    local item = inv:AddItem("Base.FishingNet")
    local a = ISPlaceFishingNetAction:new(p, item, wet, "constructedobjects_01_15")
    a:complete()
    net = wet:getObjects():get(wet:getObjects():size() - 1)
    return net:getName() .. " " .. net:getSprite():getName()
end)
if net then
    act("net bait", function() return ISAddBaitToFishNetAction:new(p, net, inv:AddItem("Base.BaitFish")) end)
    try("bait", function() return net:getSquare():getModData()["fishingNetBait"] end)
    for _, hours in ipairs({ 1, 6, 12, 20 }) do
        try("net after " .. hours, function()
            local before = inv:getItems():size()
            fishingNet.checkTrap(p, net, hours)
            local s = "gone " .. tostring(net:getObjectIndex() == -1)
            for i = before, inv:getItems():size() - 1 do s = s .. " | " .. inv:getItems():get(i):getFullType() end
            return s
        end)
    end
    try("net back", function()
        if net:getObjectIndex() == -1 then return "torn" end
        ISRemoveFishingNetAction:new(p, net):complete()
        return inv:containsType("FishingNet")
    end)
end
act("chum in the water", function() return AddChumToWaterAction:new(p, inv:AddItem("Base.Chum"), wet) end)
try("cut", function() return RecipeCodeOnTest.cutFish(instanceItem("Base.BaitFish"), nil) end)
-- the line breaks
try("break", function()
    local r = Fishing.FishingRod:new(p, -1)
    r.rodItem = rod
    Fishing.ManagerInstances[0] = m
    p:setPrimaryHandItem(rod)
    m.fishingRod = r
    r:brokeLine()
    return name(p:getPrimaryHandItem() and p:getPrimaryHandItem():getFullType())
end)
emit("== done")
luaticksDone = true
