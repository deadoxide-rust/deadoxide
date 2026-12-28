-- luabuilding: a floor laid above a square roofs it, erosion is switched off, a tree and a generator are constructed.
-- The same text runs in the original's window (a mod) and in a session of the port: only `emit`.
local seed, wasRand = 1, ZombRand
function ZombRand(a, b)
    seed = (seed * 16807) % 2147483647
    if b then return a + seed % (b - a) end
    return seed % a
end
local p = getPlayer()
local c = p:getCurrentSquare()
local px, py, pz = c:getX(), c:getY(), c:getZ()
local function try(label, f)
    local ok, v = pcall(f)
    if ok then emit(label .. " = " .. (type(v) == "userdata" and "object" or tostring(v))) return v end
    emit(label .. " = ERR")
    emit("ERR " .. label .. ": " .. tostring(v))
end
local function list(s)
    local r = {}
    for i = 0, s:getObjects():size() - 1 do
        local o = s:getObjects():get(i)
        table.insert(r, tostring(o:getSprite() and o:getSprite():getName()))
    end
    return table.concat(r, " ")
end
emit("== loaded")

-- the first free square outside by the player that has a square above it
local target
for dy = -7, 7 do
    for dx = -7, 7 do
        local s = getCell():getGridSquare(px + dx, py + dy, pz)
        if not target and s and s:isOutside() and s:getObjects():size() == 1 and (dx ~= 0 or dy ~= 0) then target = s end
    end
end
if target then
    local x, y, z = target:getX(), target:getY(), target:getZ()
    emit("target " .. (x - px) .. "," .. (y - py))
    local above = getCell():getGridSquare(x, y, z + 1)
    if not above then
        above = try("make above", function()
            local s = IsoGridSquare.new(getCell(), nil, x, y, z + 1)
            getCell():ConnectNewSquare(s, false)
            return s
        end) and getCell():getGridSquare(x, y, z + 1)
    end
    try("roof before", function() return target:haveRoofFull() end)
    if above then
        try("add floor", function() above:addFloor("carpentry_02_57") return list(above) end)
        try("floor", function() return above:getFloor() ~= nil end)
    end
    try("outside after", function() return target:isOutside() end)
    try("disable erosion", function() target:disableErosion() end)
    try("tree", function()
        local tree = IsoTree.new(target, "e_americanholly_1_2")
        target:AddSpecialObject(tree)
        return list(target)
    end)
    try("generator", function()
        local item = instanceItem("Base.Generator")
        local s = getCell():getGridSquare(x + 1, y, z)
        local g = IsoGenerator.new(item, getCell(), s)
        return tostring(g:getFuel()) .. " " .. tostring(g:isConnected())
    end)
end
ZombRand = wasRand
