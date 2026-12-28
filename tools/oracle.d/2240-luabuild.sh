# The building window (ISBuildWindow): what the scripts can build (SpriteConfigManager), the recipes of the entities, BuildLogic with
# its inputs and the building's use of them: the same script on the same saved player in the original and in a client session.
if sel luabuild && gl_agent luabuild; then
  luabuild_backup=$(mktemp -d "$HERE/target/oracle/luabuild-backup.XXXXXX")
  if [ -n "$luabuild_backup" ] && cp -R "$PZ_SAVE/." "$luabuild_backup/"; then
    luabuild_input=$luabuild_backup
    [ "$OS" = windows ] && luabuild_input=$(cygpath -m "$luabuild_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luabuild LuaItemsProbe "$luabuild_input" "$HERE_J/tests/luacraft_build_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luabuild_backup"
  else
    echo "FAIL luabuild (save backup)"
    fail=1
  fi
fi
