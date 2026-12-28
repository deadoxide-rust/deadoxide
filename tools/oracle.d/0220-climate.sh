# the original ClimateManager (with ClimateValues, ClimateForecaster, WeatherPeriod, ThunderStorm) stepped over simulated days
# inside the booted dedicated server; scenarios seed:year:month:day:hour:days[:options]: a summer week; spring storms with
# running thunder clouds; a winter blizzard; a tropical storm; then the sandbox options (Rain, ClimateCycle, FogCycle,
# DayNightCycle) and the game modes that change the weather
sel climate && server_case climate ClimateProbe 1984:1993:6:8:9.0:6 12:1995:2:10:6.0:4 8:1995:0:10:6.0:4 8:1995:5:5:6.0:5 \
  "5:1995:1:3:6.0:2:climate=6,fog=1" "5:1995:4:3:6.0:2:climate=3,fog=3,rain=5" "5:1995:4:3:6.0:2:climate=2,fog=2,rain=1" \
  "5:1995:5:3:6.0:2:climate=5" "5:1995:10:3:6.0:5:mode=Winter is Coming" "5:1995:5:3:6.0:3:mode=The Descending Fog" \
  "5:1995:7:3:6.0:2:mode=A Storm is Coming" "5:1995:5:3:6.0:1:daynight=2" "5:1995:5:3:6.0:1:daynight=3"
