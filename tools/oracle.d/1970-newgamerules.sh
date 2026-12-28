# The rules of a new game: SandboxVars into SandboxOptions and GameTime, GameTime.init's draws, ItemConfigurator.Preprocess's
# ids, the poisonous names, and a new character of every profession and trait (applyTraits, recipes, Fitness.init), then
# tests/newgamerules_script.lua on it: in the original and in a client session on the same save. PZ_SAVE as in luaitems.
if sel newgamerules && gl_agent newgamerules; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== rules$/{/^== rules$/!d}'
  newgamerules_input=$PZ_SAVE
  [ "$OS" = windows ] && newgamerules_input=$(cygpath -m "$PZ_SAVE")
  game_case newgamerules NewGameRulesProbe "$newgamerules_input" "$HERE_J/tests/newgamerules_script.lua"
  jvm_agent=
  rust_filter=
fi
