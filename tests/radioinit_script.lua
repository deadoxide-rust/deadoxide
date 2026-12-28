-- Run after each ZomboidRadio.Init (`phase` "saved", "new" and "months").
local radio = getZomboidRadio()
local media = radio:getRecordedMedia()
local manager = radio:getScriptManager()

local function line(l)
	return tostring(l:getText()) .. "|" .. l:getR() .. "|" .. l:getG() .. "|" .. l:getB() .. "|" .. l:getEffectsString() .. "|"
		.. tostring(l:isCustomAirTime()) .. "|" .. l:getAirTime()
end

local function channel(c)
	emit("CHANNEL " .. c:GetFrequency() .. " " .. c:GetName() .. " " .. tostring(c:GetCategory()) .. " tv " .. tostring(c:IsTv()) .. " vanilla "
		.. tostring(c:isVanilla()) .. " synced " .. tostring(c:isTimeSynced()) .. " loop " .. c:getCurrentScriptLoop() .. "/"
		.. c:getCurrentScriptMaxLoops() .. " air " .. c:getAirCounterMultiplier() .. " listening " .. tostring(c:GetPlayerIsListening())
		.. " last " .. tostring(c:getLastAiredLine()) .. " " .. tostring(c:getLastBroadcastID()) .. " guid " .. c:getGUID())
end

emit("== " .. phase .. " day " .. radio:getDaysSinceStart() .. " stamp " .. manager:getCurrentTimeStamp())
local channels = manager:getChannelsList()
for i = 0, channels:size() - 1 do channel(channels:get(i)) end
for _, f in ipairs({ 200, 93200, 98000, 1 }) do emit("NAME " .. f .. " " .. tostring(radio:getChannelName(f))) end
for i = 1, 5 do emit("FREQUENCY " .. radio:getRandomFrequency() .. " " .. radio:getRandomFrequency(200, 3000)) end

-- the media
local function show(d)
	emit("MEDIA " .. d:getIndex() .. " " .. d:getIndexForLua() .. " " .. d:getId() .. " " .. d:getCategory() .. " type " .. d:getMediaType() .. " spawning "
		.. d:getSpawning() .. " lines " .. d:getLineCount() .. " " .. d:getTranslatedItemDisplayName() .. " | "
		.. tostring(d:hasTitle()) .. " " .. tostring(d:getTitleEN()) .. " " .. tostring(d:getTranslatedTitle()) .. " | "
		.. tostring(d:hasSubTitle()) .. " " .. tostring(d:getSubtitleEN()) .. " " .. tostring(d:getTranslatedSubTitle()) .. " | "
		.. tostring(d:hasAuthor()) .. " " .. tostring(d:getAuthorEN()) .. " " .. tostring(d:getTranslatedAuthor()) .. " | "
		.. tostring(d:hasExtra()) .. " " .. tostring(d:getExtraEN()) .. " " .. tostring(d:getTranslatedExtra()))
	emit("SEEN " .. tostring(media:hasListenedToAll(getSpecificPlayer(0), d)) .. " " .. tostring(media:hasListenedToAll(nil, d)) .. " "
		.. tostring(media:getIndexForMediaData(d) == d:getIndex()))
end
local categories = media:getCategories()
for i = 0, categories:size() - 1 do
	local list = media:getAllMediaForCategory(categories:get(i))
	emit("CATEGORY " .. categories:get(i) .. " " .. list:size() .. " " .. RecordedMedia.getMediaTypeForCategory(categories:get(i)))
	for k = 0, list:size() - 1 do show(list:get(k)) end
end
for t = 0, 1 do
	local ok, list = pcall(function() return media:getAllMediaForType(t) end)
	emit("TYPE " .. t .. " " .. tostring(ok) .. " " .. (ok and list:size() or tostring(list)))
	for k = 0, (ok and list:size() or 0) - 1 do emit("  " .. list:get(k):getId()) end
end
if phase == "saved" then
	local list = media:getAllMediaForCategory("retail-vhs")
	for k = 0, list:size() - 1 do
		local d = list:get(k)
		for i = 0, d:getLineCount() - 1 do
			local l = d:getLine(i)
			emit("  " .. l:getTextGuid() .. "|" .. l:getTranslatedText() .. "|" .. l:getR() .. "|" .. l:getG() .. "|" .. l:getB() .. "|"
				.. tostring(l:getCodes()) .. "|" .. tostring(media:hasListenedToLine(getSpecificPlayer(0), l:getTextGuid())))
		end
	end
	emit("NOLINE " .. tostring(list:get(0):getLine(-1)) .. " " .. tostring(list:get(0):getLine(100000)))
end
for i = 1, 60 do
	for _, c in ipairs({ "CDs", "Retail-VHS", "Home-VHS" }) do
		local d = media:getRandomFromCategory(c)
		emit("RANDOM " .. c .. " " .. tostring(d and d:getId()))
	end
end
emit("RANDOM " .. tostring(media:getRandomFromCategory("nothing")) .. " " .. tostring(media:getMediaData("nothing")) .. " "
	.. tostring(pcall(function() return media:getMediaDataFromIndex(0) end)))
emit("AGAIN " .. tostring(media:register("CDs", media:getAllMediaForCategory("cds"):get(0):getId(), "x", 0)))

-- a channel and a broadcast from Lua
local own = DynamicRadioChannel.new("Mine", 90000, ChannelCategory.Bandit, "MINE-1")
own:setAirCounterMultiplier(99)
manager:AddChannel(own, false)
emit("FOUND " .. tostring(manager:getRadioChannel("MINE-1") == own) .. " " .. tostring(manager:getRadioChannel("none")) .. " "
	.. tostring(radio:getChannelName(90000)))
channel(own)
manager:AddChannel(DynamicRadioChannel.new("Refused", 90000, ChannelCategory.Radio, "MINE-2"), false)
channel(manager:getRadioChannel("MINE-1"))
manager:AddChannel(DynamicRadioChannel.new("Over", 90000, ChannelCategory.Television, "MINE-3"), true)
channel(manager:getRadioChannel("MINE-3"))
channel(own)
local bc = RadioBroadCast.new("GEN-1", -1, 7)
bc:AddRadioLine(RadioLine.new("one", 1, 0.5, 0.25))
bc:AddRadioLine(RadioLine.new(nil, 0.1, 0.2, 0.3, "BOR-1"))
bc:AddRadioLine(nil)
local timed = RadioLine.new("three", 0, 0, 0)
timed:setAirTime(2.5)
timed:setText("four")
bc:AddRadioLine(timed)
local three = manager:getRadioChannel("MINE-3")
three:setAiringBroadcast(bc)
emit("AIRING " .. tostring(three:getAiringBroadcast() == bc) .. " " .. bc:getID() .. " " .. bc:getStartStamp() .. " " .. bc:getEndStamp())
bc:setCurrentLineNumber(1)
emit("AT " .. bc:getCurrentLineNumber() .. " " .. bc:PeekNextLineText())
bc:setCurrentLineNumber(-3)
emit("AT " .. bc:getCurrentLineNumber() .. " " .. bc:PeekNextLineText())
local lines = bc:getLines()
for i = 0, lines:size() - 1 do emit("LINE " .. line(lines:get(i))) end
three:setAiringBroadcast(nil)
emit("AIRING " .. tostring(three:getAiringBroadcast()))
manager:RemoveChannel(90000)
emit("REMOVED " .. tostring(manager:getRadioChannel("MINE-3")) .. " " .. tostring(radio:getChannelName(90000)) .. " " .. three:GetName())

-- the static
for i = 1, 6 do emit("STATIC " .. radio:getRandomBzztFzzt() .. " " .. radio:computerize("Knox Event, 1993")) end
for _, v in ipairs({ 0, 20, 50, 85, 100 }) do
	emit("SCRAMBLE " .. radio:scrambleString("the [img=music] weather is fine today in Knox County", v, true, nil) .. " / "
		.. radio:scrambleString("the weather is fine today in Knox County", v, false, "~~"))
end
emit("IS " .. tostring(ZomboidRadio.isStaticSound("<bzzt>")) .. " " .. tostring(ZomboidRadio.isStaticSound("x")) .. " " .. tostring(ZomboidRadio.isStaticSound(nil)))
radio:setDisableBroadcasting(true)
radio:setDisableMediaLineLearning(true)
emit("FLAGS " .. tostring(radio:getDisableBroadcasting()) .. " " .. tostring(radio:getDisableMediaLineLearning()))
radio:setDisableBroadcasting(false)
radio:setDisableMediaLineLearning(false)
emit("LAST " .. ZombRand(1000000))
