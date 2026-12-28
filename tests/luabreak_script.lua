-- luabreak: an item that breaks and its OnBreak script (media/lua/shared/Items/OnBreak.lua): one item of each such script, held,
-- in a bag and on the ground; the pieces it leaves, what is on the ground and in the hands. Run by the original game and by
-- the port (LuaItemsProbe). A failing call prints ERR on both.
local p = getSpecificPlayer(0)
local inv = p:getInventory()
emit("== loaded")
local sq = p:getSquare()
emit("square " .. tostring(sq ~= nil))
local function item(i)
    if not i then return "nil" end
    local s = i:getFullType() .. " " .. i:getID() .. " " .. i:getCondition() .. "/" .. i:getConditionMax() .. " " .. tostring(i:isBroken())
    if not instanceof(i, "InventoryContainer") then s = s .. string.format(" %.4f", i:getBloodLevel()) end
    if i:hasSharpness() then s = s .. string.format(" s%.4f", i:getSharpness()) end
    if i:hasHeadCondition() then s = s .. " h" .. i:getHeadCondition() end
    return s .. string.format(" r%.0f", i:getWorldZRotation())
end
local known = {}
local function news(label, list, get)
    for k = 0, list:size() - 1 do
        local i = get(list:get(k))
        if i and not known[i:getID()] then known[i:getID()] = true if label then emit("  " .. label .. " " .. item(i)) end end
    end
end
local bag = inv:AddItem("Base.Bag_Schoolbag")
-- what the player and the square had before
news(nil, inv:getItems(), function(i) return i end)
news(nil, sq:getWorldObjects(), function(o) return o:getItem() end)
local before = sq:getWorldObjects():size()
local function look()
    news("inventory", inv:getItems(), function(i) return i end)
    news("bag", bag:getInventory():getItems(), function(i) return i end)
    news("ground", sq:getWorldObjects(), function(o) return o:getItem() end)
    emit("  sizes " .. inv:getItems():size() .. " " .. bag:getInventory():getItems():size() .. " " .. (sq:getWorldObjects():size() - before)
        .. " hands " .. item(p:getPrimaryHandItem()) .. ", " .. item(p:getSecondaryHandItem()) .. " random " .. ZombRand(1000000))
end
reseed()
look()
local types = {
    "Base.BallPeenHammer", "Base.BaseballBat_Broken_Nails", "Base.BlockMace", "Base.ClubHammer", "Base.FieldHockeyStick_Broken",
    "Base.FieldHockeyStick_Broken_Nails", "Base.FlintNodule", "Base.Hammer", "Base.HammerStone", "Base.IronBarHalf",
    "Base.JawboneBovide_Club", "Base.LongStick_Broken", "Base.Mace", "Base.Mace_Stone", "Base.MetalBar", "Base.RollingPin",
    "Base.Saxophone", "Base.ShortBat_RakeHead", "Base.SmithingHammer", "Base.SteelBarHalf", "Base.SteelRodHalf", "Base.TreeBranch2",
    "Base.TreeBranch_Nails", "Base.WoodenStick_Nails", "Base.HandAxe", "Base.HandAxe_Old", "Base.HandScythe", "Base.Hatchet_Bone",
    "Base.MeatCleaver", "Base.Banjo", "Base.BaseballBat", "Base.BaseballBat_Nails", "Base.BaseballBat_RakeHead", "Base.Broom",
    "Base.CanoePadelX2", "Base.FieldHockeyStick", "Base.FieldHockeyStick_Nails", "Base.GardenHoe", "Base.GuitarAcoustic", "Base.IronBar",
    "Base.LongHandle_RakeHead", "Base.LongMace", "Base.LongMace_Stone", "Base.Plank", "Base.Plank_Nails", "Base.Rake", "Base.Sapling",
    "Base.Shovel", "Base.SpadeForged", "Base.Shovel2", "Base.SteelBar", "Base.StoneMaul", "Base.TableLeg", "Base.TableLeg_Nails",
    "Base.Axe", "Base.Axe_Old", "Base.AxeStone", "Base.BaseballBat_RailSpike", "Base.BaseballBat_Sawblade", "Base.JawboneBovide_Axe",
    "Base.PickAxe", "Base.StoneAxeLarge", "Base.GuitarElectricBass", "Base.GuitarElectric", "Base.Sledgehammer", "Base.WoodAxe",
    "Base.CrudeShortSword", "Base.CrudeSword", "Base.CrudeSword_Broken", "Base.Katana", "Base.Katana_Broken", "Base.Machete",
    "Base.ShortSword", "Base.Sword", "Base.Sword_Broken", "Base.Sword_Scrap", "Base.GardenFork", "Base.GardenFork_Forged",
    "Base.SpearCrude", "Base.SpearCrudeLong", "Base.SpearHandFork", "Base.SpearHuntingKnife", "Base.SpearKnife", "Base.SpearKnifeSmall",
    "Base.SpearLong", "Base.SpearScissors", "Base.SpearScrewdriver", "Base.SpearShort", "Base.SpearSteakKnife", "Base.SpearStone",
    "Base.SpearStoneLong", "Base.Spear_Bone", "Base.Spear_BoneLong", "Base.SpearLargeKnife", "Base.SpearScrapKnife",
    "Base.SpearFightingKnife", "Base.HuntingKnife", "Base.KitchenKnife", "Base.LargeKnife", "Base.SmashedBottle",
}
local function broken(it)
    known[it:getID()] = true
    local ok = pcall(function()
        if instanceof(it, "HandWeapon") then it:setBloodLevel(0.35) end
        it:setCondition(0)
    end)
    emit("  " .. tostring(ok) .. " " .. item(it) .. " " .. tostring(it:getContainer() == nil) .. " " .. tostring(it:getWorldItem() == nil))
    look()
end
for n, t in ipairs(types) do
    emit("== " .. t .. " in the hands")
    local it = inv:AddItem(t)
    if n % 3 ~= 0 then p:setPrimaryHandItem(it) end
    if n % 3 ~= 1 then p:setSecondaryHandItem(it) end
    broken(it)
    p:setPrimaryHandItem(nil)
    p:setSecondaryHandItem(nil)
    emit("== " .. t .. " in a bag")
    broken(bag:getInventory():AddItem(t))
    emit("== " .. t .. " on the ground")
    broken(sq:AddWorldInventoryItem(t, 0.25, 0.5, 0))
end
emit("== a type on the ground")
emit("none " .. tostring(sq:AddWorldInventoryItem("Base.NoSuchItem", 0.1, 0.1, 0) == nil))
emit("key " .. item(sq:AddWorldInventoryItem(ItemKey.Weapon.PLANK, 0, 0, 0, false)))
emit("drawn place " .. item(sq:AddWorldInventoryItem("Base.Plank", 0, 0, 0)))
local a, b = inv:AddItem("Base.Axe"), inv:AddItem("Base.Hammer")
for _, v in ipairs({0.5, 3, -1}) do a:setBloodLevel(v) b:copyBloodLevelFrom(a) emit("blood " .. a:getBloodLevel() .. " " .. b:getBloodLevel()) end
local j = inv:AddItem("Base.Jacket_Leather")
for _, v in ipairs({50, 300, -1}) do j:setBloodLevel(v) b:copyBloodLevelFrom(j) emit("blood " .. j:getBloodLevel() .. " " .. b:getBloodLevel()) end
local plank = inv:AddItem("Base.Plank")
plank:setBloodLevel(1)
emit("blood " .. plank:getBloodLevel())
plank:SynchSpawn()
plank:Remove()
emit("removed " .. tostring(plank:getContainer() == nil))
emit("attacking " .. tostring(p:isAttacking()))
emit("nothing dropped " .. p:playDropItemSound(nil))
look()
