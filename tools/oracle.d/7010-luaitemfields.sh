# The fields of items that Lua reads and sets (condition, ammunition, models, sounds, colours, guns, books, food), with AmmoType,
# ModelKey and WeaponReloadType: tests/luaitemfields_script.lua on the same saved player in the original and in a client session.
if sel luaitemfields && gl_agent luaitemfields; then
  luaitemfields_backup=$(mktemp -d "$HERE/target/oracle/luaitemfields-backup.XXXXXX")
  if [ -n "$luaitemfields_backup" ] && cp -R "$PZ_SAVE/." "$luaitemfields_backup/"; then
    luaitemfields_input=$luaitemfields_backup
    [ "$OS" = windows ] && luaitemfields_input=$(cygpath -m "$luaitemfields_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luaitemfields LuaItemsProbe "$luaitemfields_input" "$HERE_J/tests/luaitemfields_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luaitemfields_backup"
  else
    echo "FAIL luaitemfields (save backup)"
    fail=1
  fi
fi
