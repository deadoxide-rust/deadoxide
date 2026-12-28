# FMODSoundEmitter, SoundManager, CharacterSoundEmitter and GameSounds with sound on: the ORIGINAL classes run over a
# recording stand-in of the native class (tests/original_probe/fmodstub, compiled into its own folder and put in front of
# the jar with -Xbootclasspath/a). 6000 random commands on three emitters (plays, stops, cues, parameters, playback
# states, time), then SoundManager (UI sounds, music, volumes, pause, listeners, world sounds, preview, a `file =` sound)
# and CharacterSoundEmitter; each command prints its result and every native call it made. The events and parameters come
# from the port's own bank reader (pz-dump fmodtable, proven against the real FMOD by the case fmodevents). Not covered:
# the emitter pool part of IsoWorld.update, the squares behind ParameterOcclusion (no square is loaded around the emitters).
soundemitter_case() {
  ./target/release/pz-dump fmodtable "$ROOT" >target/oracle/fmodtable.txt || { echo "FAIL $1 (fmodtable)"; fail=1; return; }
  mkdir -p target/fmod-stub
  javac -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/fmod-stub tests/original_probe/fmodstub/fmod/javafmodJNI.java \
    || { echo "FAIL $1 (javac stub)"; fail=1; return; }
  # relative to the game folder (where java starts): $jvm_extra is split at spaces
  jvm_extra="-Xbootclasspath/a:$(basename "$HERE")/target/fmod-stub"
  javac_cp="$HERE_J/target/fmod-stub$CPS$HERE_J/../projectzomboid.jar"
  server_case "$@"
  jvm_extra=; javac_cp=
}
sel soundemitter && soundemitter_case soundemitter SoundEmitterProbe "$HERE_J/target/oracle/fmodtable.txt" 6000
