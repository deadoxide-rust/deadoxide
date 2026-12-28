# the original zombie.characters.IsoZombie, constructed headless inside the booted server over a fixed lore preset (the
# probe sets every ZombieLore option itself, so the server's own preset does not matter): scenarios seed:count:ticks[:Key=value,..]
# (the global Rand = java.util.Random(seed) with its draw counter at 0, OutfitRNG seeded likewise, Key = a ZombieLore option's
# name). Per zombie: the draw counter, the descriptor (names from the game's own name lists and translations), health,
# direction, palette, tints, the lore stats and speed, walk type, blood. The speed, strength, cognition, memory, sight, hearing
# and crawl-under-vehicle options each in every branch. A scenario with ticks > 0 makes ONE zombie, puts it alone on the square
# (8280, 11670, 0) of the loaded chunks 1034..1035 x 1458..1459 and runs preupdate/update/postupdate that many times (no
# player, no sound, no other zombie): the first state entry, the per-tick draw, the timers and the idle wander events
sel zombie && server_case zombie ZombieProbe \
  "12345:40:0" "1:40:0:Speed=4,SprinterPercentage=50" "2:30:0:Speed=1" "3:30:0:Speed=3" \
  "4:30:0:Speed=4,SprinterPercentage=0,Strength=4,Cognition=4,DoorOpeningPercentage=50" \
  "5:30:0:Memory=5,Sight=4,Hearing=4,CrawlUnderVehicle=2" \
  "6:30:0:Memory=6,Sight=5,Hearing=5,CrawlUnderVehicle=7,Strength=1,Cognition=1" \
  "7:30:0:Strength=3,Memory=1,CrawlUnderVehicle=1,Speed=4,SprinterPercentage=100" \
  "8:30:0:Memory=3,CrawlUnderVehicle=3,Sight=1,Hearing=3" "9:30:0:Memory=4,CrawlUnderVehicle=4,Sight=3,Hearing=1" \
  "10:30:0:CrawlUnderVehicle=6,Speed=2,Cognition=2" \
  "12345:1:9000" "1:1:12000" "2:1:9000:Speed=1" "3:1:9000:Speed=3" "4:1:6000:Speed=4" "5:1:15000" "6:1:9000" "7:1:9000" "8:1:9000"
