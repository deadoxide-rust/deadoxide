-- What Lua reads and changes of the tile sprites and of the erosion system; the same text runs in the original
-- (LuaSpritesProbe.java) and in the port (pz-dump luasprites).
emit("== loaded")
local function str(v)
    if type(v) == "number" then return string.format("%.5f", v) end
    return tostring(v)
end
local function each(list, f)
    for i = 0, list:size() - 1 do f(list:get(i)) end
end
local M = IsoSpriteManager.instance

local function dump(tag, sprite)
    local p = sprite:getProperties()
    local flags, names = {}, {}
    each(p:getFlagsList(), function(f) flags[#flags + 1] = tostring(f) end)
    each(p:getPropertyNames(), function(n) names[#names + 1] = n .. "=" .. str(p:get(n)) end)
    emit(tag .. " id=" .. str(sprite:getID()) .. " name=" .. str(sprite:getName()) .. " type=" .. str(sprite:getType())
        .. " parent=" .. str(sprite:getParentObjectName()) .. " wallSE=" .. str(sprite:isWallSE()))
    emit("  flags " .. table.concat(flags, ","))
    emit("  props " .. table.concat(names, ","))
    emit("  surface " .. str(p:getSurface()) .. " " .. str(p:isSurfaceOffset()) .. " " .. str(p:isTable()) .. " "
        .. str(p:isTableTop()) .. " " .. str(p:getStackReplaceTileOffset()) .. " " .. str(p:getItemHeight()) .. " "
        .. str(p:getSlopedSurfaceDirection()) .. " " .. str(p:getSlopedSurfaceHeightMin()) .. " "
        .. str(p:getSlopedSurfaceHeightMax()))
end

-- tilesets of doors, curtains, walls, furniture, stairs, floors, plants (not of windows: each IsoWindow of a loaded map changes its sprites,
-- and the original has no map loaded here)
local sheets = { "fixtures_doors_01", "fixtures_doors_02", "fixtures_windows_curtains_01",
    "walls_exterior_house_01", "walls_garage_01", "fixtures_stairs_01", "fixtures_railings_01", "furniture_tables_high_01",
    "furniture_storage_01", "appliances_refrigeration_01", "appliances_cooking_01", "lighting_indoor_01",
    "location_shop_generic_01", "carpentry_02", "floors_interior_tilesandwood_01", "roofs_01", "blends_natural_01",
    "vegetation_foliage_01", "d_plants_1", "e_americanholly_1", "f_bushes_1", "location_community_medical_01" }
for _, sheet in ipairs(sheets) do
    for i = 0, 79 do
        dump(sheet .. "_" .. i, M:getSprite(sheet .. "_" .. i))
    end
end

emit("== lookups")
local door = M:getSprite("fixtures_doors_01_0")
emit(str(M:getSprite(door:getID()) == door) .. " " .. str(M:getSprite(-12345)) .. " " .. str(door:getProperties() == door:getProperties()))
local new = M:getSprite("a_tile_nobody_made_0")
emit(str(new:getID()) .. " " .. str(new:getName()) .. " " .. str(M:getSprite("a_tile_nobody_made_0") == new))
new = M:AddSprite("another_tile_0", 123456789)
emit(str(new:getID()) .. " " .. str(new:getName()) .. " " .. str(M:getSprite(123456789) == new))

emit("== overloads")
for _, name in ipairs({ "fixtures_doors_01_0", "fixtures_doors_01_1", "fixtures_doors_01_2", "furniture_tables_high_01_0",
    "appliances_refrigeration_01_0", "walls_exterior_house_01_0", "fixtures_stairs_01_0" }) do
    local s = M:getSprite(name)
    local p = s:getProperties()
    for _, f in ipairs({ IsoFlagType.doorN, IsoFlagType.doorW, IsoFlagType.solidtrans, IsoFlagType.WallN, IsoFlagType.WallSE, IsoFlagType.collideN }) do
        emit(name .. " " .. tostring(f) .. " " .. str(p:has(f)) .. " " .. str(s:hasProperty(f)) .. " " .. str(s:is(f))
            .. " " .. str(p:has(f:index())))
    end
    for _, t in ipairs({ IsoPropertyType.DOOR_SOUND, IsoPropertyType.CUSTOM_NAME, IsoPropertyType.GROUP_NAME,
        IsoPropertyType.IS_MOVE_ABLE, IsoPropertyType.CONTAINER, IsoPropertyType.MATERIAL }) do
        emit(name .. " " .. tostring(t) .. " " .. t:getName() .. " " .. str(p:has(t)) .. " " .. str(p:get(t)) .. " "
            .. str(s:getProperty(t)) .. " " .. str(s:hasProperty(t)) .. " " .. str(p:get(t:getName())) .. " "
            .. str(s:getProperty(t:getName())) .. " " .. str(s:hasProperty(t:getName())) .. " " .. str(p:propertyEquals(t, "door"))
            .. " " .. str(p:propertyEquals(t:getName(), "REFRIGERATOR")) .. " " .. str(t:isProperty("customname")))
    end
end

emit("== changes")
local s = M:getSprite("furniture_tables_high_01_5")
local p = s:getProperties()
p:set("CustomName", "Desk") dump("name", s)
p:set("Surface", "55") dump("surface", s)
p:set("a name nobody registered", "x") dump("unknown", s)
p:set("solidtrans", "") dump("flag by name", s)
p:set("solidtrans", "", false) dump("unchecked", s)
p:set(IsoFlagType.doorN) p:set(IsoFlagType.WallSE, "ignored") dump("flags", s)
p:set(IsoPropertyType.GROUP_NAME, "White") p:set(IsoPropertyType.CONTAINER, "crate", true) dump("types", s)
p:set("IsTable") dump("one", s)
p:unset("CustomName") p:unset(IsoFlagType.doorN) p:unset("not a name") dump("unset", s)

emit("== CustomTileProps")
-- the loops of CustomTileProps.lua's OnGameStart, over its own tables
local touched = {}
for name, values in pairs(CustomTileProps_SetPair) do
    touched[name] = true
    for key, value in pairs(values) do M:getSprite(name):getProperties():set(key, value) end
end
for name, values in pairs(CustomTileProps_RemovePair) do
    touched[name] = true
    for _, val in ipairs(values) do M:getSprite(name):getProperties():unset(val) end
end
for name, values in pairs(CustomTileProps_SetFlag) do
    touched[name] = true
    for _, value in pairs(values) do M:getSprite(name):getProperties():set(value) end
end
local names = {}
for name in pairs(touched) do names[#names + 1] = name end
table.sort(names)
for _, name in ipairs(names) do dump(name, M:getSprite(name)) end

emit("== erosion")
local main = ErosionMain.getInstance()
local debug = main:getConfig():getDebug()
emit(str(main == ErosionMain.getInstance()) .. " " .. str(main:getSpriteManager() == M) .. " " .. str(main:getEtick())
    .. " " .. str(main:isSnow()) .. " " .. str(main:getSnowFraction()) .. " " .. str(main:getSnowFractionYesterday()))
emit(str(debug:getEnabled()) .. " " .. str(debug:getStartDay()) .. " " .. str(debug:getStartMonth()))
local season = main:getSeasons()
local getters = { "getLat", "getTempMax", "getTempMin", "getTempDiff", "getSeasonLag", "getHighNoon", "getSeedA", "getSeedB",
    "getSeedC", "getCurDayPercent", "getMaxDaylightWinter", "getMaxDaylightSummer", "getDusk", "getDawn", "getDaylight",
    "getDayTemperature", "getDayMeanTemperature", "getSeason", "getDayHighNoon", "getSeasonName",
    "getSeasonDay", "getSeasonDays", "getSeasonStrength", "getSeasonProgression", "getDayNoiseVal", "isRainDay",
    "getRainDayStrength", "getRainYearAverage", "isThunderDay", "isSunnyDay", "isEndlessDay", "isEndlessNight" }
local function describe(tag)
    for _, g in ipairs(getters) do emit(tag .. " " .. g .. " " .. str(season[g](season))) end
    -- the language is each side's own
    local key = ({ "Default", "Spring", "SummerE", "SummerL", "Autumn", "Winter" })[season:getSeason() + 1]
    emit(tag .. " translated " .. str(season:getSeasonNameTranslated() == getText("IGUI_Season_" .. key)))
end
describe("loaded")
emit(str(season:isSeason(season:getSeason())) .. " " .. str(season:isSeason(9)))
for _, d in ipairs({ { 1, 0, 1994 }, { 15, 3, 1994 }, { 30, 6, 1994 }, { 28, 8, 1994 }, { 24, 11, 1994 } }) do
    season:setDay(d[1], d[2], d[3])
    describe(d[1] .. "/" .. d[2] .. "/" .. d[3])
end
season:init(38, 0, -10, 7, 31, 12.5, 64, 128, 255)
season:setRain(1, 1, 1, 0.5, 0.5, 0.5, 0.25, 0.25, 0.25, 1, 1, 1)
season:setDay(9, 6, 1993)
describe("winter is coming")
season:setCurSeason(5)
emit(str(season:getSeason()) .. " " .. season:getSeasonName())
