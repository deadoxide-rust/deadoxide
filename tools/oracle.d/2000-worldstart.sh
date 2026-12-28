# The singletons IsoWorld.init starts: the window sprites of the tile definitions, the ClimateManager after its Lua
# event, GameTime.load and init, the snow of the first cell, the fog, the weather masks and 600 frames of the plants'
# wind. PZ_SAVE as in luaitems.
if sel worldstart && gl_agent worldstart; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== state$/{/^== state$/!d}'
  worldstart_input=$PZ_SAVE
  [ "$OS" = windows ] && worldstart_input=$(cygpath -m "$PZ_SAVE")
  game_case worldstart WorldStartProbe "$worldstart_input"
  jvm_agent=
  rust_filter=
fi
