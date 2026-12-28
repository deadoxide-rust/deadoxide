-- luaweight: InventoryItem.getWeight and getActualWeight of every kind of item, and of the floor glass. The same text runs in
-- the original's window (a mod) and in the port (`pz-dump luaticks`): only `emit`.
local function both(tag, it)
    emit(tag .. " " .. (it and (tostring(it:getActualWeight()) .. " " .. tostring(it:getWeight()) .. " " .. tostring(it:getUnequippedWeight())) or "nil"))
end
for _, t in ipairs({ "Base.Axe", "Base.Pistol", "Base.AssaultRifle", "Base.Shotgun", "Base.Apple", "Base.TinnedBeans", "Base.WaterBottle",
    "Base.Pot", "Base.Tshirt_WhiteTINT", "Base.Trousers", "Base.Shoes_ArmyBoots", "Base.Bag_Schoolbag", "Base.KeyRing", "Base.Nails",
    "Base.Plank", "Base.Book", "Base.Battery", "Base.Torch", "Base.HandTorch", "Base.Thread", "Base.DuctTape", "Base.BlowTorch",
    "Base.PetrolCan", "Base.EngineParts", "Base.NormalTire1", "Base.CarBattery1", "Base.WristWatch_Left_DigitalBlack",
    "Base.CraftedFishingRod", "Base.Generator", "Base.BrokenGlass", "Base.Sheet", "Base.Steak", "Base.Pop" }) do
    both(t, instanceItem(t))
end
local shirt = instanceItem("Base.Tshirt_WhiteTINT")
shirt:setWetness(40)
both("wet shirt", shirt)
local thread = instanceItem("Base.Thread")
thread:setCurrentUsesFloat(0.5)
both("half thread", thread)
for i = 0, 3 do
    local n = "brokenglass_1_" .. i
    both(n, ISMoveableSpriteProps.new(getSprite(n)):instanceItem(n))
end
luaticksDone = true
