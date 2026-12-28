# The crafting window (ISHandcraftWindow), its recipes, their inputs, the crafting itself and the history: the same script
# (tests/luacraft_script.lua) on the same saved player in the original and in a client session. LuaItemsProbe packs the materials.
if sel luacraft && gl_agent luacraft; then
  luacraft_backup=$(mktemp -d "$HERE/target/oracle/luacraft-backup.XXXXXX")
  if [ -n "$luacraft_backup" ] && cp -R "$PZ_SAVE/." "$luacraft_backup/"; then
    luacraft_input=$luacraft_backup
    [ "$OS" = windows ] && luacraft_input=$(cygpath -m "$luacraft_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luacraft LuaItemsProbe "$luacraft_input" "$HERE_J/tests/luacraft_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luacraft_backup"
  else
    echo "FAIL luacraft (save backup)"
    fail=1
  fi
fi
