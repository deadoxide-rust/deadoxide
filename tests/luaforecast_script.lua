-- The radio's weather channel: the texts ISWeatherChannel.lua makes of the forecast. The weather is drawn at random, so
-- every number is written as #.
local function try(name, f)
    local ok, v = pcall(f)
    emit(name .. " " .. tostring(ok) .. " " .. (tostring(v):gsub("%-?%d+%.?%d*", "#")))
end
local f = getClimateManager():getClimateForecaster()
for _, day in ipairs({ 0, 1, 2, 7 }) do
    local d = f:getForecast(day)
    for kind = 1, 5 do
        try("day " .. day .. " text " .. kind, function() return type(WeatherChannel.GetForecastString(kind, d)) end)
    end
end
try("temperature", function() return WeatherChannel.GetForecastString(1, f:getForecast()) end)
try("degrees", function() return Temperature.getTemperatureString(21.26) end)
try("exact", function() return Temperature.getTemperatureString(21.26) == "21.3 \194\176C" or Temperature.getTemperatureString(21.26) end)
try("angle", function() return ClimateManager.getWindAngleString(100) .. ClimateManager.getWindAngleString(400) end)
try("speed", function() return ClimateManager.ToKph(0.5) == 60 and ClimateManager.ToMph(1) > 74.56 end)
try("none", function() return f:getForecast(30) end)
try("list", function() return f:getForecasts():size() == 40 end)
try("same day", function() return f:getForecast():getIndexOffset() == 0 and f:getForecasts():get(10):getIndexOffset() == 0 end)
try("first weather", function() return f:getDaysTillFirstWeather() >= -1 end)
local gt = getGameTime()
try("helicopter", function() return gt:getHelicopterDay1() == gt:getHelicopterDay() and gt:getHelicopterEndHour() > gt:getHelicopterStartHour() end)
try("helicopter clamps", function()
    gt:setHelicopterDay(-3) gt:setHelicopterStartHour(30) gt:setHelicopterEndHour(-1)
    return gt:getHelicopterDay() == 0 and gt:getHelicopterStartHour() == 24 and gt:getHelicopterEndHour() == 0
end)
for _, away in ipairs({ 0, 1 }) do
    try("broadcast " .. away, function()
        gt:setHelicopterDay(gt:getNightsSurvived() + away)
        local bc = WeatherChannel.CreateBroadcast(gt)
        local choppah = false
        for i = 0, bc:getLines():size() - 1 do
            if bc:getLines():get(i):getText():find("Air Activity") then choppah = true end
        end
        return tostring(bc:getLines():size() > 3) .. " " .. tostring(choppah)
    end)
end
luaticksDone = true
