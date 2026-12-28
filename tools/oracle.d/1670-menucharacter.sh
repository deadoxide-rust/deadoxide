# menucharacter: diagnostic; the headless Java probe has no initialized 3D model.
if [ "$want" = menucharacter ] && gl_agent menucharacter; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  game_case menucharacter MenuScreensProbe "$HERE_J/tests/menucharacter_script.txt" shared client
  jvm_agent=; jvm_extra=
fi
