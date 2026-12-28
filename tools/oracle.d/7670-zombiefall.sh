# zombiefall: a zombie of the ORIGINAL (ZombieAiProbe `drop=`, `fake=`) that falls from a height (IsoGameCharacter.updateFalling,
# DoLand, IsoZombie.handleLandingImpact, ZombieFallingState) and one that pretends to be dead (FakeDeadZombieState,
# FakeDeadAttackState), drawn (a ragdoll) and not
sel zombiefall && server_case zombiefall ZombieAiProbe \
  "zai:41:200:6.0:0:none:drop=20,1.0" "zai:42:300:3.0:0:force:drop=20,2.0" "zai:43:300:3.0:0:force:drop=20,3.0" \
  "zai:44:300:3.0:0:force:drop=20,5.0" "zai:45:300:3.0:0:force:ragdoll=1:drop=20,2.0" "zai:46:300:3.0:0:force:ragdoll=1:drop=20,4.0" \
  "zai:47:300:6.0:0:none:fake=20" "zai:48:300:1.0:0:force:fake=20" "zai:49:300:1.0:0:force:ragdoll=1:fake=20"
