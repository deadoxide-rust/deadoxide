-- A washer and a dryer near the player: dirty, bloody clothes washed, then dried. The same text runs in the
-- original's window (a mod) and in the port (`pz-dump luaticks`). Only `emit`; the steps go on OnTick.
local p = getPlayer()
local function f(v) if type(v) == "number" then return string.format("%.3f", v) end return tostring(v) end
local function try(label, fn)
  local ok, v = pcall(fn)
  emit(label .. " = " .. (ok and f(v) or ("ERR " .. tostring(v))))
  return ok and v or nil
end
local function find(class)
  local c = p:getCurrentSquare()
  for r = 0, 25 do for dy = -r, r do for dx = -r, r do
    local s = getCell():getGridSquare(c:getX() + dx, c:getY() + dy, c:getZ())
    if s then
      for i = 0, s:getObjects():size() - 1 do
        local o = s:getObjects():get(i)
        if instanceof(o, class) then return o end
      end
    end
  end end end
  return nil
end
-- the machines are put on the player's own floor when the map has none near
local function sprite(kind)
  for i = 0, 63 do
    local s = getSprite("appliances_laundry_01_" .. i)
    local v = s and s:getProperties() and s:getProperties():get("container")
    if v == kind then return s end
  end
  return nil
end
local function machine(class, make, kind, dx)
  local found = find(class)
  if found then return found end
  local c = p:getCurrentSquare()
  local s = getCell():getGridSquare(c:getX() + dx, c:getY(), c:getZ())
  local o = make(getCell(), s, sprite(kind))
  s:AddSpecialObject(o)
  return o
end
local washer = try("washer", function() return machine("IsoClothingWasher", IsoClothingWasher.new, "clothingwasher", 1) end)
local dryer = try("dryer", function() return machine("IsoClothingDryer", IsoClothingDryer.new, "clothingdryer", 2) end)
local shirt, other, towel, gen
try("power", function()
  local s = (washer or dryer):getSquare()
  gen = IsoGenerator.new(instanceItem("Base.Generator"), getCell(), s)
  gen:setFuel(10) gen:setCondition(100) gen:setConnected(true) gen:setActivated(true)
  return s:haveElectricity()
end)
try("dirty shirt", function()
  shirt = washer:getContainer():AddItem("Base.Tshirt_DefaultTEXTURE_TINT")
  local part = BloodBodyPartType.Torso_Upper
  shirt:setBlood(part, 1.0)
  shirt:setDirt(part, 1.0)
  -- the washer looks at the totals, which setBlood does not change; a second shirt keeps them at 0
  shirt:setBloodLevel(100) shirt:setDirtiness(100)
  other = washer:getContainer():AddItem("Base.Tshirt_DefaultTEXTURE_TINT")
  other:setBlood(part, 1.0)
  return shirt:getBlood(part)
end)
try("water", function() return washer:getFluidAmount() end)
try("washer on", function() washer:setActivated(true) return washer:isActivated() end)
local ticks, step, stage = 0, 0, "wash"
local function report(label)
  try(label .. " hour", function() return getGameTime():getTimeOfDay() end)
  try(label .. " washer", function() return washer:isActivated() end)
  try(label .. " water", function() return washer:getFluidAmount() end)
  try(label .. " blood", function() return shirt:getBlood(BloodBodyPartType.Torso_Upper) end)
  try(label .. " dirt", function() return shirt:getDirt(BloodBodyPartType.Torso_Upper) end)
  try(label .. " levels", function() return f(shirt:getBloodLevel()) .. " " .. f(shirt:getDirtiness()) end)
  try(label .. " other blood", function() return other:getBlood(BloodBodyPartType.Torso_Upper) end)
  try(label .. " wetness", function() return shirt:getWetness() end)
  try(label .. " dryer", function() return dryer:isActivated() end)
  try(label .. " towel", function() return towel and dryer:getContainer():getItems():get(dryer:getContainer():getItems():size() - 1):getFullType() end)
end
local function onTick()
  ticks = ticks + 1
  if ticks < 40 then return end
  ticks = 0
  step = step + 1
  report(stage .. " " .. step)
  if stage == "wash" and step == 4 then
    stage, step = "dry", 0
    try("to the dryer", function()
      washer:setActivated(false)
      washer:getContainer():Remove(shirt)
      dryer:getContainer():AddItem(shirt)
      towel = dryer:getContainer():AddItem("Base.BathTowelWet")
      dryer:setActivated(true)
      return dryer:isActivated()
    end)
  end
  if stage == "dry" and step == 4 then
    try("off", function() dryer:setActivated(false) gen:setActivated(false) return dryer:isActivated() end)
    Events.OnTick.Remove(onTick)
    luaticksDone = true
    return
  end
  try("half an hour later", function()
    local h = getGameTime():getTimeOfDay() + 0.5
    if h >= 24 then h = h - 24 end
    getGameTime():setTimeOfDay(h)
    return h
  end)
end
Events.OnTick.Add(onTick)
