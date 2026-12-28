-- luameal: run by the original game and by the port on the same saved player (LuaItemsProbe). Every line goes through
-- emit(); a call that fails prints ERR on both sides (its message is not compared).
local p = getSpecificPlayer(0)
local inv, stats, food, body = p:getInventory(), p:getStats(), p:getNutrition(), p:getBodyDamage()

local function name(o)
    if o == nil then return "nil" end
    if instanceof(o, "InventoryItem") then return o:getFullType() end
    if type(o) == "number" then return string.format("%.5f", o) end
    return tostring(o)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
end
local names = { "HUNGER", "THIRST", "ENDURANCE", "STRESS", "FATIGUE", "BOREDOM", "UNHAPPINESS", "POISON", "PAIN",
    "FOOD_SICKNESS", "INTOXICATION", "NICOTINE_WITHDRAWAL" }
local function person(title)
    emit("-- " .. title)
    for _, k in ipairs(names) do try("  " .. k, function() return stats:get(CharacterStat[k]) end) end
    for _, k in ipairs({ "getCalories", "getCarbohydrates", "getProteins", "getLipids" }) do
        try("  " .. k, function() return food[k](food) end)
    end
    for _, k in ipairs({ "getHealthFromFoodTimer", "getPainReduction", "getColdReduction" }) do
        try("  " .. k, function() return body[k](body) end)
    end
    for _, k in ipairs({ "getBetaEffect", "getBetaDelta", "getDepressEffect", "getDepressDelta", "getPainEffect",
        "getPainDelta", "getSleepingTabletEffect", "getSleepingTabletDelta", "getSleepingPillsTaken",
        "getTimeSinceLastSmoke" }) do
        try("  " .. k, function() return p[k](p) end)
    end
end
local function bag(title)
    local s = {}
    for i = 0, inv:getItems():size() - 1 do
        local it = inv:getItems():get(i)
        table.insert(s, it:getType() .. ":" .. string.format("%.3f", it:getActualWeight()))
    end
    emit("== " .. title .. ": " .. table.concat(s, " "))
end
-- the middle of every scale, so that both signs of a change show
local function middle()
    for _, k in ipairs({ "HUNGER", "THIRST", "ENDURANCE", "STRESS", "FATIGUE" }) do stats:set(CharacterStat[k], 0.5) end
    for _, k in ipairs({ "BOREDOM", "UNHAPPINESS", "POISON", "FOOD_SICKNESS" }) do stats:set(CharacterStat[k], 50) end
end
local function of(t)
    local l = {}
    for i = 0, inv:getItems():size() - 1 do
        local it = inv:getItems():get(i)
        if it:getType() == t then table.insert(l, it) end
    end
    return l
end
emit("== loaded")
bag("packed")
person("before")

local pills = { "PillsBeta", "PillsAntiDep", "PillsSleepingTablets", "Pills", "PillsVitamins", "RatPoison", "CorrectionFluid" }
for _, drunk in ipairs({ 0, 10, 60 }) do
    for _, t in ipairs(pills) do
        reseed()
        middle()
        stats:set(CharacterStat.INTOXICATION, drunk)
        local it = of(t)[1]
        try("pill " .. t, function() body:JustTookPill(it) return it:getCurrentUsesFloat() end)
        person(t .. " " .. drunk)
    end
end
local last = of("PillsVitamins")
try("the last pill", function() body:JustTookPill(last[#last]) return #of("PillsVitamins") end)
try("no pill", function() body:JustTookPill(nil) end)
bag("pills taken")

-- the game's own action takes one more
local act = ISTakePillAction:new(p, of("Pills")[1])
try("ISTakePillAction", function() return act:complete() end)
person("action")

local traits = p:getCharacterTraits()
stats:set(CharacterStat.INTOXICATION, 0)
local drinks = { "WaterBottle", "PopBottle", "Whiskey", "BeerBottle", "Wine", "Bleach", "Milk", "JuiceBox", "Pop" }
for pass, trait in ipairs({ "none", "IRON_GUT", "WEAK_STOMACH" }) do
    if trait ~= "none" then traits:add(CharacterTrait[trait]) end
    for _, t in ipairs(drinks) do
        for i, it in ipairs(of(t)) do
            -- each trait its own bottles, and the special ones (4 and on) a third each
            if (i == pass or i > 3) and it:getFluidContainer() then
                local c = it:getFluidContainer()
                middle()
                stats:set(CharacterStat.HUNGER, 0.3 * pass)
                local label = trait .. " " .. t .. i
                try("drink " .. label, function() return p:DrinkFluid(it, 0.3) end)
                try("left", function() return c:getAmount() end)
                person(label)
                if i <= 3 then
                    try("drink the container " .. label, function() return p:DrinkFluid(c, 0.5, true) end)
                    person(label .. " container")
                    local a = ISDrinkFluidAction:new(p, it, 1)
                    try("ISDrinkFluidAction", function() a:updateEat(0.5) return c:getAmount() end)
                    try("complete", function() return a:complete() end)
                    try("left", function() return c:getAmount() end)
                    person(label .. " all")
                    try("drink the empty one", function() return p:DrinkFluid(it, 1) end)
                end
            end
        end
    end
    if trait ~= "none" then traits:remove(CharacterTrait[trait]) end
end
try("drink a pill", function() return p:DrinkFluid(of("Pills")[1], 1) end)
try("drink nil", function() return p:DrinkFluid(nil, 1) end)
bag("drinks drunk")

for i, t in ipairs({ "CannedCornOpen", "OpenBeans", "CannedCornOpen", "OpenBeans" }) do
    local it = of(t)[1]
    middle()
    if i > 2 then p:setPrimaryHandItem(it) end
    try("eat a part of " .. t, function() return p:Eat(it, 0.25) end)
    person("part of " .. t)
    try("eat the rest", function() return p:Eat(it, 1) end)
    person("all of " .. t)
    try("in hand", function() return p:getPrimaryHandItem() end)
    bag("eaten")
end
