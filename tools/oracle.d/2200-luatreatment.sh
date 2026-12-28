# The treatment menu of the Health tab and the timed actions it queues: the same script (tests/luatreatment_script.lua) on the
# same saved player in the original and in a client session, both generators on fixed seeds. LuaItemsProbe packs the medicine.
if sel luatreatment && gl_agent luatreatment; then
  luatreatment_backup=$(mktemp -d "$HERE/target/oracle/luatreatment-backup.XXXXXX")
  if [ -n "$luatreatment_backup" ] && cp -R "$PZ_SAVE/." "$luatreatment_backup/"; then
    luatreatment_input=$luatreatment_backup
    [ "$OS" = windows ] && luatreatment_input=$(cygpath -m "$luatreatment_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luatreatment LuaItemsProbe "$luatreatment_input" "$HERE_J/tests/luatreatment_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luatreatment_backup"
  else
    echo "FAIL luatreatment (save backup)"
    fail=1
  fi
fi
