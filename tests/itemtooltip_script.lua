-- itemtooltip: run by the original game and by the port on the same saved player (ItemTooltipProbe): what each item's
-- tooltip (InventoryItem.DoTooltip, as ISToolTipInv calls it) and icon (UIElement.DrawItemIcon) measure and draw.
local p = getSpecificPlayer(0)
local items = p:getInventory():getItems()
forageSystem.init()
emit("== loaded")
emit("items " .. items:size())

-- the types whose drawing is printed whole instead of as a count and a hash
local full = { ["Base.Hammer"] = true, ["Base.WaterBottle"] = true, ["Base.Bag_Schoolbag"] = true }

local function one(tip, item, size, chr)
    local label = item:getFullType() .. " " .. size .. (chr and "" or " nobody")
    local ok, err = pcall(function()
        tip:setCharacter(chr)
        tip:setX(100)
        tip:setY(50)
        tip:setWidth(50)
        tip:setMeasureOnly(true)
        item:DoTooltip(tip)
        tip:setMeasureOnly(false)
        label = label .. " " .. tip:getWidth() .. "x" .. tip:getHeight() .. " measured " .. drawn(false)
        item:DoTooltip(tip)
        label = label .. " " .. tip:getWidth() .. "x" .. tip:getHeight() .. " drawn " .. drawn(full[item:getFullType()] == true)
    end)
    if not ok then drawn(false) end
    emit(label .. (ok and "" or " ERR"))
end

local box = ISUIElement:new(20, 30, 400, 400)
box:instantiate()

-- the first pass asks for every texture; ready() ends their loading, as the frames between do in a game
local first = ObjectTooltip.new()
first:setCharacter(p)
for i = 0, items:size() - 1 do
    pcall(function() items:get(i):DoTooltip(first) end)
    pcall(function() box.javaObject:DrawItemIcon(items:get(i), 5, 6, 0.75, 32, 32) end)
    drawn(false)
end
ready()

local function all(size, chr, only)
    getCore():setOptionTooltipFont(size)
    local tip = ObjectTooltip.new()
    for i = 0, items:size() - 1 do
        local item = items:get(i)
        if not only or item:getModData().changed then one(tip, item, size, chr) end
    end
end
all("Small", p)
all("Medium", p, true)
all("Large", p, true)
all("Small", nil, true)

emit("== every skill at 7, and a nutritionist")
train(p)
all("Small", p)

emit("== icons")
for i = 0, items:size() - 1 do
    local item = items:get(i)
    local ok = pcall(function()
        box.javaObject:DrawItemIcon(item, 5, 6, 0.75, 32, 32)
        box.javaObject:DrawItemIcon(item, 7, 9, 1, 19, 45)
    end)
    emit("icon " .. item:getFullType() .. " " .. drawn(full[item:getFullType()] == true) .. (ok and "" or " ERR"))
end

emit("== the inventory list, a row each")
local pane = ISInventoryPane:new(0, 0, 500, 300, p:getInventory(), 1)
pane:initialise()
pane:instantiate()
local button = { setVisible = function() end }
pane.player, pane.collapseAll, pane.expandAll = 0, button, button
pane.parent = { onCharacter = true }
pane.hotbar = { attachedItems = {}, isInHotbar = function() return false end }
pane.updateScrollbars = function() end
-- a stencil command leaves its other fields as the last frame had them: not compared
for _, f in ipairs({"setStencilRect", "clearStencilRect", "suspendStencil", "repaintStencilRect"}) do pane[f] = function() end end
pane:refreshContainer()
drawn(false)
local list = pane.itemslist
-- the skull on bleach and tainted water needs InventoryItem.getFluidContainer: not ported, so these rows are not compared
local function poisonous(item)
    local f = item:getFluidContainer()
    return f and not f:isEmpty() and (f:contains(Fluid.Bleach) or f:contains(Fluid.TaintedWater))
end
for _, v in ipairs(list) do v.skip = poisonous(v.items[1]) or v.name:find("^Bleach %(") or v.name:find("^Mixed Beverages %(Plastic Bottle%)") or v.name:find("%(Tainted%)") end
for pass = 1, 2 do
    for _, v in ipairs(list) do
        pane.itemslist = { v }
        pane.collapsed[v.name] = false
        local ok, err = pcall(pane.renderdetails, pane, false)
        if pass == 2 and not v.skip then emit("list " .. v.name .. " " .. v.count .. " " .. tostring(v.cat) .. " " .. drawn(false) .. (ok and "" or " ERR " .. tostring(err))) else drawn(false) end
    end
    ready()
end
