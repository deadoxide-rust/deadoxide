-- luaexercise: the numbers behind the exercise window (BodyDamage.Fitness, IsoPlayer.setFitnessSpeed, the calendar and
-- ISFitnessAction), run by the original game and by the port on the same saved player (LuaItemsProbe). Every line goes
-- through emit(); a call that fails prints ERR on both sides (its message is not compared).
local p = getSpecificPlayer(0)
local f = p:getFitness()
local parts = { "arms", "legs", "chest", "abs", "arms,chest", "legs,arms", "none", "" }
local exercises = { "squats", "pushups", "situp", "burpees", "barbellcurl", "dumbbellpress", "bicepscurl" }

local function text(v)
    if type(v) == "number" then return string.format("%.7f", v) end
    return tostring(v)
end
local function try(label, g)
    local ok, v = pcall(g)
    emit(label .. " = " .. (ok and text(v) or "ERR"))
end
local function state(label)
    local out = label .. " end=" .. text(p:getStats():get(CharacterStat.ENDURANCE)) .. " str=" .. text(p:getXp():getXP(Perks.Strength))
        .. "/" .. p:getPerkLevel(Perks.Strength) .. " fit=" .. text(p:getXp():getXP(Perks.Fitness)) .. "/" .. p:getPerkLevel(Perks.Fitness)
        .. " going=" .. tostring(f:onGoingStiffness())
    for _, e in ipairs(exercises) do out = out .. " " .. text(f:getRegularity(e)) end
    for _, b in ipairs(parts) do out = out .. " " .. text(f:getCurrentExeStiffnessTimer(b)) .. "/" .. text(f:getCurrentExeStiffnessInc(b)) end
    emit(out)
end
local function pain(label)
    local out = label
    local list = p:getBodyDamage():getBodyParts()
    for i = 0, list:size() - 1 do out = out .. " " .. text(list:get(i):getStiffness()) end
    emit(out)
end
local function speed(label)
    p:setFitnessSpeed()
    emit(label .. " speed=" .. p:getVariableString("FitnessSpeed") .. " struggle=" .. tostring(p:getVariableBoolean("FitnessStruggle")))
end

emit("== loaded")
try("repeat without an exercise", function() return f:exerciseRepeat() end)
f:init()
f:resetValues()
state("start")
speed("start")
local time = getGameTime()
-- the original's calendar is in the computer's time zone and keeps the seconds of its creation: only differences
local function millis() return time:getCalender():getTimeInMillis() end
local hour, day, from = time:getTimeOfDay(), time:getDay(), millis()
time:setTimeOfDay(hour + 0.51)
emit("half an hour " .. string.format("%.0f", millis() - from))
time:setDay(day + 3)
emit("three days " .. string.format("%.0f", millis() - from) .. " " .. time:getYear() .. "/" .. time:getMonth() .. "/" .. time:getDay())
time:setDay(day)
time:setTimeOfDay(hour)
try("unknown exercise", function() f:setCurrentExercise("swimming") return f:getCurrentExe() end)
try("no exercise", function() f:setCurrentExercise(nil) return f:getCurrentExe() end)
try("regularity of nil", function() return f:getRegularity(nil) end)
try("stiffness of nil", function() return f:getCurrentExeStiffnessInc(nil) end)

for _, e in ipairs(exercises) do
    f:setCurrentExercise(e)
    emit(e .. " set " .. tostring(f:getCurrentExe() ~= nil))
    for i = 1, 25 do f:exerciseRepeat() if i % 12 == 1 then state(e .. " " .. i) end end
end

-- the action as the window makes it
local data = FitnessExercises.exercisesType.burpees
local a = ISFitnessAction:new(p, "burpees", 20, data, data.type)
emit("action " .. string.format("%.0f", a.endMS - a.startMS) .. " " .. a.maxTime .. " " .. a.caloriesModifier .. " " .. tostring(a:isValid()) .. " " .. tostring(a:isValidStart()))
for i = 1, 40 do a:exeLooped() end
emit("reps " .. a.repnb)
state("after the action")
speed("tired")

-- three days, ten minutes at a time: the stiffness comes after twelve hours, the regularity falls after a day
pain("before")
for i = 1, 6 * 24 * 3 do
    local t = time:getTimeOfDay() + 1 / 6
    if t >= 24 then
        t = t - 24
        time:setDay(time:getDay() + 1)
    end
    time:setTimeOfDay(t)
    f:update()
    if i % 36 == 0 then
        state("step " .. i)
        pain("pain " .. i)
    end
end
f:removeStiffnessValue("legs")
state("legs removed")
f:resetValues()
state("reset")

-- a regular athlete
for i = 1, 300 do f:exerciseRepeat() end
state("athlete")
p:getStats():set(CharacterStat.ENDURANCE, 1)
speed("rested")
