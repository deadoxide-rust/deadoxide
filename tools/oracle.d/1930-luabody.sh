# What the character window reads of a hurt, dressed, trained player: the same script (tests/luabody_script.lua) on the same
# saved player in the original and in a client session. LuaItemsProbe hurts and dresses the player before it saves it.
if sel luabody && gl_agent luabody; then
  luabody_backup=$(mktemp -d "$HERE/target/oracle/luabody-backup.XXXXXX")
  if [ -n "$luabody_backup" ] && cp -R "$PZ_SAVE/." "$luabody_backup/"; then
    luabody_input=$luabody_backup
    [ "$OS" = windows ] && luabody_input=$(cygpath -m "$luabody_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case luabody LuaItemsProbe "$luabody_input" "$HERE_J/tests/luabody_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$luabody_backup"
  else
    echo "FAIL luabody (save backup)"
    fail=1
  fi
fi
