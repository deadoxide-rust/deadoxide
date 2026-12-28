-- What ForageInitProbe.java and pz-dump forageinit run: forageSystem.init again on seeded generators, then what it left.
-- Tables print in `pairs` order: the order is part of the state (the loot rolls walk it).
-- A texture prints its name without the folder of a loose file (the install's own), and its size.
local function dump(path, v)
	if type(v) == "table" then
		for k, x in pairs(v) do dump(path .. "." .. tostring(k), x); end;
	elseif type(v) == "function" then
		emit(path .. "=function");
	elseif type(v) == "userdata" then
		emit(path .. "=texture:" .. v:getName():match("[^\\/]*$") .. " " .. v:getWidth() .. " " .. v:getHeight());
	else
		emit(path .. "=" .. type(v) .. ":" .. tostring(v));
	end;
end

-- the next numbers of RandStandard (SandboxOptions.randomWaterShut is `Rand.Next(60, 180)`) and of RandLua
local function draws(where)
	local options = getSandboxOptions();
	emit("draws " .. where .. " " .. options:randomWaterShut(7) .. " " .. options:randomWaterShut(8) .. " "
		.. ZombRand(1000000) .. " " .. ZombRand(1000000));
end

emit("== loaded");
local grid = getWorld():getMetaGrid();
emit("grid " .. grid:getMinX() .. " " .. grid:getMinY() .. " " .. grid:getMaxX() .. " " .. grid:getMaxY());
emit("puddles " .. getPuddlesManager():getPuddlesSize());

draws("before");
forageSystem.isInitialised = false;
forageSystem.init();
emit("initialised " .. tostring(forageSystem.isInitialised));
draws("after init");

emit("time " .. forageSystem.currentMonth .. " " .. forageSystem.currentTime .. " " .. forageSystem.currentWeather);
dump("skillDefs", forageSystem.skillDefs);
dump("catDefs", forageSystem.catDefs);
dump("zoneDefs", forageSystem.zoneDefs);
dump("itemDefs", forageSystem.itemDefs);
for zoneName, zone in pairs(forageSystem.lootTable) do
	emit("loot " .. zoneName .. " " .. tostring(zone.definition == forageSystem.zoneDefs[zoneName]));
	for catName, cat in pairs(zone.categories) do
		emit("loot " .. zoneName .. "." .. catName .. " " .. tostring(cat.definition == forageSystem.catDefs[catName])
			.. " " .. tostring(cat.zones == cat.definition.zones));
		for itemType, item in pairs(cat.items) do
			emit("loot " .. zoneName .. "." .. catName .. "." .. itemType .. " "
				.. tostring(item.definition == forageSystem.itemDefs[itemType]));
		end;
	end;
end;

-- the scripts and items the definitions were made from
for itemType in pairs(forageSystem.itemDefs) do
	local script = ScriptManager.instance:getItem(itemType);
	local icons = script:getIconsForTexture();
	local focus = "";
	for catName in pairs(forageSystem.catDefs) do
		if script:getForageFocusCategories():contains(catName) then focus = focus .. " " .. catName; end;
	end;
	emit("script " .. itemType .. " " .. tostring(script:getObsolete()) .. " " .. script:getIcon() .. " "
		.. (icons and icons:size() or "nil") .. " " .. script:getActualWeight() .. focus);
	local item = instanceItem(itemType);
	local texture = item:getTexture();
	emit("item " .. item:getFullType() .. " " .. (texture and texture:getName() or "nil"));
	draws(itemType);
end;
emit("missing " .. tostring(instanceItem("Base.NoSuchItem")) .. " " .. tostring(ScriptManager.instance:getItem("Base.NoSuchItem")));
draws("missing");

-- StringConfigOption.getSplitCSVList: spaces go, trailing empty pieces too
local option = getSandboxOptions():getOptionByName("WorldItemRemovalList");
for _, name in ipairs({ "Base.Hat", "Base.Glasses", "Base.NoSuchItem", "" }) do
	emit("csv " .. name .. " " .. tostring(option:getSplitCSVList():contains(name)));
end;
