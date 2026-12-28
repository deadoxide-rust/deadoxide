-- zombie.iso.ISWorldObjectContextMenuLogic: the right-click menu of the world. The original is Java that only works on Lua
-- tables, Lua callbacks and exposed methods, so its port is the same text in Lua, method by method in the order of the
-- class; context_menu_logic.rs loads it and answers `fetch`, `createMenuEntries` and `callCustomFunction` with it.
-- `J` holds what Lua has no function for, `W` is zombie.ui.ISUIWrapper (isui_wrapper.lua).
-- `option.rawset(1, x)` of the original stores an Integer or a Double alike here: Lua has one number.
local J, W = ...
local M = "ISWorldObjectContextMenu"

local call, getNew, addSubMenu, getJoypadState = W.call, W.getNew, W.addSubMenu, W.getJoypadState
local addOption, addGetUpOption, addDebugOption = W.addOption, W.addGetUpOption, W.addDebugOption
local containsValue, containsKey = W.tableContainsValue, W.tableContainsKey
local format = J.format
local function on(name) return W.fn(M .. "." .. name) end
local function starts(s, prefix) return string.sub(s, 1, #prefix) == prefix end
-- Texture.trygetTexture(name).splitIcon()
local function splitIcon(name) return getTexture(name):splitIcon() end
local function setTexture(option, name)
	local texture = name ~= nil and getTexture(name) or nil
	if texture ~= nil then option.iconTexture = texture:splitIcon() end
end
local function isEmpty(t) return table.isempty(t) end
local function interactKey() return getKeyName(getCore():getKey("Interact")) end

local function compareType2(type1, type2)
	if type1 ~= nil and string.find(type1, "/", 1, true) then
		local p = string.find(type1, type2, 1, true)
		if p == nil then return false end
		local before = p > 1 and string.sub(type1, p - 1, p - 1) or nil
		local after = p + #type2 <= #type1 and string.sub(type1, p + #type2, p + #type2) or nil
		return before == nil and after == "/" or before == "/" and after == nil or before == "/" and after == "/"
	end
	return type1 == type2
end

local function compareType(name, item)
	if name ~= nil and not string.find(name, ".", 1, true) then return compareType2(name, item:getType()) end
	return compareType2(name, item:getFullType()) or compareType2(name, item:getType())
end

-- a tag on an item that is not broken: most of the original's predicates
local function whole(tag) return function(item) return not item:isBroken() and item:hasTag(tag) end end

local function addToolTip()
	local menu = rawget(_G, M)
	local pool, used = menu.tooltipPool, menu.tooltipsUsed
	local tooltip
	if #pool > 0 then
		tooltip = pool[#pool]
		pool[#pool] = nil
	else
		tooltip = W.newToolTip()
	end
	used[#used + 1] = tooltip
	W.resetToolTip(tooltip)
	return tooltip
end

-- option.toolTip with this text, and the option greyed out
local function forbid(option, description)
	local tooltip = addToolTip()
	option.notAvailable = true
	tooltip.description = description
	option.toolTip = tooltip
end

-- the note on an option that a key does too, for a player without a joypad
local function keyToolTip(option, playerNum, text)
	if getJoypadState(playerNum) == nil then
		local tooltip = addToolTip()
		tooltip.name = getText("ContextMenu_Info")
		tooltip.description = getText(text, interactKey())
		option.toolTip = tooltip
	end
end

local function isGraveFilledIn(grave)
	if grave == nil or grave:getName() == nil or grave:getName() ~= "EmptyGraves" then return false end
	if grave:getModData().filled then return true end
	local sprite = grave:getSprite()
	if sprite == nil or sprite:getName() == nil then return false end
	local name = sprite:getName()
	return name == "location_community_cemetary_01_40" or name == "location_community_cemetary_01_41"
		or name == "location_community_cemetary_01_42" or name == "location_community_cemetary_01_43"
end

local function getFishingLure(player, rod)
	if rod == nil then return nil end
	if instanceof(rod, "HandWeapon") and WeaponType.getWeaponType(rod) == WeaponType.SPEAR then return true end
	local hand = player:getSecondaryHandItem()
	if hand ~= nil and hand:isFishingLure() then return hand end
	return player:getInventory():getFirstEvalRecurse(function(item) return item:isFishingLure() end)
end

local function getFishingRod(playerObj)
	local function rodOrSpear(item)
		if item:isBroken() then return false end
		if not item:hasTag(ItemTag.FISHING_ROD) and not item:hasTag(ItemTag.FISHING_SPEAR) then return false end
		return getFishingLure(playerObj, item) ~= nil
	end
	local hand = playerObj:getPrimaryHandItem()
	if hand ~= nil and rodOrSpear(hand) then return hand end
	return playerObj:getInventory():getFirstEvalRecurse(rodOrSpear)
end

-- getFarmingSystem: the client's farming system registers as "farming", so the original finds none and every furrow still
-- counts as ground
local function getFarmingSystem()
	for i = 0, CGlobalObjects.getSystemCount() - 1 do
		local system = CGlobalObjects.getSystemByIndex(i)
		if system:getName() == "CFarmingSystem" then return system end
	end
	return nil
end

-- farmingSystem_getLuaObjectOnSquare
local function getLuaObjectOnSquare(square)
	if square == nil then return nil end
	local system = getFarmingSystem()
	local object = system ~= nil and system:getObjectAt(square:getX(), square:getY(), square:getZ()) or nil
	return object ~= nil and object:getModData() or nil
end

local GROUND = {
	["floors_exterior_natural_01_13"] = "gravel", ["blends_street_01_55"] = "gravel", ["blends_street_01_54"] = "gravel",
	["blends_street_01_53"] = "gravel", ["blends_street_01_48"] = "gravel",
	["blends_natural_01_0"] = "sand", ["blends_natural_01_5"] = "sand", ["blends_natural_01_6"] = "sand",
	["blends_natural_01_7"] = "sand", ["floors_exterior_natural_01_24"] = "sand",
	["blends_natural_01_96"] = "clay", ["blends_natural_01_103"] = "clay", ["blends_natural_01_101"] = "clay",
	["blends_natural_01_102"] = "clay",
}

local function getDirtGravelSand(square)
	local index = square:getNextNonItemObjectIndex(0)
	while index >= 0 and index < square:getObjects():size() do
		local obj = square:getObjects():get(index)
		index = square:getNextNonItemObjectIndex(index + 1)
		if (not obj:hasModData() or not obj:getModData().shovelled)
			and (isServer() or getLuaObjectOnSquare(square) == nil)
			and obj:getSprite() ~= nil and obj:getSprite():getName() ~= nil then
			local name = obj:getSprite():getName()
			local kind = GROUND[name]
			if kind == nil and (starts(name, "blends_natural_01_") or starts(name, "floors_exterior_natural")) then
				kind = "dirt"
			end
			if kind ~= nil then return { [kind] = obj } end
		end
	end
	return nil
end

local function predicateCleaningLiquid(item)
	if item == nil or not item:hasComponent(ComponentType.FluidContainer) then return false end
	local fc = item:getFluidContainer()
	return (fc:contains(Fluid.Bleach) or fc:contains(Fluid.CleaningLiquid))
		and fc:getAmount() >= ZomboidGlobals.CleanBloodBleachAmount
end

local function canCleanBlood(playerObj, square)
	local playerInv = playerObj:getInventory()
	local bleach = playerInv:getFirstEvalRecurse(predicateCleaningLiquid)
	local mop = playerInv:getFirstEvalRecurse(whole(ItemTag.CLEAN_STAINS))
	return square ~= nil and square:haveStains() and bleach ~= nil and mop ~= nil
end

local function canCleanGraffiti(playerObj, square)
	local playerInv = playerObj:getInventory()
	local cleaner = playerInv:getFirstEvalRecurse(function(item)
		local fc = item:getFluidContainer()
		return fc ~= nil and fc:getAmount() >= 1.25 and fc:contains(Fluid.Petrol)
	end)
	local mop = playerInv:getFirstEvalRecurse(whole(ItemTag.CLEAN_STAINS))
	return square ~= nil and square:haveGraffiti() and cleaner ~= nil and mop ~= nil
end

local function predicateStoreFuel(item)
	local fc = item:getFluidContainer()
	if fc == nil then return false end
	if fc:isEmpty() then return true end
	return fc:contains(Fluid.Petrol) and fc:getAmount() < fc:getCapacity() and not item:isBroken()
end

local function fetchPickupItems(fetch, v, props, playerInv)
	if props == nil then return end
	if v:getContainer() ~= nil then fetch.container = v end
	local customName = props:get("CustomName")
	if customName == nil then return end
	if not props:has("IsMoveAble") and fetch.pickupItem == nil then
		if getScriptManager():getItem(customName) ~= nil then
			fetch.pickupItem = v
		else
			local itemName = rawget(GroundCoverItems, customName)
			if itemName ~= nil and getScriptManager():getItem(itemName) ~= nil then fetch.pickupItem = v end
		end
	end
	if playerInv:getFirstEvalRecurse(whole(ItemTag.REMOVE_STUMP)) ~= nil and v:isStump() then fetch.stump = v end
	if v:getSquare():getOre() ~= nil and playerInv:getFirstEvalRecurse(function(item)
		return not item:isBroken() and (item:hasTag(ItemTag.PICK_AXE) or item:hasTag(ItemTag.STONE_MAUL)
			or item:hasTag(ItemTag.SLEDGEHAMMER) or item:hasTag(ItemTag.CLUB_HAMMER))
	end) ~= nil then
		if string.find(customName, "ironOre", 1, true) then fetch.ore = v end
		if string.find(customName, "copperOre", 1, true) then fetch.ore = v end
		if customName == "FlintBoulder" then fetch.ore = v end
		if customName == "LimestoneBoulder" then fetch.ore = v end
	end
end

-- the side of a fence the character is on, and the way over it
local function hopFrom(object, playerObj)
	if object:hasProperty(IsoFlagType.HoppableN) then
		if object:getY() <= playerObj:getY() then return object:getSquare(), IsoDirections.N end
		return object:getSquare():getAdjacentSquare(IsoDirections.N), IsoDirections.S
	end
	if object:getX() <= playerObj:getX() then return object:getSquare(), IsoDirections.W end
	return object:getSquare():getAdjacentSquare(IsoDirections.W), IsoDirections.E
end

local function fetchThrowCorpseOver(playerObj, fetch, key)
	if fetch.throwCorpseOver ~= nil then return end
	local object = fetch[key]
	if object == nil then return end
	local fromSquare, dir = hopFrom(object, playerObj)
	if playerObj:canThrowCorpseOver(fromSquare, dir) then fetch.throwCorpseOver = object end
end

-- v instanceof IHasHealth
local function hasHealth(v)
	return instanceof(v, "IsoBarricade") or instanceof(v, "IsoCompost") or instanceof(v, "IsoDoor")
		or instanceof(v, "IsoThumpable") or instanceof(v, "IsoTree")
end

local L = {}

function L.fetch(fetch, v, player, doSquare)
	local fetchSquares = rawget(_G, M).fetchSquares
	local playerObj = getSpecificPlayer(player)
	local playerInv = playerObj:getInventory()
	local props = v:getProperties()
	local vSquare = v:getSquare()
	if doSquare and vSquare ~= nil then
		local worldItems = vSquare:getWorldObjects()
		if worldItems ~= nil and not worldItems:isEmpty() then fetch.worldItem = worldItems:get(0) end
		fetch.building = vSquare:getBuilding()
	end

	if v:hasFluid() then
		local storeWater = fetch.storeWater
		if instanceof(v, "IsoFeedingTrough") then
			local trough = v:getMasterTrough()
			if trough ~= nil and not containsValue(storeWater, trough) then storeWater[#storeWater + 1] = trough end
		elseif not containsValue(storeWater, v) then
			storeWater[#storeWater + 1] = v
		end
	end

	fetch.c = fetch.c + 1
	if instanceof(v, "IsoWindow") then
		fetch.window = v
	elseif instanceof(v, "IsoCurtain") then
		fetch.curtain = v
	end

	local thumpable = instanceof(v, "IsoThumpable")
	if instanceof(v, "IsoDoor") or thumpable and v:isDoor() then
		fetch.door = v
		if instanceof(v, "IsoDoor") then
			local keyId = v:checkKeyId()
			fetch.doorKeyId = keyId
			if keyId == -1 then fetch.doorKeyId = nil end
		end
		if thumpable and v:getKeyId() ~= -1 then fetch.doorKeyId = v:getKeyId() end
	end

	if instanceof(v, "IsoAnimalTrack") then fetch.animaltrack = v end
	if doSquare then
		local track = vSquare:getAnimalTrack()
		if track ~= nil then fetch.animaltrack = track end
	end

	fetch.item = v
	if instanceof(v, "IsoButcherHook") then fetch.butcherHook = v end
	if v:hasComponent(ComponentType.ContextMenuConfig) and not v:hasComponent(ComponentType.FluidContainer) then
		fetch.entityContext = v
	end

	local sprite = v:getSprite()
	local spriteProps = sprite ~= nil and sprite:getProperties() or nil
	if sprite ~= nil and sprite:getName() ~= nil then
		fetch.tilename = sprite:getName()
		if v:getContainer() ~= nil and v:getContainer():getType() ~= nil then
			fetch.tilename = fetch.tilename .. " / Container Report: " .. v:getContainer():getType()
		end
		fetch.tileObj = v
	end

	if instanceof(v, "IsoCompost") then fetch.compost = v end

	if sprite ~= nil and spriteProps:has(IsoFlagType.HoppableN) then
		if fetch.hoppableN == nil then
			fetch.hoppableN = v
		elseif fetch.hoppableN ~= v and fetch.hoppableN_2 ~= v then
			fetch.hoppableN_2 = v
		end
	end
	if sprite ~= nil and spriteProps:has(IsoFlagType.HoppableW) then
		if fetch.hoppableW == nil then
			fetch.hoppableW = v
		elseif fetch.hoppableW ~= v and fetch.hoppableW_2 ~= v then
			fetch.hoppableW_2 = v
		end
	end

	if playerObj:isDraggingCorpse() and playerObj:getJoypadBind() ~= -1 and playerObj:getCurrentSquare() ~= nil then
		local here = playerObj:getCurrentSquare()
		local opposite = here:getAdjacentSquare(playerObj:getCardinalDirection():Rot180())
		local window = here:getWindowTo(opposite)
		if window ~= nil then fetch.window = window end
		local windowFrame = here:getWindowFrameTo(opposite)
		if windowFrame ~= nil then fetch.windowFrame = windowFrame end
		local thumpableWindow = here:getWindowThumpableTo(opposite)
		if thumpableWindow ~= nil then fetch.thumpableWindow = thumpableWindow end
	end

	if playerObj:isDraggingCorpse() and fetch.throwCorpseOver == nil then
		fetchThrowCorpseOver(playerObj, fetch, "hoppableW")
		fetchThrowCorpseOver(playerObj, fetch, "hoppableN")
		if playerObj:getJoypadBind() ~= -1 then
			local dir = playerObj:getCardinalDirection():Rot180()
			if playerObj:canThrowCorpseOver(dir) then
				local here = playerObj:getCurrentSquare()
				fetch.throwCorpseOver = here:getHoppableTo(here:getAdjacentSquare(dir))
			end
		end
	end

	if thumpable and not v:isDoor() then
		fetch.thump = v
		if v:canBeLockByPadlock() and not v:isLockedByPadlock() and v:getLockedByCode() == 0 then fetch.padlockThump = v end
		if v:isLockedByPadlock() then fetch.padlockedThump = v end
		if v:getLockedByCode() > 0 then fetch.digitalPadlockedThump = v end
		if v:isWindow() then fetch.thumpableWindow = v end
		if v:isWindowN() then
			if fetch.thumpableWindowN == nil then
				fetch.thumpableWindowN = v
			elseif fetch.thumpableWindowN ~= v and fetch.thumpableWindowN_2 ~= v then
				fetch.thumpableWindowN_2 = v
			end
		end
		if v:isWindowW() then
			if fetch.thumpableWindowW == nil then
				fetch.thumpableWindowW = v
			elseif fetch.thumpableWindowW ~= v and fetch.thumpableWindowW_2 ~= v then
				fetch.thumpableWindowW_2 = v
			end
		end
		if v:propertyEquals("CustomName", "Rain Collector Barrel") then fetch.rainCollectorBarrel = v end
	end

	if instanceof(v, "IsoTree") then fetch.tree = v end
	if instanceof(v, "IsoTree") or props ~= nil and props:has("CanAttachAnimal") then fetch.attachAnimalTo = v end
	if instanceof(v, "IsoClothingDryer") then fetch.clothingDryer = v end
	if instanceof(v, "IsoClothingWasher") then fetch.clothingWasher = v end
	if instanceof(v, "IsoCombinationWasherDryer") then fetch.comboWasherDryer = v end
	if instanceof(v, "IsoStove") and v:getContainer() ~= nil then fetch.stove = v end

	if instanceof(v, "IsoDeadBody") then
		if v:isAnimal() then
			fetch.animalbody = v
		else
			local body = fetch.body
			if body == nil or body:DistToSquared(playerObj) > v:DistToSquared(playerObj) then fetch.body = v end
		end
	end

	if instanceof(v, "IsoCarBatteryCharger") then fetch.carBatteryCharger = v end
	if instanceof(v, "IsoGenerator") then fetch.generator = v end

	if doSquare then
		local deadBody = vSquare ~= nil and vSquare:getDeadBody() or nil
		if deadBody ~= nil and fetch.body == nil and deadBody:isAnimal() then fetch.body = deadBody end
		if deadBody ~= nil and fetch.animalbody == nil and deadBody:isAnimal() then fetch.animalbody = deadBody end
	end

	if sprite ~= nil then
		if spriteProps:has(IsoFlagType.bed) then fetch.bed = v end
		if spriteProps:has(IsoFlagType.makeWindowInvincible) then fetch.invincibleWindow = true end
	end

	if instanceof(v, "IsoWindowFrame") then fetch.windowFrame = v end
	if instanceof(v, "IsoBrokenGlass") then fetch.brokenGlass = v end
	if instanceof(v, "IsoTrap") then fetch.trap = v end
	if v:getName() ~= nil and v:getName() == "EmptyGraves" and not isGraveFilledIn(v) then fetch.graves = v end
	if instanceof(v, "IsoLightSwitch") and vSquare ~= nil and (vSquare:getRoom() ~= nil or v:getCanBeModified()) then
		fetch.lightSwitch = v
	end

	if doSquare and vSquare ~= nil and (vSquare:getProperties():has(IsoFlagType.HoppableW)
		or vSquare:getProperties():has(IsoFlagType.HoppableN)) then
		fetch.canClimbThrough = true
	end

	if sprite ~= nil and spriteProps:has(IsoFlagType.water) and vSquare:DistToProper(playerObj:getSquare()) < 20
		and not playerObj:isSitOnGround() then
		fetch.canFish = true
		if vSquare:getWater() ~= nil and vSquare:getWater():isShore() then fetch.canFish = false end
		if vSquare:DistToProper(playerObj:getSquare()) < 8 and not playerInv:getAllTypeRecurse("Base.Chum"):isEmpty() then
			fetch.canAddChum = true
		end
	end

	if doSquare then
		local groundType = getDirtGravelSand(vSquare)
		fetch.groundType = groundType
		if groundType ~= nil then fetch.groundSquare = vSquare end
	end

	local hasCuttingTool = playerInv:getFirstEvalRecurse(whole(ItemTag.CUT_PLANT))
	if sprite ~= nil then
		if spriteProps:has(IsoFlagType.canBeCut) and hasCuttingTool ~= nil then fetch.canBeCut = vSquare end
		if spriteProps:has(IsoFlagType.canBeRemoved) then fetch.canBeRemoved = vSquare end
	end

	if hasCuttingTool ~= nil then
		local attached = v:getAttachedAnimSprite()
		if attached ~= nil then
			for n = 0, attached:size() - 1 do
				local s = attached:get(n)
				if s ~= nil and s:getParentSprite() ~= nil and s:getParentSprite():getName() ~= nil
					and starts(s:getParentSprite():getName(), "f_wallvines_") then
					fetch.wallVine = vSquare
					break
				end
			end
		end
	end

	if sprite ~= nil and spriteProps:has(IsoFlagType.water) and playerInv:containsTypeRecurse("FishingNet") then
		fetch.canTrapFish = true
	end
	if v:getName() ~= nil and v:getName() == "FishingNet" and vSquare ~= nil then fetch.trapFish = v end

	if doSquare then
		local properties = vSquare:getProperties()
		if properties:has(IsoFlagType.climbSheetN) or properties:has(IsoFlagType.climbSheetW)
			or properties:has(IsoFlagType.climbSheetS) or properties:has(IsoFlagType.climbSheetE) then
			fetch.sheetRopeSquare = vSquare
		end
		if properties:has(IsoPropertyType.LADDER_N) or properties:has(IsoPropertyType.LADDER_W)
			or properties:has(IsoPropertyType.LADDER_S) or properties:has(IsoPropertyType.LADDER_E) then
			fetch.ladder_square = vSquare
		end
		if vSquare:getLadderUnder() ~= nil then fetch.ladder_square = vSquare end
		if FireFighting.getSquareToExtinguish(vSquare) ~= nil then
			fetch.extinguisher = FireFighting.getExtinguisher(playerObj)
			fetch.firetile = vSquare
		end
		fetch.clickedSquare = vSquare
	end

	if doSquare and playerInv:getFirstEvalRecurse(whole(ItemTag.CLEAR_ASHES)) ~= nil and sprite ~= nil then
		local spriteName = sprite:getName()
		if spriteName == nil then spriteName = v:getSpriteName() end
		if spriteName == "floors_burnt_01_1" or spriteName == "floors_burnt_01_2" then
			local ashes = fetch.ashes
			if ashes == nil or ashes:getTargetAlpha() <= v:getTargetAlpha() then fetch.ashes = v end
		end
	end

	if doSquare then
		local function sledge(name) return function(item) return not item:isBroken() and compareType(name, item) end end
		local sledgehammer = playerInv:getFirstEvalRecurse(sledge("Sledgehammer"))
		if sledgehammer == nil then sledgehammer = playerInv:getFirstEvalRecurse(sledge("Sledgehammer2")) end
		if sledgehammer ~= nil and sledgehammer:getCondition() > 0 and sprite ~= nil
			and (spriteProps:has(IsoFlagType.solidtrans) or spriteProps:has(IsoFlagType.collideW)
				or spriteProps:has(IsoFlagType.collideN) or spriteProps:has(IsoFlagType.bed) or thumpable
				or spriteProps:has(IsoFlagType.windowN) or spriteProps:has(IsoFlagType.windowW)
				or v:getType() == IsoObjectType.stairsBN or v:getType() == IsoObjectType.stairsMN
				or v:getType() == IsoObjectType.stairsTN or v:getType() == IsoObjectType.stairsBW
				or v:getType() == IsoObjectType.stairsMW or v:getType() == IsoObjectType.stairsTW
				or (props:has("DoorWallN") or props:has("DoorWallW")) and not vSquare:haveDoor()
				or spriteProps:has(IsoFlagType.waterPiped))
			and (sprite:getName() == nil or not starts(sprite:getName(), "blends_natural_02")
				or not starts(sprite:getName(), "floors_burnt_01_")) then
			local destroy = fetch.destroy
			if destroy == nil or destroy:getTargetAlpha() <= v:getTargetAlpha() then fetch.destroy = v end
		end
		if canCleanBlood(playerObj, vSquare) then fetch.haveBlood = vSquare end
		if canCleanGraffiti(playerObj, vSquare) then fetch.haveGraffiti = vSquare end
	end

	if instanceof(v, "IsoPlayer") and v ~= playerObj then fetch.clickedPlayer = v end
	if instanceof(v, "IsoAnimal") then
		local animals = fetch.clickedAnimals
		if not containsValue(animals, v) then animals[#animals + 1] = v end
	end

	if v:getPipedFuelAmount() > 0 then
		if playerInv:getFirstEvalRecurse(predicateStoreFuel) ~= nil then fetch.haveFuel = v end
		fetch.haveFuelDebug = v
	end
	if sprite ~= nil and spriteProps:has("fuelAmount") then fetch.fuelPump = v end

	if instanceof(v, "IsoFeedingTrough") then
		local trough = v:getMasterTrough()
		if trough ~= nil and trough:hasComponent(ComponentType.FluidContainer) then
			local t = fetch.fluidcontainer
			if not containsValue(t, trough) then t[#t + 1] = trough end
		end
	elseif v:hasComponent(ComponentType.FluidContainer) then
		local t = fetch.fluidcontainer
		if not containsValue(t, v) then t[#t + 1] = v end
	end

	if doSquare then
		fetch.safehouse = SafeHouse.getSafeHouse(vSquare)
		fetch.safehouseAllowInteract = SafeHouse.isSafehouseAllowInteract(vSquare, playerObj)
		fetch.safehouseAllowLoot = SafeHouse.isSafehouseAllowLoot(vSquare, playerObj)
	end

	local preWaterShutoff = getGameTime():getWorldAgeHours() / 24 + (getSandboxOptions():getTimeSinceApo() - 1) * 30
		< getSandboxOptions():getOptionByName("WaterShutModifier"):getValue()
	local vCanBeWaterPiped = v:getModData().canBeWaterPiped or false
	if v:hasModData() and vSquare ~= nil and vCanBeWaterPiped and vSquare:isInARoom() and v:FindExternalWaterSource() ~= nil then
		fetch.canBeWaterPiped = v
	end
	if props ~= nil and vSquare ~= nil and props:has(IsoFlagType.waterPiped) and not v:getUsesExternalWaterSource()
		and (vSquare:isInARoom() and v:FindExternalWaterSource() ~= nil
			or vSquare:getRoom() ~= nil and preWaterShutoff and vCanBeWaterPiped) then
		fetch.canBeWaterPiped = v
	end

	if props ~= nil then fetchPickupItems(fetch, v, props, playerInv) end
	if hasHealth(v) then fetch.health = v end
	fetch.item = v
	if v:canUnplug() then fetch.canUnplug = v end

	if doSquare and vSquare ~= nil and fetchSquares[vSquare] == nil then
		-- the lists are asked for again each time, as the original does
		local i = 0
		while i < vSquare:getObjects():size() do
			L.fetch(fetch, vSquare:getObjects():get(i), player, false)
			i = i + 1
		end
		i = 0
		while i < vSquare:getStaticMovingObjects():size() do
			L.fetch(fetch, vSquare:getStaticMovingObjects():get(i), player, false)
			i = i + 1
		end
		local animals = fetch.clickedAnimals
		for x = vSquare:getX() - 1, vSquare:getX() + 1 do
			for y = vSquare:getY() - 1, vSquare:getY() + 1 do
				local sq = getCell():getGridSquare(x, y, vSquare:getZ())
				if sq ~= nil then
					for n = 0, sq:getMovingObjects():size() - 1 do
						local o = sq:getMovingObjects():get(n)
						if instanceof(o, "IsoPlayer") and o ~= playerObj then fetch.clickedPlayer = o end
						if instanceof(o, "IsoAnimal") and not containsValue(animals, o) then animals[#animals + 1] = o end
					end
				end
			end
		end
	end

	if doSquare then
		fetch.animalZone = DesignationZoneAnimal.getZone(vSquare:getX(), vSquare:getY(), vSquare:getZ())
		fetchSquares[vSquare] = true
	end
end

-- getAllObjects, getAllObjectOnSquare
local function getAllObjects(worldobjects)
	local copy, doneSquares, doneObjects = {}, {}, {}
	local function add(object)
		if not doneObjects[object] then
			doneObjects[object] = true
			copy[#copy + 1] = object
		end
	end
	for _, object in pairs(worldobjects) do
		if not doneObjects[object] then
			local square = object:getSquare()
			if square ~= nil and not doneSquares[square] then
				doneSquares[square] = true
				for i = 0, square:getObjects():size() - 1 do add(square:getObjects():get(i)) end
			end
			add(object)
		end
	end
	return copy
end

local function checkBlowTorchForBarricade(chr)
	return chr:getInventory():getFirstEvalRecurse(function(item)
		return item:getType() == "BlowTorch" and item:getCurrentUses() >= 1
	end) ~= nil
end
L.checkBlowTorchForBarricade = checkBlowTorchForBarricade

local function isSomethingTo(item, playerObj)
	if item == nil or item:getSquare() == nil then return false end
	local playerSq = playerObj:getCurrentSquare()
	if not AdjacentFreeTileFinder.isTileOrAdjacent(playerSq, item:getSquare()) then
		playerSq = AdjacentFreeTileFinder.Find(item:getSquare(), playerObj, nil)
	end
	return playerSq ~= nil and item:getSquare():isSomethingTo(playerSq)
end

local function getMoveableDisplayName(obj)
	if obj == nil or obj:getSprite() == nil then return nil end
	local props = obj:getSprite():getProperties()
	if not props:has("CustomName") then return nil end
	local name = props:get("CustomName")
	if props:has("GroupName") then name = props:get("GroupName") .. " " .. name end
	return Translator.getMoveableDisplayName(name)
end

local function doDestroyMenu(worldobjects, playerInv, context, playerObj)
	local sledgehammer = playerInv:getFirstTagRecurse(ItemTag.SLEDGEHAMMER)
	if sledgehammer == nil and playerObj:isBuildCheat() then sledgehammer = instanceItem("Base.Sledgehammer") end
	if sledgehammer ~= nil and not sledgehammer:isBroken()
		and (not isClient() or getServerOptions():getBoolean("AllowDestructionBySledgehammer")) then
		local option = addOption(context, getText("ContextMenu_Destroy"), worldobjects, on("onDestroy"), playerObj, sledgehammer)
		option.iconTexture = sledgehammer:getIcon():splitIcon()
	end
end

-- zombie.characters.MedicalRequests.isCheckForbidden
local function isCheckForbidden(sender, destination)
	return math.abs(destination:getX() - sender:getX()) > 2 or math.abs(destination:getY() - sender:getY()) > 2
		or math.abs(destination:getZ() - sender:getZ()) >= 1
end

local function doClickedPlayerMenu(worldobjects, test, playerObj, clicked, context)
	local check = not clicked:isAnimal() and (not clicked:isInvisible()
		or playerObj:getRole() ~= nil and playerObj:getRole():hasCapability(Capability.SeesInvisiblePlayers))
	if not playerObj:hasTrait(CharacterTrait.HEMOPHOBIC) and check then
		if test then return true end
		local option = addGetUpOption(context, getText("ContextMenu_Medical_Check"), worldobjects, on("onMedicalCheck"), playerObj, clicked)
		if isCheckForbidden(playerObj, clicked) then
			forbid(option, getText("ContextMenu_GetCloser", clicked:getDisplayName()))
		end
	end
	if clicked:isAsleep() and getDebug() then
		if test then return true end
		addGetUpOption(context, getText("ContextMenu_Wake_Other", clicked:getDisplayName()), worldobjects, on("onWakeOther"), playerObj, clicked)
	end
	if isClient() and check and canSeePlayerStats() then
		if test then return true end
		addGetUpOption(context, "Check Stats", worldobjects, on("onCheckStats"), playerObj, clicked)
	end
	if not clicked:isAsleep() and check and isClient() then
		local ui = rawget(_G, "ISTradingUI") ~= nil and call("ISTradingUI", "GetUIForPlayer", playerObj) or nil
		if ui == nil or not call("ISTradingUI", "isVisible", ui) then
			local name = clicked:getDisguisedDisplayName()
			local option = addGetUpOption(context, getText("ContextMenu_Trade", name), worldobjects, on("onTrade"), playerObj, clicked)
			if math.abs(playerObj:getX() - clicked:getX()) > 2 or math.abs(playerObj:getY() - clicked:getY()) > 2 then
				forbid(option, getText("ContextMenu_GetCloserToTrade", name))
			end
		end
	end
	return false
end

local function doBurnBodyMenu(player, worldobjects, test, playerInv, context, body)
	local petrol = playerInv:getFirstEvalRecurse(function(item)
		local fc = item:getFluidContainer()
		return fc ~= nil and fc:contains(Fluid.Petrol) and fc:getAmount() > 0.5
	end) ~= nil
	if petrol and (playerInv:containsTagRecurse(ItemTag.START_FIRE) or playerInv:containsTypeRecurse("Lighter")
		or playerInv:containsTypeRecurse("Matches")) then
		if test then return true end
		addGetUpOption(context, getText("ContextMenu_Burn_Corpse"), worldobjects, on("onBurnCorpse"), player, body)
	end
	return false
end

local function doExtinguishFireMenu(worldobjects, test, context, firetile, extinguisher, playerObj)
	if test then return true end
	addGetUpOption(context, getText("ContextMenu_ExtinguishFire"), worldobjects, on("onRemoveFire"), firetile, extinguisher, playerObj)
	return false
end

local function doBuryCorpseMenu(player, test, graves, context, playerObj)
	if test then return true end
	local count = graves:getModData().corpses or 0
	local option = addGetUpOption(context, getText("ContextMenu_BuryCorpse", format("%d", count)), graves, on("onBuryCorpse"),
		player, playerObj:getPrimaryHandItem())
	if playerObj:DistToSquared(graves:getX() + 0.5, graves:getY() + 0.5) > 1.5 then
		option.notAvailable = true
		-- made and never put on the option: the original's own oversight
		local tooltip = W.newToolTip()
		W.initialise(tooltip)
		W.setVisible(tooltip, false)
		tooltip.name = getText("ContextMenu_BuryCorpse", count)
		tooltip.description = getText("Tooltip_grave_addcorpse_far")
	end
	return false
end

local function formatWaterAmount(object, amount, max)
	if max >= 9999 then return format("%s: %s", object:getFluidUiName(), getText("Tooltip_WaterUnlimited")) end
	return format("%s: %.2fL / %.2fL", object:getFluidUiName(), amount, max)
end

local function doDrinkWaterMenu(object, player, playerObj, worldobjects, context)
	if object:getSquare():getBuilding() ~= playerObj:getBuilding() then return end
	if instanceof(object, "IsoClothingDryer") or instanceof(object, "IsoClothingWasher") then return end
	local fluid = object:getPrimaryFluid()
	if fluid == nil or not fluid:isCategory(FluidCategory.Beverage) then return end
	local option = addGetUpOption(context, getText("ContextMenu_Drink"), worldobjects, on("onDrink"), object, player)
	object:getFluidAmount()
	local tooltip = addToolTip()
	local text = tooltip.description .. formatWaterAmount(object, object:getFluidAmount(), object:getFluidCapacity())
	tooltip.description = text
	if object:isTaintedWater() and getSandboxOptions():getOptionByName("EnableTaintedWaterText"):getValue() then
		tooltip.description = text .. " <BR> <RGB.1,0.5,0.5> " .. getText("Tooltip_item_TaintedWater")
	end
	option.toolTip = tooltip
end

local function createWaterSourceTooltip(sink)
	local tooltip = addToolTip()
	local description = tooltip.description or ""
	if sink:isTaintedWater() and getSandboxOptions():getOptionByName("EnableTaintedWaterText"):getValue() then
		local tainted = "<RGB:1,0.5,0.5> " .. getText("Tooltip_item_TaintedWater")
		description = description ~= "" and description .. "\n" .. tainted or tainted
		tooltip.description = description
	end
	tooltip.maxLineWidth = 512
	if description == "" then return nil end
	return tooltip
end

-- String.compareTo as a comparator of names
local function compareStrings(a, b) return a < b and -1 or a > b and 1 or 0 end

local function doFillFluidMenu(sink, playerNum, playerObj, worldobjects, context)
	if sink:getSquare():getBuilding() ~= playerObj:getBuilding() then return end
	local pourInto = playerObj:getInventory():getAllEvalRecurse(function(item)
		local fc = item:getFluidContainer()
		return fc ~= nil and not fc:isFull() and fc:canAddFluid(Fluid.Water)
	end)
	if pourInto:isEmpty() then return end
	local fillOption = addOption(context, getText("ContextMenu_Fill"), worldobjects, nil)
	if sink:getSquare() == nil then
		fillOption.notAvailable = true
		return
	end
	if playerObj:hasFullInventory() then
		forbid(fillOption, getText("ContextMenu_FullInventory"))
		return
	end
	local allContainers, allContainerTypes, ofType = {}, {}, {}
	for i = 0, pourInto:size() - 1 do
		local container = pourInto:get(i)
		if sink:canTransferFluidTo(container:getFluidContainer()) then allContainers[#allContainers + 1] = container end
	end
	W.tableSort(allContainers, function(a, b) return compareStrings(a:getName(), b:getName()) end)
	local previous
	for _, container in pairs(allContainers) do
		if previous ~= nil and container:getName() ~= nil and container:getName() ~= previous:getName() then
			allContainerTypes[#allContainerTypes + 1] = ofType
			ofType = {}
		end
		ofType[#ofType + 1] = container
		previous = container
	end
	allContainerTypes[#allContainerTypes + 1] = ofType
	local containerMenu = getNew(context)
	addSubMenu(fillOption, containerMenu)
	local tooltip = createWaterSourceTooltip(sink)
	if #allContainers > 1 then
		local option = addGetUpOption(containerMenu, getText("ContextMenu_FillAll"), worldobjects, on("onTakeWater"), sink,
			allContainers, nil, playerNum)
		option.toolTip = tooltip
	end
	for _, containerType in pairs(allContainerTypes) do
		if not isEmpty(containerType) then
			local destItem = containerType[1]
			if #containerType > 1 then
				local option = addOption(containerMenu, format("%s (%d)", destItem:getName(), #containerType), worldobjects, nil)
				option.itemForTexture = destItem
				local typeMenu = getNew(containerMenu)
				addSubMenu(option, typeMenu)
				local typeOption = addGetUpOption(typeMenu, getText("ContextMenu_FillOne"), worldobjects, on("onTakeWater"), sink,
					{}, destItem, playerNum)
				typeOption.toolTip = tooltip
				if containerType[2] ~= nil then
					typeOption = addGetUpOption(typeMenu, getText("ContextMenu_FillAll"), worldobjects, on("onTakeWater"), sink,
						containerType, nil, playerNum)
					typeOption.toolTip = tooltip
				end
			else
				local option = addOption(containerMenu, destItem:getName(), worldobjects, on("onTakeWater"), sink, nil, destItem, playerNum)
				option.itemForTexture = destItem
				local t = createWaterSourceTooltip(sink)
				if t ~= nil then
					if instanceof(destItem, "DrainableComboItem") then
						t.description = format("%s <LINE> %s: %d/10", t.description, getText("ContextMenu_ItemWaterCapacity"),
							math.floor(destItem:getCurrentUsesFloat() * 10))
					end
					option.toolTip = t
				else
					local tooltipInv = J.pcall(on("addToolTipInv"), destItem)
					if type(tooltipInv) == "table" then option.toolTip = tooltipInv end
				end
			end
		end
	end
end

local function setWashClothingTooltip(soapRemaining, waterRemaining, soapRequired, waterRequired, washList, option)
	local tooltip = addToolTip()
	local description = tooltip.description or ""
	if soapRemaining < soapRequired then
		description = description .. getText("IGUI_Washing_WithoutSoap") .. " <LINE> "
	else
		description = format("%s%s: %.2f / %.0f <LINE> ", description, getText("IGUI_Washing_Soap"),
			math.min(soapRemaining, soapRequired), soapRequired)
	end
	tooltip.description = format("%s%s: %.2f / %.0f", description, getText("ContextMenu_WaterName"),
		math.min(waterRemaining, waterRequired), waterRequired)
	option.toolTip = tooltip
	if waterRemaining < waterRequired then option.notAvailable = true end
end

-- Math.ceil(sum / parts * 100.0F)
local function percent(sum, parts) return math.ceil(J.float(J.float(sum / parts) * 100)) end

local function doWashClothingMenu(sink, player, playerObj, context)
	if sink:getSquare():getBuilding() ~= playerObj:getBuilding() then return end
	local playerInv = playerObj:getInventory()
	local washEquipment, washList = false, {}
	local soapList = playerInv:getSoapList(nil, true)
	local washYourself = (call("ISWashYourself", "GetRequiredWater", playerObj) or 0) > 0
	local function collect(items, wanted)
		local list = {}
		for i = 0, items:size() - 1 do
			local item = items:get(i)
			if wanted(item) then
				washEquipment = true
				washList[#washList + 1] = item
				list[#list + 1] = item
			end
		end
		return list
	end
	local washClothing = collect(playerInv:getItemsFromCategory("Clothing"), function(item)
		return not item:isHidden() and (item:hasBlood() or item:hasDirt()) and not item:hasTag(ItemTag.BREAK_WHEN_WET)
	end)
	local washOther = collect(playerInv:getAllTag(ItemTag.CAN_BE_WASHED, ArrayList.new()), function(item)
		return item:getJobDelta() == 0
	end)
	local washWeapon = collect(playerInv:getItemsFromCategory("Weapon"), function(item) return item:hasBlood() end)
	local washContainer = collect(playerInv:getItemsFromCategory("Container"), function(item)
		return not item:isHidden() and (item:hasBlood() or item:hasDirt())
	end)
	local function compareClothingBlood(a, b)
		local soapA = call("ISWashClothing", "GetRequiredSoap", a) or 0
		local soapB = call("ISWashClothing", "GetRequiredSoap", b) or 0
		return soapA < soapB and -1 or soapA > soapB and 1 or 0
	end
	W.tableSort(washList, compareClothingBlood)
	W.tableSort(washClothing, compareClothingBlood)
	W.tableSort(washOther, compareClothingBlood)
	W.tableSort(washWeapon, compareClothingBlood)
	W.tableSort(washContainer, compareClothingBlood)
	if not washYourself and not washEquipment then return end

	local mainOption = addOption(context, getText("ContextMenu_Wash"), nil, nil)
	local menu = getNew(context)
	addSubMenu(mainOption, menu)
	if soapList ~= nil and not soapList:isEmpty() then call("ISWashClothing", "GetSoapRemaining", soapList) end
	local waterRemaining = sink:getFluidAmount()
	if washYourself then
		local soapRemaining = call("ISWashYourself", "GetSoapRemaining", soapList) or 0
		local soapRequired = call("ISWashYourself", "GetRequiredSoap", playerObj) or 0
		local waterRequired = call("ISWashYourself", "GetRequiredWater", playerObj) or 0
		local barSoaps = playerInv:getSoapList(nil, false)
		local option = addGetUpOption(menu, getText("ContextMenu_Yourself"), playerObj, on("onWashYourself"), sink, barSoaps)
		local tooltip = addToolTip()
		local description = tooltip.description or ""
		if soapRemaining < soapRequired then
			description = description .. getText("IGUI_Washing_WithoutSoap") .. " <LINE> "
		else
			description = format("%s%s: %.2f / %.2f <LINE> ", description, getText("IGUI_Washing_Soap"),
				math.min(soapRemaining, soapRequired), soapRequired)
		end
		description = format("%s%s: %.2f / %.2f", description, getText("ContextMenu_WaterName"),
			math.min(waterRemaining, waterRequired), waterRequired)
		local visual, bodyBlood, bodyDirt = playerObj:getHumanVisual(), 0, 0
		local parts = BloodBodyPartType.MAX:index()
		for i = 0, parts - 1 do
			local part = BloodBodyPartType.FromIndex(i)
			bodyBlood = J.float(bodyBlood + visual:getBlood(part))
			bodyDirt = J.float(bodyDirt + visual:getDirt(part))
		end
		if bodyBlood > 0 then
			description = format("%s <LINE> %s: %.0f / 100", description, getText("Tooltip_clothing_bloody"), percent(bodyBlood, parts))
		end
		if bodyDirt > 0 then
			description = format("%s <LINE> %s: %.0f / 100", description, getText("Tooltip_clothing_dirty"), percent(bodyDirt, parts))
		end
		tooltip.description = description
		option.toolTip = tooltip
		if waterRemaining < 1 then option.notAvailable = true end
	end

	if not washEquipment then return end
	local soapRemaining = call("ISWashClothing", "GetSoapRemaining", soapList) or 0
	local function all(list, text)
		if isEmpty(list) then return end
		local soapRequired, waterRequired = call(M, "calculateSoapAndWaterRequired", list)
		local option = addGetUpOption(menu, getText(text), playerObj, on("onWashClothing"), sink, soapList, list, nil)
		setWashClothingTooltip(soapRemaining, waterRemaining, soapRequired or 0, waterRequired or 0, list, option)
	end
	all(washClothing, "ContextMenu_WashAllClothing")
	all(washContainer, "ContextMenu_WashAllContainer")
	all(washWeapon, "ContextMenu_WashAllWeapon")
	all(washOther, "ContextMenu_WashAllBandage")
	for _, item in pairs(washList) do
		local soapRequired = call("ISWashClothing", "GetRequiredSoap", item) or 0
		local waterRequired = call("ISWashClothing", "GetRequiredWater", item) or 0
		local tooltip = addToolTip()
		local description = tooltip.description or ""
		if soapRemaining < soapRequired then
			description = description .. getText("IGUI_Washing_WithoutSoap") .. " <LINE> "
		else
			description = format("%s%s: %.0f / %.0f <LINE> ", description, getText("IGUI_Washing_Soap"),
				math.min(soapRemaining, soapRequired), soapRequired)
		end
		description = format("%s%s: %.2f / %.0f", description, getText("ContextMenu_WaterName"),
			math.min(waterRemaining, waterRequired), waterRequired)
		if (item:IsClothing() or item:IsInventoryContainer() or item:IsWeapon()) and item:getBloodLevel() > 0 then
			description = format("%s <LINE> %s: %.0f / 100", description, getText("Tooltip_clothing_bloody"),
				math.ceil(item:getBloodLevelAdjustedHigh()))
		end
		if item:IsClothing() and item:getDirtiness() > 0 then
			description = format("%s <LINE> %s: %.0f / 100", description, getText("Tooltip_clothing_dirty"),
				math.ceil(item:getDirtiness()))
		end
		tooltip.description = description
		local option = addGetUpOption(menu, getText("ContextMenu_WashClothing", item:getDisplayName()), playerObj,
			on("onWashClothing"), sink, soapList, nil, item)
		option.toolTip = tooltip
		option.itemForTexture = item
		if waterRemaining < waterRequired then option.notAvailable = true end
	end
end

-- the note of a machine that cannot run
local function machineToolTip(option, object, description)
	option.notAvailable = true
	local tooltip = addToolTip()
	option.toolTip = tooltip
	W.setVisible(tooltip, false)
	tooltip.name = getMoveableDisplayName(object)
	tooltip.description = description
end

local function needsText(object, water)
	local description = ""
	if not object:getContainer():isPowered() then description = getText("IGUI_RadioRequiresPowerNearby") end
	if water and object:getFluidAmount() <= 0 then
		if description ~= "" then description = description .. "\n" end
		description = description .. getText("IGUI_RequiresWaterSupply")
	end
	return description
end

local function turnText(object) return getText(object:isActivated() and "ContextMenu_Turn_Off" or "ContextMenu_Turn_On") end

local function toggleClothingWasher(context, worldobjects, playerId, playerObj, object)
	if object == nil or object:getContainer() == nil or isSomethingTo(object, playerObj) then return false end
	local option = addGetUpOption(context, turnText(object), worldobjects, on("onToggleClothingWasher"), object, playerId)
	if not object:getContainer():isPowered() or object:getFluidAmount() <= 0 then
		machineToolTip(option, object, needsText(object, true))
	end
	return false
end

local function toggleComboWasherDryer(context, playerObj, object, addObjectSubmenu)
	if object:getContainer() == nil or isSomethingTo(object, playerObj) then return false end
	local objectName = object:getName()
	if objectName == nil then objectName = "Combo Washer/Dryer" end
	local props = object:getProperties()
	if props ~= nil then
		local groupName, customName = props:get("GroupName"), props:get("CustomName")
		if groupName ~= nil and customName ~= nil then
			objectName = Translator.getMoveableDisplayName(groupName .. " " .. customName)
		elseif customName ~= nil then
			objectName = Translator.getMoveableDisplayName(customName)
		end
	end
	local subMenu = context
	if addObjectSubmenu then
		local subOption = addOption(context, objectName, nil, nil)
		subMenu = getNew(context)
		addSubMenu(subOption, subMenu)
	end
	local option = addGetUpOption(subMenu, turnText(object), playerObj, on("onToggleComboWasherDryer"), object)
	local label = getText(object:isModeWasher() and "ContextMenu_ComboWasherDryer_SetModeDryer"
		or "ContextMenu_ComboWasherDryer_SetModeWasher")
	if not object:getContainer():isPowered() or object:isModeWasher() and object:getFluidAmount() <= 0 then
		machineToolTip(option, object, needsText(object, object:isModeWasher()))
	end
	addGetUpOption(subMenu, label, playerObj, on("onSetComboWasherDryerMode"), object, object:isModeWasher() and "dryer" or "washer")
	return false
end

local function toggleClothingDryer(context, playerId, playerObj, worldobjects, object)
	if object == nil or object:getContainer() == nil or isSomethingTo(object, playerObj) then return false end
	local option = addGetUpOption(context, turnText(object), worldobjects, on("onToggleClothingDryer"), object, playerId)
	if not object:getContainer():isPowered() then machineToolTip(option, object, getText("IGUI_RadioRequiresPowerNearby")) end
	return false
end

local function onWashingDryer(source, context, object, player, worldobjects)
	local mainOption = addOption(context, source, nil, nil)
	local menu = getNew(context)
	addSubMenu(mainOption, menu)
	return toggleClothingDryer(menu, player:getPlayerNum(), player, worldobjects, object)
end

local function doWashClothingOrYourselfMenu(fetch, player, worldobjects, storeWaters, fluidcontainer, context, clothingWasher,
	comboWasherDryer, playerObj)
	for _, storeWater in pairs(storeWaters) do
		if not containsValue(fluidcontainer, storeWater) then
			local source = getMoveableDisplayName(storeWater)
			if source == nil and instanceof(storeWater, "IsoWorldInventoryObject") and storeWater:getItem() ~= nil then
				source = storeWater:getFluidUiName()
			end
			if source == nil then source = getText("ContextMenu_NaturalWaterSource") end
			local mainOption = addOption(context, source, nil, nil)
			setTexture(mainOption, storeWater:getSpriteName())
			local menu = getNew(context)
			addSubMenu(mainOption, menu)
			if storeWater:hasWater() and fetch.clothingDryer == nil and storeWater ~= clothingWasher and storeWater ~= comboWasherDryer then
				doWashClothingMenu(storeWater, player, playerObj, menu)
			end
			doDrinkWaterMenu(storeWater, player, playerObj, worldobjects, menu)
			doFillFluidMenu(storeWater, player, playerObj, worldobjects, menu)
			if storeWater == clothingWasher and toggleClothingWasher(menu, worldobjects, player, playerObj, clothingWasher) then
				return true
			end
			if storeWater == comboWasherDryer and toggleComboWasherDryer(menu, playerObj, comboWasherDryer, false) then return true end
		end
	end
	return false
end

local function canDigHere(worldObjects)
	local squares, did = {}, {}
	for _, object in pairs(worldObjects) do
		local square = object:getSquare()
		if square ~= nil and not did[square] then
			squares[#squares + 1] = square
			did[square] = true
		end
	end
	for _, square in pairs(squares) do
		if square:getZ() > 0 then return false end
		local floor = square:getFloor()
		if floor ~= nil and floor:getTextureName() ~= nil and (starts(floor:getTextureName(), "floors_exterior_natural")
			or starts(floor:getTextureName(), "blends_natural_01")) then
			return true
		end
	end
	return false
end

local function doShovelAndRackMenu(player, worldobjects, test, context, shovel, rakedung, playerObj, graves)
	local shovelOption = addOption(context, getText("ContextMenu_Shovel"), worldobjects, nil)
	shovelOption.iconTexture = shovel:getTex()
	local menu = getNew(context)
	addSubMenu(shovelOption, menu)
	if rakedung ~= nil and playerObj:getVehicle() == nil then
		if test then return true end
		addGetUpOption(menu, getText("ContextMenu_RakeDung"), playerObj, on("onRakeDung"), rakedung)
	end
	if (getJoypadState(player) ~= nil or canDigHere(worldobjects)) and playerObj:getVehicle() == nil then
		if test then return true end
		addGetUpOption(menu, getText("ContextMenu_DigGraves"), worldobjects, on("onDigGraves"), player, shovel)
	end
	if graves ~= nil then
		if test then return true end
		addGetUpOption(menu, getText("ContextMenu_FillGrave", format("%d", graves:getModData().corpses or 0)), graves,
			on("onFillGrave"), player, shovel)
	end
	return false
end

local function doTrapMenu(player, worldobjects, test, context)
	if test then return true end
	local doneSquare = {}
	for _, value in pairs(worldobjects) do
		local square = value:getSquare()
		if square ~= nil and not doneSquare[square] then
			doneSquare[square] = true
			for n = 0, square:getObjects():size() - 1 do
				local trap = square:getObjects():get(n)
				if instanceof(trap, "IsoTrap") and trap:getItem() ~= nil and not trap:isExploding() then
					addGetUpOption(context, getText("ContextMenu_TrapTake", trap:getItem():getName()), worldobjects, on("onTakeTrap"),
						trap, player)
				end
			end
		end
	end
	return false
end

local function doPadLockMenu(fetch, player, worldobjects, test, playerInv, context)
	local thump = fetch.padlockThump
	if thump ~= nil then
		local padlock = playerInv:FindAndReturn("Padlock")
		if padlock ~= nil and padlock:getNumberOfKey() > 0 then
			if test then return true end
			addGetUpOption(context, getText("ContextMenu_PutPadlock"), worldobjects, on("onPutPadlock"), player, thump, padlock)
		end
		local digital = playerInv:FindAndReturn("CombinationPadlock")
		if digital ~= nil then
			if test then return true end
			addGetUpOption(context, getText("ContextMenu_PutCombinationPadlock"), worldobjects, on("onPutDigitalPadlock"), player,
				thump, digital)
		end
	end
	local locked = fetch.padlockedThump
	if locked ~= nil and playerInv:haveThisKeyId(locked:getKeyId()) ~= nil then
		if test then return true end
		addGetUpOption(context, getText("ContextMenu_RemovePadlock"), worldobjects, on("onRemovePadlock"), player, locked)
	end
	local digitalLocked = fetch.digitalPadlockedThump
	if digitalLocked ~= nil then
		if test then return true end
		addGetUpOption(context, getText("ContextMenu_RemoveCombinationPadlock"), worldobjects, on("onRemoveDigitalPadlock"), player,
			digitalLocked)
	end
	return false
end

local function doWaterPipeMenu(player, worldobjects, test, object, context, playerInv)
	if test then return true end
	local name = getMoveableDisplayName(object) or ""
	local option = addGetUpOption(context, getText("ContextMenu_PlumbItem", name), worldobjects, on("onPlumbItem"), player, object)
	option.iconTexture = getTexture("Item_PipeWrench")
	if playerInv:getFirstEvalRecurse(function(item) return compareType("PipeWrench", item) and not item:isBroken() end) == nil
		and playerInv:getFirstEvalRecurse(function(item) return item:hasTag(ItemTag.PIPE_WRENCH) and not item:isBroken() end) == nil then
		forbid(option, getText("Tooltip_NeedWrench", getItemName("Base.PipeWrench")))
		option.toolTip.name = getText("ContextMenu_PlumbItem", name)
	end
	return false
end

local function doFishNetOptions(context, playerObj, square)
	local fishNetOption = addOption(context, getText("ContextMenu_Place_Fishing_Net"), nil, nil)
	fishNetOption.iconTexture = splitIcon("Item_FishTrap")
	local isNotAvailable = square:DistToProper(playerObj:getCurrentSquare()) >= 5
	local menu = getNew(context)
	addSubMenu(fishNetOption, menu)
	local nets = playerObj:getInventory():getAllEvalRecurse(function(item) return compareType("Base.FishingNet", item) end)
	for k = 0, nets:size() - 1 do
		local option = addGetUpOption(menu, nets:get(k):getDisplayName(), nil, on("onFishingNet"), playerObj, nets:get(k))
		option.notAvailable = isNotAvailable
	end
end

local function doPlacedFishNetOptions(context, playerObj, trapFish)
	local fishingNetTS = trapFish:getSquare():getModData().fishingNetTS
	local netOption = addOption(context, getText("ContextMenu_FishingNet"), nil, nil)
	netOption.iconTexture = splitIcon(trapFish:getTextureName())
	local menu = getNew(context)
	addSubMenu(netOption, menu)
	if fishingNetTS ~= nil then
		local hourElapsed = math.floor((getGameTime():getCalender():getTimeInMillis() - fishingNetTS) / 60000 / 60)
		if hourElapsed > 0 then
			addGetUpOption(menu, getText("ContextMenu_Check_Trap"), nil, on("onCheckFishingNet"), playerObj, trapFish, hourElapsed)
		end
	end
	addGetUpOption(menu, getText("ContextMenu_Remove_Trap"), nil, on("onRemoveFishingNet"), playerObj, trapFish)
	if trapFish:getSquare():getModData().fishingNetBait == nil then
		local suboption = addOption(menu, getText("ContextMenu_Add_Bait"), nil, nil)
		local subMenu = getNew(menu)
		addSubMenu(suboption, subMenu)
		local items = playerObj:getInventory():getAllEvalRecurse(function(item) return item:getFullType() == "Base.Chum" end)
		for i = 0, items:size() - 1 do
			local item = items:get(i)
			local option = addGetUpOption(subMenu, item:getName(), nil, on("onAddBaitToFishingNet"), playerObj, trapFish, item)
			option.notAvailable = false
		end
		if items:isEmpty() then forbid(suboption, getText("Tooltip_NeedChumForAddToFishingNet")) end
	end
end

local function doChumOptions(context, playerObj, square)
	local option = addOption(context, getText("ContextMenu_AddChum"), nil, nil)
	local menu = getNew(context)
	addSubMenu(option, menu)
	local items = playerObj:getInventory():getAllTypeRecurse("Base.Chum")
	for i = 0, items:size() - 1 do
		local item = items:get(i)
		addGetUpOption(menu, item:getDisplayName(), playerObj, on("onAddBaitToWater"), item, square)
	end
end

local function doCreateChumOptions(context, playerObj, square)
	addGetUpOption(context, getText("ContextMenu_MakeChum"), playerObj, on("doCreateChumOptions_makeChum"), square)
end

local function doFishingMenu(fetch, worldobjects, test, context, playerObj, clickedSquare, player, playerInv)
	if getJoypadState(player) ~= nil then
		local px, py, pz = playerObj:getX(), playerObj:getY(), playerObj:getZ()
		local rod = getFishingRod(playerObj)
		local lure = getFishingLure(playerObj, rod)
		local net = playerInv:getFirstTypeRecurse("FishingNet")
		local function water(dx, dy)
			local square = getCell():getGridSquare(px + dx, py + dy, pz)
			if square ~= nil and square:has(IsoFlagType.water) and not square:getObjects():isEmpty() then return square end
			return nil
		end
		local haveTarget = false
		if rod ~= nil and lure ~= nil or net ~= nil then
			for dy = -5, 5 do
				for dx = -5, 5 do
					if water(dx, dy) ~= nil then
						if rod ~= nil and lure ~= nil then fetch.canFish = true haveTarget = true end
						if net ~= nil then fetch.canTrapFish = true haveTarget = true end
						break
					end
				end
				if haveTarget then break end
			end
		end
		-- the original never leaves the outer loop: after the net it still looks at the first square of each row
		haveTarget = false
		for dy = -5, 5 do
			for dx = -5, 5 do
				local square = water(dx, dy)
				if square ~= nil then
					for i = 0, square:getObjects():size() - 1 do
						local v = square:getObjects():get(i)
						if v:getName() ~= nil and v:getName() == "FishingNet" then
							fetch.trapFish = v
							haveTarget = true
							break
						end
					end
				end
				if haveTarget then break end
			end
		end
	end

	if fetch.canTrapFish then
		if test then return true end
		doFishNetOptions(context, playerObj, clickedSquare)
	end
	if not call("Fishing", "isNoFishZone", clickedSquare:getX(), clickedSquare:getY()) then
		if fetch.trapFish ~= nil then
			if test then return true end
			doPlacedFishNetOptions(context, playerObj, fetch.trapFish)
		end
		if fetch.canFish then
			local option = addOption(context, getText("ContextMenu_Fishing"), worldobjects, on("openFishWindow"))
			option.iconTexture = splitIcon("Item_FishingRod")
		end
		if fetch.canAddChum then doChumOptions(context, playerObj, clickedSquare) end
	end
	return false
end

local function getBedQuality(playerObj, bed)
	local first, second = playerObj:getPrimaryHandItem(), playerObj:getSecondaryHandItem()
	local pillow = first ~= nil and first:hasTag(ItemTag.PILLOW) or second ~= nil and second:hasTag(ItemTag.PILLOW)
	local function pillowOn(square)
		local objects = square:getWorldObjects()
		for i = 0, objects:size() - 1 do
			local item = objects:get(i):getItem()
			if item ~= nil and item:hasTag(ItemTag.PILLOW) then return true end
		end
		return false
	end
	local vehicle = playerObj:getVehicle()
	if vehicle ~= nil then
		if pillow then return "badBedPillow" end
		local cont = vehicle:getPartForSeatContainer(vehicle:getSeat(playerObj)):getItemContainer()
		return cont:containsTag(ItemTag.PILLOW) and "badBedPillow" or "badBed"
	end
	if bed == nil then
		if pillow or pillowOn(playerObj:getSquare()) then return "floorPillow" end
		return "floor"
	end
	local bedType = bed:getProperty("BedType")
	if bedType == nil then bedType = "averageBed" end
	if not bed:propertyEquals("CustomName", "Tent") and not bed:propertyEquals("CustomName", "Shelter") then
		if pillow then return bedType .. "Pillow" end
		if bed:getSquare() ~= nil then
			local objects = ArrayList.new()
			bed:getSpriteGridObjectsIncludingSelf(objects)
			for i = 0, objects:size() - 1 do
				if pillowOn(objects:get(i):getSquare()) then return bedType .. "Pillow" end
			end
		end
		return bedType
	end
	local cont = bed:getContainer()
	if cont ~= nil then
		if cont:containsTag(ItemTag.TENT_BED) then bedType = "averageBed" end
		if cont:containsTag(ItemTag.PILLOW) then return bedType .. "Pillow" end
	end
	return pillow and bedType .. "Pillow" or bedType
end

local function doSleepOption(context, bed, player, playerObj)
	if playerObj:getVehicle() ~= nil then return end
	local text = getText(bed ~= nil and "ContextMenu_Sleep" or "ContextMenu_SleepOnGround")
	local bedType = getBedQuality(playerObj, bed)
	if bedType == "floorPillow" then text = getText("ContextMenu_SleepOnGroundPillow") end
	if bed ~= nil and bed:getSquare():getRoom() ~= playerObj:getSquare():getRoom() then return end
	local isOnBed = playerObj:getSitOnFurnitureObject() == bed
	if bed ~= nil and not isOnBed then
		local objects = ArrayList.new()
		bed:getSpriteGridObjectsIncludingSelf(objects)
		isOnBed = objects:contains(playerObj:getSitOnFurnitureObject())
	end
	local option = (isOnBed and addOption or addGetUpOption)(context, text, bed, on("onSleep"), player)
	local tooltipText
	local function no(key)
		option.notAvailable = true
		tooltipText = getText(key)
	end
	local stats = playerObj:getStats()
	local sleepNeeded = not isClient() or getServerOptions():getBoolean("SleepNeeded")
	if sleepNeeded and stats:get(CharacterStat.FATIGUE) <= J.float(0.3) then no("IGUI_Sleep_NotTiredEnough") end
	local zombies = stats:getNumVisibleZombies() > 0 or stats:getNumChasingZombies() > 0 or stats:getNumVeryCloseZombies() > 0
	if sleepNeeded and zombies then no("IGUI_Sleep_NotSafe") end
	if sleepNeeded and playerObj:getHoursSurvived() - playerObj:getLastHourSleeped() <= 1 then
		no("ContextMenu_NoSleepTooEarly")
	elseif playerObj:getSleepingTabletEffect() < 2000 then
		local moodles = playerObj:getMoodles()
		if moodles:getMoodleLevel(MoodleType.PAIN) >= 2 and stats:get(CharacterStat.FATIGUE) <= J.float(0.85) then
			no("ContextMenu_PainNoSleep")
		elseif moodles:getMoodleLevel(MoodleType.PANIC) >= 1 then
			no("ContextMenu_PanicNoSleep")
		elseif moodles:getMoodleLevel(MoodleType.NOXIOUS_SMELL) >= 1 then
			no("ContextMenu_SmellNoSleep")
		end
	end
	if bed ~= nil then
		local bedTypeText = getTextOrNull("Tooltip_BedType_" .. bedType)
		if bedTypeText ~= nil then
			local line = getText("Tooltip_BedType", bedTypeText)
			tooltipText = tooltipText ~= nil and tooltipText .. " <BR> " .. line or line
		end
	end
	if tooltipText ~= nil then
		local tooltip = addToolTip()
		tooltip.name = getText("ContextMenu_Sleeping")
		tooltip.description = tooltipText
		option.toolTip = tooltip
	end
end

local function doBedMenu(player, test, context, bed, playerObj)
	if bed == nil then
		doSleepOption(context, nil, player, playerObj)
		return false
	end
	local menu = W.getContextFromOption(context, bed:getTileName())
	if menu == nil then
		local bedOption = addOption(context, bed:getTileName(), nil, nil)
		setTexture(bedOption, bed:getSpriteName())
		menu = getNew(context)
		addSubMenu(bedOption, menu)
	end
	if not isSomethingTo(bed, playerObj) and not bed:isFurnitureOccupied(playerObj)
		and (not playerObj:isSittingOnFurniture() or not playerObj:isSitOnFurnitureObject(bed)) then
		if test then return true end
		if bed:getSquare():getRoom() == playerObj:getSquare():getRoom() or bed:getSquare():isCanSee(player) then
			addGetUpOption(menu, getText("ContextMenu_Rest"), bed, on("onRest"), player)
		end
	end
	if not call(M, "chairCheck", bed) and not isSomethingTo(bed, playerObj)
		and (not isClient() or getServerOptions():getBoolean("SleepAllowed")) then
		if test then return true end
		doSleepOption(menu, bed, player, playerObj)
	end
	if menu.numOptions <= 1 then W.removeLastOption(context) end
	return false
end

local function getBestWindowFrame(playerObj)
	local playerSq = playerObj:getCurrentSquare()
	local dir = playerObj:getCardinalDirection()
	for _, d in ipairs({ dir, dir:Rot180(), dir:RotRight(2), dir:RotLeft(2) }) do
		local thumpableWindow = playerSq:getWindowThumpableTo(playerSq:getAdjacentSquare(d))
		if thumpableWindow ~= nil then return thumpableWindow end
	end
	return nil
end

-- the option to throw the dragged corpse through the window
local function throwThroughWindow(context, playerObj, window)
	if playerObj:isDraggingCorpse() and instanceof(playerObj:getGrapplingTarget(), "IsoGameCharacter")
		and J.canClimbThroughWindow(playerObj, window) then
		addOption(context, getText("ContextMenu_ThrowCorpseThroughWindow"), playerObj, on("onThrowCorpseThroughWindow"), window)
	end
end

local function doBarricadeOption(playerObj, context, tile, itemIcon, optionName)
	local option = addGetUpOption(context, getText(optionName), tile, on("onBarricade"), playerObj)
	option.iconTexture = getTexture(itemIcon)
	if playerObj:tooDarkToRead() then forbid(option, getText("IGUI_CraftingWindow_RequiresLight")) end
end

local function doBarricadeMenu(able, playerObj, playerInv, context)
	local canBarricade = able:isBarricadeAllowed()
	local hasHammer = playerInv:getFirstEvalRecurse(function(item) return item:hasTag(ItemTag.HAMMER) and not item:isBroken() end) ~= nil
	local barricade = able:getBarricadeForCharacter(playerObj)
	local weldingRods = playerInv:getUsesTypeRecurse("Base.WeldingRods")
	local metalWelding = playerObj:getPerkLevel(Perks.MetalWelding)
	if playerObj:isBuildCheat() or able:isBarricadeAllowed() and (barricade == nil or barricade:canAddPlank()) and hasHammer
		and playerInv:containsTypeRecurse("Base.Plank") and playerInv:getItemCountRecurse("Base.Nails") >= 2 then
		doBarricadeOption(playerObj, context, "carpentry_01_8", "Item_Plank", "ContextMenu_Barricade")
	end
	if playerObj:isBuildCheat() or canBarricade and barricade == nil and checkBlowTorchForBarricade(playerObj)
		and playerInv:containsTypeRecurse("Base.SheetMetal") and weldingRods >= 1 and metalWelding >= 3 then
		doBarricadeOption(playerObj, context, "constructedobjects_01_24", "Item_SheetMetal", "ContextMenu_MetalBarricade")
	end
	if playerObj:isBuildCheat() or canBarricade and barricade == nil and checkBlowTorchForBarricade(playerObj)
		and (playerInv:getItemCountRecurse("Base.MetalBar") >= 3 or playerInv:getItemCountRecurse("Base.IronBar") >= 3)
		and weldingRods >= 3 and metalWelding >= 3 then
		doBarricadeOption(playerObj, context, "constructedobjects_01_55", "Item_SteelRod_Full", "ContextMenu_MetalBarBarricade")
	end
end

local function checkUnbarricadeCapacity(option, playerObj, itemType, count)
	local material = getScriptManager():FindItem(itemType)
	if not playerObj:getInventory():hasRoomFor(playerObj, material:getActualWeight() * count) then
		forbid(option, "<RGB:1,0,0> " .. getText("IGUI_ToHeavy"))
	end
end

-- The three ways to take a barricade off, true when `test` ends the menu there. `capacity`: the original also asks
-- whether the character can carry what comes off (doors and windows, not thumpables and window frames).
local function unbarricadeOptions(object, playerObj, worldobjects, test, context, hasTool, capacity)
	local barricade = object:getBarricadeForCharacter(playerObj)
	local function add(callback, item, count)
		local option = addGetUpOption(context, getText("ContextMenu_Unbarricade"), worldobjects, on(callback), object, playerObj:getPlayerNum())
		if capacity then checkUnbarricadeCapacity(option, playerObj, item, count) end
	end
	if barricade ~= nil and barricade:getNumPlanks() > 0 and hasTool then
		if test then return true end
		add("onUnbarricade", "Base.Plank", 1)
	end
	if barricade ~= nil and barricade:isMetal() and checkBlowTorchForBarricade(playerObj) then
		if test then return true end
		add("onUnbarricadeMetal", "Base.SheetMetal", 1)
	end
	if barricade ~= nil and barricade:isMetalBar() and checkBlowTorchForBarricade(playerObj) then
		if test then return true end
		add("onUnbarricadeMetalBar", "Base.MetalBar", 3)
	end
	return false
end

-- with `test`, a barricade the character could put up ends the menu of a frame
local function couldWeldBarricade(object, playerObj, playerInv)
	return not object:haveSheetRope() and object:getBarricadeForCharacter(playerObj) == nil and checkBlowTorchForBarricade(playerObj)
		and (playerInv:containsTypeRecurse("SheetMetal") or playerInv:getItemCountRecurse("Base.MetalBar") >= 3)
end

local function doThumpableWindowFrameMenu(fetch, worldobjects, test, context, player, hasRemoveBarricadeTool)
	local playerObj = getSpecificPlayer(player)
	local playerInv = playerObj:getInventory()
	local window = fetch.thumpableWindow
	if window == nil then return false end
	if window:getSquare():getWindow(window:getGridSquareEdgeFacingDirection()) ~= nil then return false end
	local windowOption = addOption(context, getText("ContextMenu_Window"), nil, nil)
	local menu = getNew(context)
	addSubMenu(windowOption, menu)
	if window:HasCurtains() == nil and playerInv:containsTypeRecurse("Sheet") then
		if test then return true end
		addGetUpOption(menu, getText("ContextMenu_Add_sheet"), worldobjects, on("onAddSheet"), window, player)
	end
	if window:canClimbThrough(playerObj) then
		if test then return true end
		local option = addGetUpOption(menu, getText("ContextMenu_Climb_through"), worldobjects, on("onClimbThroughWindow"), window, player)
		keyToolTip(option, player, "Tooltip_TapKey")
		throwThroughWindow(menu, playerObj, window)
	end
	if window:isBarricadeAllowed() then
		doBarricadeMenu(window, playerObj, playerInv, menu)
		-- `test` answers false here in the original
		unbarricadeOptions(window, playerObj, worldobjects, test, menu, hasRemoveBarricadeTool, false)
	end
	return false
end

local function doThumpableMenu(thump, worldobjects, test, playerObj, hasRemoveBarricadeTool, context)
	return thump:isBarricadeAllowed()
		and unbarricadeOptions(thump, playerObj, worldobjects, test, context, hasRemoveBarricadeTool, false)
end

local function doTreeMenu(fetch, context, worldobjects, test, playerObj, playerInv)
	call("AnimalContextMenu", "attachAnimalToObject", fetch.attachAnimalTo, playerObj, worldobjects, context)
	local tree = fetch.tree
	if tree ~= nil then
		local axe = playerInv:getFirstEvalRecurse(whole(ItemTag.CHOP_TREE))
		if axe ~= nil then
			if test then return true end
			local option = addGetUpOption(context, getText("ContextMenu_Chop_Tree"), worldobjects, on("onChopTree"), playerObj, tree)
			option.iconTexture = axe:getTex()
		end
	end
	return false
end

local function doFuelMenu(fetch, player, test, context)
	local pump, haveFuel = fetch.fuelPump, fetch.haveFuel
	local power = pump ~= nil and (getSandboxOptions():getOptionByName("AllowExteriorGenerator"):getValue()
		and pump:getSquare():haveElectricity() or pump:getSquare():hasGridPower())
	if haveFuel ~= nil and power then
		if test then return true end
		call(M, "doFillFuelMenu", haveFuel, player, context)
	elseif pump ~= nil then
		local text = not power and "ContextMenu_FuelPumpNoPower" or pump:getPipedFuelAmount() <= 0 and "ContextMenu_FuelPumpEmpty"
			or "ContextMenu_FuelPumpNoContainer"
		addOption(context, getText(text), nil, nil).notAvailable = true
	end
	return false
end

local function doCarBatteryMenu(fetch, context, worldobjects, test, playerObj, playerInv)
	return fetch.carBatteryCharger ~= nil
		and call(M, "handleCarBatteryCharger", test, context, worldobjects, playerObj, playerInv) or false
end

local function doCleaningMenu(fetch, player, worldobjects, test, playerObj, context)
	for _, c in ipairs({ { fetch.haveBlood or false, "ContextMenu_CleanStains", "onCleanBlood", "Tooltip_CleanStains" },
		{ fetch.haveGraffiti or false, "ContextMenu_CleanGraffiti", "onCleanGraffiti", "Tooltip_CleanGraffiti" } }) do
		if c[1] and playerObj:getVehicle() == nil then
			if test then return true end
			local option = addGetUpOption(context, getText(c[2]), worldobjects, on(c[3]), c[1], player)
			local tooltip = addToolTip()
			tooltip.description = getText(c[4])
			option.toolTip = tooltip
		end
	end
	return false
end

local function doGeneratorMenu(fetch, player, worldobjects, test, playerObj, context, playerInv)
	local generator = fetch.generator
	if generator == nil or playerObj:getVehicle() ~= nil then return false end
	local canDo = playerObj:getPerkLevel(Perks.Electricity) >= 3 or playerObj:isRecipeActuallyKnown("Generator")
	if test then return true end
	local generatorOption = addOption(context, getText("ContextMenu_Generator"), worldobjects, nil)
	generatorOption.iconTexture = getTexture("Item_Generator")
	local menu = getNew(context)
	addSubMenu(generatorOption, menu)
	local function near() return playerObj:DistToSquared(generator:getX() + 0.5, generator:getY() + 0.5) < 4 end
	local function info(option, text)
		local tooltip = addToolTip()
		tooltip.name = getText("IGUI_Generator_TypeGas")
		tooltip.description = text
		option.toolTip = tooltip
	end
	local option = addGetUpOption(menu, getText("ContextMenu_GeneratorInfo"), worldobjects, on("onInfoGenerator"), generator, player)
	if near() then info(option, call("ISGeneratorInfoWindow", "getRichText", generator, true)) end
	if generator:isConnected() then
		if generator:isActivated() then
			addGetUpOption(menu, getText("ContextMenu_Turn_Off"), worldobjects, on("onActivateGenerator"), false, generator, player)
		else
			addGetUpOption(menu, getText("ContextMenu_GeneratorUnplug"), worldobjects, on("onPlugGenerator"), generator, player, false)
			if generator:getFuel() > 0 then
				option = addGetUpOption(menu, getText("ContextMenu_Turn_On"), worldobjects, on("onActivateGenerator"), true, generator, player)
				local text = call("ISGeneratorInfoWindow", "getRichText", generator, near()) or ""
				if text ~= "" then info(option, text) end
			end
		end
	else
		option = addGetUpOption(menu, getText("ContextMenu_GeneratorPlug"), worldobjects, on("onPlugGenerator"), generator, player, true)
		if not canDo then forbid(option, getText("ContextMenu_GeneratorPlugTT")) end
	end
	local function petrol(item)
		local fc = item:getFluidContainer()
		return fc ~= nil and fc:contains(Fluid.Petrol) and fc:getAmount() >= J.float(0.099)
	end
	if not generator:isActivated() and generator:getFuelPercentage() < 100 and playerInv:getFirstEvalRecurse(petrol) ~= nil then
		call(M, "onAddFuelGenerator", worldobjects, playerInv:getFirstEvalRecurse(petrol), generator, player,
			W.getContextFromOption(context, getText("ContextMenu_Generator")))
	end
	if not generator:isActivated() and generator:getCondition() < 100 then
		option = addGetUpOption(menu, getText("ContextMenu_GeneratorFix"), worldobjects, on("onFixGenerator"), generator, player)
		if not canDo then forbid(option, getText("ContextMenu_GeneratorPlugTT")) end
		if not playerInv:containsTypeRecurse("ElectronicsScrap") then forbid(option, getText("ContextMenu_GeneratorFixTT")) end
	end
	if not generator:isConnected() then
		addGetUpOption(menu, getText("ContextMenu_GeneratorTake"), worldobjects, on("onTakeGenerator"), generator, player)
	end
	return false
end

local function canPlayerForceWindow(player, hasForcingTool, window, invincibleWindow)
	return hasForcingTool and window ~= nil and not window:IsOpen() and not window:isSmashed()
		and (window:isPermaLocked() or window:isLocked())
		and (invincibleWindow or window:isBarricaded() or not window:isNotValidForForcing())
		and IsoGridSquare.isWithinReachOfCharacter(player, window) and not IsoGridSquare.isCharacterInSameRoom(player, window)
end

local function canPlayerForceDoor(player, hasForcingTool, door)
	return hasForcingTool and door ~= nil and not door:IsOpen() and door:isLocked()
		and (door:isForceLocked() or door:isBarricaded() or not door:isNotValidForForcing())
		and IsoGridSquare.isWithinReachOfCharacter(player, door) and not IsoGridSquare.isCharacterInSameRoom(player, door)
end

local function doDoorMenu(fetch, worldobjects, test, context, playerObj, hasRemoveBarricadeTool, hasForcingTool)
	local playerInv = playerObj:getInventory()
	local text = getText("ContextMenu_Door_option")
	local doorOption = addOption(context, text, nil, nil)
	local menu = getNew(context)
	addSubMenu(doorOption, menu)
	local doorContext = W.getContextFromOption(context, text)
	local door, doorKeyId = fetch.door, fetch.doorKeyId
	if door == nil then return menu end
	local num = playerObj:getPlayerNum()
	if canPlayerForceDoor(playerObj, hasForcingTool, door) then
		local option = addGetUpOption(menu, getText("ContextMenu_Force"), worldobjects, on("onForceOpen"), door, num)
		option.iconTexture = getTexture("Item_Crowbar")
		if door:isForceLocked() or door:isBarricaded() then
			forbid(option, getText(door:isForceLocked() and "ContextMenu_Force_cannotBeForced" or "ContextMenu_Force_isBarricaded"))
		end
	end

	local curtain = door:HasCurtains()
	if curtain ~= nil then
		if test then return nil end
		local option = addGetUpOption(menu, getText(curtain:isCurtainOpen() and "ContextMenu_Close_curtains" or "ContextMenu_Open_curtains"),
			worldobjects, on("onOpenCloseCurtain"), door, num)
		local sprite = curtain:getCurtainSprite()
		if sprite ~= nil then option.iconTexture = sprite:getTextureForCurrentFrame(IsoDirections.N):splitIcon() end
		call(M, "addRemoveCurtainOption", doorContext, worldobjects, door, num)
	elseif door:canAddCurtain() and playerInv:containsTypeRecurse("Sheet") then
		if test then return nil end
		local option = addGetUpOption(menu, getText("ContextMenu_Add_sheet"), worldobjects, on("onAddSheet"), door, num)
		option.iconTexture = getTexture("Item_Sheet")
	end
	if test then return nil end

	local openOption = addGetUpOption(menu, getText(door:IsOpen() and "ContextMenu_Close_door" or "ContextMenu_Open_door"), worldobjects,
		on("onOpenCloseDoor"), door, num)
	keyToolTip(openOption, num, "Tooltip_OpenClose")
	local function locked(option)
		if door:couldBeOpen(playerObj) then return end
		local tooltip = addToolTip()
		tooltip.name = getText("Tooltip_DoorIsLocked")
		option.toolTip = tooltip
		option.notAvailable = true
	end
	locked(openOption)

	if door:isHoppable() and door:canClimbOver(playerObj) then
		local option = addGetUpOption(menu, getText("ContextMenu_Climb_over"), worldobjects, on("onClimbOverFence"), door, nil, num)
		keyToolTip(option, num, "Tooltip_Climb")
	end

	if not door:IsOpen() and doorKeyId ~= nil then
		local hasKey = playerInv:haveThisKeyId(doorKeyId) ~= nil
		if hasKey or not playerObj:isOutside() and not door:getProperties():has(IsoPropertyType.FORCE_LOCKED) then
			local option
			if not door:isLockedByKey() then
				option = addGetUpOption(menu, getText("ContextMenu_LockDoor"), worldobjects, on("onLockDoor"), num, door)
			else
				option = addGetUpOption(menu, getText("ContextMenu_UnlockDoor"), worldobjects, on("onUnLockDoor"), num, door, doorKeyId)
			end
			locked(option)
		end
	end

	setTexture(doorOption, door:getSpriteName())
	doBarricadeMenu(door, playerObj, playerInv, menu)
	unbarricadeOptions(door, playerObj, worldobjects, test, menu, hasRemoveBarricadeTool, true)
	return menu
end

local function doHoppableMenu(test, context, hoppable, playerObj)
	local fromSquare, dir = hopFrom(hoppable, playerObj)
	if playerObj:isDraggingCorpse() and playerObj:canThrowCorpseOver(fromSquare, dir) then
		if test then return true end
		addOption(context, getText("ContextMenu_ThrowCorpseOverFence"), playerObj, on("onThrowCorpseOverFence"), hoppable, dir)
	end
	return false
end

local function doWindowMenu(fetch, worldObjects, test, context, window, invincibleWindow, playerObj, hasRemoveBarricadeTool,
	hasHammer, hasForcingTool)
	local playerInv = playerObj:getInventory()
	local windowFrame, thumpableWindow = fetch.windowFrame, fetch.thumpableWindow
	local none = window == nil and windowFrame == nil and thumpableWindow == nil
	local windowText = getText(none and "ContextMenu_escape_rope" or "ContextMenu_Window")
	local windowOption = addOption(context, windowText, nil, nil)
	local menu = getNew(context)
	addSubMenu(windowOption, menu)
	local curtain = fetch.curtain
	local windowContext = W.getContextFromOption(context, windowText)
	local num = playerObj:getPlayerNum()
	if canPlayerForceWindow(playerObj, hasForcingTool, window, invincibleWindow) then
		local option = addGetUpOption(menu, getText("ContextMenu_Force"), worldObjects, on("onForceOpen"), window, num)
		option.iconTexture = getTexture("Item_Crowbar")
		if invincibleWindow or window:isBarricaded() then
			forbid(option, getText(invincibleWindow and "ContextMenu_Force_cannotBeForced" or "ContextMenu_Force_isBarricaded"))
		end
	end

	if window ~= nil and not invincibleWindow then
		local barricade = window:getBarricadeForCharacter(playerObj)
		local texture = window:getSpriteName() ~= nil and getTexture(window:getSpriteName()) or nil
		windowOption.iconTexture = texture ~= nil and texture:splitIcon() or getTexture("Build_WindowBlack")
		local curtain2 = window:HasCurtains()
		if curtain == nil then curtain = curtain2 end
		if window:isSmashed() and not window:isGlassRemoved() and barricade == nil then
			if test then return nil end
			local option = addGetUpOption(menu, getText("ContextMenu_RemoveBrokenGlass"), worldObjects, on("onRemoveBrokenGlass"), window, num)
			if playerObj:getPrimaryHandItem() == nil then forbid(option, getText("Tooltip_RemoveBrokenGlassNoItem")) end
		end
		if curtain2 == nil and playerInv:containsTypeRecurse("Sheet") then
			if test then return nil end
			local option = addGetUpOption(menu, getText("ContextMenu_Add_sheet"), worldObjects, on("onAddSheet"), window, num)
			option.iconTexture = getTexture("Item_Sheet")
		end
		if window:canClimbThrough(playerObj) then
			if test then return nil end
			local option = addGetUpOption(menu, getText("ContextMenu_Climb_through"), worldObjects, on("onClimbThroughWindow"), window, num)
			keyToolTip(option, num, window:isGlassRemoved() and "Tooltip_TapKey" or "Tooltip_Climb")
			throwThroughWindow(menu, playerObj, window)
		end
		if window:IsOpen() and not window:isSmashed() and barricade == nil then
			if test then return nil end
			local option = addGetUpOption(menu, getText("ContextMenu_Close_window"), worldObjects, on("onOpenCloseWindow"), window, num)
			keyToolTip(option, num, "Tooltip_OpenClose")
		end
		if not window:IsOpen() and not window:isSmashed() and barricade == nil then
			if test then return nil end
			if window:getSprite() == nil or not window:getSprite():getProperties():has("WindowLocked") then
				local option = addGetUpOption(menu, getText("ContextMenu_Open_window"), worldObjects, on("onOpenCloseWindow"), window, num)
				keyToolTip(option, num, "Tooltip_OpenClose")
			end
			addGetUpOption(menu, getText("ContextMenu_Smash_window"), worldObjects, on("onSmashWindow"), window, num)
		end
	end

	for _, key in ipairs({ "window", "hoppableN", "hoppableN_2", "hoppableW", "hoppableW_2", "thumpableWindowN", "thumpableWindowN_2",
		"thumpableWindowW", "thumpableWindowW_2" }) do
		local object = fetch[key]
		if object ~= nil and not object:getSprite():getProperties():has(IsoFlagType.makeWindowInvincible) then
			call(M, "doSheetRopeOptions", windowContext, object, worldObjects, num, playerObj, playerInv, hasHammer, test)
		end
	end

	if curtain == nil and windowFrame ~= nil then curtain = windowFrame:HasCurtains() end
	if curtain == nil and thumpableWindow ~= nil then curtain = thumpableWindow:HasCurtains() end
	if curtain ~= nil and not invincibleWindow then
		local text = getText(curtain:IsOpen() and "ContextMenu_Close_curtains" or "ContextMenu_Open_curtains")
		if test then return nil end
		local texture = curtain:getSpriteName() ~= nil and getTexture(curtain:getSpriteName()) or nil
		if texture == nil then texture = getTexture("Item_Sheet") end
		if window == nil then
			windowOption.name = getText("ContextMenu_Curtain")
			windowOption.iconTexture = texture:splitIcon()
		end
		if not curtain:getSquare():getProperties():has(IsoFlagType.exterior) then
			if not playerObj:getCurrentSquare():has(IsoFlagType.exterior) then
				local option = addGetUpOption(menu, text, worldObjects, on("onOpenCloseCurtain"), curtain, num)
				option.iconTexture = texture:splitIcon()
				keyToolTip(option, num, "Tooltip_OpenCloseCurtains")
				call(M, "addRemoveCurtainOption", windowContext, worldObjects, curtain, num)
			end
		else
			addGetUpOption(menu, text, worldObjects, on("onOpenCloseCurtain"), curtain, num)
			call(M, "addRemoveCurtainOption", windowContext, worldObjects, curtain, num)
		end
	end

	if window ~= nil and not invincibleWindow then
		doBarricadeMenu(window, playerObj, playerInv, menu)
		if unbarricadeOptions(window, playerObj, worldObjects, test, menu, hasRemoveBarricadeTool, true) then return nil end
	end

	if windowFrame ~= nil and window == nil and thumpableWindow == nil then
		if windowFrame:getCurtain() == nil and playerInv:containsTypeRecurse("Sheet") then
			if test then return nil end
			addGetUpOption(menu, getText("ContextMenu_Add_sheet"), worldObjects, on("onAddSheet"), windowFrame, num)
		end
		local ropes = windowFrame:countAddSheetRope()
		if windowFrame:canAddSheetRope() and not windowFrame:isBarricaded() and playerObj:getCurrentSquare():getZ() > 0
			and playerInv:containsTypeRecurse("Nails") then
			local sheets = playerInv:getItemCountRecurse("SheetRope") >= ropes
			if sheets or playerInv:getItemCountRecurse("Rope") >= ropes then
				if test then return nil end
				addGetUpOption(menu, getText(sheets and "ContextMenu_Add_escape_rope_sheet" or "ContextMenu_Add_escape_rope"),
					worldObjects, on("onAddSheetRope"), windowFrame, num, sheets)
			end
		end
		if windowFrame:haveSheetRope() then
			if test then return nil end
			addGetUpOption(menu, getText("ContextMenu_Remove_escape_rope"), worldObjects, on("onRemoveSheetRope"), windowFrame, num)
		end
		if windowFrame:isBarricadeAllowed() then
			doBarricadeMenu(windowFrame, playerObj, playerInv, menu)
			if test and couldWeldBarricade(windowFrame, playerObj, playerInv) then return nil end
			if unbarricadeOptions(windowFrame, playerObj, worldObjects, test, menu, hasRemoveBarricadeTool, false) then return nil end
		end
		if test then return nil end
		if windowFrame:canClimbThrough(playerObj) and not windowFrame:hasWindow() then
			local option = addGetUpOption(menu, getText("ContextMenu_Climb_through"), worldObjects, on("onClimbThroughWindow"), windowFrame, num)
			keyToolTip(option, num, "Tooltip_TapKey")
			throwThroughWindow(menu, playerObj, windowFrame)
		end
	end
	return menu
end

local function prePickupGroundCoverItem(context, worldobjects, player, pickupItem)
	local customName, itemName = pickupItem:getProperty("CustomName"), nil
	if customName ~= nil then
		local cover = rawget(GroundCoverItems, customName)
		if cover ~= nil then
			local item = getScriptManager():getItem(cover)
			if item ~= nil then itemName = getText(item:getDisplayName()) end
		end
	end
	if itemName ~= nil then
		local option = addGetUpOption(context, getText("ContextMenu_Remove_GroundItem", itemName), worldobjects,
			on("onPickupGroundCoverItem"), player, pickupItem)
		option.iconTexture = splitIcon(pickupItem:getSpriteName())
	end
end

local function doGardeningSubmenu(context, worldObjects, playerObj, fetch, test)
	local gardeningOption = addOption(context, getText("ContextMenu_Gardening"), worldObjects, nil)
	local menu = getNew(context)
	addSubMenu(gardeningOption, menu)
	local playerInv = playerObj:getInventory()
	local num = playerObj:getPlayerNum()
	local free = playerObj:getVehicle() == nil
	local scythe = playerInv:getFirstEvalRecurse(whole(ItemTag.SCYTHE))
	if scythe ~= nil and free then
		local option = addGetUpOption(menu, getText("ContextMenu_ScytheGrass"), playerObj, on("onScytheGrass"), scythe)
		option.iconTexture = scythe:getTex()
	end
	if fetch.canBeRemoved ~= nil and free then
		addGetUpOption(menu, getText("ContextMenu_RemoveGrass"), worldObjects, on("onRemoveGrass"), fetch.canBeRemoved, num)
	end
	if fetch.compost ~= nil then call(M, "handleCompost", test, menu, worldObjects, playerObj, playerInv) end
	if fetch.canBeCut ~= nil and free then
		addGetUpOption(menu, getText("ContextMenu_RemoveBush"), worldObjects, on("onRemovePlant"), fetch.canBeCut, false, num)
	end
	if fetch.wallVine ~= nil and free then
		addGetUpOption(menu, getText("ContextMenu_RemoveWallVine"), worldObjects, on("onRemovePlant"), fetch.wallVine, true, num)
	end
	if fetch.stump ~= nil and free then
		local option = addGetUpOption(menu, getText("ContextMenu_Remove_Stump"), worldObjects, on("onRemoveGroundCoverItemStump"), num,
			fetch.stump)
		option.iconTexture = splitIcon(fetch.stump:getSpriteName())
	end
	if fetch.pickupItem ~= nil and free then prePickupGroundCoverItem(menu, worldObjects, num, fetch.pickupItem) end
	call("ISFarmingMenu", "doDigMenu", playerObj, menu, worldObjects, test)
	if menu.numOptions <= 1 then W.removeLastOption(context) end
end

-- the squares of the clicked objects, then those around the mouse, and the items on them near the mouse
-- (getSquaresInRadius, getWorldObjectsInRadius; with a joypad only the items of the squares themselves)
local function worldItemsNear(worldobjects, playerNum, x, y)
	local squares, done, items = {}, {}, {}
	for _, object in pairs(worldobjects) do
		local square = object:getSquare()
		if square ~= nil and not done[square] then
			done[square] = true
			squares[#squares + 1] = square
		end
	end
	if #squares == 0 then return nil end
	if getJoypadState(playerNum) ~= nil then
		for _, square in ipairs(squares) do
			for i = 0, square:getWorldObjects():size() - 1 do items[#items + 1] = square:getWorldObjects():get(i) end
		end
		return items
	end
	for n = 1, #squares do
		local z = squares[n]:getZ()
		local worldX, worldY = screenToIsoX(playerNum, x, y, z), screenToIsoY(playerNum, x, y, z)
		for sy = math.floor(worldY - 1), math.ceil(worldY + 1) do
			for sx = math.floor(worldX - 1), math.ceil(worldX + 1) do
				local square = getCell():getGridSquare(sx, sy, z)
				if square ~= nil and not done[square] then
					done[square] = true
					squares[#squares + 1] = square
				end
			end
		end
	end
	local radius = 48 / getCore():getZoom(playerNum)
	for _, square in ipairs(squares) do
		local objects = square:getWorldObjects()
		for i = 0, objects:size() - 1 do
			local object = objects:get(i)
			local dx, dy = object:getScreenPosX(playerNum) - x, object:getScreenPosY(playerNum) - y
			if dx * dx + dy * dy <= radius * radius then items[#items + 1] = object end
		end
	end
	return items
end

-- the items by name, in the order of their first one
local function byName(items, name)
	local list = {}
	for _, object in ipairs(items) do
		local itemName = name(object) or "???"
		if list[itemName] == nil then list[itemName] = {} end
		table.insert(list[itemName], object)
	end
	return list
end

local function handleInteraction(x, y, test, context, worldobjects, playerObj)
	if test then return true end
	local items = worldItemsNear(worldobjects, playerObj:getPlayerNum(), x, y)
	if items == nil or #items == 0 then return false end
	for _, list in pairs(byName(items, function(o) return o:getName() or o:getItem():getName() end)) do
		local item, square = list[1]:getItem(), list[1]:getSquare()
		if instanceof(item, "Radio") then
			for i = 0, square:getObjects():size() - 1 do
				local object = square:getObjects():get(i)
				if instanceof(object, "IsoRadio") and (object:getModData().RadioItemID or 0) == item:getID() then
					local option = addGetUpOption(context, getText("IGUI_DeviceOptions"), playerObj, on("activateRadio"), object)
					option.itemForTexture = item
					break
				end
			end
		end
	end
	return false
end

local function addGrabCorpseSubmenuOption(worldobjects, menu, corpse, player)
	local option = addGetUpOption(menu, getText("IGUI_ItemCat_Corpse"), worldobjects, on("onGrabCorpseItem"), corpse, player)
	local icons = rawget(_G, "ContainerButtonIcons")
	if icons ~= nil then option.iconTexture = corpse:isFemale() and icons.inventoryfemale or icons.inventorymale end
	local tooltip = addToolTip()
	tooltip.description = getText("Tooltip_GrappleCorpse")
	option.toolTip = tooltip
	if corpse:getSquare():haveFire() then
		option.notAvailable = true
		tooltip.description = getText("Tooltip_GrappleCorpseFire")
	end
	call(M, "initWorldItemHighlightOption", option, corpse)
end

local function handleGrabCorpseSubmenu(fetch, playerObj, worldobjects, menu, test)
	local body = fetch.body
	if body == nil or body:isAnimal() or playerObj:getVehicle() ~= nil then return false end
	if playerObj:getInventory():getItemCount("Base.CorpseMale") > 0 then return false end
	if test then return true end
	local player = playerObj:getPlayerNum()
	local square, corpses = body:getSquare(), {}
	local function add(sq)
		local list = sq:getStaticMovingObjects()
		for i = 0, list:size() - 1 do corpses[#corpses + 1] = list:get(i) end
	end
	add(square)
	for d = 0, 7 do
		local square2 = square:getAdjacentSquare(IsoDirections.fromIndex(d))
		if square2 ~= nil then add(square2) end
	end
	if #corpses <= 1 then
		addGrabCorpseSubmenuOption(worldobjects, menu, body, player)
		return false
	end
	W.tableSort(corpses, function(a, b)
		local da, db = a:DistToSquared(playerObj), b:DistToSquared(playerObj)
		return da < db and -1 or da > db and 1 or 0
	end)
	for _, corpse in pairs(corpses) do addGrabCorpseSubmenuOption(worldobjects, menu, corpse, player) end
	return false
end

local function handleGrabWorldItem(fetch, x, y, test, context, worldobjects, playerObj, playerInv)
	if playerObj:getVehicle() ~= nil then return false end
	if test then return true end
	local player = playerObj:getPlayerNum()
	if playerObj:isGrappling() then
		local option = addOption(context, getText("ContextMenu_Drop_Corpse"), playerObj, on("handleGrabWorldItem_onDropCorpse"))
		local tooltip = addToolTip()
		tooltip.description = getText("Tooltip_GrappleCorpse")
		option.toolTip = tooltip
	end
	local worldItems = worldItemsNear(worldobjects, player, x, y)
	if worldItems == nil then return false end
	local body = fetch.body
	local bodyItem = body ~= nil and not body:isAnimal() and playerObj:getVehicle() == nil
		and playerInv:getItemCount("Base.CorpseMale") == 0
	if #worldItems == 0 and not bodyItem then return false end
	local itemList = byName(worldItems, function(object)
		local item = object:getItem()
		if instanceof(item, "Food") then item:updateAge() end
		return item:getName()
	end)

	local extended, addedExtended = {}, false
	local grabOption = addOption(context, getText("ContextMenu_Grab"), worldobjects, nil)
	local grabMenu = getNew(context)
	addSubMenu(grabOption, grabMenu)
	for name, items in pairs(itemList) do
		local one = items[1]
		if one:getSquare() ~= nil and one:getSquare():isWallTo(playerObj:getSquare()) then
			W.removeLastOption(context)
			break
		end
		local item = one:getItem()
		if item ~= nil and (item:getWorldStaticItem() ~= nil or item:getClothingItem() ~= nil or instanceof(item, "HandWeapon")) then
			extended[name] = items
			addedExtended = true
		end
		if #items > 1 then name = format("%s (%d)", name, #items) end
		if #items > 2 then
			local option = addOption(grabMenu, name, worldobjects, nil)
			option.onHighlightParams = { items }
			option.onHighlight = on("handleGrabWorldItem_onHighlightMultiple")
			local menu = getNew(grabMenu)
			addSubMenu(option, menu)
			addOption(menu, getText("ContextMenu_Grab_one"), worldobjects, on("onGrabWItem"), one, player)
			addOption(menu, getText("ContextMenu_Grab_half"), worldobjects, on("onGrabHalfWItems"), items, player)
			addOption(menu, getText("ContextMenu_Grab_all"), worldobjects, on("onGrabAllWItems"), items, player)
		elseif #items > 1 and item:getActualWeight() >= 3 then
			local option = addOption(grabMenu, name, worldobjects, nil)
			local menu = getNew(grabMenu)
			addSubMenu(option, menu)
			addOption(menu, getText("ContextMenu_Grab_one"), worldobjects, on("onGrabWItem"), one, player)
			addOption(menu, getText("ContextMenu_Grab_all"), worldobjects, on("onGrabAllWItems"), items, player)
		else
			local option = addOption(grabMenu, name, worldobjects, on("onGrabAllWItems"), items, player)
			option.itemForTexture = item
			option.onHighlightParams = { one }
			option.onHighlight = on("handleGrabWorldItem_onHighlight")
		end
	end

	if getJoypadState(player) ~= nil then addedExtended = false end
	if addedExtended then
		local placementOption = addOption(context, getText("ContextMenu_ExtendedPlacement"), nil, nil)
		local placementMenu = getNew(context)
		addSubMenu(placementOption, placementMenu)
		local names = {}
		for name in pairs(extended) do names[#names + 1] = name end
		W.tableSort(names, compareStrings)
		for _, name in pairs(names) do
			local menu, items = placementMenu, extended[name]
			if #items > 2 and #names > 1 then
				local option = addOption(placementMenu, name, worldobjects, nil)
				option.itemForTexture = items[1]:getItem()
				option.onHighlightParams = { items }
				option.onHighlight = on("handleGrabWorldItem_onHighlightMultiple")
				menu = getNew(placementMenu)
				addSubMenu(option, menu)
			end
			for _, item in pairs(items) do
				local option = addOption(menu, name, item, on("onExtendedPlacement"), playerObj)
				option.itemForTexture = item:getItem()
				option.onHighlightParams = { item }
				option.onHighlight = on("handleGrabWorldItem_onHighlight")
			end
		end
	end
	return handleGrabCorpseSubmenu(fetch, playerObj, worldobjects, grabMenu, test)
end

local function doContextConfigOptions(context, entity, playerObj)
	local entries = entity:getComponent(ComponentType.ContextMenuConfig):getEntries()
	for n = 0, entries:size() - 1 do
		local entry = entries:get(n)
		local text = getText("ContextMenu_" .. tostring(entry:getMenu()))
		local customSubmenu, icon = entry:getCustomSubmenu(), entry:getIcon()
		if customSubmenu ~= nil then
			local option = addOption(context, text, nil, nil)
			J.pcall(W.fn(customSubmenu), context, { option = option, entity = entity, playerObj = playerObj, extraParam = entry:getExtraParam() })
		end
		if entry:getCustomFunction() ~= nil then
			local option = addGetUpOption(context, text, context, on("onCustomFunction"), entity, playerObj, entry)
			option.iconTexture = icon ~= nil and getTexture(icon) or nil
		end
	end
end

-- callCustomFunction(entry, context, entity, playerObj) and callCustomFunction(entry, item, playerObj)
function L.callCustomFunction(entry, a, b, c)
	if c ~= nil then
		J.pcall(W.fn(entry:getCustomFunction()), a, b, c, entry:getExtraParam())
	else
		J.pcall(W.fn(entry:getCustomFunction()), a, b, entry:getExtraParam())
	end
end

local function doFluidContainerMenu(context, object, player, playerObj, worldObjects)
	if instanceof(object, "IsoWorldInventoryObject") then return nil end
	local containerName = getMoveableDisplayName(object)
	if containerName == nil then containerName = object:getFluidUiName() end
	local option = addOption(context, containerName, nil, nil)
	setTexture(option, object:getSpriteName())
	local menu = getNew(context)
	addSubMenu(option, menu)
	local isTrough = false
	if instanceof(object, "IsoFeedingTrough") then
		object = object:getMasterTrough()
		context.troughSubmenu = menu
		context.dontShowLiquidOption = true
		isTrough = true
	end
	local fluidContainer = object:getFluidContainer()
	if not isTrough then addOption(menu, getText("Fluid_Show_Info"), player, on("onFluidInfo"), fluidContainer) end
	if fluidContainer ~= nil and fluidContainer:canPlayerEmpty() then
		addOption(menu, getText("Fluid_Transfer_Fluids"), player, on("onFluidTransfer"), fluidContainer)
		-- NOT PORTED: the debug menu that adds any fluid (Core.debug)
		if object:hasFluid() then
			doDrinkWaterMenu(object, player, playerObj, worldObjects, menu)
			doFillFluidMenu(object, player, playerObj, worldObjects, menu)
		end
		if object:hasWater() then doWashClothingMenu(object, player, playerObj, menu) end
		if object:hasFluid() and object:getFluidCapacity() < 9999 then
			addOption(menu, getText("Fluid_Empty"), player, on("onFluidEmpty"), fluidContainer)
		end
	end
	return menu
end

local function addFluidFromItem(fetch, test, context, into, worldobjects, playerObj, playerInv)
	if into == nil or into:isFluidInputLocked() then return end
	local pourOut, items = {}, playerInv:getItems()
	for i = 0, items:size() - 1 do
		local item = items:get(i)
		if item:canStoreWater() and into:canTransferFluidFrom(item:getFluidContainer()) and item:getFluidContainer():canPlayerEmpty() then
			pourOut[#pourOut + 1] = item
		end
	end
	if #pourOut == 0 or test or into:getFluidAmount() >= into:getFluidCapacity() then return end
	local option = addOption(context, getText("ContextMenu_AddFluidFromItem"), worldobjects, nil)
	local menu = getNew(context)
	addSubMenu(option, menu)
	for _, item in ipairs(pourOut) do
		local subOption = addOption(menu, item:getName(), worldobjects, on("onAddFluidFromItem"), into, item, playerObj)
		subOption.itemForTexture = item
		if item:IsDrainable() then
			local tooltip = addToolTip()
			local tx = getTextManager():MeasureStringX(tooltip.font, getText("ContextMenu_WaterName") .. ":") + 20
			local text = format("%s: <SETX.%d> %d / %d", getText("ContextMenu_WaterName"), tx, item:getCurrentUses(),
				math.floor(1 / item:getUseDelta() + 0.0001))
			tooltip.description = text
			local fc = item:getFluidContainer()
			if fc ~= nil and fc:isTainted() and getSandboxOptions():getOptionByName("EnableTaintedWaterText"):getValue() then
				tooltip.description = text .. " <BR> <RGB.1,0.5,0.5> " .. getText("Tooltip_item_TaintedWater")
			end
			subOption.toolTip = tooltip
		end
	end
end

local function doStoveOption(fetch, test, context, player, playerObj)
	local stove = fetch.stove
	if stove == nil or isSomethingTo(stove, playerObj) or stove:getContainer() == nil or not stove:getContainer():isPowered() then
		return false
	end
	if test then return true end
	local stoveOption = addOption(context, stove:getTileName(), nil, nil)
	local texture = stove:getSpriteName() ~= nil and getTexture(stove:getSpriteName()) or nil
	if texture ~= nil then
		stoveOption.iconTexture = texture:splitIcon()
	else
		stoveOption.iconTexture = ContainerButtonIcons[stove:isMicrowave() and "microwave" or "stove"]
	end
	local menu = getNew(context)
	addSubMenu(stoveOption, menu)
	addGetUpOption(menu, getText(stove:Activated() and "ContextMenu_Turn_Off" or "ContextMenu_Turn_On"), nil, on("onToggleStove"), stove,
		player)
	local container = stove:getContainer()
	if container:isMicrowave() then
		addGetUpOption(menu, getText("ContextMenu_StoveSetting"), nil, on("onMicrowaveSetting"), stove, player)
	elseif container:isStove() then
		addGetUpOption(menu, getText("ContextMenu_StoveSetting"), nil, on("onStoveSetting"), stove, player)
	end
	return false
end

local function doPlugOption(fetch, test, context, player, playerObj)
	local object = fetch.canUnplug
	if object == nil or isSomethingTo(object, playerObj) then return false end
	if test then return true end
	local option = addOption(context, object:getTileName(), nil, nil)
	setTexture(option, object:getSpriteName())
	local menu = getNew(context)
	addSubMenu(option, menu)
	addGetUpOption(menu, getText(object:isUnplugged() and "ContextMenu_PlugIn" or "ContextMenu_Unplug"), nil, on("onPlugUnplug"), object,
		player)
	return false
end

local function isGraveFullOfCorpses(grave)
	if grave == nil or grave:getName() == nil or grave:getName() ~= "EmptyGraves" then return false end
	return (grave:getModData().corpses or 0) >= (call("ISEmptyGraves", "getMaxCorpses", grave) or 0)
end

-- the menu of everything the character may touch; true when `test` found something
local function interactEntries(fetch, context, player, worldobjects, x, y, test, allObjects, playerObj, playerInv, clickedSquare)
	if fetch.firetile ~= nil and fetch.extinguisher ~= nil
		and doExtinguishFireMenu(worldobjects, test, context, fetch.firetile, fetch.extinguisher, playerObj) then
		return true
	end
	local heavyItem = playerObj:getPrimaryHandItem()
	if heavyItem ~= nil and heavyItem:isForceDropHeavyItem() then
		addOption(context, getText("ContextMenu_DropNamedItem", heavyItem:getDisplayName()), { heavyItem },
			ISInventoryPaneContextMenu.onUnEquip, player)
	end
	handleInteraction(x, y, test, context, worldobjects, playerObj)
	if handleGrabWorldItem(fetch, x, y, test, context, worldobjects, playerObj, playerInv) then return true end
	local body = fetch.body
	if body ~= nil and not body:isAnimal() and playerObj:getVehicle() == nil
		and doBurnBodyMenu(player, worldobjects, test, playerInv, context, body) then
		return true
	end

	if getJoypadState(player) ~= nil and playerObj:getCurrentSquare() ~= nil and fetch.window ~= nil and fetch.thumpableWindow ~= nil then
		-- getBestWindowFrame only ever answers a thumpable: the original's IsoWindowFrame branch never runs
		local frame = getBestWindowFrame(playerObj)
		if frame ~= nil then
			fetch.window = frame:getSquare():getWindow(frame:getGridSquareEdgeFacingDirection())
			fetch.thumpableWindow = frame
		end
	end

	local function tool(tag) return playerInv:getFirstEvalRecurse(function(item) return item:hasTag(tag) and not item:isBroken() end) ~= nil end
	local hasHammer = tool(ItemTag.HAMMER)
	local hasRemoveBarricadeTool = tool(ItemTag.REMOVE_BARRICADE)
	local hasForcingTool = tool(ItemTag.CROWBAR)
	if doThumpableWindowFrameMenu(fetch, worldobjects, test, context, player, hasRemoveBarricadeTool) then return true end
	local invincibleWindow, thump, window = fetch.invincibleWindow or false, fetch.thump, fetch.window
	if thump ~= nil and not invincibleWindow and window == nil
		and doThumpableMenu(thump, worldobjects, test, playerObj, hasRemoveBarricadeTool, context) then
		return true
	end
	if fetch.throwCorpseOver ~= nil and doHoppableMenu(test, context, fetch.throwCorpseOver, playerObj) then return true end
	local windowMenu = doWindowMenu(fetch, worldobjects, test, context, window, invincibleWindow, playerObj, hasRemoveBarricadeTool,
		hasHammer, hasForcingTool)
	if windowMenu == nil then return true end
	if windowMenu.numOptions <= 1 then W.removeLastOption(context) end
	if fetch.brokenGlass ~= nil then
		addGetUpOption(context, getText("ContextMenu_PickupBrokenGlass"), worldobjects, on("onPickupBrokenGlass"), fetch.brokenGlass,
			playerObj:getPlayerNum())
	end
	local doorMenu = doDoorMenu(fetch, worldobjects, test, context, playerObj, hasRemoveBarricadeTool, hasForcingTool)
	if doorMenu == nil then return true end
	if doorMenu.numOptions <= 1 then W.removeLastOption(context) end
	if doGeneratorMenu(fetch, player, worldobjects, test, playerObj, context, playerInv) then return true end
	if fetch.haveFuelDebug ~= nil and getDebug() then
		W.addDebugOption(context, format("%s: %d", getText("ContextMenu_PumpFuelAmount"), fetch.haveFuelDebug:getPipedFuelAmount()), nil, nil)
	end
	if fetch.butcherHook ~= nil and playerObj:getVehicle() == nil then
		if test then return true end
		addGetUpOption(context, getText("ContextMenu_ButcherHook"), fetch.butcherHook, on("onButcherHook"), playerObj)
	end
	if doCarBatteryMenu(fetch, context, worldobjects, test, playerObj, playerInv) then return true end
	call("ISTrapMenu", "doTrapMenu", player, context, worldobjects, test)
	call("ISFarmingMenu", "doFarmingMenu", player, context, worldobjects, test)
	call("ISBBQMenu", "OnFillWorldObjectContextMenu", player, context, worldobjects, test)
	call("ISCampingMenu", "doCampingMenu", player, context, worldobjects, test)
	if fetch.entityContext ~= nil then
		if test then return true end
		doContextConfigOptions(context, fetch.entityContext, playerObj)
	end
	if test then return true end
	call("ISRadioAndTvMenu", "createMenu", allObjects, context, playerObj)
	if fetch.ashes ~= nil then
		addGetUpOption(context, getText("ContextMenu_Clear_Ashes"), worldobjects, on("onClearAshes"), player, fetch.ashes)
	end
	if fetch.ore ~= nil and playerObj:getVehicle() == nil then
		addGetUpOption(context, getText("ContextMenu_Remove_Ore"), worldobjects, on("onRemoveGroundCoverItemHammerOrPickAxe"), player,
			fetch.ore)
	end
	if fetch.trap ~= nil and fetch.trap:getItem() ~= nil then doTrapMenu(player, worldobjects, test, context) end
	local picked = IsoObjectPicker.Instance:PickCorpse(x, y)
	if picked ~= nil and picked:isAnimal() then fetch.animalbody = picked end
	if playerObj:getVehicle() == nil and fetch.animalbody ~= nil then
		call("AnimalContextMenu", "doAnimalBodyMenu", context, player, fetch.animalbody)
	end
	doPadLockMenu(fetch, player, worldobjects, test, playerInv, context)
	if fetch.canBeWaterPiped ~= nil then doWaterPipeMenu(player, worldobjects, test, fetch.canBeWaterPiped, context, playerInv) end
	if playerObj:getVehicle() == nil and fetch.groundType ~= nil and fetch.groundType.sand ~= nil
		and playerObj:isRecipeActuallyKnown("MakeChum") then
		doCreateChumOptions(context, playerObj, fetch.groundSquare)
	end
	local ropeSquare = fetch.sheetRopeSquare
	if ropeSquare ~= nil and playerObj:canClimbSheetRope(ropeSquare) and playerObj:getPerkLevel(Perks.Strength) >= 0 then
		addGetUpOption(context, getText("ContextMenu_Climb_Sheet_Rope"), worldobjects, on("onClimbSheetRope"), ropeSquare, false, player)
	end
	local ladderSquare = fetch.ladder_square
	if ladderSquare ~= nil then
		local icon = getTexture("media/ui/Ladder_Icon.png")
		local ladder = playerObj:getClimbLadderDown(ladderSquare)
		if ladder ~= nil then
			addGetUpOption(context, getText("ContextMenu_Climb_Down_Ladder"), ladderSquare, on("onClimbLadder"), true, playerObj,
				ladder).iconTexture = icon
		end
		ladder = playerObj:getClimbLadder(ladderSquare)
		if ladder ~= nil then
			addGetUpOption(context, getText("ContextMenu_Climb_Ladder"), ladderSquare, on("onClimbLadder"), false, playerObj,
				ladder).iconTexture = icon
		end
	end
	for _, object in pairs(fetch.fluidcontainer) do
		if instanceof(object, "IsoFeedingTrough") then object = object:getMasterTrough() end
		if object ~= nil and not instanceof(object, "IsoWorldInventoryObject") then
			local menu = doFluidContainerMenu(context, object, player, playerObj, worldobjects)
			addFluidFromItem(fetch, test, menu, object, worldobjects, playerObj, playerInv)
			if object:hasComponent(ComponentType.ContextMenuConfig) then doContextConfigOptions(menu, object, playerObj) end
		end
	end
	local combo, storeWater = fetch.comboWasherDryer, fetch.storeWater
	doWashClothingOrYourselfMenu(fetch, player, worldobjects, storeWater, fetch.fluidcontainer, context, fetch.clothingWasher, combo, playerObj)
	if isEmpty(storeWater) and combo ~= nil then toggleComboWasherDryer(context, playerObj, combo, true) end
	call("ISFeedingTroughMenu", "OnFillWorldObjectContextMenu", player, context, worldobjects, test)
	local barrel = fetch.rainCollectorBarrel
	if barrel ~= nil and not containsValue(fetch.fluidcontainer, barrel) then
		addFluidFromItem(fetch, test, context, barrel, worldobjects, playerObj, playerInv)
	end
	local worldItem = fetch.worldItem
	if worldItem ~= nil and worldItem:getItem() ~= nil and worldItem:getFluidCapacity() > 0
		and not containsValue(fetch.fluidcontainer, worldItem) then
		addFluidFromItem(fetch, test, context, worldItem, worldobjects, playerObj, playerInv)
	end
	local dryer = fetch.clothingDryer
	if dryer ~= nil then onWashingDryer(getMoveableDisplayName(dryer), context, dryer, playerObj, worldobjects) end
	doStoveOption(fetch, test, context, player, playerObj)
	doPlugOption(fetch, test, context, player, playerObj)
	if fetch.bed ~= nil or playerObj:getStats():get(CharacterStat.FATIGUE) > J.float(0.9) then
		doBedMenu(player, test, context, fetch.bed, playerObj)
	end
	if call(M, "doLightSwitchOption", test, context, player) then return true end
	doTreeMenu(fetch, context, worldobjects, test, playerObj, playerInv)
	if clickedSquare ~= nil then doFishingMenu(fetch, worldobjects, test, context, playerObj, clickedSquare, player, playerInv) end
	doFuelMenu(fetch, player, test, context)
	local clickedPlayer = fetch.clickedPlayer
	if clickedPlayer ~= nil and clickedPlayer ~= playerObj then doClickedPlayerMenu(worldobjects, test, playerObj, clickedPlayer, context) end
	doCleaningMenu(fetch, player, worldobjects, test, playerObj, context)
	return false
end

-- NOT PORTED: the reports of the debug mode (Core.debug, the sandbox's script name spam): health, tile, room, seed, loot.
function L.createMenuEntries(fetch, context, player, worldobjects, x, y, test)
	local playerObj = getSpecificPlayer(player)
	local playerInv = playerObj:getInventory()
	local clickedSquare = fetch.clickedSquare
	local allObjects = getAllObjects(worldobjects)
	local copy = copyTable(worldobjects)
	call("DebugContextMenu", "doDebugMenu", player, context, copy, test)
	table.wipe(copy)
	local allowInteract = fetch.safehouseAllowInteract or false
	if allowInteract and interactEntries(fetch, context, player, worldobjects, x, y, test, allObjects, playerObj, playerInv, clickedSquare) then
		return true
	end

	local safehouse = fetch.safehouse
	if safehouse ~= nil and safehouse:playerAllowed(playerObj) then
		if test then return true end
		addOption(context, getText("ContextMenu_ViewSafehouse"), worldobjects, on("onViewSafeHouse"), safehouse, playerObj)
	end
	if not fetch.safehouseAllowLoot then
		local text = getText("ContextMenu_NoSafehousePermissionObjects")
		addOption(context, text, nil, nil).notAvailable = true
		call("HaloTextHelper", "addBadText", playerObj, text)
	end
	if safehouse == nil and clickedSquare ~= nil and clickedSquare:getBuilding() ~= nil and clickedSquare:getBuilding():getDef() ~= nil then
		local reason = SafeHouse.canBeSafehouse(clickedSquare, playerObj)
		if reason ~= nil then
			if test then return true end
			local option = addOption(context, getText("ContextMenu_SafehouseClaim"), worldobjects, on("onTakeSafeHouse"), clickedSquare, player)
			if reason ~= "" then
				forbid(option, reason)
				W.setVisible(option.toolTip, false)
			end
		end
	end
	if allowInteract then
		if fetch.clickedAnimals ~= nil and not isEmpty(fetch.clickedAnimals) then
			triggerEvent("OnClickedAnimalForContext", player, context, fetch.clickedAnimals, test)
		end
		if fetch.animaltrack ~= nil then call("ISAnimalTracksMenu", "handleIsoTracks", context, fetch.animaltrack, playerObj) end
	end
	if SafeHouse.isSafehouseAllowClaimWar(safehouse, playerObj) then
		addOption(context, getText("ContextMenu_WarClaim"), worldobjects, on("onClaimWar"), safehouse:getOnlineID(), playerObj:getUsername())
	end
	if fetch.animalZone ~= nil then call("AnimalContextMenu", "doDesignationZoneMenu", context, fetch.animalZone, playerObj) end

	if allowInteract and playerObj:getVehicle() == nil then
		if test then return true end
		local function inHandOrBag(tag)
			local item, hand = playerInv:getFirstEvalRecurse(whole(tag)), playerObj:getPrimaryHandItem()
			if hand ~= nil and not hand:isBroken() and hand:hasTag(tag) then return hand end
			return item
		end
		local rakedung, shovel = inHandOrBag(ItemTag.TAKE_DUNG), inHandOrBag(ItemTag.DIG_GRAVE)
		local graves = fetch.graves
		if shovel ~= nil then doShovelAndRackMenu(player, worldobjects, test, context, shovel, rakedung, playerObj, graves) end
		local hand = playerObj:getPrimaryHandItem()
		if graves ~= nil and not isGraveFullOfCorpses(graves)
			and (playerObj:isGrappling() or hand ~= nil and hand:hasTag(ItemTag.ANIMAL_CORPSE)) then
			doBuryCorpseMenu(player, test, graves, context, playerObj)
		end
		if rakedung ~= nil and rakedung ~= shovel then
			local rakeOption = addOption(context, getText("ContextMenu_Rake"), worldobjects, nil)
			local menu = getNew(context)
			addSubMenu(rakeOption, menu)
			addGetUpOption(menu, getText("ContextMenu_RakeDung"), playerObj, on("onRakeDung"), rakedung)
		end
		doGardeningSubmenu(context, worldobjects, playerObj, fetch, test)
		call("ISDisassembleMenu", "createMenu", allObjects, context, playerObj)
		doDestroyMenu(worldobjects, playerInv, context, playerObj)
	end
	if playerObj:getVehicle() == nil and not playerObj:isSitOnGround() and not playerObj:isSittingOnFurniture() then
		if test then return true end
		addOption(context, getText("ContextMenu_SitGround"), player, on("onSitOnGround"))
	end
	if playerObj:getVehicle() == nil then
		if test then return true end
		addGetUpOption(context, getText("ContextMenu_Walk_to"), worldobjects, on("onWalkTo"), fetch.item, player)
	end
	return false
end

return L
