-- luatreatment: the treatment menu of the Health tab (ISHealthPanel:doBodyPartContextMenu) and the timed actions it
-- queues, run by the original game and by the port on the same saved player (LuaItemsProbe). Every line goes through
-- emit(); a call that fails prints ERR on both sides (its message is not compared).
local p = getSpecificPlayer(0)
local inv, body, stats = p:getInventory(), p:getBodyDamage(), p:getStats()

local function name(o)
    if o == nil then return "nil" end
    if instanceof(o, "InventoryItem") then return o:getFullType() end
    if type(o) == "number" then return string.format("%.4f", o) end
    return tostring(o)
end
local failures = false
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
    if not ok and failures then print("ERR " .. label .. ": " .. tostring(v)) end
end
local function part(k) return body:getBodyPart(BodyPartType[k]) end
local fields = { "HasInjury", "bandaged", "bitten", "bleeding", "scratched", "stitched", "deepWounded", "isCut", "IsInfected",
    "IsFakeInfected", "isInfectedWound", "isSplint", "haveGlass", "haveBullet", "isNeedBurnWash", "isGetBandageXp",
    "isGetStitchXp", "isGetSplintXp", "getBandageLife", "getScratchTime", "getBiteTime", "getDeepWoundTime", "getFractureTime",
    "getSplintFactor", "getBurnTime", "getCutTime", "getWoundInfectionLevel", "getStiffness", "getBleedingTime",
    "getAdditionalPain", "getStitchTime", "getPlantainFactor", "getComfreyFactor", "getGarlicFactor", "getAlcoholLevel",
    "getBandageType", "getSplintItem", "getLastTimeBurnWash", "getHealth", "IsBleedingStemmed", "IsCauterized", "isBandageDirty",
    "manipulatingUsername", "getPain", "getBandageNeededDamageLevel" }
local function wound(title, k)
    local b, out = part(k), title .. " " .. k
    for _, f in ipairs(fields) do
        local ok, v = pcall(function() return b[f](b) end)
        out = out .. " " .. (ok and name(v) or f .. ":ERR")
    end
    emit(out)
end
local function things()
    local count, order = {}, {}
    for i = 0, inv:getItems():size() - 1 do
        local it = inv:getItems():get(i)
        local t = it:getFullType() .. "/" .. it:getCurrentUses()
        if not count[t] then table.insert(order, t) end
        count[t] = (count[t] or 0) + 1
    end
    local out = "items"
    for _, t in ipairs(order) do out = out .. " " .. t .. (count[t] > 1 and "x" .. count[t] or "") end
    emit(out .. " weight " .. name(inv:getCapacityWeight()))
end
local function doctor()
    emit("doctor level " .. name(p:getPerkLevel(Perks.Doctor)) .. " xp " .. name(p:getXp():getXP(Perks.Doctor))
        .. " panic " .. name(stats:get(CharacterStat.PANIC)))
end

emit("== loaded")
reseed()
things()
doctor()

emit("== the items a treatment asks for")
for i = 0, inv:getItems():size() - 1 do
    local it = inv:getItems():get(i)
    local t = it:getType()
    for _, f in ipairs({ "getBandagePower", "getAlcoholPower", "isAlcoholic", "isInfected", "IsDrainable", "getModule",
        "getReplaceOnUse", "isDisappearOnUse", "isKeepOnDeplete" }) do
        try(t .. " " .. f, function() return it[f](it) end)
    end
    for _, k in ipairs({ "SEWING_NEEDLE", "THREAD", "REMOVE_GLASS", "REMOVE_BULLET", "REUSABLE_BANDAGE" }) do
        try(t .. " " .. k, function() return it:hasTag(ItemTag[k]) end)
    end
    try(t .. " hasComponent", function() return it:hasComponent(ComponentType.FluidContainer) end)
    try(t .. " hasComponent Durability", function() return it:hasComponent(ComponentType.Durability) end)
    if it:getFluidContainer() then
        local f = it:getFluidContainer()
        try(t .. " one container", function() return f == it:getFluidContainer() end)
        for _, k in ipairs({ "getAmount", "getCapacity", "getFreeCapacity", "getFilledRatio", "isEmpty", "isFull", "isMixture",
            "canPlayerEmpty", "isInputLocked", "isHiddenAmount", "isMultiTileMoveable", "getContainerName",
            "getTranslatedContainerName", "getUiName", "getPrimaryFluidAmount", "isWaterSource", "isWaterOnlySource", "isPoisonous",
            "isTainted", "isTaintedStatusKnown", "getPoisonRatio", "getPoisonEffect", "getRainCatcher", "isFilledWithCleanWater",
            "getCustomDrinkSound", "getTransferRate" }) do
            try(t .. " " .. k, function() return f[k](f) end)
        end
        local q = f:getProperties()
        for _, k in ipairs({ "getAlcohol", "getThirstChange", "getHungerChange", "getStressChange", "getUnhappyChange",
            "getFatigueChange", "getCalories", "getCarbohydrates", "getLipids", "getProteins", "getPoison", "getFluReduction",
            "getPainReduction", "getEnduranceChange", "getFoodSicknessChange", "hasProperties" }) do
            try(t .. " " .. k, function() return q[k](q) end)
        end
        local c = f:getColor()
        try(t .. " color", function() return name(c:getR()) .. name(c:getG()) .. name(c:getB()) end)
        for _, k in ipairs({ "Water", "TaintedWater", "Bleach", "Whiskey" }) do
            local w = Fluid.Get(k)
            try(t .. " contains " .. k, function() return f:contains(w) end)
            try(t .. " isPureFluid " .. k, function() return f:isPureFluid(w) end)
            try(t .. " isPrimaryFluid " .. k, function() return f:isPrimaryFluid(w) end)
            try(t .. " getSpecificFluidAmount " .. k, function() return f:getSpecificFluidAmount(w) end)
            try(t .. " getRatioForFluid " .. k, function() return f:getRatioForFluid(w) end)
        end
        local w = f:getPrimaryFluid()
        if w then
            for _, k in ipairs({ "getFluidTypeString", "getTranslatedName", "isPoisonous" }) do
                try(t .. " fluid " .. k, function() return w[k](w) end)
            end
            for _, k in ipairs({ "Beverage", "Alcoholic", "Hazardous", "Water", "Medical", "Poisons" }) do
                try(t .. " isCategory " .. k, function() return w:isCategory(FluidCategory[k]) end)
                try(t .. " isAllCategory " .. k, function() return f:isAllCategory(FluidCategory[k]) end)
            end
            try(t .. " same fluid", function() return w == Fluid.Get(w:getFluidTypeString()) end)
        end
    end
end

-- the menu, without the window it opens in
local options
local function fake()
    local c = { list = {} }
    function c:addOption(text, target, on, ...)
        local o = { text = text, target = target, on = on, args = { ... }, menu = self }
        table.insert(self.list, o)
        table.insert(options, o)
        return o
    end
    function c:getNew() return fake() end
    function c:addSubMenu(o, sub)
        o.sub = sub
        sub.under = o
    end
    function c:isEmpty() return #self.list == 0 end
    function c:setVisible() end
    function c:getIsVisible() return true end
    return c
end
ISContextMenu.get = function() return fake() end
getPlayerInventory = function()
    return { inventoryPane = { inventoryPage = { backpacks = { { inventory = inv },
        { inventory = inv:getFirstType("Bag_Schoolbag"):getInventory() } } } } }
end
getPlayerLoot = function() return { inventoryPane = { inventoryPage = { backpacks = {} } } } end
getPlayerInfoPanel = function() return nil end
local panel = setmetatable({ character = p, getAbsoluteX = function() return 0 end, getAbsoluteY = function() return 0 end },
    { __index = ISHealthPanel })
local function menu(k)
    options = {}
    local ok, err = pcall(function() panel:doBodyPartContextMenu(part(k), 3, 4) end)
    if not ok then print("ERR menu: " .. tostring(err)) end
    local out = "menu " .. k .. (ok and "" or " ERR")
    for _, o in ipairs(options) do
        out = out .. " | " .. tostring(o.text) .. (o.sub and " >" or "") .. " " .. tostring(o.args[1]) .. " " .. tostring(o.args[2])
            .. (o.itemForTexture and " " .. o.itemForTexture:getFullType() or "")
    end
    emit(out)
end

-- every action the queue holds, each one ended after two updates
local function drain()
    local queue = ISTimedActionQueue.getTimedActionQueue(p)
    for step = 1, 12 do
        local act = queue.queue[1]
        if not act then break end
        local a = act.action
        try("  " .. act.Type .. " maxTime", function() return act.maxTime end)
        try("  valid", function() return a:valid() end)
        try("  waitToStart", function() a:waitToStart() return a:isStarted() end)
        for i = 1, 2 do try("  update", function() a:update() return a:getJobDelta() end) end
        try("  BandageType", function() return p:getVariableString("BandageType") end)
        try("  PerformingAction", function() return p:getVariableString("PerformingAction") end)
        try("  end", function() if not a:finished() then a:setCurrentTime(100000) a:update() end return a:finished() end)
        try("  perform", function() a:perform() return true end)
        try("  complete", function() a:complete() return true end)
        try("  removed", function() p:getCharacterActions():remove(a) return p:getCharacterActions():size() end)
        if queue.queue[1] == act then
            emit("  STUCK")
            queue.queue = {}
        end
    end
end
-- picks the option of the open menu whose text and first arguments hold `what`, of the submenu of the option `under` if given
local function choose(k, what, under)
    menu(k)
    for _, o in ipairs(options) do
        local all = tostring(o.text) .. " " .. tostring(o.args[1]) .. " " .. tostring(o.args[2])
        if o.on and string.find(all, what, 1, true) and (not under or o.menu.under and o.menu.under.text == under) then
            emit("chose " .. all)
            local ok, err = pcall(o.on, o.target, o.args[1], o.args[2], o.args[3])
            if not ok then
                emit("chose ERR")
                print("ERR choose: " .. tostring(err))
            end
            drain()
            wound("after", k)
            things()
            doctor()
            return
        end
    end
    emit("no option " .. what)
end

emit("== wounds")
local hurt = {
    Hand_L = function(b) b:setScratched(true, true) end,
    Hand_R = function(b) b:setCut(true) end,
    ForeArm_L = function(b) b:generateDeepWound() end,
    ForeArm_R = function(b) b:generateDeepShardWound() end,
    UpperArm_L = function(b) b:setHaveBullet(true, 0) end,
    UpperArm_R = function(b) b:setBurned() end,
    Torso_Upper = function(b) b:SetBitten(true) end,
    Torso_Lower = function(b) b:SetScratchedWindow(true) end,
    Glass = function(b) b:generateDeepShardWound() end,
    Head = function(b) b:SetBitten(true, false) end,
    Neck = function(b) b:setCut(true, false) end,
    Groin = function(b) b:setScratched(true, false) end,
    UpperLeg_L = function(b) b:setFractureTime(21) end,
    UpperLeg_R = function(b) b:setFractureTime(33) end,
    LowerLeg_L = function(b) b:generateDeepWound() end,
    LowerLeg_R = function(b) b:setBurnTime(50) b:setNeedBurnWash(true) end,
    Foot_L = function(b) b:setInfectedWound(true) b:setWoundInfectionLevel(4) end,
    Foot_R = function(b) b:setBleedingTime(10) b:setDeepWounded(true) b:setDeepWoundTime(9) end,
}
for i = 0, BodyPartType.ToIndex(BodyPartType.MAX) - 1 do
    local k = BodyPartType.ToString(BodyPartType.FromIndex(i))
    wound("before", k)
    try("wound " .. k, function() hurt[k](part(k)) return true end)
    wound("hurt", k)
    menu(k)
end

emit("== treatments")
choose("Hand_L", "Base.Bandage")
choose("Hand_L", getText("ContextMenu_Remove_Bandage"))
choose("Hand_L", "Base.AlcoholBandage")
choose("Hand_L", getText("ContextMenu_Remove_Bandage"))
choose("Hand_R", "Base.RippedSheetsDirty")
choose("Hand_R", getText("ContextMenu_Remove_Bandage"))
choose("Hand_R", "Base.Disinfectant")
choose("Hand_R", "Base.AlcoholWipes")
choose("Hand_R", "Base.Whiskey")
choose("Hand_R", "Base.AlcoholedCottonBalls")
choose("ForeArm_L", "Base.SutureNeedle")
choose("ForeArm_L", getText("ContextMenu_Remove_Stitch"))
choose("ForeArm_L", "Base.Needle")
choose("ForeArm_R", "Hands")
choose("ForeArm_R", "Base.Needle")
hurt.Glass(part("Torso_Lower"))
choose("Torso_Lower", "Base.Tweezers")
choose("Torso_Lower", "Base.Needle")
choose("UpperArm_L", "Base.SutureNeedleHolder")
choose("UpperArm_R", "Base.Bandage")
choose("LowerLeg_R", "Base.Bandage", getText("ContextMenu_Clean_Burn"))
menu("LowerLeg_R")
choose("LowerLeg_R", "Base.Bandage", getText("ContextMenu_Bandage"))
choose("UpperLeg_L", "Base.Splint")
choose("UpperLeg_L", getText("ContextMenu_Remove_Splint"))
choose("UpperLeg_R", "Base.RippedSheets Base.Plank")
choose("UpperLeg_R", getText("ContextMenu_Remove_Splint"))
choose("Groin", "PlantainCataplasm")
choose("Neck", "ComfreyCataplasm")
choose("Head", "WildGarlicCataplasm")
choose("Head", "Base.Bandaid")
choose("Head", getText("ContextMenu_Remove_Bandage"))
choose("Torso_Upper", "Base.RippedSheets")
choose("Foot_R", "Base.DenimStrips")
choose("Foot_R", getText("ContextMenu_Remove_Bandage"))
for i = 0, BodyPartType.ToIndex(BodyPartType.MAX) - 1 do
    local k = BodyPartType.ToString(BodyPartType.FromIndex(i))
    menu(k)
    wound("end", k)
end

emit("== the setters, by sandbox option and trait")
local traits = p:getCharacterTraits()
local severity = getSandboxOptions():getOptionByName("InjurySeverity")
for _, trait in ipairs({ "none", "FAST_HEALER", "SLOW_HEALER" }) do
    if trait ~= "none" then try("add " .. trait, function() traits:add(CharacterTrait[trait]) return p:hasTrait(CharacterTrait[trait]) end) end
    for s = 1, 3 do
        try("severity " .. s, function() severity:setValue(s) return severity:getValue() end)
        for i, k in ipairs({ "Hand_L", "Hand_R", "ForeArm_L", "ForeArm_R", "UpperArm_L", "UpperArm_R", "Torso_Upper",
            "Torso_Lower", "Head", "Neck", "Groin" }) do
            reseed()
            try("restore", function() part(k):RestoreToFullHealth() return true end)
            try("wound " .. k, function() hurt[k](part(k)) return true end)
            wound(trait .. " " .. s, k)
        end
        for _, time in ipairs({ 12, 39, 45, 90 }) do
            part("Neck"):RestoreToFullHealth()
            try("stitch", function() part("Neck"):setStitched(true) part("Neck"):setStitchTime(time) return true end)
            wound("stitched " .. time, "Neck")
            try("unstitch", function() part("Neck"):setStitched(false) return true end)
            wound("unstitched " .. time, "Neck")
        end
        for _, level in ipairs({ 0, 3, 10 }) do
            part("Neck"):RestoreToFullHealth()
            try("bullet", function() part("Neck"):setHaveBullet(true, level) part("Neck"):setHaveBullet(false, level) return true end)
            wound("bullet out " .. level, "Neck")
        end
    end
    if trait ~= "none" then try("remove " .. trait, function() traits:remove(CharacterTrait[trait]) return p:hasTrait(CharacterTrait[trait]) end) end
end
severity:setValue(2)
local b = part("Foot_L")
for _, c in ipairs({ { "setStiffness", 130 }, { "setStiffness", -4 }, { "setPlantainFactor", 130 }, { "setComfreyFactor", -1 },
    { "setGarlicFactor", 55.5 }, { "setAlcoholLevel", 7 }, { "setAdditionalPain", 33 }, { "setWoundInfectionLevel", -5 },
    { "setBiteTime", 12 }, { "setScratchTime", 170 }, { "setCutTime", 170 }, { "setBandageLife", 3 }, { "setBandageType", "Base.Bandage" },
    { "setSplintItem", "Base.Plank" }, { "setSplintFactor", 2 }, { "SetInfected", true }, { "SetFakeInfected", true },
    { "setBleeding", true }, { "setGetBandageXp", false }, { "setGetStitchXp", false }, { "setGetSplintXp", false },
    { "setLastTimeBurnWash", 6 }, { "setManipulatingUsername", "someone" }, { "setBandageType" }, { "setManipulatingUsername" },
    { "SetHealth", 61 }, { "AddHealth", 70 }, { "ReduceHealth", 30 }, { "AddDamage", 5 } }) do
    try(c[1], function() b[c[1]](b, c[2]) return true end)
    wound(c[1], "Foot_L")
end
try("SetBandaged", function() body:SetBandaged(BodyPartType.ToIndex(BodyPartType.Foot_L), true, 4.5, true, "Base.AlcoholBandage") return true end)
wound("SetBandaged", "Foot_L")
try("setBandaged", function() b:setBandaged(false, 0) return true end)
wound("setBandaged", "Foot_L")
try("setBandaged 4", function() b:setBandaged(true, 2, false, "Base.Bandage") return true end)
wound("setBandaged 4", "Foot_L")

emit("== experience")
local events = {}
Events.AddXP.Add(function(chr, perk, amount) table.insert(events, "AddXP " .. tostring(perk) .. " " .. name(amount)) end)
Events.LevelPerk.Add(function(chr, perk, level, up)
    table.insert(events, "LevelPerk " .. tostring(perk) .. " " .. name(level) .. " " .. tostring(up))
end)
local function skill(title, perk, f)
    events = {}
    try(title, function() f() return true end)
    emit(title .. " " .. tostring(perk) .. " level " .. name(p:getPerkLevel(perk)) .. " xp " .. name(p:getXp():getXP(perk))
        .. " multiplier " .. name(p:getXp():getMultiplier(perk)) .. " | " .. table.concat(events, " | ") .. " | fitness "
        .. name(stats:get(CharacterStat.FITNESS)))
end
local perks = { Perks.Doctor, Perks.Fitness, Perks.Strength, Perks.Sprinting, Perks.Axe, Perks.Aiming, Perks.Woodwork, Perks.Cooking,
    Perks.PlantScavenging }
local function learn(title)
    for _, perk in ipairs(perks) do
        for _, amount in ipairs({ 1, 15, 90, 700 }) do
            skill(title .. " addXp " .. amount, perk, function() addXp(p, perk, amount) end)
        end
        skill(title .. " addXpNoMultiplier", perk, function() addXpNoMultiplier(p, perk, 130) end)
        skill(title .. " AddXP", perk, function() p:getXp():AddXP(perk, 130) end)
        skill(title .. " AddXP loses", perk, function() p:getXp():AddXP(perk, -400) end)
    end
end
learn("plain")
for _, trait in ipairs({ "FAST_LEARNER", "SLOW_LEARNER", "PACIFIST", "CRAFTY" }) do
    traits:add(CharacterTrait[trait])
    learn(trait)
    traits:remove(CharacterTrait[trait])
end
skill("addXpMultiplier", Perks.Doctor, function() addXpMultiplier(p, Perks.Doctor, 3, 1, 4) end)
skill("multiplied", Perks.Doctor, function() addXp(p, Perks.Doctor, 50) end)
skill("past the book", Perks.Doctor, function() addXp(p, Perks.Doctor, 5000) end)
skill("every level", Perks.Doctor, function() addXp(p, Perks.Doctor, 90000) end)
skill("over", Perks.Doctor, function() addXp(p, Perks.Doctor, 5) end)

emit("== tags")
for _, id in ipairs({ "SewingNeedle", "Thread", "sewing_needle", "base:sewingneedle", "base:thread", "NoSuchTag" }) do
    try("tag " .. id, function() return ItemTag.get(ResourceLocation.of(id)) end)
    try("has " .. id, function() return inv:getFirstType("SutureNeedle"):hasTag(ItemTag.get(ResourceLocation.of(id))) end)
end
-- without the plain needle and thread the menu looks for the tags
for _, k in ipairs({ "Base.Needle", "Base.Thread" }) do
    while inv:getFirstType(k) do inv:Remove(inv:getFirstType(k)) end
end
part("Neck"):generateDeepWound()
menu("Neck")
inv:AddItem("Base.Thread")
menu("Neck")

emit("== fluids")
local names = { "Water", "Petrol", "RubbingAlcohol", "TaintedWater", "Beer", "Whiskey", "SodaPop", "Coffee", "Tea", "Wine", "Bleach",
    "Blood", "Honey", "Mead", "Acid", "SpiffoJuice", "SecretFlavoring", "CarbonatedWater", "CowMilk", "SheepMilk", "CleaningLiquid",
    "AnimalBlood", "AnimalGrease", "Dye", "HairDye", "PoisonPotent", "AnimalMilk", "Cola", "ColaDiet", "GingerAle", "Cologne", "Perfume",
    "JuiceTomato", "Vodka", "Champagne", "Nothing" }
local measures = { "getAlcohol", "getThirstChange", "getHungerChange", "getStressChange", "getUnhappyChange", "getFatigueChange",
    "getCalories", "getCarbohydrates", "getLipids", "getProteins", "getPoison", "getFluReduction", "getPainReduction",
    "getEnduranceChange", "getFoodSicknessChange" }
local bottle = inv:getFirstType("Whiskey"):getFluidContainer()
local flask = inv:getFirstType("WaterBottle"):getFluidContainer()
local function fluid(title, f)
    local out = title .. " " .. name(f:getAmount()) .. " " .. f:getUiName() .. " " .. tostring(f:isFull()) .. tostring(f:isMixture())
        .. tostring(f:isPoisonous()) .. tostring(f:isTaintedStatusKnown()) .. tostring(f:isWaterOnlySource()) .. " " .. name(f:getPoisonRatio())
        .. " " .. tostring(f:getPoisonEffect()) .. " " .. tostring(f:getPrimaryFluid()) .. " " .. name(f:getPrimaryFluidAmount())
    local q, c = f:getProperties(), f:getColor()
    for _, k in ipairs(measures) do out = out .. " " .. name(q[k](q)) end
    emit(out .. " " .. name(c:getR()) .. " " .. name(c:getG()) .. " " .. name(c:getB()))
end
for _, k in ipairs(names) do
    try("get " .. k, function() return Fluid.Get(k) end)
    bottle:Empty()
    try("add " .. k, function() bottle:addFluid(k, 0.3) return true end)
    fluid(k, bottle)
    local row = "blend " .. k
    for _, o in ipairs(names) do
        local a, b = Fluid.Get(k), Fluid.Get(o)
        if a and b then row = row .. " " .. (a:canBlendWith(b) and 1 or 0) .. (bottle:canAddFluid(b) and 1 or 0) end
    end
    emit(row)
end
bottle:Empty()
fluid("empty", bottle)
for _, k in ipairs({ "Water", "Whiskey", "Bleach", "TaintedWater", "Cola", "Coffee", "Tea", "Wine", "Beer", "Mead", "Vodka" }) do
    try("mix " .. k, function() bottle:addFluid(k, 0.07) return true end)
    fluid("with " .. k, bottle)
end
try("type", function() bottle:addFluid(FluidType.Water, 0.01) return true end)
try("fluid", function() bottle:addFluid(Fluid.Water, 0.01) return true end)
try("none", function() bottle:addFluid("Water", -1) return true end)
fluid("typed", bottle)
for _, f in ipairs({ function() bottle:adjustAmount(0.4) end, function() bottle:adjustSpecificFluidAmount(Fluid.Get("Whiskey"), 0.2) end,
    function() bottle:adjustSpecificFluidAmount(Fluid.Get("Water"), 0) end, function() bottle:removeFluid(0.11) end,
    function() flask:copyFluidsFrom(bottle) end, function() bottle:adjustAmount(50) end, function() bottle:addFluid("Water", 9) end,
    function() bottle:setInputLocked(true) bottle:addFluid("Water", 1) end, function() bottle:removeFluid() end,
    function() bottle:setInputLocked(false) bottle:addFluid("Water", 0.9995) end, function() bottle:adjustAmount(0) end }) do
    try("change", function() f() return true end)
    fluid("bottle", bottle)
    fluid("flask", flask)
end
