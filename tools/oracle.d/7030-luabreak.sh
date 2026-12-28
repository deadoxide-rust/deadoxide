# An item that breaks and its OnBreak script, held, in a bag and on the ground, with the pieces it leaves:
# tests/luabreak_script.lua on the same saved player in the original and in a client session.
if sel luabreak && gl_agent luabreak; then
  luabreak_backup=$(mktemp -d "$HERE/target/oracle/luabreak-backup.XXXXXX")
  if [ -n "$luabreak_backup" ] && cp -R "$PZ_SAVE/." "$luabreak_backup/"; then
    luabreak_input=$luabreak_backup
    [ "$OS" = windows ] && luabreak_input=$(cygpath -m "$luabreak_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luabreak LuaItemsProbe "$luabreak_input" "$HERE_J/tests/luabreak_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luabreak_backup"
  else
    echo "FAIL luabreak (save backup)"
    fail=1
  fi
fi
