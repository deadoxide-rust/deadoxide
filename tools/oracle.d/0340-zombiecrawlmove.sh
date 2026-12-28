# E65e: the crawling zombie moves: `CrawlingZombieTurnState`, then its wander walk in `WalkTowardState` with the target
# (`pathToCharacter`, the turn direction), up to the attack (whose defence test is not ported)
sel zombiecrawlmove && server_case zombiecrawlmove ZombieAiProbe \
  "zai:301:2600:3.0:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:301:2540:3.0:0:hit20,2480@Base.BaseballBat@1.0@ck" \
  "zai:301:2590:0:-3.0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:301:2800:-3.0:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:301:2000:-2.0:-3.0:hit20@Base.BaseballBat@1.0@ck"
