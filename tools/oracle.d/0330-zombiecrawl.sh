# E65e: the crawler conversion (flag `k` forces `becomeCrawler` on the first hit: both sides set it before the hit; seed 351
# draws it itself, `NextBool(30)`): `ZombieOnGroundState`
# -> `setCrawler`, the switch to the zombie-crawler action group / animation set / AI states, `ZombieReanimateState`, the
# crawler's idle, wander and pathfind, hits on a crawler, the crawler's corpse
sel zombiecrawl && server_case zombiecrawl ZombieAiProbe \
  "zai:300:3400:3.0:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:300:600:3.0:0:hit20,300,330,360,390,420,450,480@Base.BaseballBat@1.0@ck" \
  "zai:301:400:3.0:0:hit20,150@Base.BaseballBat@1.0@ck" \
  "zai:302:400:3.0:0:hit20,108@Base.BaseballBat@1.0@ck" \
  "zai:303:300:0.5:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:351:700:3.0:0:hit20,400@Base.BaseballBat@1.0@c"
