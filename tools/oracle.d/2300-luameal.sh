# What pills, drinks and the foods that leave something behind do to the player: the same script (tests/luameal_script.lua) on
# the same saved player in the original and in a client session. LuaItemsProbe packs the items.
if sel luameal && gl_agent luameal; then
  luameal_backup=$(mktemp -d "$HERE/target/oracle/luameal-backup.XXXXXX")
  if [ -n "$luameal_backup" ] && cp -R "$PZ_SAVE/." "$luameal_backup/"; then
    luameal_input=$luameal_backup
    [ "$OS" = windows ] && luameal_input=$(cygpath -m "$luameal_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luameal LuaItemsProbe "$luameal_input" "$HERE_J/tests/luameal_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luameal_backup"
  else
    echo "FAIL luameal (save backup)"
    fail=1
  fi
fi
