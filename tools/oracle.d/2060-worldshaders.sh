# The GLSL every shader of the world gives the driver (a GL20 that only writes it down), its uniforms and texture units.
if sel worldshaders; then
  mkdir -p target/original-probe-glsource
  javac -nowarn -encoding UTF-8 -d target/original-probe-glsource tests/original_probe/glsource/org/lwjgl/opengl/GL20.java \
    && jar --create --file target/original-probe-glsource/glsource.jar -C target/original-probe-glsource org \
    || { echo "FAIL worldshaders (GL20)"; fail=1; }
  # relative to the game folder: $jvm_extra is split at spaces
  jvm_extra="-Xbootclasspath/a:$(basename "$HERE_J")/target/original-probe-glsource/glsource.jar"
  game_case worldshaders WorldShadersProbe
  jvm_extra=
fi
