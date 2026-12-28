# What IsoWorld.init makes and keeps for a new world: the basements drawn from a seed and `map_basements.bin`,
# processZones, the breakable objects without ThumpSound, the annotated-map stashes, the persistent outfits and
# `z_outfits.bin`, the vehicle ids, then tests/newworldstate_script.lua over ModData, TemplateText and StashSystem.
# PZ_SAVE as in luaitems.
if sel newworldstate && gl_agent newworldstate; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== state$/{/^== state$/!d}'
  newworldstate_input=$PZ_SAVE
  [ "$OS" = windows ] && newworldstate_input=$(cygpath -m "$PZ_SAVE")
  game_case newworldstate NewWorldStateProbe "$newworldstate_input" "$HERE_J/tests/newworldstate_script.lua"
  jvm_agent=
  rust_filter=
fi
