-- luaitemfields: the fields of items that Lua reads and sets: condition and breaking, ammunition, models, sounds, colours,
-- guns, literature, food. Run by the original game and by the port (LuaItemsProbe). A failing call prints ERR on both.
local p = getSpecificPlayer(0)
local inv = p:getInventory()
local function show(o)
    if o == nil then return "nil" end
    if type(o) == "number" then return string.format("%.4f", o) end
    if instanceof(o, "InventoryItem") then return o:getFullType() end
    if instanceof(o, "ArrayList") then
        local s = "["
        for i = 0, o:size() - 1 do s = s .. (i > 0 and " " or "") .. show(o:get(i)) end
        return s .. "]"
    end
    return tostring(o)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and show(v) or "ERR"))
end

emit("== loaded")
emit("== constants")
for _, name in ipairs({"BULLETS_3030", "BULLETS_308", "BULLETS_357", "BULLETS_38", "BULLETS_44", "BULLETS_45", "BULLETS_556",
    "BULLETS_9MM", "CAP_GUN_CAP", "SHOTGUN_SHELLS"}) do
    local a = AmmoType[name]
    try(name, function() return tostring(a) .. " " .. a:getItemKey() .. " " .. a:getTranslationName() .. " " .. tostring(a:equals(AmmoType[name])) end)
    try("  get", function() return AmmoType.get(ResourceLocation.of(tostring(a))) == a end)
end
try("no such ammo", function() return AmmoType.get(ResourceLocation.of("base:none")) end)
for _, name in ipairs({"NONE", "BOLT_ACTION", "BOLT_ACTION_NO_MAG", "DOUBLE_BARREL_SHOTGUN", "DOUBLE_BARREL_SHOTGUN_SAWN",
    "HANDGUN", "LEVER_ACTION", "REVOLVER", "SHOTGUN"}) do
    local t = WeaponReloadType[name]
    try(name, function() return "[" .. tostring(t) .. "] " .. t:name() .. " " .. t:ordinal() .. " " .. tostring(WeaponReloadType.fromValue(tostring(t)) == t) end)
end
try("no such reload", function() return WeaponReloadType.fromValue("x"):name() end)
try("model key", function() return tostring(ModelKey.TIN_CAN_EMPTY) .. " " .. ModelKey.MYSTERY_CAN_OPEN:id() end)

-- every getter without arguments, on one item of each kind
local getters = {
    "getAmmoType", "getStaticModel", "getWorldStaticModel", "getBreakSound", "getDescription", "getTooltip", "getAttachSound",
    "getDetachSound", "getDropSound", "getPlaceOneSound", "getPlaceMultipleSound", "getPourLiquidOnGroundSound",
    "getOpeningRecipe", "getDoubleClickRecipe", "getMakeUpType", "getConsolidateOption", "getAnimalFeedType",
    "getClothingItemName", "getItemAfterCleaning", "isAnimalFeed", "getMaxMilk", "getFireFuelRatio", "getEngineLoudness",
    "isCanBandage", "isVisualAid", "isRemoteController", "canBeRemote", "isProtectFromRainWhileEquipped", "isSpice", "IsMap",
    "getColorRed", "getColorGreen", "getColorBlue", "getA", "isCustomColor", "getWorldXRotation",
    "getWorldYRotation", "getWorldZRotation", "isCustomName", "getRemoteRange", "getMaxCapacity", "haveExtraItems", "getExtraItems",
    "getStashMap", "isWaterSource", "isDamaged", "isSharpenable", "getConditionLowerChance", "getLightStrength", "canEmitLight",
}
local weapon = {
    "getAmmoPerShoot", "getEjectAmmoStartSound", "getEjectAmmoSound", "getEjectAmmoStopSound", "getInsertAmmoStartSound",
    "getInsertAmmoSound", "getInsertAmmoStopSound", "getRackSound", "getClickSound", "getShellFallSound", "getDoorHitSound",
    "getDamageCategory", "getWeaponReloadType", "isRackAfterShoot", "isInsertAllBulletsReload", "isManuallyRemoveSpentRounds",
    "needToBeClosedOnceReload", "canChamberRound", "getJamGunChance", "getEnduranceMod", "isUseEndurance", "getMinDamage",
    "getMaxDamage", "getWeaponSprite", "getFireMode", "getFireModePossibilities", "isSelectFire",
}
local literature = {"getLvlSkillTrained", "getNumLevelsTrained", "getReadType", "getAlreadyReadPages", "canBeWrite", "getLockedBy", "isEmptyPages"}
local food = {"getMilkType", "getSpices", "isbDangerousUncooked", "isBadCold", "isGoodHot", "isAnimalSkeleton", "getAge"}
local function all(it, list)
    for _, m in ipairs(list) do try("  " .. m, function() return it[m](it) end) end
end
local types = {
    "Base.Pistol", "Base.Pistol2", "Base.Revolver", "Base.Shotgun", "Base.DoubleBarrelShotgun", "Base.VarmintRifle", "Base.HuntingRifle",
    "Base.AssaultRifle", "Base.AssaultRifle2", "Base.9mmClip", "Base.556Clip", "Base.Bullets9mm", "Base.Axe", "Base.HandAxe", "Base.KitchenKnife",
    "Base.BaseballBat", "Base.SpearCrafted", "Base.PipeBomb", "Base.Hammer", "Base.Saw", "Base.Bucket", "Base.Pot", "Base.WaterBottle",
    "Base.PopBottle", "Base.Whiskey", "Base.TinnedBeans", "Base.CannedCorn", "Base.TinOpener", "Base.Steak", "Base.Egg", "Base.Salt", "Base.Pepper",
    "Base.Milk", "Base.Cheese", "Base.Apple", "Base.Book", "Base.BookCarpentry1", "Base.CookingMag1", "Base.Notebook", "Base.Newspaper",
    "Base.HandTorch", "Base.Candle", "Base.Lighter", "Base.Battery", "Base.Thread", "Base.Bandage", "Base.RippedSheetsDirty", "Base.Lipstick",
    "Base.Umbrella", "Base.Glasses", "Base.Jacket_Leather", "Base.Hat_CrashHelmet", "Base.Bag_Schoolbag", "Base.Key1", "Base.LouisvilleMap1",
    "Base.RemoteCraftedV1", "Base.TinCanEmpty", "Base.Plank", "Base.Log", "Base.Money", "Base.AnimalFeedBag", "Base.Dirtbag",
}
local made = {}
-- the kind of a hand axe is drawn
reseed()
for _, t in ipairs(types) do
    local it = inv:AddItem(t)
    made[t] = it
    emit("== " .. t .. " " .. show(it) .. " " .. (it and it:getID() or "-") .. " " .. ZombRand(1000000))
    if it then
        all(it, getters)
        if instanceof(it, "HandWeapon") then all(it, weapon); try("  fatigue", function() return it:getFatigueMod(p) end) end
        if instanceof(it, "Literature") then all(it, literature); try("  known", function() return it:getKnownRecipes(p) end) end
        if instanceof(it, "Food") then all(it, food) end
        for _, id in ipairs({"Activate", "Deactivate", "Nothing"}) do try("  sound " .. id, function() return it:getSoundByID(id) end) end
        try("  owner", function() return it:getOwner() == p end)
        try("  player", function() return it:getPlayer() == p end)
        try("  outermost", function() return it:getOutermostContainer() == inv end)
        try("  activation", function() it:playActivateDeactivateSound() end)
    end
end

emit("== the ammunition scripts ask about")
try("same object", function() return made["Base.Shotgun"]:getAmmoType() == AmmoType.SHOTGUN_SHELLS end)
try("other object", function() return made["Base.Pistol"]:getAmmoType() == AmmoType.SHOTGUN_SHELLS end)
try("same reload", function() return made["Base.Shotgun"]:getWeaponReloadType() == WeaponReloadType.SHOTGUN end)
try("key", function() return inv:containsWithModule(made["Base.Pistol"]:getAmmoType():getItemKey()) end)

emit("== condition")
local function cond(it) return it:getCondition() .. "/" .. it:getConditionMax() .. " " .. tostring(it:isBroken()) .. " " .. tostring(it:isDamaged()) end
for _, t in ipairs({"Base.Axe", "Base.KitchenKnife", "Base.Pistol", "Base.Jacket_Leather", "Base.HandTorch", "Base.BaseballBat"}) do
    local it = made[t]
    emit(t .. " " .. ZombRand(1000000))
    -- a break calls the item's OnBreak script, which asks IsoPlayer.isAttacking (not ported): only items without one break here
    local breaks = t ~= "Base.Axe" and t ~= "Base.KitchenKnife" and t ~= "Base.BaseballBat"
    for _, v in ipairs(breaks and {3, 5, 0, 2.9, -4, 999} or {3, 5, 2.9, 999}) do
        try("  set " .. v, function() it:setCondition(v) return cond(it) end)
        try("  quiet " .. v, function() it:setConditionNoSound(v) return cond(it) end)
        try("  false " .. v, function() it:setCondition(v, false) return cond(it) end)
    end
    try("  max", function() it:setConditionMax(6) it:setCondition(50) return cond(it) end)
    if breaks then try("  broken", function() it:setBroken(true) return cond(it) end) end
    try("  mended", function() it:setBroken(false) return cond(it) end)
    for i = 1, 4 do try("  random", function() it:randomizeCondition() return cond(it) end) end
end
local axe, axe2 = made["Base.Axe"], inv:AddItem("Base.HandAxe")
emit("axe " .. axe2:getID())
axe:setCondition(2)
try("from", function() axe2:setConditionFrom(axe) return cond(axe2) end)
try("from head", function() axe2:setConditionFromHeadCondition(axe) return cond(axe2) end)
local knife, knife2 = inv:AddItem("Base.KitchenKnife"), inv:AddItem("Base.HuntingKnife")
-- few enough checks for nothing to break
for i = 1, 15 do try("  sharpness check", function() return tostring(knife:sharpnessCheck(0, 0.1)) .. " " .. show(knife:getSharpness()) end) end
try("sharpness from", function() knife2:setSharpnessFrom(knife) return knife2:getSharpness() end)
try("sharpenable", function() return knife:isSharpenable() end)
local bat = inv:AddItem("Base.BaseballBat")
local function wear(label, it, n, f)
    for i = 1, n do try(label, function() return tostring(f(it)) .. " " .. cond(it) .. " " .. show(it:hasSharpness() and it:getSharpness() or 0)
        .. " " .. (it:hasHeadCondition() and it:getHeadCondition() or 0) end) end
end
wear("  damage", bat, 12, function(i) return i:damageCheck() end)
wear("  damage 0 0.1", bat, 12, function(i) return i:damageCheck(0, 0.1) end)
wear("  damage no maintenance", axe2, 4, function(i) return i:damageCheck(0, 0.05, false) end)
wear("  damage off", axe2, 4, function(i) return i:damageCheck(1, 0.02, true, false) end)

emit("== set")
local it = inv:AddItem("Base.Plank")
try("break sound", function() it:setBreakSound("Boom") return it:getBreakSound() end)
try("no break sound", function() it:setBreakSound(nil) return it:getBreakSound() end)
try("description", function() it:setDescription("text") return it:getDescription() end)
try("static model", function() it:setStaticModel("Axe") return it:getStaticModel() end)
try("static model key", function() it:setStaticModel(ModelKey.MYSTERY_CAN_OPEN) return it:getStaticModel() end)
try("static model nil", function() it:setWorldStaticModel("Axe") it:getModData().x = 1 return it:getWorldStaticModel() end)
try("world model key", function() it:setWorldStaticModel(ModelKey.TIN_CAN_EMPTY) return it:getWorldStaticModel() end)
try("tooltip", function() it:setTooltip("Tooltip_x") return it:getTooltip() end)
try("red", function() it:setColorRed(0.1) it:setColorGreen(0.2) it:setColorBlue(0.3) return show(it:getColorRed()) .. show(it:getColorGreen()) .. show(it:getColorBlue()) end)
try("custom colour", function() it:setCustomColor(true) return it:isCustomColor() end)
try("rotation", function() it:setWorldXRotation(10) it:setWorldYRotation(20.5) it:setWorldZRotation(370) return show(it:getWorldXRotation()) .. show(it:getWorldYRotation()) .. show(it:getWorldZRotation()) end)
try("custom name", function() it:setName("mine") it:setCustomName(true) return tostring(it:isCustomName()) .. it:getName() end)
try("not custom", function() it:setCustomName(false) return it:isCustomName() end)
try("capacity", function() it:setMaxCapacity(12) return it:getMaxCapacity() end)
try("key", function() made["Base.Key1"]:setKeyId(77) return made["Base.Key1"]:getKeyId() end)
local gun = made["Base.AssaultRifle"]
try("damage", function() gun:setMinDamage(0.5) gun:setMaxDamage(1.25) return show(gun:getMinDamage()) .. show(gun:getMaxDamage()) end)
try("mode", function() gun:setFireMode("Single") return gun:getFireMode() end)
try("sprite", function() gun:setWeaponSprite("Axe") return tostring(gun:getWeaponSprite()) .. " " .. tostring(gun:getStaticModel()) end)
try("a food's age", function() local a = made["Base.Apple"] a:setAge(400) return show(a:getAge()) .. tostring(a:isRotten()) .. tostring(a:getStaticModel()) end)
for i = 0, inv:getItems():size() - 1 do
    local f = inv:getItems():get(i)
    if f:getFullType() == "Base.Steak" then
        try("steak", function() return tostring(f:isRotten()) .. tostring(f:isCooked()) .. tostring(f:isBurnt()) .. " " .. tostring(f:getStaticModel()) end)
    end
end
local book, note = made["Base.BookCarpentry1"], made["Base.Notebook"]
try("pages", function() book:setAlreadyReadPages(30) return book:getAlreadyReadPages() end)
try("locked", function() note:setLockedBy("me") return note:getLockedBy() end)
try("unlocked", function() note:setLockedBy(nil) return note:getLockedBy() end)
try("page 1", function() return "[" .. note:seePage(1) .. "]" end)
try("no page", function() return note:seePage(2) end)
try("add", function() note:addPage(1, "one") note:addPage(2, string.rep("x", 17000)) return note:seePage(1) .. #note:seePage(2) .. tostring(note:isEmptyPages()) end)
local mag = made["Base.CookingMag1"]
try("knows", function() p:learnRecipe(mag:getLearnedRecipes():get(0)) return mag:getKnownRecipes(p) end)
emit("random " .. ZombRand(1000000))
