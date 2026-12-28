# Compare the loaded player against an untouched backup. Java opens its own writable
# copy in game_case's scratch; the Rust side gets the backup as read-only input.
if sel saveplayer && gl_agent saveplayer; then
  saveplayer_backup=$(mktemp -d "$HERE/target/oracle/saveplayer-backup.XXXXXX")
  if [ -n "$saveplayer_backup" ] && cp -R "$PZ_SAVE/." "$saveplayer_backup/"; then
    saveplayer_input=$saveplayer_backup
    [ "$OS" = windows ] && saveplayer_input=$(cygpath -m "$saveplayer_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    game_case saveplayer SavePlayerProbe "$saveplayer_input"
    jvm_agent=
  else
    echo "FAIL saveplayer (save backup)"
    fail=1
  fi
fi
