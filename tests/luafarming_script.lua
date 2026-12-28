-- luafarming: furrows, seeds, water and the ten-minute step of SFarmingSystem over days. The same text runs in the original's
-- window (a mod) and in a session of the port: only `emit`. A call that fails prints ERR (its message is not compared).
-- The farming scripts draw with the global ZombRand, whose seed Lua cannot set: here it is a fixed sequence on both sides.
local seed, wasRand = 1, ZombRand
function ZombRand(a, b)
    seed = (seed * 16807) % 2147483647
    if b then return a + seed % (b - a) end
    return seed % a
end
local p = getSpecificPlayer(0)
local sys = SFarmingSystem.instance

local function name(o)
    if o == nil then return "nil" end
    if type(o) == "number" then return string.format("%.5f", o) end
    return tostring(o)
end
local failures = false
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
    if not ok and failures then print("ERR " .. label .. ": " .. tostring(v)) end
    return ok and v or nil
end
local keys = { "state", "nbOfGrow", "typeOfSeed", "mildewLvl", "aphidLvl", "fliesLvl", "slugsLvl", "hasWeeds", "naturalLight",
    "waterLvl", "waterNeeded", "waterNeededMax", "lastWaterHour", "nextGrowing", "hasSeed", "hasVegetable", "cursed", "compost",
    "bonusYield", "health", "badCare", "exterior", "spriteName", "objectName", "fertilizer" }
local function fields(t)
    local s = {}
    for _, k in ipairs(keys) do table.insert(s, k .. ":" .. name(t[k])) end
    return table.concat(s, " ")
end
emit("== loaded")
emit("hours " .. name(sys.hoursElapsed) .. " plants " .. name(sys:getLuaObjectCount()))

-- five free squares of the ground by the player
local at, squares = p:getCurrentSquare(), {}
for dy = -7, 7 do
    for dx = -7, 7 do
        local sq = getCell():getGridSquare(at:getX() + dx, at:getY() + dy, 0)
        if #squares < 5 and sq and sq:isOutside() and sq:getObjects():size() == 1 and not sys:getLuaObjectOnSquare(sq) then
            table.insert(squares, sq)
        end
    end
end
emit("squares " .. #squares)
local plants = {}
local function look(title)
    emit("-- " .. title .. " random " .. ZombRand(1000000))
    for i, sq in ipairs(squares) do
        local plant = sys:getLuaObjectOnSquare(sq)
        if plant then
            emit(" " .. i .. " " .. fields(plant))
            local o = plant:getIsoObject()
            try(" " .. i .. " object", function()
                return o and (tostring(o:getName()) .. " " .. tostring(o:getSpriteName()) .. " " .. tostring(o:hasModData()))
            end)
            if o then emit(" " .. i .. " table " .. fields(o:getModData())) end
        else
            emit(" " .. i .. " none")
        end
    end
end
for i, sq in ipairs(squares) do try("plow " .. i, function() sys:plow(sq) end) end
look("plowed")
for i, seed in ipairs({ "Carrots", "Tomato", "Potatoes", "Cabbages" }) do
    try("seed " .. seed, function() sys:getLuaObjectOnSquare(squares[i]):seed(seed, i) end)
end
look("seeded")
for i = 1, 3 do try("water " .. i, function() sys:getLuaObjectOnSquare(squares[i]):water(nil, 3 * i) end) end
look("watered")

local time = getGameTime()
local hour = time:getTimeOfDay()
local function pass(hours)
    for _ = 1, hours do
        hour = (hour + 1) % 24
        time:setTimeOfDay(hour)
        local ok, e = pcall(function() sys:EveryTenMinutes() end)
        if not ok then
            emit("EveryTenMinutes ERR")
            if failures then print("ERR " .. tostring(e)) end
            return
        end
    end
end
pass(1) look("an hour")
pass(23) look("a day")
pass(72) look("four days")
for i = 1, 3 do try("water " .. i, function() sys:getLuaObjectOnSquare(squares[i]):water(nil, 5) end) end
pass(240) look("two weeks")
try("remove", function() sys:removePlant(sys:getLuaObjectOnSquare(squares[1])) end)
look("one taken away")
ZombRand = wasRand
