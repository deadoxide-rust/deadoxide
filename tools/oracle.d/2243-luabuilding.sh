# A floor laid above a square, erosion switched off, a tree and a generator constructed: tests/luabuilding_script.lua. No probe, as
# luafarming: the original's answer was captured in its own window and only its sha256 is kept.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luabuilding; then
  luabuilding_golden=tests/golden/engine/luabuilding.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luabuilding: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luabuilding; mkdir -p target/oracle/luabuilding/Saves/Sandbox/saved-player
    ./target/release/pz-dump luadoors "$ROOT" target/oracle/luabuilding "$PZ_DOORS_SAVE" tests/luabuilding_script.lua 2>target/oracle/luabuilding.rust.err \
      | sed -n '/^== loaded/,$p' >target/oracle/luabuilding.rust.txt
    if [ ! -f $luabuilding_golden ]; then
      echo "FAIL luabuilding: no captured answer yet"; fail=1
    elif [ "$(sha256sum <target/oracle/luabuilding.rust.txt | cut -d' ' -f1)" = "$(cat $luabuilding_golden)" ]; then
      echo "OK   luabuilding: $(wc -l <target/oracle/luabuilding.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luabuilding: not the captured answer"; fail=1
    fi
  fi
fi
