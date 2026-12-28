# The global object systems (campfires, crops, rain barrels, traps, troughs) with the game's Lua on both sides, their
# messages and gos_*.bin; SpawnPoints.initSinglePlayer; FishSchoolManager and fishingData.bin. PZ_SAVE as in luaitems.
if sel worldsystems && gl_agent worldsystems; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== systems$/{/^== systems$/!d}'
  worldsystems_input=$PZ_SAVE
  [ "$OS" = windows ] && worldsystems_input=$(cygpath -m "$PZ_SAVE")
  game_case worldsystems WorldSystemsProbe "$worldsystems_input" "$HERE_J/tests/worldsystems_script.lua"
  jvm_agent=
  rust_filter=
fi
