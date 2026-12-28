# Furrows, seeds, water and the ten-minute step of the farming system over two weeks: tests/luafarming_script.lua. No probe,
# as luadoors: the plants need the loaded world of the real game, so the original's answer was captured in its own window
# and only its sha256 is kept. PZ_DOORS_SAVE: the save it was captured on, made before the original ran.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luafarming; then
  luafarming_golden=tests/golden/engine/luafarming.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luafarming: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luafarming; mkdir -p target/oracle/luafarming/Saves/Sandbox/saved-player
    ./target/release/pz-dump luadoors "$ROOT" target/oracle/luafarming "$PZ_DOORS_SAVE" tests/luafarming_script.lua 2>target/oracle/luafarming.rust.err \
      | sed -n '/^== loaded/,$p' >target/oracle/luafarming.rust.txt
    if [ ! -f $luafarming_golden ]; then
      echo "FAIL luafarming: no captured answer yet"; fail=1
    elif [ "$(sha256sum <target/oracle/luafarming.rust.txt | cut -d' ' -f1)" = "$(cat $luafarming_golden)" ]; then
      echo "OK   luafarming: $(wc -l <target/oracle/luafarming.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luafarming: not the captured answer"; fail=1
    fi
  fi
fi
