-- luabody: what the character window reads of a hurt, dressed, trained player, run by the original game and by the port on
-- the same saved player (LuaItemsProbe). Every line goes through emit(); a call that fails prints ERR on both sides.
local p = getSpecificPlayer(0)
local function show(v)
    if type(v) == "number" then return string.format("%.5f", v) end
    return tostring(v)
end
local function all(label, o, names)
    for _, m in ipairs(names) do
        local ok, v = pcall(function() return o[m](o) end)
        emit(label .. " " .. m .. " = " .. (ok and show(v) or "ERR"))
    end
end

emit("== loaded")
local body = p:getBodyDamage()
emit("same " .. tostring(body == p:getBodyDamage()) .. tostring(p:getXp() == p:getXp())
    .. tostring(body:getThermoregulator() == body:getThermoregulator()))
all("body", body, { "HasInjury", "getHealth", "getOverallBodyHealth" })
local heat = body:getThermoregulator()
all("heat", heat, { "getCoreTemperature", "getCoreTemperatureUI", "getHeatGeneration", "getHeatGenerationUI", "getMetabolicRate",
    "getMetabolicRateReal", "getMetabolicTarget", "getSetPoint", "getCoreHeatDelta", "getBodyHeatDelta", "getCoreRateOfChange",
    "getExternalAirTemperature", "getNodeSize" })
for i = 0, BodyPartType.ToIndex(BodyPartType.MAX) - 1 do
    local part = BodyPartType.FromIndex(i)
    local label = BodyPartType.ToString(part)
    local b = body:getBodyPart(part)
    all(label, b, { "HasInjury", "isDeepWounded", "isBurnt", "isGetBandageXp", "isGetStitchXp", "isGetSplintXp",
        "getLastTimeBurnWash", "getBandageNeededDamageLevel", "getBandageType", "getSplintItem", "getSkinSurface", "getDistToCore",
        "getAdditionalPain", "getHealth", "getBiteTime", "getScratchTime", "getCutTime", "getFractureTime", "getBurnTime",
        "getBleedingTime", "getStiffness", "bandaged", "scratched", "isSplint", "getPain" })
    emit(label .. " with stiffness " .. show(b:getAdditionalPain(true)) .. " without " .. show(b:getAdditionalPain(false)))
    local node = heat:getNodeForType(part)
    emit("same " .. tostring(node == heat:getNodeForType(part)))
    all(label, node, { "getDistToCore", "getSkinSurface", "getInsulation", "getWindresist", "getCelcius", "getSkinCelcius",
        "getHeatDelta", "getPrimaryDelta", "getSecondaryDelta", "getClothingWetness", "getBodyWetness", "getBodyResponse",
        "getSkinCelciusUI", "getHeatDeltaUI", "getPrimaryDeltaUI", "getSecondaryDeltaUI", "getInsulationUI", "getWindresistUI",
        "getClothingWetnessUI", "getBodyWetnessUI", "getBodyResponseUI" })
end
emit("no node " .. tostring(heat:getNodeForType(BodyPartType.MAX)) .. tostring(heat:getNodeForType(nil)))

for i = -1, 18 do
    emit("defense " .. i .. " " .. show(p:getBodyPartClothingDefense(i, false, false)) .. " "
        .. show(p:getBodyPartClothingDefense(i, true, false)) .. " " .. show(p:getBodyPartClothingDefense(i, false, true)) .. " "
        .. show(p:getBodyPartClothingDefense(i, true, true)))
end
local xp = p:getXp()
all("xp", xp, { "getLevel", "getTotalXp" })
for i = 0, PerkFactory.PerkList:size() - 1 do
    local perk = PerkFactory.PerkList:get(i)
    emit(perk:getId() .. " xp " .. show(xp:getXP(perk)) .. " multiplier " .. show(xp:getMultiplier(perk)) .. " boost "
        .. show(xp:getPerkBoost(perk)) .. " of level 1 " .. show(perk:getXp1()) .. " " .. show(perk:getXp2()) .. " "
        .. show(perk:getXp3()) .. " " .. show(perk:getXp4()) .. " " .. show(perk:getXp5()) .. " " .. show(perk:getXp6()) .. " "
        .. show(perk:getXp7()) .. " " .. show(perk:getXp8()) .. " " .. show(perk:getXp9()) .. " " .. show(perk:getXp10()) .. " level " .. show(p:getPerkLevel(perk)))
end
emit("none " .. show(xp:getXP(Perks.None)) .. " " .. show(xp:getMultiplier(Perks.None)) .. " " .. show(xp:getPerkBoost(Perks.None)))

local function seen()
    local m = p:getModData().MusicIntensityEvent
    return show(m and m.HealthPanel_SeeBite == getGameTime():getWorldAgeHours())
end
emit("bite seen " .. seen())
MusicIntensityConfig.getInstance():checkHealthPanelVisible(p)
emit("bite seen " .. seen())
MusicIntensityConfig.getInstance():checkHealthPanelVisible(nil)
emit("hours " .. show(getGameTime():getWorldAgeHours()))
