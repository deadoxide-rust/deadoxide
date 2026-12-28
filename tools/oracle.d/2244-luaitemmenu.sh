# The inventory's right-click menu on 66 kinds of item, in the bag, in a hand and on the floor:
# tests/luaitemmenu_script.lua. No probe, as luafarming: the original's answer was captured in its own window and only
# its sha256 is kept, with the icons of 'Wear' masked: the colour of a garment is drawn at random.
PZ_DOORS_SAVE=${PZ_DOORS_SAVE:-target/compare/base}
if sel luaitemmenu; then
  luaitemmenu_golden=tests/golden/engine/luaitemmenu.windows.sha256
  if [ "$OS" != windows ] || [ ! -f "$PZ_DOORS_SAVE/map_ver.bin" ]; then
    echo "SKIP luaitemmenu: the save of the capture is not here (PZ_DOORS_SAVE)"
  else
    rm -rf target/oracle/luaitemmenu; mkdir -p target/oracle/luaitemmenu/Saves/Sandbox/saved-player
    ./target/release/pz-dump luaticks "$ROOT" target/oracle/luaitemmenu "$PZ_DOORS_SAVE" tests/luaitemmenu_script.lua 2>target/oracle/luaitemmenu.rust.err \
      | sed -n -e "/^  'Wear' /s/texture Item_[A-Za-z0-9_]*/texture (drawn at random)/" -e '/^player /,$p' >target/oracle/luaitemmenu.rust.txt
    if [ ! -f $luaitemmenu_golden ]; then
      echo "FAIL luaitemmenu: no captured answer yet"; fail=1
    elif [ "$(sha256sum <target/oracle/luaitemmenu.rust.txt | cut -d' ' -f1)" = "$(cat $luaitemmenu_golden)" ]; then
      echo "OK   luaitemmenu: $(wc -l <target/oracle/luaitemmenu.rust.txt | tr -d ' ') lines identical to the captured answer"
    else
      echo "FAIL luaitemmenu: not the captured answer"; fail=1
    fi
  fi
fi
