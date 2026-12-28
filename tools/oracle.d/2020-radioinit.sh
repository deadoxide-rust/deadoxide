# ZomboidRadio.Init with the Lua handlers: recorded media, radio scripts, dynamic channels; the Lua API of both.
if sel radioinit && gl_agent radioinit; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== radio$/{/^== radio$/!d}'
  radioinit_input=$PZ_SAVE
  [ "$OS" = windows ] && radioinit_input=$(cygpath -m "$PZ_SAVE")
  game_case radioinit RadioInitProbe "$radioinit_input" "$HERE_J/tests/radioinit_script.lua"
  jvm_agent=
  rust_filter=
fi
