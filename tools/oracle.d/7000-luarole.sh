# zombie.characters.Role and what a singleplayer player answers about its role: the same script (tests/luarole_script.lua) on the
# same saved player in the original and in a client session.
if sel luarole && gl_agent luarole; then
  luarole_backup=$(mktemp -d "$HERE/target/oracle/luarole-backup.XXXXXX")
  if [ -n "$luarole_backup" ] && cp -R "$PZ_SAVE/." "$luarole_backup/"; then
    luarole_input=$luarole_backup
    [ "$OS" = windows ] && luarole_input=$(cygpath -m "$luarole_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luarole LuaItemsProbe "$luarole_input" "$HERE_J/tests/luarole_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luarole_backup"
  else
    echo "FAIL luarole (save backup)"
    fail=1
  fi
fi
