-- luaitemmenu: the inventory's right-click menu on an item of each kind, in the bag and on the floor, as
-- ISInventoryPaneContextMenu.createMenu builds it. The same text runs in the original's window (a mod) and in a session of the port: only `emit`.
local p = getPlayer()
local c = p:getCurrentSquare()
local px, py, pz = c:getX(), c:getY(), c:getZ()
-- a session of the port without its windows has no speed controls; the menus only ask whether the game is paused
if not UIManager.getSpeedControls() then
  UIManager.getSpeedControls = function() return { getCurrentGameSpeed = function() return 1 end } end
end
emit("player " .. px .. " " .. py .. " " .. pz)
-- the handlers by name
local names = {}
for _, t in ipairs({ "ISWorldObjectContextMenu", "ISInventoryPaneContextMenu", "ISFarmingMenu", "ISTrapMenu", "ISBBQMenu",
  "ISCampingMenu", "ISRadioAndTvMenu", "ISFeedingTroughMenu", "ISDisassembleMenu", "AnimalContextMenu", "DebugContextMenu",
  "ISAnimalTracksMenu", "ISBlacksmithMenu", "ISMoveableTools", "ISWorldObjectContextMenuLogic" }) do
  local class = rawget(_G, t)
  if class then for k, v in pairs(class) do if type(v) == "function" then names[v] = t .. "." .. k end end end
end
-- a value without its address
local function s(v)
  if v == nil or type(v) == "boolean" then return tostring(v) end
  if type(v) == "number" then return string.format("%.3f", v) end
  if type(v) == "string" then return "'" .. v .. "'" end
  if type(v) == "function" then return names[v] or "function" end
  if type(v) == "table" then
    return "table"
  end
  for _, k in ipairs({ "IsoPlayer", "IsoGridSquare", "InventoryItem", "IsoDoor", "IsoWindow", "IsoCurtain", "IsoLightSwitch",
    "IsoThumpable", "IsoStove", "IsoWorldInventoryObject", "IsoTree", "IsoDeadBody", "IsoObject", "Texture", "ArrayList" }) do
    if instanceof(v, k) then
      if k == "InventoryItem" then return v:getFullType() end
      if k == "IsoGridSquare" then return "square " .. (v:getX() - px) .. "," .. (v:getY() - py) end
      if k == "Texture" then return "texture " .. tostring(v:getName()) end
      if k == "IsoPlayer" or k == "ArrayList" then return k end
      return k .. " " .. tostring(v:getSpriteName())
    end
  end
  -- a boxed java.lang.Integer (the original's Java builds part of the menu)
  if tonumber(tostring(v)) then return string.format("%.3f", tonumber(tostring(v))) end
  return "object"
end
local function dump(context, menu, indent)
  for i = 1, menu.numOptions - 1 do
    local o = menu.options[i]
    if o then
      local line = indent .. s(o.name) .. " " .. s(o.target) .. " " .. s(o.onSelect)
      local last = 0
      for n = 1, 10 do if o["param" .. n] ~= nil then last = n end end
      for n = 1, last do line = line .. " " .. s(o["param" .. n]) end
      if o.notAvailable then line = line .. " NOT" end
      if o.iconTexture then line = line .. " icon " .. s(o.iconTexture) end
      if o.itemForTexture then line = line .. " item " .. s(o.itemForTexture) end
      if o.toolTip then line = line .. " tip " .. s(o.toolTip.name) .. " " .. s(o.toolTip.description) end
      emit((string.gsub(string.gsub(line, "\n", "\\n"), "\r", "")))
      if o.subOption then dump(context, context:getSubMenu(o.subOption), indent .. "  ") end
    else
      emit(indent .. i .. " nil")
    end
  end
end
local kinds = { "Base.Apple", "Base.CannedCorn", "Base.OpenBeans", "Base.WaterBottle", "Base.PopBottle", "Base.Bandage",
  "Base.PillsAntiDep", "Base.PillsVitamins", "Base.Cigarettes", "Base.Lighter", "Base.Matches", "Base.HandTorch", "Base.Battery",
  "Base.BaseballBat", "Base.Axe", "Base.KitchenKnife", "Base.Pistol", "Base.9mmClip", "Base.Bullets9mmBox", "Base.Shotgun",
  "Base.Shirt_Denim", "Base.Trousers_Denim", "Base.Shoes_ArmyBoots", "Base.Hat_BaseballCap", "Base.Bag_Schoolbag",
  "Base.Garbagebag", "Base.Book", "Base.BookCarpentry1", "Base.Newspaper", "Base.Notebook", "Base.Pencil", "Base.MuldraughMap",
  "Base.CarrotSeed", "Base.Hammer", "Base.Saw", "Base.Screwdriver", "Base.Plank", "Base.Nails", "Base.Log", "Base.Sheet",
  "Base.RippedSheets", "Base.Needle", "Base.Thread", "Base.Radio_Standard", "Base.RadioBlack", "Base.WristWatch_Left_DigitalBlack",
  "Base.AlarmClock2", "Base.Key1", "Base.KeyRing", "Base.PetrolCan", "Base.Propane_Refill", "Base.FishingRod",
  "Base.TrapMouse", "Base.PipeBomb", "Base.Money", "Base.Generator", "Base.Pot", "Base.Kettle", "Base.TinOpener", "Base.Egg",
  "Base.Steak", "Base.Bleach", "Base.Lipstick", "Base.Disinfectant", "Base.Ring_Left_RingFinger_Gold", "Base.CDplayer" }
local inv = p:getInventory()
local function menu(label, own, item)
  local ok, context = pcall(ISInventoryPaneContextMenu.createMenu, 0, own, { item }, 100, 100)
  if not ok then emit(label .. " ERROR") emit("ERR " .. tostring(context))
  elseif type(context) == "table" then
    emit(label .. " " .. context.numOptions - 1)
    dump(context, context, "  ")
    context:hideAndChildren()
  else emit(label .. " " .. s(context)) end
end
for _, kind in ipairs(kinds) do
  local item = instanceItem(kind)
  if not item then emit(kind .. " none")
  else
    inv:AddItem(item)
    menu(kind .. " bag", true, item)
    if kind == "Base.BaseballBat" or kind == "Base.HandTorch" then
      p:setPrimaryHandItem(item) menu(kind .. " hand", true, item) p:setPrimaryHandItem(nil)
    end
    inv:Remove(item)
    local w = c:AddWorldInventoryItem(item, 0.5, 0.5, 0)
    menu(kind .. " floor", false, item)
    if item:getWorldItem() then item:getWorldItem():removeFromWorld() item:getWorldItem():removeFromSquare() item:setWorldItem(nil) end
  end
end
emit("END")
