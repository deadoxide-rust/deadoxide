# The world map's API objects V1 to V3 (UIWorldMapV1, V2, V3) and the styles of its layers (WorldMapStyleV1, V2): the same script
# (tests/luamapstyle_script.lua) in the original and in a client session. The map data (worldmap.xml) is not covered.
if sel luamapstyle && gl_agent luamapstyle; then
  luamapstyle_backup=$(mktemp -d "$HERE/target/oracle/luamapstyle-backup.XXXXXX")
  if [ -n "$luamapstyle_backup" ] && cp -R "$PZ_SAVE/." "$luamapstyle_backup/"; then
    luamapstyle_input=$luamapstyle_backup
    [ "$OS" = windows ] && luamapstyle_input=$(cygpath -m "$luamapstyle_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luamapstyle LuaItemsProbe "$luamapstyle_input" "$HERE_J/tests/luamapstyle_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luamapstyle_backup"
  else
    echo "FAIL luamapstyle (save backup)"
    fail=1
  fi
fi
