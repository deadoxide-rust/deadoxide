-- luamenu: the world's right-click menu on every square around players[0], as ISWorldObjectContextMenu.createMenu builds
-- it. The same text runs in the original's window (a mod) and in a session of the port: only `emit`.
local p = getPlayer()
local c = p:getCurrentSquare()
local px, py, pz = c:getX(), c:getY(), c:getZ()
local R = MENU_R or 7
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
for y = py - R, py + R do for x = px - R, px + R do
  local square = getCell():getGridSquare(x, y, pz)
  if square and square:getObjects():size() > 0 then
    local objects = {}
    for i = 0, square:getObjects():size() - 1 do table.insert(objects, square:getObjects():get(i)) end
    emit("square " .. (x - px) .. "," .. (y - py) .. " " .. #objects)
    -- the headless port has no camera; the place only moves the menu
    local okx, sx = pcall(isoToScreenX, 0, x + 0.5, y + 0.5, pz)
    local oky, sy = pcall(isoToScreenY, 0, x + 0.5, y + 0.5, pz)
    if not (okx and oky and sx and sy) then sx, sy = 0, 0 end
    local ok, context = pcall(ISWorldObjectContextMenu.createMenu, 0, objects, sx, sy, false)
    if not ok then
      emit("  ERROR " .. tostring(context))
    elseif type(context) == "table" then
      emit("  size " .. s(context.width) .. " " .. s(context.height))
      dump(context, context, "  ")
      context:hideAndChildren()
    else
      emit("  " .. s(context))
    end
  end
end end
emit("END")
