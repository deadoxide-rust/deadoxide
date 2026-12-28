# turning zombies of the attack, on the x86_64 JRE: the arm64 `libjassimp` gives some rotation keys one ulp off, so the
# arm64 JVM's `zai:363:900:0:-0.6:force:see=1` differs from the port in 10 lines (`look`, ticks 15-24) and the x86_64 one
# is byte-identical (`zombieattack` stays on the arm64 JVM)
sel zombieattackx && server_case_x86 zombieattackx ZombieAiProbe \
  "zai:363:900:0:-0.6:force:see=1" \
  "zai:371:700:0.5:0.5:force:see=1" \
  "zai:372:700:-0.5:-0.5:force:see=1" \
  "zai:373:700:0:0.7:force:see=1:hurt=40"
