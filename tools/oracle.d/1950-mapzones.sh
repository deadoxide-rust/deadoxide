# What the vanilla OnLoadMapZones handlers (metazoneHandler.lua, basements.lua) register through IsoWorld, IsoMetaGrid and
# BasementsV1, fired twice, then a script with zones over the map's edges: in the original client and in a session.
if sel mapzones && gl_agent mapzones; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  game_case mapzones MapZonesProbe "$HERE_J/tests/mapzones_script.lua"
  jvm_agent=
fi
