# E65d: `isBeingSteppedOn` (the bone world positions of the headless animation player: every bone at the zombie's own
# position) with the player stand-in close to a lying zombie: the reanimate timer restarts, the get-up comes late
sel zombiestep && server_case zombiestep ZombieAiProbe \
  "zai:47:500:-0.5:0:hit20@Base.Axe@1.0@c" "zai:46:500:0:0.5:hit20@Base.BaseballBat@1.0@c" \
  "zai:71:500:0.5:0:hit20@Base.BaseballBat@1.0@c" "zai:72:500:0.2:0.2:hit20@Base.LeadPipe@1.0@c" \
  "zai:73:500:-1.0:0.3:hit20@Base.Axe@1.0@c" "zai:74:500:0.9:0:hit20@Base.HuntingKnife@1.0@c" \
  "zai:75:300:0.4:0:hit20@Base.BaseballBat@100.0"
