# How a food warms, cooks, burns, ages, rots, freezes and thaws with the clock and its container: the same script
# (tests/luafood_script.lua) on the same saved player in the original and in a client session.
if sel luafood && gl_agent luafood; then
  luafood_backup=$(mktemp -d "$HERE/target/oracle/luafood-backup.XXXXXX")
  if [ -n "$luafood_backup" ] && cp -R "$PZ_SAVE/." "$luafood_backup/"; then
    luafood_input=$luafood_backup
    [ "$OS" = windows ] && luafood_input=$(cygpath -m "$luafood_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luafood LuaItemsProbe "$luafood_input" "$HERE_J/tests/luafood_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luafood_backup"
  else
    echo "FAIL luafood (save backup)"
    fail=1
  fi
fi
