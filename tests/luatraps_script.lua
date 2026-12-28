-- luatraps: each kind of animal trap placed, baited, checked by the hour, sprung, emptied, taken back and destroyed, through the
-- game's own trap Lua. The same text runs in the original's window (a mod) and in the port (`pz-dump luaticks`): only `emit`.
-- The trap scripts draw with the global ZombRand, whose seed Lua cannot set: here it is a fixed sequence on both sides.
local seed, wasRand = 1, ZombRand
function ZombRand(a, b)
    seed = (seed * 16807) % 2147483647
    if b then return a + seed % (b - a) end
    return seed % a
end
local p = getSpecificPlayer(0)
local sys, client = STrapSystem.instance, CTrapSystem.instance
local inv = p:getInventory()

local function name(o)
    if o == nil then return "nil" end
    if type(o) == "number" then return string.format("%.5f", o) end
    return tostring(o)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
    if not ok then print("ERR " .. label .. ": " .. tostring(v)) end
    return ok and v or nil
end
local keys = { "trapType", "trapBait", "trapBaitDay", "lastUpdate", "baitAmountMulti", "animalHour", "openSprite", "closedSprite",
    "zone", "player", "trappingSkill", "destroyed", "animalAliveHour" }
local function fields(t)
    local s = {}
    for _, k in ipairs(keys) do table.insert(s, k .. ":" .. name(t[k])) end
    local a = t.animal
    table.insert(s, "animal:" .. name(type(a) == "table" and a.type or a and tostring(a)))
    local zones = {}
    for k in pairs(t.zones or {}) do table.insert(zones, k) end
    table.sort(zones)
    return table.concat(s, " ") .. " zones:" .. table.concat(zones, ",")
end
emit("== loaded")
emit("traps " .. name(sys:getLuaObjectCount()) .. " skill " .. name(p:getPerkLevel(Perks.Trapping)))

local at, squares = p:getCurrentSquare(), {}
for dy = -9, 9 do
    for dx = -9, 9 do
        local sq = getCell():getGridSquare(at:getX() + dx, at:getY() + dy, 0)
        if #squares < 6 and sq and sq:isOutside() and sq:getObjects():size() == 1 and math.abs(dx) + math.abs(dy) > 2
            and (dx + dy) % 2 == 0 and not sys:getLuaObjectOnSquare(sq) then
            table.insert(squares, sq)
        end
    end
end
-- the steps are a coroutine, so that the world's frames run between them
local function wait(frames) for _ = 1, frames do coroutine.yield() end end
local function steps()
emit("squares " .. #squares)

local function look(title)
    emit("-- " .. title .. " random " .. ZombRand(1000000) .. " count " .. name(sys:getLuaObjectCount()))
    for i, sq in ipairs(squares) do
        local trap = sys:getLuaObjectOnSquare(sq)
        if trap then
            emit(" " .. i .. " " .. fields(trap))
            local o = trap:getIsoObject()
            try(" " .. i .. " object", function()
                return o and (tostring(o:getName()) .. " " .. tostring(o:getSprite():getName()) .. " " .. name(o:getHealth())
                    .. "/" .. name(o:getMaxHealth()) .. " " .. tostring(o:isBlockAllTheSquare()) .. " " .. tostring(o:isThumpable())
                    .. " " .. tostring(o:isCanPassThrough()))
            end)
            if o then emit(" " .. i .. " table " .. fields(o:getModData())) end
        else
            local ground = {}
            for k = 0, sq:getWorldObjects():size() - 1 do
                local item = sq:getWorldObjects():get(k):getItem()
                table.insert(ground, item:getFullType())
            end
            emit(" " .. i .. " none, on the ground: " .. table.concat(ground, ","))
        end
    end
end
local function catch(item)
    if not item then return "nothing" end
    return item:getFullType() .. " hunger " .. name(item:getBaseHunger()) .. " " .. name(item:getHungChange())
        .. " weight " .. name(item:getActualWeight()) .. " cal " .. name(item:getCalories()) .. " prot " .. name(item:getProteins())
        .. " lip " .. name(item:getLipids()) .. " carb " .. name(item:getCarbohydrates())
end
local function last() return inv:getItems():get(inv:getItems():size() - 1) end

local kinds = { "TrapCrate", "TrapBox", "TrapCage", "TrapSnare", "TrapStick", "TrapMouse" }
for i, kind in ipairs(kinds) do
    try("place " .. kind, function()
        local item = inv:AddItem("Base." .. kind)
        local bo = TrapBO:new(p, item)
        local sq, north = squares[i], i % 2 == 0
        emit(" valid " .. tostring(bo:isValid(sq, north)))
        bo:create(sq:getX(), sq:getY(), 0, north, north and bo.northSprite or bo.sprite)
        return inv:contains(item)
    end)
end
wait(3) -- what the server side made reaches the client side with the next frame
look("placed")

-- the bait the way ISAddBaitAction gives it
local baits = { "Base.Worm", "Base.Carrots", "Base.Apple", "Base.Lettuce", "Base.Bread", "Base.Cheese" }
for i, kind in ipairs(baits) do
    try("bait " .. kind, function()
        local bait = inv:AddItem(kind)
        local trap = client:getLuaObjectOnSquare(squares[i])
        local action = ISAddBaitAction:new(p, bait, trap)
        emit(" valid " .. tostring(action:isValid()) .. " time " .. name(action.maxTime))
        action:complete()
        return bait:getHungChange()
    end)
end
wait(3)
look("baited")
try("discard", function() return ISRemoveBaitAction:new(p, sys:getLuaObjectOnSquare(squares[1])):complete() end)

-- a day, then the hours: a player this near keeps the animals away, so the square is not given
try("EveryDays", function() STrapSystem.EveryDays() end)
try("checkTrap", function() STrapSystem.checkTrap() end)
look("a day later")
local time = getGameTime()
local was = time:getTimeOfDay()
for h = 1, 48 do
    time:setTimeOfDay((20 + h) % 24)
    for i, sq in ipairs(squares) do
        local trap = sys:getLuaObjectOnSquare(sq)
        if trap then
            local ok, e = pcall(function() trap:setDef() trap:checkForAnimal(nil) end)
            if not ok then emit("hour " .. h .. " trap " .. i .. " ERR") print("ERR " .. tostring(e)) end
        end
    end
end
time:setTimeOfDay(was)
look("two days without the player")
-- what the bait did not bring is put there: one animal with only an item, one bird
for i, sq in ipairs(squares) do
    local trap = sys:getLuaObjectOnSquare(sq)
    if trap and not trap.animal.type then
        for _, animal in ipairs(TrapAnimals) do
            if animal.traps[trap.trapType] and not animal.aliveAnimals then
                try("animal " .. i .. " " .. animal.type, function() trap:setAnimal(animal) end)
                break
            end
        end
    end
end
try("addSound", function() STrapSystem.addSound() end)
try("checkTrap", function() STrapSystem.checkTrap() end)
look("full")

-- only the animals that are an item: the others need IsoAnimal
for i = 1, 6 do
    local trap = sys:getLuaObjectOnSquare(squares[i])
    if trap and trap.animal.type and not trap.animal.aliveAnimals then
        local xp = p:getXp():getXP(Perks.Trapping)
        try("empty " .. i .. " " .. trap.animal.type, function()
            ISCheckTrapAction:new(p, trap):complete()
            return p:getXp():getXP(Perks.Trapping) - xp
        end)
        try(" in the bag", function() return catch(last()) end)
    end
end
look("emptied")

try("menu", function()
    local context = ISContextMenu.get(0, 0, 0)
    ISTrapMenu.doTrapMenu(0, context, squares[4]:getObjects() and { squares[4]:getObjects():get(0) }, false)
    local names = {}
    for _, o in ipairs(context.options) do table.insert(names, tostring(o.name)) end
    context:closeAll()
    return table.concat(names, ",")
end)
try("take back", function()
    ISRemoveTrapAction:new(p, sys:getLuaObjectOnSquare(squares[4])):complete()
    return last():getFullType()
end)
try("destroyed", function()
    local trap = sys:getLuaObjectOnSquare(squares[1])
    trap.destroyed = true
    trap:stateToIsoObject(trap:getIsoObject())
end)
for i = 2, 3 do
    try("smashed " .. i, function()
        local o = sys:getLuaObjectOnSquare(squares[i]):getIsoObject()
        o:destroy()
    end)
end
look("some taken away")
ZombRand = wasRand

-- the devices put on the ground (IsoTrap): a noise maker by timer, taken up again, by remote control and by sensor
local function device(label, kind, timer)
    local item = inv:AddItem(kind)
    if timer then item:setExplosionTimer(timer) end
    try(label .. " put", function() return ISPlaceTrap:new(p, item):complete() end)
    local objects = p:getCurrentSquare():getObjects()
    for i = 0, objects:size() - 1 do
        local o = objects:get(i)
        if instanceof(o, "IsoTrap") then return o end
    end
end
local function describe(o)
    return name(o:getItem():getFullType()) .. " sprite " .. name(o:getSpriteName()) .. " timer " .. name(o:getTimerBeforeExplosion())
        .. " sensor " .. name(o:getSensorRange()) .. " noise " .. name(o:getNoiseRange()) .. " " .. name(o:getNoiseDuration())
        .. " explosion " .. name(o:getExplosionPower()) .. " " .. name(o:getExplosionRange()) .. " fire " .. name(o:getFireRange())
        .. " smoke " .. name(o:getSmokeRange()) .. " sound " .. name(o:getExplosionSound()) .. " remote "
        .. name(o:getRemoteControlID()) .. " exploding " .. name(o:isExploding()) .. " instant " .. name(o:isInstantExplosion())
end
for _, kind in ipairs({ "Base.NoiseTrap", "Base.NoiseTrapTriggered", "Base.NoiseTrapSensorV1", "Base.NoiseTrapRemote",
    "Base.PipeBombTriggered", "Base.SmokeBombTriggered", "Base.FlameTrapTriggered", "Base.AerosolbombTriggered" }) do
    if getScriptManager():FindItem(kind) then
        local o = device(kind, kind, 10)
        if o then
            try(kind .. " is", function() return describe(o) end)
            try(kind .. " taken", function()
                local taken = ISTakeTrap:new(p, o)
                return name(taken:isValid()) .. " " .. name(taken:complete()) .. " " .. name(o:getObjectIndex()) .. " "
                    .. name(inv:contains(o:getItem()))
            end)
        else
            emit(kind .. " is not there")
        end
    end
end
try("remote", function()
    local o = device("remote", "Base.NoiseTrapRemote", 0)
    if not o then return "none" end
    o:setRemoteControlID(77)
    IsoTrap.triggerRemote(p, 77, 5)
    return name(o:getObjectIndex() ~= -1)
end)
end
local co = coroutine.create(steps)
local function onTick()
    if luaticksDone then return end
    local ok, e = coroutine.resume(co)
    if ok and coroutine.status(co) == "dead" then emit("== done") end
    if not ok then emit("FAILED") print("ERR steps: " .. tostring(e)) end
    luaticksDone = not ok or coroutine.status(co) == "dead"
end
Events.OnTick.Add(onTick)
