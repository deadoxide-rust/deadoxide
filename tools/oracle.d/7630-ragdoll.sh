# ragdoll: a zombie of the ORIGINAL that is drawn (a model slot, so its bones move) with the game's own physics library around
# it (ZombieAiProbe `ragdoll=1`: the chunk block's shapes, three steps of 0.01 s before every tick) is shot in the chest,
# the head and a leg until it is a corpse in the pose it stopped in, and beaten with fists, a bat and an axe (which the
# original never answers with a ragdoll); per tick the controller (RagdollController) and the bits of every bone, against
# the port over tools/bullet_bridge
sel ragdoll && server_case ragdoll ZombieAiProbe \
  "zai:12345:150:1.5:0:force:ragdoll=1:shot=20,1,Base.Pistol" "zai:1:150:1.5:0:force:ragdoll=1:shot=20,2,Base.Pistol,0" \
  "zai:2:200:0.8:0:hit20,40,60,80@Base.BaseballBat:ragdoll=1" \
  "zai:12:500:1.0:0:hit20@Base.BareHands@1.0@c:ragdoll=1" "zai:100:400:1.0:0:hit20@Base.BaseballBat@100.0:ragdoll=1" \
  "zai:113:400:0.8:0.8:hit20@Base.Axe@100.0@c:ragdoll=1" "zai:3:400:3.0:0:force:ragdoll=1:shot=20,1,Base.Pistol,0" \
  "zai:4:400:-2.0:1.0:force:ragdoll=1:shot=30,5,Base.Pistol,0" \
  "zai:6:400:2.0:0:force:ragdoll=1:boom=20,1,Base.PipeBomb,-1,0" \
  "zai:7:400:2.0:0:force:ragdoll=1:boom=20,4,Base.PipeBomb,0,1,1"
