# GameWindow.save's own files: what the trackers, the Lua's world tables and the map symbols of a loaded save write back.
if sel gamesave && gl_agent gamesave; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== save$/{/^== save$/!d}'
  gamesave_input=$PZ_SAVE
  [ "$OS" = windows ] && gamesave_input=$(cygpath -m "$PZ_SAVE")
  game_case gamesave GameSaveProbe "$gamesave_input" "$HERE_J/tests/gamesave_script.lua"
  jvm_agent=
  rust_filter=
fi
