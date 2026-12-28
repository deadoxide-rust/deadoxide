# the ORIGINAL zombie AI run headless in single-player mode (ZombieAiProbe: GameServer.server false, one player stand-in,
# zai:<seed>:<ticks>:<dx>:<dy>:<force|none>): the idle/face-target/lunge/attack/path-find/walk-toward states per tick with
# the animation variables, the draws and the angles; the first 24 scenarios end before the deferred (animation root) movement
# starts, the rest walk and lunge by it (E65a: keyframe root motion, collision, separate) and `zsq` prints the collide, path
# and vision matrices of the loaded squares
sel zombieai && server_case zombieai ZombieAiProbe \
  "zai:12345:200:0.6:0:force" "zai:1:60:0.6:0:force" "zai:2:60:0.6:0:force" "zai:3:60:0.6:0:force" \
  "zai:4:60:0.6:0:force" "zai:1:9:0:0.6:force" "zai:2:9:-0.6:0:force" "zai:3:9:0:-0.6:force" "zai:4:9:0.6:0.6:force" \
  "zai:5:9:2.0:0:force" "zai:6:9:0:2.0:force" "zai:7:9:-2.0:0:force" "zai:8:9:0:-2.0:force" "zai:9:9:3.0:0:force" \
  "zai:5:60:-1.0:-1.0:force" "zai:6:60:-2.0:2.0:force" "zai:12345:60:5.0:5.0:force" "zai:12345:2000:3.0:0:none" \
  "zai:7:2000:3.0:0:none" "zai:2:2000:3.0:0:none" "zai:12:2200:3.0:0:none" "zai:3:1389:3.0:0:none" \
  "zai:1:2269:3.0:0:none" "zai:9:1774:3.0:0:none" "zsq" \
  "zai:12345:200:2.0:0:force" "zai:1:200:0:2.0:force" "zai:2:200:-2.0:0:force" "zai:3:200:0:-2.0:force" \
  "zai:4:300:3.0:3.0:force" "zai:5:300:-3.0:1.0:force" "zai:12345:400:5.0:5.0:force" \
  "zai:3:3000:3.0:0:none" "zai:1:3000:3.0:0:none" "zai:9:3000:3.0:0:none" \
  "zai:6:300:-0.7:0:force" "zai:7:300:0.45:0.2:force" "zai:10:400:1.0:1.0:force" "zai:13:400:4.0:-3.0:force" \
  "zai:10:300:0.3:0.3:force" "zai:2:3000:3.0:0:none"
