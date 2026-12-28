-- newworldstate: the state a world keeps for Lua, run by the original game and by the port on the same save
-- (NewWorldStateProbe). Every line goes through emit(); a call that fails prints ERR on both sides.
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and tostring(v) or "ERR"))
end
local function dump(label, t, depth)
    local keys, byName = {}, {}
    for k in pairs(t) do
        local name = type(k) .. " " .. tostring(k)
        table.insert(keys, name)
        byName[name] = k
    end
    table.sort(keys)
    emit(label .. " #" .. #keys)
    for _, name in ipairs(keys) do
        local v = t[byName[name]]
        if type(v) == "table" then
            if depth < 6 then dump(label .. "." .. name, v, depth + 1) end
        else
            emit(label .. "." .. name .. " = " .. tostring(v))
        end
    end
end
local function names(label)
    local list, sorted = ModData.getTableNames(), {}
    for i = 0, list:size() - 1 do table.insert(sorted, list:get(i)) end
    table.sort(sorted)
    emit(label .. ": " .. table.concat(sorted, "|"))
end

emit("== ModData")
names("saved")
for _, name in ipairs({ "forageData", "UniqueVehiclesSpawned", "nothing" }) do
    try("exists " .. name, function() return ModData.exists(name) end)
    local t = ModData.get(name)
    if t then dump(name, t, 0) end
end
local made = ModData.getOrCreate("made")
made.x = 1
try("same table", function() return ModData.getOrCreate("made") == made and ModData.get("made").x == 1 end)
try("create again", function() return ModData.create("made") end)
try("create", function() return type(ModData.create("second")) end)
try("random name", function()
    local name = ModData.create()
    local ok = #name == 36 and name:sub(15, 15) == "4" and ModData.exists(name)
    ModData.remove(name)
    return ok
end)
ModData.add("added", { y = 2, [3] = "three" })
dump("added", ModData.get("added"), 0)
ModData.add("made", { x = 5 })
try("replaced", function() return ModData.get("made").x end)
try("remove", function() return ModData.remove("made").x end)
try("remove again", function() return ModData.remove("made") end)
try("transmit", function() return ModData.transmit("nothing") end)
try("request", function() return ModData.request("added") end)
try("add a number", function() return ModData.add("n", 5) end)
names("after")

emit("== TemplateText")
local function build(text, t)
    try("build " .. text, function()
        if t then return TemplateText.Build(text, t) end
        return TemplateText.Build(text)
    end)
end
for i = 1, 5 do
    build("Hello ${firstname} ${lastname}, a ${fruit}.")
    build("${maleName} ${femaleName} ${FIRSTNAME} ${LastName}")
end
build("no keys at all")
build("")
build("${nothing} stays?")
build("${firstname")
build("$ {firstname} $firstname }${ fruit }")
build("${${fruit}}")
build("${firstname} ${lastname} ${fruit}", { firstname = "John", lastname = "Doe" })
for i = 1, 4 do
    build("${firstname} ${fruit} ${n}", { fruit = { "rotten Apple", "rotten Banana" }, n = 5 })
end
build("${fruit} ${other}", { fruit = {}, other = "${firstname}" })
TemplateText.RegisterKey("Colour", { "red", "green", "blue", "${fruit}" })
TemplateText.RegisterKey("fruit", { "Lemon" })
TemplateText.RegisterKey("empty", {})
TemplateText.RegisterKey("numbers", { 1, 2.5, true })
for i = 1, 6 do build("${colour} ${Colour} ${fruit} ${numbers}") end
build("${empty}")
try("bad table", function() return TemplateText.RegisterKey("k", "text") end)
try("bad build", function() return TemplateText.Build("${fruit}", 4) end)
TemplateText.Reset()
build("${firstname} ${fruit}")

emit("== StashSystem")
local all = StashSystem.getAllStashes()
local possible = StashSystem.getPossibleStashes()
emit(all:size() .. " " .. possible:size() .. " " .. StashSystem.getAlreadyReadMap():size())
for i = 0, all:size() - 1 do
    local s = all:get(i)
    local same = StashSystem.getStash(s:getName()):getItem() == s:getItem()
    emit(tostring(s:getName()) .. " " .. tostring(s:getItem()) .. " " .. s:getBuildingX() .. " " .. s:getBuildingY() .. " " .. tostring(same))
end
for i = 0, possible:size() - 1 do emit(possible:get(i):getName()) end
try("no stash", function() return StashSystem.getStash("nothing") end)
StashSystem.getAlreadyReadMap():add("read")
possible:clear()
StashSystem.init()
emit(StashSystem.getPossibleStashes():size() .. " " .. StashSystem.getAlreadyReadMap():size())
StashSystem.reinit()
emit(StashSystem.getPossibleStashes():size() .. " " .. StashSystem.getAlreadyReadMap():size() .. " " .. StashSystem.getAllStashes():size())
StashSystem.Reset()
try("reset", function() return StashSystem.getAllStashes() end)
try("no list", function() return StashSystem.getStash("x") end)
