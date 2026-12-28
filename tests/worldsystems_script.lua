-- Run three times (`phase` 1 to 3) with SinglePlayerServer.update and SinglePlayerClient.update in between.
local function show(v, depth)
	if type(v) == "table" then
		if depth > 2 then return "{...}" end
		local out = {}
		for k, w in pairs(v) do
			if type(w) ~= "function" and k ~= "luaSystem" and k ~= "__index" then
				table.insert(out, tostring(k) .. "=" .. show(w, depth + 1))
			end
		end
		return "{" .. table.concat(out, ",") .. "}"
	end
	if type(v) == "userdata" then return "java" end
	return type(v) .. ":" .. tostring(v)
end

local function objects(side, system)
	emit(side .. " " .. system:getName() .. " " .. system:getObjectCount())
	for i = 0, system:getObjectCount() - 1 do
		local o = system:getObjectByIndex(i)
		emit("  " .. o:getX() .. "," .. o:getY() .. "," .. o:getZ() .. " " .. show(o:getModData(), 0))
	end
end

local function all()
	for i = 0, SGlobalObjects.getSystemCount() - 1 do
		local s = SGlobalObjects.getSystemByIndex(i)
		objects("S", s)
		emit("  version " .. s:loadedWorldVersion() .. " state " .. show(s:getInitialStateForClient(), 0))
	end
	for i = 0, CGlobalObjects.getSystemCount() - 1 do objects("C", CGlobalObjects.getSystemByIndex(i)) end
end

local function list(system, l)
	local out = {}
	for i = 0, l:size() - 1 do
		local o = l:get(i)
		table.insert(out, o:getX() .. "," .. o:getY() .. "," .. o:getZ())
	end
	system:finishedWithList(l)
	return #out .. " " .. table.concat(out, " ")
end

local function near(system)
	for _, c in ipairs({ { 1300, 1460 }, { 1301, 1460 }, { 0, 0 } }) do
		emit("CHUNK " .. c[1] .. "," .. c[2] .. " " .. tostring(system:hasObjectsInChunk(c[1], c[2])) .. " "
			.. list(system, system:getObjectsInChunk(c[1], c[2])))
	end
	for _, p in ipairs({ { 10400, 11680, 0 }, { 10407, 11687, 0 }, { 10408, 11680, 0 }, { 10400, 11680, 1 } }) do
		emit("ADJACENT " .. p[1] .. "," .. p[2] .. "," .. p[3] .. " " .. list(system, system:getObjectsAdjacentTo(p[1], p[2], p[3])))
	end
end

local farming = SFarmingSystem.instance
local plants = CFarmingSystem.instance

if phase == 1 then
	all()
	-- what arrives at each side
	farming.OnClientCommand = function(self, command, player, args)
		emit("SERVER " .. command .. " " .. tostring(player == getSpecificPlayer(0)) .. " " .. show(args, 0))
	end
	plants.OnServerCommand = function(self, command, args) emit("CLIENT " .. command .. " " .. show(args, 0)) end
	for i, p in ipairs({ { 10400, 11680, 0 }, { 10401, 11681, 0 }, { 10400, 11680, 1 }, { 10407, 11687, 0 }, { 10408, 11680, 0 } }) do
		local o = farming.system:newObject(p[1], p[2], p[3])
		local plant = farming:newLuaObject(o)
		plant:initNew()
		plant.typeOfSeed = "Carrots"
		plant.nbOfGrow = i
		plant.health = 50 + i / 3
		plant.hasSeed = i % 2 == 0
		plant.unsaved = "not a key"
		farming:newLuaObjectOnClient(plant)
	end
	near(farming.system)
	emit("SAME " .. tostring(pcall(function() farming.system:newObject(10400, 11680, 0) end)))
	farming:sendCommand("hello", { a = 1, b = "two", c = { d = true } })
	plants:sendCommand(getSpecificPlayer(0), "water", { x = 10400, y = 11680, uses = 2.5 })
	objects("C", plants.system)
elseif phase == 2 then
	objects("C", plants.system)
	near(plants.system)
	local plant = farming:getLuaObjectAt(10401, 11681, 0)
	plant.nbOfGrow = 7
	plant.health = nil
	farming:updateLuaObjectOnClient(plant)
	farming.system:removeGlobalObjectOnClient(farming.system:getObjectAt(10400, 11680, 0))
	farming.system:removeObject(farming.system:getObjectAt(10400, 11680, 0))
	near(farming.system)
	farming.hoursElapsed = 1234
else
	all()
end
