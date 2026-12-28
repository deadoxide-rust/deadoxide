-- luaanimals: run by the original game and by the port on the same save and seeds (LuaAnimalsProbe). Every line goes
-- through emit(); a call that fails prints ERR on both sides (its message is not compared). saved(animal) is the hex of
-- what IsoAnimal.save writes: every field a save keeps, in order.
local function show(v)
    if v == nil then return "nil" end
    if type(v) == "number" then return string.format("%.6f", v) end
    return tostring(v)
end
local function read(title, o, names)
    local s = {}
    for _, k in ipairs(names) do
        local ok, v = pcall(function() return o[k](o) end)
        table.insert(s, k .. "=" .. (ok and show(v) or "ERR"))
    end
    emit(title .. ": " .. table.concat(s, " "))
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and show(v) or "ERR"))
    return ok and v or nil
end
local ANIMAL = { "getAnimalID", "getAnimalType", "GetAnimSetName", "getMate", "getBabyType", "getMilkType",
    "getNextStageAnimalType", "getInventoryIconTextureName", "getTypeAndBreed", "isFemale", "isBaby", "isGeriatric",
    "isWild", "isDead", "canBeSheared", "canBeMilked", "canBePet", "canBeAttached", "canHaveEggs", "canPoop", "hasUdder",
    "haveMatingSeason", "isInMatingSeason", "needHutch", "needMom", "readyToBeSheared", "readyToBeMilked", "getHealth",
    "getStress", "getHunger", "getThirst", "getThirstBoost", "getHungerBoost", "getAnimalSize", "getAnimalOriginalSize",
    "getAnimalTrailerSize", "getMeatRatio", "getBloodQuantity", "getFeatherNumber", "getAge", "getEggsPerDay",
    "getFertilizedTimeMax", "getMinAgeForBaby", "getCurrentClutchSize", "getHoursSurvived" }
local DATA = { "getMilkQuantity", "getWoolQuantity", "getSize", "getOriginalSize", "getMinSize", "getMaxSize", "getWeight",
    "getMaxMilk", "getMinMilk", "getMaxMilkActual", "getMaxWool", "getMaxAgeGeriatric", "getGeriatricPercentage",
    "getPregnancyTime", "getFertilizedTime", "getDaysSurvived", "getClutchSize", "getAge", "isPregnant", "isFertilized",
    "canHaveMilk", "canHaveBaby", "getMilkInc", "getWoolInc", "getPregnantPeriod", "getTimeBeforeNextPregnancy",
    "haveLayingEggPeriod", "isInLayingEggPeriod" }
local ALLELE = { "getCurrentValue", "getTrueRatioValue", "isDominant", "isUsed", "getGeneticDisorder" }
local function dump(title, a)
    read(title, a, ANIMAL)
    read(title .. " data", a:getData(), DATA)
    try(title .. " saved", function() return saved(a) end)
end
local function genes(title, a)
    local list = a:getFullGenomeList()
    for i = 0, list:size() - 1 do
        local g = list:get(i)
        read(title .. " " .. g:getName() .. " 1", g:getAllele1(), ALLELE)
        read(title .. " " .. g:getName() .. " 2", g:getAllele2(), ALLELE)
    end
    local d = a:getGeneticDisorder()
    for i = 0, d:size() - 1 do emit(title .. " disorder " .. d:get(i)) end
end
local x, y, z = getPlayer():getXi(), getPlayer():getYi(), getPlayer():getZi()
local function make(kind, breed) return IsoAnimal.new(getCell(), x, y, z, kind, breed) end

emit("== loaded")
local defs = getAllAnimalsDefinitions()
for i = 0, defs:size() - 1 do
    local def = defs:get(i)
    local breeds = def:getBreeds()
    for j = 0, breeds:size() - 1 do
        local kind, breed = def:getAnimalType(), breeds:get(j):getName()
        local title = kind .. " " .. breed
        reseed()
        local ok, a = pcall(make, kind, breed)
        if ok then
            dump(title, a)
            genes(title, a)
            try(title .. " next", function() return make(kind, breed):getAnimalID() end)
        else
            emit(title .. " ERR")
        end
    end
end

emit("== ages")
for _, kind in ipairs({ "cowcalf", "cow", "bull", "chick", "hen", "ewe", "sow", "doe", "rat" }) do
    reseed()
    local breeds = AnimalDefinitions.getDef(kind):getBreeds()
    local a = make(kind, breeds:get(0):getName())
    for _, days in ipairs({ 0, 5, 40, 100, 400, 3000 }) do
        try(kind .. " age " .. days, function() a:setAgeDebug(days) end)
        dump(kind .. " " .. days, a)
    end
    try(kind .. " random age", function() a:randomizeAge() end)
    dump(kind .. " random", a)
end

emit("== away")
for _, kind in ipairs({ "cow", "hen", "ewe", "cowcalf" }) do
    for _, hours in ipairs({ 1, 23, 24, 200, 2000 }) do
        reseed()
        local a = make(kind, AnimalDefinitions.getDef(kind):getBreeds():get(0):getName())
        a:setWild(false)
        a:updateLastTimeSinceUpdate()
        try(kind .. " away " .. hours, function() a:updateStatsAway(hours) end)
        dump(kind .. " away " .. hours, a)
        try("next", function() return make("rat", nil):getAnimalID() end)
    end
end

emit("== products")
for seed = 1, 3 do
    reseed()
    for _ = 1, seed do make("rat", nil) end
    local cow = make("cow", "holstein")
    cow:setAgeDebug(500)
    local d = cow:getData()
    d:setCanHaveMilk(true)
    d:setMilkQuantity(8)
    dump("cow milk " .. seed, cow)
    for _ = 1, 30 do d:updateHungerAndThirst(false) end
    dump("cow hungry " .. seed, cow)
    d:updateHealth()
    dump("cow health " .. seed, cow)
    local ewe = make("ewe", "suffolk")
    ewe:setAgeDebug(500)
    ewe:getData():setWoolQuantity(6)
    dump("ewe wool " .. seed, ewe)
end

emit("== copy")
reseed()
local from, to = make("hen", "leghorn"), make("hen", "rhodeisland")
try("genome", function() to:copyGenome(from:getFullGenome()) end)
genes("copied", to)
to:setCustomName("Nugget")
to:changeStress(12.5)
to:setHealth(0.4)
dump("named", to)
for level = 0, 10, 2 do
    try("age text " .. level, function() return to:getAgeText(false, level) end)
    try("health text " .. level, function() return to:getHealthText(false, level) end)
    try("appearance " .. level, function() return to:getAppearanceText(false) end)
    try("stress " .. level, function() return to:getStressTxt(false, level) end)
end
