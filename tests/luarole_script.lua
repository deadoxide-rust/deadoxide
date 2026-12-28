-- luarole: zombie.characters.Role as Lua reaches it, and what a player of a singleplayer game answers about its role.
-- Run by the original game and by the port (LuaItemsProbe). A call that fails prints ERR on both sides.
local p = getSpecificPlayer(0)
local function show(o)
    if type(o) == "number" then return string.format("%.4f", o) end
    if instanceof(o, "Color") then
        return string.format("%.4f %.4f %.4f %.4f", o:getR(), o:getG(), o:getB(), o:getAlphaFloat())
    end
    return tostring(o)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and show(v) or "ERR"))
end

emit("== loaded")
emit("== player")
try("role", function() return p:getRole() end)
try("level", function() return p:getAccessLevel() end)
for _, l in ipairs({"none", "None", "NONE", "admin", ""}) do
    try("is level " .. l, function() return p:isAccessLevel(l) end)
end
try("roles", function() return getRoles():size() end)
try("same list", function() return getRoles() == getRoles() end)
try("setRole text", function() return p:setRole("admin") end)
try("level after", function() return p:getAccessLevel() end)
try("static has", function() return Role.hasCapability(p, Capability.AddItem) end)
try("static has nil", function() return Role.hasCapability(nil, Capability.AddItem) end)
try("debug mode", function() return Role.isUsingDebugMode() end)

emit("== role")
local r = Role.new("moderator")
local function state()
    try("  id", function() return r:getId() end)
    try("  name", function() return r:getName() end)
    try("  description", function() return "[" .. r:getDescription() .. "]" end)
    try("  color", function() return r:getColor() end)
    try("  read only", function() return r:isReadOnly() end)
    try("  position", function() return r:getPosition() end)
    try("  defaults", function() return r:getDefaults():size() end)
    try("  capabilities", function() return r:getCapabilities():size() end)
    try("  empty", function() return r:getCapabilities():isEmpty() end)
    try("  admin power", function() return r:hasAdminPower() end)
    try("  admin tool", function() return r:hasAdminTool() end)
end
state()
r:setId(7)
r:setPosition(3.9)
r:setName(string.rep("n", 70))
r:setDescription(string.rep("d", 600))
r:setColor(Color.new(0.25, 0.5, 0.75, 0.5))
try("name length", function() return #r:getName() end)
try("description length", function() return #r:getDescription() end)
r:setName("mod")
r:setDescription("text")
state()
local c = Color.new(0.1, 0.2, 0.3, 1)
r:setColor(c)
c:set(0.9, 0.9, 0.9)
try("a colour of its own", function() return r:getColor() end)
try("one object", function() return r:getColor() == r:getColor() end)
try("nil name", function() r:setName(nil) end)
try("nil colour", function() r:setColor(nil) end)
try("text as capability", function() return r:addCapability("AddItem") end)

emit("== capabilities")
-- each alone: which ones make an administrator
local all = {
    "ToggleInvisibleHimself", "ToggleGodModHimself", "ToggleNoclipHimself", "UseFastMoveCheat", "UseTimedActionInstantCheat",
    "ToggleUnlimitedCarry", "ToggleUnlimitedEndurance", "ToggleUnlimitedAmmo", "ToggleKnowAllRecipes", "UseBuildCheat",
    "UseFarmingCheat", "UseFishingCheat", "UseHealthCheat", "UseMechanicsCheat", "UseMovablesCheat", "CanSeeAll", "CanHearAll",
    "ManipulateZombie", "UseBrushToolManager", "UseLootZed", "UseLootLog", "AnimalCheats", "ClimateManager", "CanSeePlayersStats",
    "AddItem", "SeePublicServerOptions", "CanSetupNonPVPZone", "FactionCheat", "RolesRead", "SeeNetworkUsers", "CanSetupSafehouses",
    "AnswerTickets", "SeePlayersConnected", "GetStatistic", "SandboxOptions", "PVPLogTool", "RolesWrite", "KickUser", "BanUnbanUser",
    "LoginOnServer", "PriorityLogin", "NoSuchCapability",
}
for _, name in ipairs(all) do
    local cap = Capability[name]
    local one = Role.new(name)
    try(name, function()
        local added, again = one:addCapability(cap), one:addCapability(cap)
        local s = tostring(added) .. " " .. tostring(again) .. " has " .. tostring(one:hasCapability(cap))
        s = s .. " set " .. tostring(one:getCapabilities():contains(cap)) .. " text " .. tostring(one:getCapabilities():contains(name))
        s = s .. " power " .. tostring(one:hasAdminPower()) .. " tool " .. tostring(one:hasAdminTool())
        return s .. " removed " .. tostring(one:removeCapability(cap)) .. " " .. tostring(one:removeCapability(cap))
    end)
end
r:addCapability(Capability.AddItem)
r:addCapability(Capability.UseBuildCheat)
state()
local live = r:getCapabilities()
r:cleanCapability()
try("the set is the role's own", function() return live:size() end)
r:addCapability(Capability.AddItem)
r:setReadOnly()
try("read only add", function() return r:addCapability(Capability.KickUser) end)
try("read only remove", function() return r:removeCapability(Capability.AddItem) end)
r:cleanCapability()
state()
try("setRole role", function() return p:setRole(r) end)
try("role still", function() return p:getRole() end)
