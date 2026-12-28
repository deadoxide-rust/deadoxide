# The right-click menu of every square around the player: its options, submenus and tooltips, as the game's own Lua
# makes them (tests/luamenu_script.lua). No probe: as for `luadoors`, the original's answer was captured in its own window
# (42.23, 2026-12-24) and only its sha256 is kept. PZ_DOORS_SAVE: the same save as there.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luamenu; then
  luamenu_golden=tests/golden/engine/luamenu.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luamenu: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luamenu; mkdir -p target/oracle/luamenu/Saves/Sandbox/saved-player
    ./target/release/pz-dump luamenu "$ROOT" target/oracle/luamenu "$PZ_DOORS_SAVE" tests/luamenu_script.lua 2>target/oracle/luamenu.rust.err \
      | sed -n '/^player /,$p' >target/oracle/luamenu.rust.txt
    if [ "$(sha256sum <target/oracle/luamenu.rust.txt | cut -d' ' -f1)" = "$(cat $luamenu_golden)" ]; then
      echo "OK   luamenu: $(wc -l <target/oracle/luamenu.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luamenu: not the captured answer"; fail=1
    fi
  fi
fi
