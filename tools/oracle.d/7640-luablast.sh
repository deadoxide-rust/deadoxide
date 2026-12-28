# Sixty pipe bombs at the player's feet: which wounds IsoTrap.explosion -> BodyDamage.DamageFromWeapon leaves and on how many
# parts: tests/luablast_script.lua. As luafarming: the original's answer was captured in its own window and only its sha256
# is kept. PZ_DOORS_SAVE: the save it was captured on.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luablast; then
  luablast_golden=tests/golden/engine/luablast.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luablast: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luablast; mkdir -p target/oracle/luablast/Saves/Sandbox/saved-player
    ./target/release/pz-dump luadoors "$ROOT" target/oracle/luablast "$PZ_DOORS_SAVE" tests/luablast_script.lua 2>target/oracle/luablast.rust.err \
      | sed -n '/^== loaded/,$p' >target/oracle/luablast.rust.txt
    if [ ! -f $luablast_golden ]; then
      echo "FAIL luablast: no captured answer yet"; fail=1
    elif [ "$(sha256sum <target/oracle/luablast.rust.txt | cut -d' ' -f1)" = "$(cat $luablast_golden)" ]; then
      echo "OK   luablast: $(wc -l <target/oracle/luablast.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luablast: not the captured answer"; fail=1
    fi
  fi
fi
