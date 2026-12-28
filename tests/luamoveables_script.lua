-- luamoveables: furniture and a window around players[0] are picked up, placed again and broken. The same text runs in
-- the original's window (a mod) and in a session of the port: only `emit`. ZombRand is a fixed sequence on both sides.
local seed, wasRand = 1, ZombRand
function ZombRand(a, b)
    seed = (seed * 16807) % 2147483647
    if b then return a + seed % (b - a) end
    return seed % a
end
local p = getPlayer()
local c = p:getCurrentSquare()
local px, py, pz = c:getX(), c:getY(), c:getZ()
local R = 7
local function at(s) return s and (s:getX() - px) .. "," .. (s:getY() - py) .. "," .. (s:getZ() - pz) or "nil" end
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

local furniture, windows = {}, {}
for y = py - R, py + R do for x = px - R, px + R do
    local s = getCell():getGridSquare(x, y, pz)
    if s then
        for i = 0, s:getObjects():size() - 1 do
            local o = s:getObjects():get(i)
            if instanceof(o, "IsoWindow") then
                if #windows < 2 then table.insert(windows, { s, o }) end
            elseif o ~= s:getFloor() and o:getSprite() and o:getSprite():getName() and #furniture < 4 then
                local props = ISMoveableSpriteProps.new(o:getSprite())
                if props.isMoveable and not props.isMultiSprite and props.type ~= "Window"
                    and props.type ~= "WindowObject" then
                    table.insert(furniture, { s, o })
                end
            end
        end
    end
end end
emit("furniture " .. #furniture .. " windows " .. #windows)

for i, f in ipairs(furniture) do
    local s, o = f[1], f[2]
    local name = o:getSprite():getName()
    local props = ISMoveableSpriteProps.new(o:getSprite())
    emit("-- furniture " .. i .. " " .. at(s) .. " " .. name .. " " .. tostring(props.type))
    local item = try("pickup " .. i, function()
        return props:pickUpMoveableInternal(p, s, o, nil, name, true, false)
    end)
    emit(" square " .. list(s))
    if item then
        try("item " .. i, function() return item:getFullType() .. " " .. item:getDisplayName() end)
        try("place " .. i, function() props:placeMoveableInternal(p, s, item, name) end)
        emit(" square " .. list(s))
    end
end
for i, w in ipairs(windows) do
    local s, o = w[1], w[2]
    emit("-- window " .. i .. " " .. at(s) .. " " .. tostring(o:getSprite():getName()))
    try("smashed " .. i, function() return o:isSmashed() end)
    try("smash " .. i, function() o:smashWindow() end)
    try("smashed " .. i, function() return o:isSmashed() end)
    try("glass " .. i, function() return o:isGlassRemoved() end)
    try("remove glass " .. i, function() o:removeBrokenGlass() end)
    try("glass " .. i, function() return o:isGlassRemoved() end)
    emit(" square " .. list(s))
end
ZombRand = wasRand
