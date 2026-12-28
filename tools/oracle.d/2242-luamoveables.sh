# Furniture and a window picked up, placed again and broken: tests/luamoveables_script.lua. No probe, as
# luafarming: the original's answer was captured in its own window and only its sha256 is kept.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luamoveables; then
  luamoveables_golden=tests/golden/engine/luamoveables.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luamoveables: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luamoveables; mkdir -p target/oracle/luamoveables/Saves/Sandbox/saved-player
    ./target/release/pz-dump luadoors "$ROOT" target/oracle/luamoveables "$PZ_DOORS_SAVE" tests/luamoveables_script.lua 2>target/oracle/luamoveables.rust.err \
      | sed -n '/^== loaded/,$p' >target/oracle/luamoveables.rust.txt
    if [ ! -f $luamoveables_golden ]; then
      echo "FAIL luamoveables: no captured answer yet"; fail=1
    elif [ "$(sha256sum <target/oracle/luamoveables.rust.txt | cut -d' ' -f1)" = "$(cat $luamoveables_golden)" ]; then
      echo "OK   luamoveables: $(wc -l <target/oracle/luamoveables.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luamoveables: not the captured answer"; fail=1
    fi
  fi
fi
