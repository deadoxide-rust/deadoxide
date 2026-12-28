-- A fire started in a room near the player, left to burn and put out: the same text runs in the original's window
-- (a mod) and in the port (`pz-dump luaticks`). Only `emit`; the steps go on OnTick.
local p = getPlayer()
local function f(v) if type(v) == "number" then return string.format("%.3f", v) end return tostring(v) end
local function try(label, fn)
  local ok, v = pcall(fn)
  emit(label .. " = " .. (ok and f(v) or ("ERR " .. tostring(v))))
  return ok and v or nil
end
local function emptyIndoor()
  local c = p:getCurrentSquare()
  for r = 3, 25 do for dy = -r, r do for dx = -r, r do
    local s = getCell():getGridSquare(c:getX() + dx, c:getY() + dy, c:getZ())
    if s and s:getBuilding() and s:isFree(false) then return s end
  end end end
  return nil
end
local sq = try("indoor square", function() return emptyIndoor() end)
local function objects(s)
  local out = {}
  for i = 0, s:getObjects():size() - 1 do
    local o = s:getObjects():get(i)
    out[#out + 1] = tostring(o:getSprite() and o:getSprite():getName() or "nil:" .. o:getObjectName())
  end
  return table.concat(out, ",")
end
local function burning()
  local n = 0
  for dy = -4, 4 do for dx = -4, 4 do
    local s = getCell():getGridSquare(sq:getX() + dx, sq:getY() + dy, sq:getZ())
    if s and s:haveFire() then n = n + 1 end
  end end
  return n
end
local function report(label)
  try(label .. " hour", function() return getGameTime():getTimeOfDay() end)
  try(label .. " haveFire", function() return sq:haveFire() end)
  try(label .. " squares with fire", burning)
  try(label .. " objects", function() return objects(sq) end)
  try(label .. " health", function() return p:getBodyDamage():getOverallBodyHealth() end)
  try(label .. " on fire", function() return p:isOnFire() end)
end
report("before")
try("StartFire", function() IsoFireManager.StartFire(getCell(), sq, true, 500) return sq:haveFire() end)
local ticks, step = 0, 0
local function onTick()
  ticks = ticks + 1
  if ticks < 200 then return end
  ticks = 0
  step = step + 1
  report("step " .. step)
  if step == 8 then
    try("stopFire", function() sq:stopFire() return sq:haveFire() end)
    try("StartFire again on the burnt square", function()
      IsoFireManager.StartFire(getCell(), sq, false, 500)
      return sq:haveFire()
    end)
  end
  if step >= 9 then
    Events.OnTick.Remove(onTick)
    luaticksDone = true
  end
end
Events.OnTick.Add(onTick)
