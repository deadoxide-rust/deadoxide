# What Lua reads and changes of the tile sprites (IsoSpriteManager, IsoSprite, PropertyContainer, CustomTileProps.lua's
# loops) and of the erosion system (ErosionMain, its config and season): the same script on the same save in the original
# and in a client session. PZ_SAVE as in luaitems.
if sel luasprites && gl_agent luasprites; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
  luasprites_input=$PZ_SAVE
  [ "$OS" = windows ] && luasprites_input=$(cygpath -m "$PZ_SAVE")
  game_case luasprites LuaSpritesProbe "$luasprites_input" "$HERE_J/tests/luasprites_script.lua"
  jvm_agent=
  rust_filter=
fi
