# The animals over their Lua API: every type and breed as `new IsoAnimal` makes it (genes, disorders, size, stress, looks
# and what IsoAnimal.save writes), then its ages, the hours nobody saw it (updateStatsAway), milk, wool, hunger, health and
# the texts of the animal window: the same script on the same save and seeds in the original and in a client session.
# Not covered: anything that needs the animal in the world (behaviour, canBePregnant, walking, hutches, trailers, corpses, drawing).
if sel luaanimals && gl_agent luaanimals; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  jvm_extra=-Duser.timezone=UTC
  rust_filter='0,/^== loaded$/{/^== loaded$/!d}'
  luaanimals_input=$PZ_SAVE
  [ "$OS" = windows ] && luaanimals_input=$(cygpath -m "$PZ_SAVE")
  game_case luaanimals LuaAnimalsProbe "$luaanimals_input" "$HERE_J/tests/luaanimals_script.lua"
  jvm_agent=; jvm_extra=
  rust_filter=
fi
