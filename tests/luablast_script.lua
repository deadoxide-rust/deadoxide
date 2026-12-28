-- Sixty pipe bombs set off at the player's feet, healed after each: the same text runs in the original's window and in the
-- port (`pz-dump luadoors`). The wounds are drawn, so what is compared is which kinds and how many parts one blast wounds.
emit("== loaded")
local p = getPlayer()
local inv = p:getInventory()
local body = p:getBodyDamage()
local kinds, most, least, wounds, hits = {}, 0, 99, 0, {}
local function blast(id)
    local item = inv:AddItem("Base.PipeBombRemote")
    item:setRemoteControlID(id)
    ISPlaceTrap:new(p, item):complete()
    IsoTrap.triggerRemote(p, id, 5)
    local n = 0
    local parts = body:getBodyParts()
    for i = 0, parts:size() - 1 do
        local b = parts:get(i)
        local kind = (b:isDeepWounded() and "deep" or "") .. (b:isCut() and "cut" or "") .. (b:scratched() and "scratch" or "")
        if kind ~= "" then
            n = n + 1
            kinds[kind] = true
            hits[i] = true
            if b:getHealth() < 100 then wounds = wounds + 1 end
        end
        if b:isBurnt() then kinds.burnt = true end
    end
    most = math.max(most, n)
    least = math.min(least, n)
    for i = 0, parts:size() - 1 do parts:get(i):RestoreToFullHealth() end
end
local ok, e = pcall(function() for i = 1, 60 do blast(900 + i) end end)
emit("ran = " .. tostring(ok) .. " " .. tostring(e))
local all, parts = {}, 0
for k in pairs(kinds) do all[#all + 1] = k end
for _ in pairs(hits) do parts = parts + 1 end
table.sort(all)
emit("kinds = " .. table.concat(all, " "))
emit("parts one blast wounds = " .. least .. " to " .. most)
emit("more than eight parts hit in all = " .. tostring(parts > 8))
emit("a wound takes health = " .. tostring(wounds > 40))
emit("dead = " .. tostring(p:isDead()))
luaticksDone = true
