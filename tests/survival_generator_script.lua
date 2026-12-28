-- A generator running for some hours inside the player's room, with its toxic air and a gas mask: the same text runs
-- in the original's window (a mod) and in the port (`pz-dump luaticks`). Only `emit`; the steps go on OnTick.
local p = getPlayer()
local function f(v) if type(v) == "number" then return string.format("%.3f", v) end return tostring(v) end
local function try(label, fn)
  local ok, v = pcall(fn)
  emit(label .. " = " .. (ok and f(v) or ("ERR " .. tostring(v))))
  return ok and v or nil
end
local function emptyIndoor()
  local c = p:getCurrentSquare()
  for r = 1, 25 do for dy = -r, r do for dx = -r, r do
    local s = getCell():getGridSquare(c:getX() + dx, c:getY() + dy, c:getZ())
    if s and s:getBuilding() and s:isFree(false) then return s end
  end end end
  return nil
end
local sq = try("indoor square", function() return p:getCurrentSquare():getBuilding() and p:getCurrentSquare() or emptyIndoor() end)
local gen, mask
if sq then
  gen = try("IsoGenerator.new", function() return IsoGenerator.new(instanceItem("Base.Generator"), getCell(), sq) end)
end
try("setCondition", function() gen:setCondition(100) return gen:getCondition() end)
try("setFuel", function() gen:setFuel(10) return gen:getFuel() end)
try("setConnected", function() gen:setConnected(true) return gen:isConnected() end)
try("setActivated", function() gen:setActivated(true) return gen:isActivated() end)
try("mask", function() mask = p:getInventory():AddItem("Base.Hat_GasMask") return mask:getFullType() end)
local function report(label)
  try(label .. " hour", function() return getGameTime():getTimeOfDay() end)
  try(label .. " fuel", function() return gen:getFuel() end)
  try(label .. " condition", function() return gen:getCondition() end)
  try(label .. " activated", function() return gen:isActivated() end)
  try(label .. " totalPower", function() return gen:getTotalPowerUsing() end)
  try(label .. " powered", function() return sq:haveElectricity() end)
  try(label .. " building toxic", function() return sq:getBuilding():isToxic() end)
  try(label .. " in that building", function() return getPlayer():getCurrentSquare():getBuilding() == sq:getBuilding() end)
  try(label .. " filter", function() return mask:getUsedDelta() end)
end
local ticks, step = 0, 0
local function onTick()
  ticks = ticks + 1
  if ticks < 40 then return end
  ticks = 0
  step = step + 1
  report("step " .. step)
  if step == 2 then
    try("wear mask", function()
      mask:setFilterType("Base.GasmaskFilter")
      mask:setUsedDelta(1.0)
      p:setWornItem(mask:getBodyLocation(), mask)
      return true
    end)
  end
  if step < 5 then
    try("one hour later", function()
      local h = getGameTime():getTimeOfDay() + 1
      if h >= 24 then h = h - 24 end
      getGameTime():setTimeOfDay(h)
      return h
    end)
  else
    try("off", function() gen:setActivated(false) return gen:isActivated() end)
    Events.OnTick.Remove(onTick)
    luaticksDone = true
  end
end
Events.OnTick.Add(onTick)
