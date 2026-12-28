# What Foraging/forageSystem.lua's `init` (the handler of OnLoadedMapZones) makes: its skill, category, zone and item
# definitions and the loot table, in `pairs` order, then instanceItem of every foraged type (its texture) and the next
# numbers of RandStandard and RandLua, which show the draws. The same script on the same save and seeds in the original
# and in a client session. PZ_SAVE as in luaitems.
if sel forageinit && gl_agent forageinit; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
  forageinit_input=$PZ_SAVE
  [ "$OS" = windows ] && forageinit_input=$(cygpath -m "$PZ_SAVE")
  game_case forageinit ForageInitProbe "$forageinit_input" "$HERE_J/tests/forageinit_script.lua"
  jvm_agent=
  rust_filter=
fi
