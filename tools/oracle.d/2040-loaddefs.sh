# What a loading world makes once: AnimalDefinitions with the genome, VirtualZombieManager.init's zombie,
# GameEntityManager.Init with the save's meta entities, and AnimationPlayerRecorder's trigger file.
if sel loaddefs && gl_agent loaddefs; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== defs$/{/^== defs$/!d}'
  loaddefs_input=$PZ_SAVE
  [ "$OS" = windows ] && loaddefs_input=$(cygpath -m "$PZ_SAVE")
  game_case loaddefs LoadDefsProbe "$loaddefs_input" "$HERE_J/tests/loaddefs_script.lua" \
    "$HERE_J/tests/loaddefs_entities.txt"
  jvm_agent=
  rust_filter=
fi
