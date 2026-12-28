-- zombie.ui.ISUIWrapper.{ISUIElementWrapper, ISPanelWrapper, ISScrollBarWrapper, ISContextMenuWrapper, ISToolTipWrapper,
-- LuaHelpers}: what the original does in Java to the Lua tables of its windows, method by method. A wrapper only holds its
-- table, so here each method takes the table. `J` holds what Lua has no function for (context_menu_logic.rs).
local J = ...
local W = {}

-- LuaHelpers -----------------------------------------------------------------------------------------------------------

-- LuaManager.getFunctionObject: rawget along the dots; nil and a line in the log without the function
local function fn(name)
	local t, from = _G, 1
	while type(t) == "table" do
		local dot = string.find(name, ".", from, true)
		t = rawget(t, string.sub(name, from, dot and dot - 1 or #name))
		if not dot then break end
		from = dot + 1
	end
	if type(t) ~= "function" then
		J.log("no such function \"" .. name .. "\"")
		return nil
	end
	return t
end
W.fn = fn

-- LuaHelpers.callLuaClass without a context: LuaCaller.protectedCall, so an error ends that call only
function W.call(class, name, ...)
	return J.pcall(fn(class .. "." .. name), ...)
end
local call = W.call

function W.getJoypadState(playerNum)
	return rawget(rawget(JoypadState, "players"), playerNum + 1)
end

function W.tableContainsKey(t, value)
	if t == nil then return false end
	for k in pairs(t) do if k == value then return true end end
	return false
end

function W.tableContainsValue(t, value)
	if t == nil then return false end
	for _, v in pairs(t) do if v == value then return true end end
	return false
end

-- LuaHelpers.tableSort: the entries sorted (List.sort is stable), each put back under its own old key
function W.tableSort(t, compare)
	local list = {}
	for k, v in pairs(t) do table.insert(list, { k, v }) end
	for i = 2, #list do
		local e, j = list[i], i - 1
		while j >= 1 and compare(list[j][2], e[2]) > 0 do
			list[j + 1] = list[j]
			j = j - 1
		end
		list[j + 1] = e
	end
	table.wipe(t)
	for _, e in ipairs(list) do rawset(t, e[1], e[2]) end
end

local function getPlayerData(id) return rawget(ISPlayerData, id + 1) end

local function getPlayerContextMenu(id)
	local data = getPlayerData(id)
	return data ~= nil and rawget(data, "contextMenu") or nil
end

-- ISUIElementWrapper ---------------------------------------------------------------------------------------------------

local function setRGBA(rgba, r, g, b, a)
	rawset(rgba, "r", r)
	rawset(rgba, "g", g)
	rawset(rgba, "b", b)
	rawset(rgba, "a", a)
	return rgba
end

local function newElement(x, y, width, height)
	local t = {}
	setmetatable(t, ISUIElement)
	rawset(ISUIElement, "__index", ISUIElement)
	rawset(t, "x", x)
	rawset(t, "y", y)
	rawset(t, "width", width)
	rawset(t, "height", height)
	rawset(t, "anchorLeft", true)
	rawset(t, "anchorRight", false)
	rawset(t, "anchorTop", true)
	rawset(t, "anchorBottom", false)
	rawset(t, "dock", "none")
	rawset(t, "minimumWidth", 0)
	rawset(t, "minimumHeight", 0)
	rawset(t, "scrollwidth", 0)
	rawset(t, "removed", false)
	return t
end

local function number(t, key) return rawget(t, key) or 0 end
local function bool(t, key) return rawget(t, key) or false end

local function instantiate(t)
	local o = UIElement.new(t)
	rawset(t, "javaObject", o)
	o:setX(number(t, "x"))
	o:setY(number(t, "y"))
	o:setHeight(number(t, "height"))
	o:setWidth(number(t, "width"))
	o:setAnchorLeft(bool(t, "anchorLeft"))
	o:setAnchorRight(bool(t, "anchorRight"))
	o:setAnchorTop(bool(t, "anchorTop"))
	o:setAnchorBottom(bool(t, "anchorBottom"))
	o:setWantKeyEvents(bool(t, "wantKeyEvents"))
	o:setWantExtraMouseEvents(bool(t, "wantExtraMouseEvents"))
	o:setForceCursorVisible(bool(t, "forceCursorVisible"))
	call(rawget(getmetatable(t), "Type"), "createChildren", t)
end
W.instantiate = instantiate

function W.initialise(t)
	rawset(t, "children", {})
	local id = number(ISUIElement, "IDMax")
	rawset(t, "ID", id)
	rawset(ISUIElement, "IDMax", id + 1)
end

-- the element, made when it is still missing
local function java(t)
	if rawget(t, "javaObject") == nil then instantiate(t) end
	return rawget(t, "javaObject")
end

local function addToUIManager(t) UIManager.AddUI(java(t)) end

local function setVisible(t, visible)
	java(t):setVisible(visible)
	local f, target = rawget(t, "visibleFunction"), rawget(t, "visibleTarget")
	if target ~= nil and f ~= nil then J.pcall(f, target, t) end
end
W.setVisible = setVisible

local function bringToTop(t)
	local o = rawget(t, "javaObject")
	if o ~= nil then o:bringToTop() end
end

local function setForceCursorVisible(t, force)
	local o = rawget(t, "javaObject")
	if o == nil then
		rawset(t, "forceCursorVisible", force)
	else
		rawset(t, "forceCursorVisible", nil)
		o:setForceCursorVisible(force)
	end
end

local function getKeepOnScreen(t)
	local keep = rawget(t, "keepOnScreen")
	if keep ~= nil then return keep end
	return rawget(t, "parent") == nil
end

local function clamp(v, max) return math.max(0, math.min(v, max)) end

local function setHeight(t, h)
	rawset(t, "height", h)
	local y = number(t, "y")
	if getKeepOnScreen(t) then
		y = clamp(y, getCore():getScreenHeight() - number(t, "height"))
		rawset(t, "y", y)
	end
	local o = rawget(t, "javaObject")
	if o ~= nil then
		o:setHeight(h)
		o:setY(y)
	end
end

local function setWidth(t, w)
	rawset(t, "width", w)
	local x = number(t, "x")
	if getKeepOnScreen(t) then
		x = clamp(x, getCore():getScreenWidth() - number(t, "width"))
		rawset(t, "x", x)
	end
	local o = rawget(t, "javaObject")
	if o ~= nil then
		o:setWidth(w)
		o:setX(x)
	end
end

local function setX(t, x)
	if getKeepOnScreen(t) then x = clamp(x, getCore():getScreenWidth() - number(t, "width")) end
	rawset(t, "x", x)
	local o = rawget(t, "javaObject")
	if o ~= nil then o:setX(x) end
end

local function setY(t, y)
	if getKeepOnScreen(t) then y = clamp(y, getCore():getScreenHeight() - number(t, "height")) end
	rawset(t, "y", y)
	local o = rawget(t, "javaObject")
	if o ~= nil then o:setY(y) end
end

local function getX(t) return java(t):getX() end
local function getY(t) return java(t):getY() end
local function getWidth(t) return java(t):getWidth() end
local function getHeight(t) return java(t):getHeight() end
local function getXScroll(t) return java(t):getXScroll() end
local function getYScroll(t) return java(t):getYScroll() end

local function getScrollHeight(t)
	local o = rawget(t, "javaObject")
	return o == nil and 0 or o:getScrollHeight()
end

local function getScrollAreaHeight(t)
	local h = rawget(t, "hscroll")
	return h ~= nil and getHeight(t) - getHeight(h) or getHeight(t)
end

local function getScrollAreaWidth(t)
	local v = rawget(t, "vscroll")
	if v ~= nil and getHeight(v) < getScrollHeight(t) then return getWidth(t) - getWidth(v) end
	return getWidth(t)
end

-- ISScrollBarWrapper.updatePos
local function updatePos(bar)
	local parent = rawget(bar, "parent")
	if parent == nil then return end
	local size, area, scroll
	if bool(bar, "vertical") then
		size, area = getScrollHeight(parent), getScrollAreaHeight(parent)
		scroll = size > area and -getYScroll(parent)
	else
		size, area = number(parent, "scrollwidth"), getScrollAreaWidth(parent)
		scroll = size > area and -getXScroll(parent)
	end
	if size > area then
		local pos = scroll / (size - area)
		if pos < 0 then pos = 0 end
		if pos > 1 then pos = 1 end
		rawset(bar, "pos", pos)
	end
end

local function updateScrollbars(t)
	local v = rawget(t, "vscroll")
	if v ~= nil then updatePos(v) end
	local o = rawget(t, "javaObject")
	local y = o:getYScroll()
	if -y > getScrollHeight(t) - getScrollAreaHeight(t) then y = -(getScrollHeight(t) - getScrollAreaHeight(t)) end
	if -y < 0 then y = 0 end
	o:setYScroll(y)
	local h = rawget(t, "hscroll")
	if h ~= nil then updatePos(h) end
end

local function setScrollHeight(t, h)
	local o = rawget(t, "javaObject")
	if o ~= nil then
		o:setScrollHeight(h)
		updateScrollbars(t)
	end
end

-- ISPanelWrapper -------------------------------------------------------------------------------------------------------

local function newPanel(x, y, width, height)
	local t = newElement(x, y, width, height)
	setmetatable(t, ISPanel)
	rawset(ISPanel, "__index", ISPanel)
	rawset(t, "x", x)
	rawset(t, "y", y)
	rawset(t, "background", true)
	rawset(t, "backgroundColor", setRGBA({}, 0, 0, 0, 0.5))
	rawset(t, "borderColor", setRGBA({}, 0.4, 0.4, 0.4, 1))
	rawset(t, "width", width)
	rawset(t, "height", height)
	rawset(t, "anchorLeft", true)
	rawset(t, "anchorRight", false)
	rawset(t, "anchorTop", true)
	rawset(t, "anchorBottom", false)
	rawset(t, "moveWithMouse", false)
	return t
end

local function noBackground(t) rawset(t, "background", false) end

-- ISContextMenuWrapper -------------------------------------------------------------------------------------------------

local function newContextMenu(x, y, width, height, zoom)
	local t = newPanel(x, y, width, height)
	setmetatable(t, ISContextMenu)
	rawset(ISContextMenu, "__index", ISContextMenu)
	local font = UIFont.Medium
	local fontHgt = getTextManager():getFontFromEnum(font):getLineHeight()
	local padY = number(t, "padY")
	rawset(t, "x", x)
	rawset(t, "y", y)
	rawset(t, "zoom", zoom)
	rawset(t, "font", font)
	rawset(t, "padY", 6)
	rawset(t, "fontHgt", fontHgt)
	rawset(t, "itemHgt", fontHgt + padY * 2)
	rawset(t, "padTopBottom", 0)
	rawset(t, "borderColor", setRGBA({}, 1, 1, 1, 0.15))
	rawset(t, "backgroundColor", setRGBA({}, 0.1, 0.1, 0.1, 0.7))
	rawset(t, "backgroundColorMouseOver", setRGBA({}, 0.3, 0.3, 0.3, 1))
	rawset(t, "width", width)
	rawset(t, "height", height)
	rawset(t, "anchorLeft", true)
	rawset(t, "anchorRight", false)
	rawset(t, "anchorTop", true)
	rawset(t, "anchorBottom", false)
	rawset(t, "parent", {})
	rawset(t, "keepOnScreen", true)
	rawset(t, "options", {})
	rawset(t, "numOptions", 1)
	rawset(t, "optionPool", {})
	rawset(t, "visibleCheck", false)
	rawset(t, "forceVisible", true)
	rawset(t, "toolTip", nil)
	rawset(t, "subOptionNums", 0)
	rawset(t, "player", 0)
	rawset(t, "scrollIndicatorHgt", 14)
	rawset(t, "arrowUp", getTexture("media/ui/ArrowUp.png"))
	rawset(t, "arrowDown", getTexture("media/ui/ArrowDown.png"))
	rawset(t, "tickTexture", getTexture("media/ui/inventoryPanes/Tickbox_Tick.png"))
	return t
end

local function clear(t)
	local options, pool = rawget(t, "options"), rawget(t, "optionPool")
	for _, option in pairs(options) do rawset(pool, #pool + 1, option) end
	table.wipe(options)
	rawset(t, "numOptions", 1)
	rawset(t, "mouseOver", -1)
	rawset(t, "subMenu", nil)
	setHeight(t, 0)
	rawset(t, "addedDefaultOptions", false)
end

local function allocOption(t, name, target, onSelect, ...)
	local pool = rawget(t, "optionPool")
	local option
	if #pool == 0 then
		option = {}
	else
		option = rawget(pool, #pool)
		rawset(pool, #pool, nil)
	end
	table.wipe(option)
	rawset(option, "id", rawget(t, "numOptions"))
	rawset(option, "name", name)
	rawset(option, "onSelect", onSelect)
	rawset(option, "target", target)
	for i = 1, select("#", ...) do
		local v = select(i, ...)
		rawset(option, "param" .. i, v)
	end
	rawset(option, "subOption", nil)
	return option
end

function W.addSubMenu(option, menu) rawset(option, "subOption", rawget(menu, "subOptionNums")) end

local function getOptionFromName(t, name)
	for _, option in pairs(rawget(t, "options")) do
		if name == rawget(option, "name") then return option end
	end
	return nil
end

local function calcHeight(t)
	local itemHgt = number(t, "itemHgt")
	local itemsHgt = (number(t, "numOptions") - 1) * itemHgt
	local screenHgt = getCore():getScreenHeight()
	local pad = number(t, "padTopBottom")
	if itemsHgt + pad * 2 > screenHgt then
		local indicator = number(t, "scrollIndicatorHgt")
		local area = math.floor((screenHgt - pad * 2 - indicator * 2) / itemHgt) * itemHgt
		rawset(t, "scrollAreaHeight", area)
		setHeight(t, area + pad * 2 + indicator * 2)
		setScrollHeight(t, itemsHgt)
	else
		rawset(t, "scrollAreaHeight", itemsHgt)
		setHeight(t, itemsHgt + pad * 2)
		setScrollHeight(t, itemsHgt)
	end
end

local function calcWidth(t)
	local maxWidth, font = 0, rawget(t, "font")
	for _, k in pairs(rawget(t, "options")) do
		local w = getTextManager():MeasureStringX(font, rawget(k, "name") or "")
		if w > maxWidth then maxWidth = w end
	end
	local iconSize = number(t, "itemHgt") - 12
	local textForIconShift = iconSize + 4 + 2
	return math.max(textForIconShift + maxWidth + 24 + getTextManager():MeasureStringX(font, ">") + 4, 100)
end

local function addOption(t, name, target, onSelect, ...)
	if getCore():isTutorial() and getOptionFromName(t, name) ~= nil then return nil end
	local option = allocOption(t, name, target, onSelect, ...)
	rawset(option, "iconTexture", nil)
	rawset(option, "color", nil)
	rawset(rawget(t, "options"), rawget(t, "numOptions"), option)
	rawset(t, "numOptions", rawget(t, "numOptions") + 1)
	calcHeight(t)
	setWidth(t, calcWidth(t))
	return option
end
W.addOption = addOption

function W.addDebugOption(t, name, target, onSelect, ...)
	if getDebugOptions():getBoolean("UI.HideDebugContextMenuOptions") then return nil end
	local option = addOption(t, name, target, onSelect, ...)
	rawset(option, "iconTexture", getTexture("media/textures/Item_Plumpabug_Left.png"))
	rawset(option, "color", nil)
	return option
end

function W.addGetUpOption(t, name, target, onSelect, ...)
	if select("#", ...) > 9 then J.log("ISContextMenuLogic:addGetUpOption - only 9 additional arguments are supported") end
	return addOption(t, name, t, rawget(t, "onGetUpAndThen"), onSelect, target, ...)
end

local function isOptionSingleMenu(t) return getCore():getOptionSingleContextMenu(number(t, "player")) end

local function setSlideGoalX(t, startX, finalX)
	setX(t, finalX)
	rawset(t, "slideGoalX", nil)
	if isOptionSingleMenu(t) and W.getJoypadState(number(t, "player")) ~= nil then
		setX(t, startX)
		rawset(t, "slideGoalX", finalX)
		rawset(t, "slideGoalTime", getTimestampMs())
	end
end

local function setSlideGoalY(t, startY, finalY)
	setY(t, finalY)
	rawset(t, "slideGoalY", nil)
	if isOptionSingleMenu(t) and W.getJoypadState(number(t, "player")) ~= nil then
		setY(t, startY)
		rawset(t, "slideGoalY", finalY)
		rawset(t, "slideGoalDY", finalY - startY)
		rawset(t, "slideGoalTime", getTimestampMs())
	end
end

function W.removeLastOption(t)
	local pool, options = rawget(t, "optionPool"), rawget(t, "options")
	rawset(pool, #pool + 1, rawget(options, #options))
	rawset(options, #options, nil)
	rawset(t, "numOptions", rawget(t, "numOptions") - 1)
	local x, y = rawget(t, "requestX"), rawget(t, "requestY")
	if x ~= nil and y ~= nil then
		setSlideGoalX(t, x + 20, x)
		setSlideGoalY(t, y - 10, y)
	end
	calcHeight(t)
	setWidth(t, calcWidth(t))
end

local function setFont(t, font)
	local fontHgt = getTextManager():getFontHeight(font)
	local padY = number(t, "padY")
	rawset(t, "font", font)
	rawset(t, "fontHgt", fontHgt)
	rawset(t, "itemHgt", fontHgt + padY * 2)
end

local function setFontFromOption(t)
	local font = getCore():getOptionContextMenuFont()
	if font == "Large" then
		setFont(t, UIFont.Large)
	elseif font == "Small" then
		setFont(t, UIFont.Small)
	else
		setFont(t, UIFont.Medium)
	end
end

-- ISContextMenuWrapper.getNew
function W.getNew(parent)
	local player = number(parent, "player")
	local context = getPlayerContextMenu(player)
	local pool = rawget(context, "subMenuPool")
	local sub
	if #pool == 0 then
		sub = newContextMenu(0, 0, 1, 1, 1.5)
	else
		sub = rawget(pool, #pool)
		rawset(pool, #pool, nil)
	end
	rawset(context, "subInstance", sub)
	W.initialise(sub)
	instantiate(sub)
	addToUIManager(sub)
	clear(sub)
	setFontFromOption(sub)
	setX(sub, getX(parent))
	setY(sub, getY(parent))
	rawset(sub, "parent", parent)
	rawset(sub, "forceVisible", true)
	setVisible(sub, false)
	bringToTop(sub)
	rawset(sub, "player", player)
	setForceCursorVisible(context, player == 0)
	local nums = number(context, "subOptionNums") + 1
	rawset(context, "subOptionNums", nums)
	rawset(sub, "subOptionNums", nums)
	rawset(rawget(context, "instanceMap"), nums, sub)
	return sub
end

function W.getContextFromOption(t, name)
	local option = getOptionFromName(t, name)
	if option == nil then return nil end
	return rawget(rawget(t, "instanceMap"), rawget(option, "subOption"))
end

-- ISToolTipWrapper -----------------------------------------------------------------------------------------------------

function W.newToolTip()
	local t = newPanel(0, 0, 0, 0)
	setmetatable(t, ISToolTip)
	rawset(ISToolTip, "__index", ISToolTip)
	noBackground(t)
	rawset(t, "name", nil)
	rawset(t, "description", "")
	rawset(t, "borderColor", setRGBA({}, 0.4, 0.4, 0.4, 1))
	rawset(t, "backgroundColor", setRGBA({}, 0, 0, 0, 0))
	rawset(t, "width", 0)
	rawset(t, "height", 0)
	rawset(t, "anchorLeft", true)
	rawset(t, "anchorRight", false)
	rawset(t, "anchorTop", true)
	rawset(t, "anchorBottom", false)
	local panel = call("ISRichTextPanel", "new", ISRichTextPanel, 0, 0, 0, 0)
	rawset(t, "descriptionPanel", panel)
	rawset(panel, "marginLeft", 0)
	rawset(panel, "marginRight", 0)
	W.initialise(panel)
	instantiate(panel)
	noBackground(panel)
	rawset(panel, "backgroundColor", setRGBA({}, 0, 0, 0, 0.3))
	rawset(panel, "borderColor", setRGBA({}, 1, 1, 1, 0.1))
	rawset(t, "owner", nil)
	rawset(t, "followMouse", true)
	rawset(t, "nameMarginX", 50)
	rawset(t, "defaultMyWidth", 220)
	return t
end

function W.resetToolTip(t)
	setVisible(t, false)
	noBackground(t)
	rawset(t, "name", nil)
	rawset(t, "description", "")
	rawset(t, "texture", nil)
	rawset(t, "footNote", nil)
	setRGBA(rawget(t, "borderColor"), 0.4, 0.4, 0.4, 1)
	setRGBA(rawget(t, "backgroundColor"), 0, 0, 0, 0)
	rawset(t, "width", 0)
	rawset(t, "height", 0)
	rawset(t, "maxLineWidth", nil)
	rawset(t, "desiredX", nil)
	rawset(t, "desiredY", nil)
	rawset(t, "anchorLeft", true)
	rawset(t, "anchorRight", false)
	rawset(t, "anchorTop", true)
	rawset(t, "anchorBottom", false)
	local panel = rawget(t, "descriptionPanel")
	rawset(panel, "marginLeft", 0)
	rawset(panel, "marginRight", 0)
	setRGBA(rawget(panel, "backgroundColor"), 0, 0, 0, 0.3)
	setRGBA(rawget(panel, "borderColor"), 1, 1, 1, 0.1)
	rawset(t, "owner", nil)
	rawset(t, "contextMenu", nil)
	rawset(t, "followMouse", true)
end

return W
