# The exercise window: BodyDamage.Fitness, the speed of the exercises, the calendar and ISFitnessAction. The same script
# (tests/luaexercise_script.lua) on the same saved player in the original and in a client session.
if sel luaexercise && gl_agent luaexercise; then
  luaexercise_backup=$(mktemp -d "$HERE/target/oracle/luaexercise-backup.XXXXXX")
  if [ -n "$luaexercise_backup" ] && cp -R "$PZ_SAVE/." "$luaexercise_backup/"; then
    luaexercise_input=$luaexercise_backup
    [ "$OS" = windows ] && luaexercise_input=$(cygpath -m "$luaexercise_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luaexercise LuaItemsProbe "$luaexercise_input" "$HERE_J/tests/luaexercise_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luaexercise_backup"
  else
    echo "FAIL luaexercise (save backup)"
    fail=1
  fi
fi
