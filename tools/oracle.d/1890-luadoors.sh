# Doors, windows, curtains and switches around the player as Lua sees them, and what a door does when it is used:
# tests/luadoors_script.lua. No probe: the doors need the loaded world of the real game, so the original's answer was
# captured in its own window (42.23, 2026-12-22: the script in a mod, `emit` to a file, after "click to start") and
# only its sha256 is kept. PZ_DOORS_SAVE: a copy of the save it was captured on, made before the original ran.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luadoors; then
  luadoors_golden=tests/golden/engine/luadoors.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luadoors: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luadoors; mkdir -p target/oracle/luadoors/Saves/Sandbox/saved-player
    ./target/release/pz-dump luadoors "$ROOT" target/oracle/luadoors "$PZ_DOORS_SAVE" tests/luadoors_script.lua 2>target/oracle/luadoors.rust.err \
      | sed -n '/^player /,$p' >target/oracle/luadoors.rust.txt
    if [ "$(sha256sum <target/oracle/luadoors.rust.txt | cut -d' ' -f1)" = "$(cat $luadoors_golden)" ]; then
      echo "OK   luadoors: $(wc -l <target/oracle/luadoors.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luadoors: not the captured answer"; fail=1
    fi
  fi
fi
