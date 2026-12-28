-- luamapstyle: the world map's API objects V1, V2 and V3, their bounds and view, and the styles of the layers: by hand, and as
-- the game's own MapUtils makes them. Run by the original game and by the port (LuaItemsProbe). A call that fails prints ERR on
-- both sides.
local function show(o)
    if type(o) == "number" then return string.format("%.6f", o) end
    if type(o) == "string" or type(o) == "boolean" or o == nil then return tostring(o) end
    return "object"
end
local function try(label, f)
    local ok, v = pcall(f)
    emit(label .. " = " .. (ok and show(v) or "ERR"))
end

emit("== loaded")
local map = UIWorldMap.new({})
map:setX(10); map:setY(20); map:setWidth(900); map:setHeight(600)
local v1, v2, v3 = map:getAPIv1(), map:getAPIv2(), map:getAPIv3()

emit("== apis")
try("v1 same", function() return map:getAPIv1() == v1 end)
try("v2 same", function() return map:getAPIv2() == v2 end)
try("v3 is api", function() return map:getAPI() == v3 end)
try("v1 is v2", function() return v1 == v2 end)
try("v1 class", function() return instanceof(v1, "UIWorldMapV1") end)
try("v1 not v2", function() return instanceof(v1, "UIWorldMapV2") end)
try("v2 class", function() return instanceof(v2, "UIWorldMapV2") end)
try("style v1 same", function() return v1:getStyleAPI() == v1:getStyleAPI() end)
try("style v1 v2", function() return v1:getStyleAPI() == v2:getStyleAPI() end)
try("style v1 v3", function() return v1:getStyleAPI() == v3:getStyleAPI() end)
try("style v1 has no text", function() return v1:getStyleAPI().newTextLayer == nil end)
try("style v3 has text", function() return v3:getStyleAPI().newTextLayer == nil end)
try("dim", function() return v2:isDimUnsharedSymbols() end)
try("dim set", function() v1:setBoolean("DimUnsharedSymbols", true); return v2:isDimUnsharedSymbols() end)
try("dim through v3", function() return v3:getBoolean("DimUnsharedSymbols") end)
try("double", function() return v1:getDouble("Nothing", 2.5) end)
try("double set", function() v1:setDouble("Nothing", 9); return v1:getDouble("Nothing", 2.5) end)
try("colours", function()
    v1:setBackgroundRGBA(0.1, 0.2, 0.3, 1); v1:setUnvisitedRGBA(0.1, 0.2, 0.3, 1)
    v1:setUnvisitedGridRGBA(0.1, 0.2, 0.3, 1); v1:setDropShadowWidth(4)
end)

emit("== bounds")
local getters = { "getMinXInCells", "getMinYInCells", "getMaxXInCells", "getMaxYInCells", "getWidthInCells", "getHeightInCells",
    "getMinXInSquares", "getMinYInSquares", "getMaxXInSquares", "getMaxYInSquares", "getWidthInSquares", "getHeightInSquares",
    "getZoomF", "getBaseZoom", "getWorldScale", "getCenterWorldX", "getCenterWorldY", "getDataCount", "getImagesCount" }
local function state(label, api)
    for _, g in ipairs(getters) do try(label .. " " .. g, function() return api[g](api) end) end
end
state("empty", v1)
v1:setBoundsInCells(3, 5, 40, 60); state("cells", v1)
v1:setBoundsInCells(-3, -5, 7, 0); state("negative cells", v2)
v1:setBoundsInSquares(100, 200, 20000, 15000); state("squares", v3)

emit("== images")
v1:addImages("media/maps/Nowhere"); state("no such map", v1)
v1:addImages("media/maps/Muldraugh, KY"); state("Muldraugh", v1)
v1:addImages("media/maps/Muldraugh, KY"); state("again", v2)
v1:centerOn(8000, 9000); state("centred", v1)
v1:setZoom(15.5); state("zoomed", v1)
v1:moveView(30, -40); state("moved", v3)
v1:setBoundsInCells(10, 10, 50, 50); state("new bounds", v1)
v1:resetView(); state("reset", v1)

emit("== style by hand")
local s1, s3 = v1:getStyleAPI(), v3:getStyleAPI()
local ids = { "a", "b", "c", "d", "e", "f", "zz" }
local function list(label)
    for n, s in ipairs({ s1, s3 }) do
        local t = {}
        for i = 0, s:getLayerCount() - 1 do
            local l = s:getLayerByIndex(i)
            t[#t + 1] = tostring(l:getId()) .. ":" .. l:getTypeString() .. ":" .. string.format("%.2f", l:getMinZoom())
        end
        emit(label .. " " .. n .. " = " .. table.concat(t, " "))
    end
    for _, id in ipairs(ids) do try(label .. " index " .. id, function() return s1:indexOfLayer(id) end) end
end
list("none")
local a = s1:newLineLayer("a")
local b = s1:newPolygonLayer("b")
local c = s1:newTextureLayer("c")
local d = s3:newTextLayer("d")
local e = s3:newPyramidLayer("e")
list("five")
try("a is the first", function() return s1:getLayerByIndex(0) == a end)
try("a by name", function() return s1:getLayerByName("a") == a end)
try("a of v3", function() return s3:getLayerByName("a") == a end)
try("d is the fourth", function() return s3:getLayerByIndex(3) == d end)
try("no such name", function() return s1:getLayerByName("zz") end)
try("d of v1", function() return instanceof(s1:getLayerByName("d"), "WorldMapTextStyleLayerV1") end)
try("d of v1 font", function() return s1:getLayerByName("d").getFont == nil end)
try("d of v3", function() return instanceof(s3:getLayerByName("d"), "WorldMapTextStyleLayerV1") end)
try("e of v3", function() return instanceof(s3:getLayerByName("e"), "WorldMapPyramidStyleLayerV1") end)
try("past the end", function() return s1:getLayerByIndex(5) end)
try("before the start", function() return s1:getLayerByIndex(-1) end)
a:setMinZoom(12.25); b:setId("f"); list("renamed")
s1:moveLayer(0, 3); list("moved")
s3:moveLayer(4, 0); list("moved back")
s1:removeLayerById("zz"); s1:removeLayerById("c"); list("removed")
s1:removeLayerByIndex(0); list("removed first")
try("remove past the end", function() s1:removeLayerByIndex(9) end)

emit("== stops")
local function stops(label, l)
    if l.getFillStops then
        for i = 0, l:getFillStops() - 1 do
            emit(string.format("%s fill %d = %.4f %d %d %d %d", label, i, l:getFillZoom(i), l:getFillRed(i), l:getFillGreen(i),
                l:getFillBlue(i), l:getFillAlpha(i)))
        end
    end
    if l.getTextureStops then
        for i = 0, l:getTextureStops() - 1 do
            -- not getTexture: without a graphics card the original cannot make one
            emit(string.format("%s texture %d = %.4f %s %s", label, i, l:getTextureZoom(i), tostring(l:getTexturePath(i)),
                l.getTextureScaling and l:getTextureScaling(i) or "-"))
        end
    end
    if l.getScaleStops then emit(label .. " scales = " .. l:getScaleStops()) end
    if l.getFilterKey then emit(label .. " filter = " .. tostring(l:getFilterKey()) .. " " .. tostring(l:getFilterValue())) end
    if l.isTile then
        emit(string.format("%s square = %d %d %d %d %d %d %s %s", label, l:getMinXInSquares(), l:getMinYInSquares(),
            l:getMaxXInSquares(), l:getMaxYInSquares(), l:getWidthInSquares(), l:getHeightInSquares(), tostring(l:isTile()),
            tostring(l:isUseWorldBounds())))
    end
    if l.getPyramidFileName then emit(label .. " file = " .. tostring(l:getPyramidFileName())) end
    if l.getLineHeight then emit(label .. " text = " .. tostring(l:getFont()) .. " " .. l:getLineHeight()) end
end
local grass = "media/textures/worldMap/Grass.png"
local layers = { line = a, polygon = s1:newPolygonLayer("p"), texture = s1:newTextureLayer("t"), text = s3:newTextLayer("x"),
    pyramid = s3:newPyramidLayer("y") }
for _, k in ipairs({ "line", "polygon", "texture", "text", "pyramid" }) do
    local l = layers[k]
    stops(k .. " new", l)
    l:addFill(3, 1.9, 2, 3, 4); l:addFill(30, 300, -5, 0, 255); l:addFill(5.5, 9, 8, 7, 6)
    stops(k, l)
    try(k .. " move", function() l:moveFill(0, 2) end); stops(k .. " moved", l)
    try(k .. " rgba", function() l:setFillRGBA(1, 11, 12, 13, 14) end)
    try(k .. " zoom", function() l:setFillZoom(0, 99); l:setFillZoom(1, -1) end); stops(k .. " set", l)
    try(k .. " remove", function() l:removeFill(1) end); stops(k .. " removed", l)
    try(k .. " bad remove", function() l:removeFill(7) end)
    try(k .. " bad zoom", function() return l:getFillZoom(-1) end)
    try(k .. " bad move", function() l:moveFill(0, 9) end); stops(k .. " after the bad move", l)
    try(k .. " clear", function() l:removeAllFill() end); stops(k .. " cleared", l)
    try(k .. " bad number", function() l:addFill("x", 1, 2, 3, 4) end)
    try(k .. " short", function() l:addFill(1, 2, 3) end)
end
try("line filter", function() a:setFilter("highway", "trail"); a:addLineWidth(3, 1.5) end)
for _, k in ipairs({ "polygon", "texture" }) do
    local l = layers[k]
    l:addTexture(0, grass); l:addTexture(14.5, nil); l:addTexture(20, "media/textures/worldMap/NoSuchFile.png")
    stops(k .. " pictures", l)
    try(k .. " scaled", function() l:addTexture(21, grass, "ScreenPixel") end)
    try(k .. " badly scaled", function() l:addTexture(21, grass, "Nothing") end)
    try(k .. " nil scaled", function() l:addTexture(21, grass, nil) end)
    try(k .. " set scaled", function() l:setTextureScaling(0, "ScreenPixel") end)
    try(k .. " set badly", function() l:setTextureScaling(0, "x") end)
    try(k .. " path", function() l:setTexturePath(2, grass); l:setTextureZoom(1, 25) end)
    try(k .. " nil path", function() l:setTexturePath(0, nil) end); stops(k .. " nil path", l)
    try(k .. " shift", function() l:moveTexture(2, 0); l:removeTexture(1) end)
    stops(k .. " pictures after", l)
end
local p, t, x, y = layers.polygon, layers.texture, layers.text, layers.pyramid
p:setFilter("railway", "*"); p:addScale(1, 4); p:addScale(2, 5); p:moveScale(1, 0); p:setScaleZoom(0, 40)
try("scale", function() p:setScaleValue(1, -3) end); p:removeScale(0); stops("polygon end", p)
t:setBoundsInSquares(10, 20, 300, 100); t:setTile(true); t:setUseWorldBounds(true); t:removeAllTexture(); stops("texture end", t)
x:setFont(UIFont.SdfBold); x:setLineHeight(48); stops("text end", x)
try("nil font", function() x:setFont(nil) end)
try("nil font after", function() return x:getFont() end)
try("bad font", function() x:setFont("Small") end)
y:setPyramidFileName("forest.pyramid.zip"); stops("pyramid end", y)
s1:clear(); list("cleared")
try("a layer taken out", function() a:setMinZoom(3); return a:getMinZoom() end)

emit("== the game's own styles")
local function dump(label, s)
    emit(label .. " layers = " .. s:getLayerCount())
    for i = 0, s:getLayerCount() - 1 do
        local l = s:getLayerByIndex(i)
        emit(string.format("%s %d = %s %s %.4f", label, i, l:getId(), l:getTypeString(), l:getMinZoom()))
        stops(label .. " " .. i, l)
    end
end
local ui = { javaObject = map, mapAPI = v1 }
for _, f in ipairs({ "initDefaultStyleV1", "initDefaultStyleV3", "initDefaultTextLayersV3", "overlayPaper" }) do
    try(f, function() MapUtils[f](ui) end)
    dump(f, s3)
end
emit("== end")
