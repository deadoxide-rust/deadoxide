-- newgamerules: what Lua does to a new character, run by the original game and by the port on the same player
-- (NewGameRulesProbe). Every line goes through emit(); a call that fails prints ERR on both sides.
local p = getSpecificPlayer(0)
local inv = p:getInventory()
local function name(o)
    if o == nil then return "nil" end
    if type(o) == "number" then return string.format("%.4f", o) end
    if instanceof(o, "InventoryItem") then return o:getFullType() .. " '" .. o:getName() .. "'" end
    return tostring(o)
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and name(v) or "ERR"))
end
local function recipes()
    local list = {}
    for i = 0, p:getKnownRecipes():size() - 1 do table.insert(list, p:getKnownRecipes():get(i)) end
    table.sort(list)
    return #list .. " " .. table.concat(list, "|")
end

emit("== script")
for _, id in ipairs({ "Cooking", "Woodwork", "PlantScavenging", "MAX", "None", "nothing", "cooking" }) do
    try("FromString " .. id, function() return Perks.FromString(id) end)
    try("same " .. id, function() return Perks.FromString(id) == Perks[id] end)
end
try("FromString nil", function() return Perks.FromString(nil) end)

-- recipes
try("learn", function() return p:learnRecipe("Generator") end)
try("learn again", function() return p:learnRecipe("Generator") end)
try("learn no meta", function() return p:learnRecipe("Herbalist", false) end)
try("learn nothing known", function() return p:learnRecipe("no such recipe") end)
emit(recipes())
-- every MetaRecipe of the vanilla craft recipes
for _, meta in ipairs({
    "base:makebonearmor", "base:assemble_shoulder_armor", "base:kitchentools", "base:assembleadvancedframepack",
    "base:makestoneblade", "base:makefliescure", "base:makebulletprooflimbarmor", "base:maketirearmor",
    "base:maketireshoulderarmorleft", "base:makesawbladeweapon", "base:forge_fine_butter_knives",
    "base:sharpenbone", "base:sewshirt", "base:makewoodarmor", "base:sewdressknees", "base:sewcrudeleatherbackpack",
    "base:makespikedclub", "base:forge_fine_spoons", "base:makerailspikeweapon", "base:canreinforceweapon",
    "base:sewbandolier", "base:spikepadding", "base:makemagazinearmor", "base:bindspear", "base:sewhidepants",
    "base:carvebat", "base:assemblelargeframepack", "base:forge_fine_forks", "base:sewskirtknees",
    "base:forge_file", "base:forge_metalworking_chisel", "base:sewhidefannybag", "base:sewlongjohns",
}) do
    try("meta " .. meta, function() return p:learnRecipe(meta) end)
    emit(recipes())
end
for _, r in ipairs({ "MakeBandage", "Generator", "Herbalist", "x" }) do
    try("display " .. r, function() return getRecipeDisplayName(r) end)
end

for _, args in ipairs({ { "IGUI_HaloNote_LearnedRecipe", "x" }, { "IGUI_HaloNote_LearnedRecipe" }, { "UI_Yes" }, { "no such key", 2.5 } }) do
    try("text " .. args[1], function() return Translator.getText(unpack(args)) end)
end

-- levels, with the LevelPerk handler
for _, id in ipairs({ "Woodwork", "Doctor", "Strength", "Fitness", "Electricity" }) do
    for _ = 1, 12 do
        try("level " .. id, function() p:LevelPerk(Perks[id]) return p:getPerkLevel(Perks[id]) end)
    end
    emit(recipes())
end
try("level MAX", function() p:LevelPerk(Perks.MAX) end)
try("level nil", function() p:LevelPerk(nil) end)

-- traits and profession
local traits = p:getCharacterTraits()
for _, t in ipairs({ CharacterTrait.INVENTIVE, CharacterTrait.OBESE, CharacterTrait.INVENTIVE }) do
    try("add", function() traits:add(t) return p:hasTrait(t) end)
    try("remove", function() traits:remove(t) return p:hasTrait(t) end)
end
for _, id in ipairs({ "UNEMPLOYED", "FIRE_OFFICER", "BURGLAR", "SECURITY_GUARD" }) do
    try("profession " .. id, function() return p:getDescriptor():isCharacterProfession(CharacterProfession[id]) end)
end
try("same fitness", function() return p:getFitness() == p:getFitness() end)

-- the halo text's queue takes these without a failure
try("good", function() HaloTextHelper.addGoodText(p, "good", "[br/]") end)
try("bad", function() HaloTextHelper.addBadText(p, "bad") end)
try("text", function() HaloTextHelper.addText(p, "good") end)
try("nil", function() HaloTextHelper.addText(p, nil) end)

-- items by type
for _, t in ipairs({ "Base.Bag_Schoolbag", "Base.BaseballBat", "Base.TinnedSoup", "Base.Bandage",
    "Base.Lighter", "Base.Hat_BaseballCap", "Base.NoSuchItem", "BaseballBat" }) do
    try("AddItem " .. t, function()
        local item = inv:AddItem(t)
        return item and (item:getFullType() .. (item:getContainer() == inv and " in" or " lost")
            .. (inv:getItems():get(inv:getItems():size() - 1) == item and " last" or " elsewhere"))
    end)
end
try("in the bag", function()
    local bag = inv:getFirstTypeRecurse("Bag_Schoolbag"):getInventory()
    local item = bag:AddItem("Base.Bandage")
    return item:getFullType() .. tostring(item:getContainer() == bag) .. bag:getItems():size()
end)
for _, t in ipairs({ "Base.IDcard", "Base.Passport" }) do
    try("named " .. t, function() local i = inv:AddItem(t) i:nameAfterDescriptor(p:getDescriptor()) return i end)
    try("monogram " .. t, function() local i = inv:AddItem(t) i:monogramAfterDescriptor(p:getDescriptor()) return i end)
end
try("named after nobody", function() local i = inv:AddItem("Base.BaseballBat") i:nameAfterDescriptor(nil) return i end)

-- key rings: some with a key of the building
try("key ring", function() return p:createKeyRing() end)
local ids, withKey, count = {}, 0, 0
for _ = 1, 60 do
    local ring = p:createKeyRing(ItemKey.Container.KEY_RING)
    local items = ring:getInventory():getItems()
    if items:size() > 0 then
        withKey = withKey + 1
        local key = items:get(0)
        if not ids[key:getKeyId()] then ids[key:getKeyId()] = true count = count + 1 end
        if key:getFullType() ~= "Base.Key1" then emit("not a key") end
    end
end
emit("rings with a key: " .. tostring(withKey > 0 and withKey < 60) .. ", buildings " .. count)
