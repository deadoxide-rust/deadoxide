# What Lua does to a player's items (ItemContainer, the hands): the same script on the same saved player in the original
# and in a client session. The probe writes the player it tests into its scratch copy of PZ_SAVE's players.db.
if sel luaitems && gl_agent luaitems; then
  luaitems_backup=$(mktemp -d "$HERE/target/oracle/luaitems-backup.XXXXXX")
  if [ -n "$luaitems_backup" ] && cp -R "$PZ_SAVE/." "$luaitems_backup/"; then
    luaitems_input=$luaitems_backup
    [ "$OS" = windows ] && luaitems_input=$(cygpath -m "$luaitems_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luaitems LuaItemsProbe "$luaitems_input" "$HERE_J/tests/luaitems_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luaitems_backup"
  else
    echo "FAIL luaitems (save backup)"
    fail=1
  fi
fi
