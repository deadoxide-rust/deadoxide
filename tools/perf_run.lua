WORLD
WAIT 60
-- tools/perf_run.py's route, run by the game's own Lua: standing, walking a square across chunks, standing with both
-- inventory windows open. Lua/perf_run.txt of the cachedir gets a line per phase and per leg, with its time.
local STAND, WALK, INVENTORY = 10000, 30000, 8000
local REACH = 8
local target
local legs = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}}
local phase, t0, leg = "", 0, 0
local function note(text)
  local w = getFileWriter("perf_run.txt", true, true)
  w:writeln(getTimestampMs() .. " " .. text)
  w:close()
end
local function start(name) phase, t0 = name, getTimestampMs() note("PHASE " .. name) end
local bad, last, side = {}, "", 0
-- a leg goes to the free square of the 16 around that is furthest along the heading; the heading turns every 5 legs
-- and when a leg did not move the player
local function walk(p)
  local x, y, z = math.floor(p:getX()), math.floor(p:getY()), math.floor(p:getZ())
  if last == x .. "," .. y then side = side + 1 if target then bad[target] = true end end
  last = x .. "," .. y
  leg = leg + 1
  if leg % 5 == 0 then side = side + 1 end
  local d, best, most = legs[side % 4 + 1], nil, nil
  for dx = -REACH, REACH do for dy = -REACH, REACH do
    local s = getCell():getGridSquare(x + dx, y + dy, z)
    if s and s:isFree(false) and not bad[(x + dx) .. "," .. (y + dy)] then
      local v = (dx * d[1] + dy * d[2]) - 0.3 * math.abs(dx * d[2] + dy * d[1])
      if not most or v > most then best, most = s, v end
    end
  end end
  note("LEG " .. leg .. " at " .. last .. " to " .. (best and best:getX() .. "," .. best:getY() or "none"))
  if best then
    target = best:getX() .. "," .. best:getY()
    ISTimedActionQueue.add(ISWalkToTimedAction:new(p, best))
  end
end
local function tick()
  local now, p = getTimestampMs(), getPlayer()
  if phase == "stand" and now - t0 > STAND then
    start("walk")
  elseif phase == "walk" then
    if now - t0 > WALK then
      ISTimedActionQueue.clear(p)
      for _, w in ipairs({getPlayerInventory(0), getPlayerLoot(0)}) do w.pin = true w.isCollapsed = false w:setVisible(true) end
      start("inventory")
    elseif #ISTimedActionQueue.getTimedActionQueue(p).queue == 0 then
      walk(p)
    end
  elseif phase == "inventory" and now - t0 > INVENTORY then
    start("end")
  end
end
setGameSpeed(1)
Events.OnTick.Add(tick)
start("stand")
