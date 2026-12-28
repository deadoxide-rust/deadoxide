-- luadoors: doors, windows, curtains and switches around players[0], the squares' edges, and what a door does when the
-- character uses it. The same text runs in the original's window (a mod) and in a session of the port: only `emit`.
local p = getPlayer()
local c = p:getCurrentSquare()
local px, py, pz = c:getX(), c:getY(), c:getZ()
local R = 7 -- the squares' eight neighbours stay in the 3x3 chunks a session of the port reads
local function f(v) return type(v) == "number" and string.format("%.3f", v) or tostring(v) end
local function at(s) return s and (s:getX() - px) .. "," .. (s:getY() - py) .. "," .. (s:getZ() - pz) or "nil" end
local DIRS = { "N", "NW", "W", "SW", "S", "SE", "E", "NE" }
emit("player " .. px .. " " .. py .. " " .. pz)
local objects = {}
local rooms, roomCount = {}, 0
local function room(s)
  local r = s:getRoom()
  if r == nil then return "-" end
  if not rooms[r] then roomCount = roomCount + 1 rooms[r] = roomCount end
  return rooms[r] .. ":" .. r:getName()
end
for y = py - R, py + R do for x = px - R, px + R do
  local s = getCell():getGridSquare(x, y, pz)
  if s then
    local line = at(s) .. " stand " .. tostring(s:canStand()) .. " room " .. room(s) .. " dist " .. f(s:DistToProper(p))
    for _, d in ipairs(DIRS) do
      local n = s:getAdjacentSquare(IsoDirections[d])
      line = line .. " " .. d .. (n and (":" .. (s:isDoorBlockedTo(n) and "d" or "") .. (s:canReachTo(n) and "r" or "")
        .. (s:isDoorTo(n) and "D" or "") .. (s:isBlockedTo(n) and "b" or "") .. (s:isWindowTo(n) and "w" or "")) or ":nil")
    end
    for _, k in ipairs({ "exterior", "solid", "solidtrans", "cutN", "cutW", "collideN", "collideW" }) do
      if s:has(IsoFlagType[k]) then line = line .. " " .. k end
    end
    if s:has("DoorWallN") then line = line .. " DoorWallN" end
    if s:has("DoorWallW") then line = line .. " DoorWallW" end
    emit(line)
    for i = 0, s:getObjects():size() - 1 do
      local o = s:getObjects():get(i)
      for _, k in ipairs({ "IsoDoor", "IsoWindow", "IsoCurtain", "IsoLightSwitch", "IsoThumpable" }) do
        if instanceof(o, k) then table.insert(objects, { o, k }) end
      end
    end
  end
end end
local READS = {
  IsoDoor = { "getNorth", "IsOpen", "isLocked", "isLockedByKey", "getKeyId", "checkKeyId", "getKeyId", "isLockedByKey", "isBarricaded",
    "isObstructed", "isHoppable", "isExterior", "isDestroyed", "getObjectIndex" },
  IsoWindow = { "getNorth", "IsOpen", "isLocked", "isPermaLocked", "isSmashed", "isDestroyed", "isBarricaded", "isGlassRemoved", "getObjectIndex" },
  IsoCurtain = { "getNorth", "IsOpen", "getObjectIndex" },
  IsoLightSwitch = { "isActivated", "canSwitchLight", "getObjectIndex" },
  IsoThumpable = { "getNorth", "IsOpen", "isDoor", "isLockedByKey", "getKeyId", "getObjectIndex" },
}
local function read(e)
  local line = e[2] .. " " .. at(e[1]:getSquare()) .. " " .. tostring(e[1]:getSprite() and e[1]:getSprite():getName())
  for _, g in ipairs(READS[e[2]]) do line = line .. " " .. g .. "=" .. f(e[1][g](e[1])) end
  return line
end
local function facing()
  local v = p:getForwardDirection()
  return " dir " .. tostring(p:getDir()) .. " " .. f(v:getX()) .. " " .. f(v:getY())
end
for _, e in ipairs(objects) do
  emit(read(e))
  local o = e[1]
  if e[2] == "IsoDoor" or e[2] == "IsoWindow" then emit("  opposite " .. at(o:getOppositeSquare())) end
  emit("  approach " .. at(AdjacentFreeTileFinder.FindWindowOrDoor(o:getSquare(), o, p)))
  p:faceThisObject(o)
  emit("  face" .. facing())
  p:faceThisObjectAlt(o)
  emit("  alt" .. facing())
end
-- what the character's use does, with the door locked and not
for _, e in ipairs(objects) do
  if e[2] == "IsoDoor" then
    local o = e[1]
    o:ToggleDoor(p) emit("toggled " .. read(e))
    o:ToggleDoor(p) emit("again " .. read(e))
    if o:IsOpen() then o:ToggleDoor(p) end
    o:setLockedByKey(true) emit("locked " .. read(e))
    o:ToggleDoor(p) emit("tried " .. read(e))
    o:setLockedByKey(false)
    if o:IsOpen() then o:ToggleDoor(p) end
    emit("closed " .. read(e) .. " blocks " .. tostring(o:getSquare():isDoorBlockedTo(o:getOppositeSquare())))
  end
end
emit("END")
