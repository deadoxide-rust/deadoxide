-- luafood: run by the original game and by the port on the same saved player (LuaItemsProbe). Every line goes through
-- emit(); a call that fails prints ERR on both sides (its message is not compared).
local time = getGameTime()
local function show(v)
    if v == nil then return "nil" end
    if type(v) == "number" then return string.format("%.5f", v) end
    if instanceof(v, "InventoryItem") then return v:getFullType() end
    return tostring(v)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and show(v) or "ERR"))
end
local READS = { "getHeat", "getAge", "getFreezingTime", "getCookingTime", "isFrozen", "isCooked", "isBurnt", "isFresh",
    "isRotten", "getHungChange", "getThirstChange", "getUnhappyChange", "getBoredomChange", "getCalories", "canBeFrozen",
    "isFreezing", "isThawing" }
local function read(title, it)
    local s = {}
    for _, k in ipairs(READS) do
        local ok, v = pcall(function() return it[k](it) end)
        table.insert(s, k .. "=" .. (ok and show(v) or "ERR"))
    end
    emit(title .. ": " .. table.concat(s, " "))
end
local function names(c)
    local s = {}
    for i = 0, c:getItems():size() - 1 do table.insert(s, c:getItems():get(i):getType()) end
    return table.concat(s, " ")
end
-- a time of day from 7 on keeps the age of the world a plain sum
local function at(nights, hour) time:setNightsSurvived(nights) time:setTimeOfDay(hour) end
local function box(ty) return ItemContainer.new(ty, nil, nil) end

emit("== loaded")
local foods = { "Base.Steak", "Base.Bread", "Base.Lettuce", "Base.Icecream", "Base.TinnedBeans", "Base.MeatPatty", "Base.Egg" }

emit("== age")
for _, t in ipairs(foods) do
    at(10, 8)
    local c = box("counter")
    local it = c:AddItem(t)
    try("made " .. t, function() return it end)
    if it then
        try("first", function() it:updateAge() end)
        for _, step in ipairs({ { 10, 8.2 }, { 10, 12 }, { 11, 8 }, { 13, 9.5 }, { 20, 7 }, { 60, 7 } }) do
            at(step[1], step[2])
            try("age", function() it:updateAge() end)
            read(t .. " " .. step[1] .. " " .. step[2], it)
        end
    end
end

emit("== thaw")
for _, t in ipairs({ "Base.Steak", "Base.Icecream", "Base.Bread" }) do
    for _, warm in ipairs({ 0, 1.7 }) do
        at(10, 8)
        local c = box("counter")
        c:setCustomTemperature(warm)
        try("temperature", function() return c:getTemperature() end)
        local it = c:AddItem(t)
        try("freeze", function() it:updateAge() it:freeze() end)
        read(t .. " frozen", it)
        for _, hour in ipairs({ 8.1, 8.5, 9, 9.6, 12 }) do
            at(10, hour)
            try("age", function() it:updateAge() end)
            read(t .. " " .. warm .. " " .. hour, it)
        end
    end
end

emit("== cook")
try("multiplier", function() return time:getMultiplier() end)
for _, t in ipairs({ "Base.Steak", "Base.MeatPatty", "Base.Bread", "Base.Egg" }) do
    for _, kind in ipairs({ "stove", "microwave" }) do
        at(10, 8)
        reseed()
        local c = box(kind)
        c:setCustomTemperature(1.9)
        local it = c:AddItem(t)
        try("age", function() it:updateAge() end)
        -- a food burnt for long makes a fire where the container stands: this one stands nowhere, so it stops at burnt
        for round = 1, 60 do
            local ok = pcall(function() for _ = 1, 100 do if not it:isBurnt() then it:update() end end end)
            time:setTimeOfDay(8 + round / 10)
            if round % 6 == 0 then read(t .. " " .. kind .. " " .. round .. " " .. tostring(ok), it) end
        end
        emit("in it: " .. names(c))
    end
end

emit("== set")
for _, f in ipairs({ { "setCooked", true }, { "setCooked", false }, { "setBurnt", true }, { "setFrozen", true },
    { "setFreezingTime", 40 }, { "setFreezingTime", 250 }, { "setFreezingTime", -5 }, { "setHeat", 2.5 }, { "setAge", 3 } }) do
    at(10, 8)
    local it = box("counter"):AddItem("Base.Steak")
    try(f[1] .. " " .. tostring(f[2]), function() it[f[1]](it, f[2]) end)
    read("Base.Steak", it)
end
