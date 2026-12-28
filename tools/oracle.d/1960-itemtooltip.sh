# The tooltip (InventoryItem.DoTooltip) and the icon (UIElement.DrawItemIcon) of one item of every script type and of a
# list of changed ones: the same script on the same saved player in the original and in a client session.
if sel itemtooltip && gl_agent itemtooltip; then
  itemtooltip_backup=$(mktemp -d "$HERE/target/oracle/itemtooltip-backup.XXXXXX")
  if [ -n "$itemtooltip_backup" ] && cp -R "$PZ_SAVE/." "$itemtooltip_backup/"; then
    itemtooltip_input=$itemtooltip_backup
    [ "$OS" = windows ] && itemtooltip_input=$(cygpath -m "$itemtooltip_backup")
    jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
    rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
    game_case itemtooltip ItemTooltipProbe "$itemtooltip_input" "$HERE_J/tests/itemtooltip_script.lua"
    jvm_agent=
    rust_filter=
    rm -rf "$itemtooltip_backup"
  else
    echo "FAIL itemtooltip (save backup)"
    fail=1
  fi
fi
