# the zombie's attack carried to its end, and eating: the player's defence test, the damage and the body update from the
# front, behind and the side, a crawler's walk up and bites, the player's death and the zombie eating it, a lying corpse
# (beside the zombie, walked to, with two or three zombies already on its list). Forced the same way on both sides
# (`see=1`): the squares are visible, the zombie has seen its target for a second before every tick, the weather is
# fixed, the player's emitter is the game's dummy one; `hurt=` sets the body parts' health, `corpse=` lays the corpse
# there with a count of other zombies on its list (they are not ticked) and ends the wait before the corpse search.
# `hit...@e` hits a zombie that is not forced to target the player (eating its corpse, or walking to it); the scenarios
# end before the zombie answers the world sound of the hit (`RespondToSound` is not ported and the port refuses it).
# `speed=1` makes every zombie a sprinter: its bite slows the player (`slowFactor`, `slowTimer`, printed with the player).
# After a hit the outfit generator's position is compared too: the zombie's blood (BloodClothingType.addBlood) and a
# slashing weapon's damage texture (DamageModelDefinitions.OnHitZombie) draw from it.
sel zombieattack && server_case zombieattack ZombieAiProbe \
  "zai:360:600:0.6:0:force:see=1" \
  "zai:361:900:-0.6:0:force:see=1" \
  "zai:362:900:0:0.6:force:see=1" \
  "zai:360:600:0.6:0:force:see=1:hurt=40" \
  "zai:301:3600:3.0:0:hit20@Base.BaseballBat@1.0@ck:see=1" \
  "zai:301:25:3.0:0:hit20@Base.Axe@1.0:see=1" \
  "zai:301:25:3.0:0:hit20@Base.HuntingKnife@1.0:see=1" \
  "zai:301:25:3.0:0:hit20@Base.LeadPipe@1.0:see=1" \
  "zai:365:600:3.0:0:none:see=1:corpse=8280.5,11671.1" \
  "zai:367:600:3.0:0:none:see=1:corpse=8280.5,11671.1,2" \
  "zai:365:600:3.0:0:none:see=1:corpse=8280.5,11671.1,3" \
  "zai:368:900:3.0:0:none:see=1:corpse=8277.5,11670.5" \
  "zai:369:900:-3.0:0:none:see=1:corpse=8282.8,11670.5" \
  "zai:370:900:3.0:0:none:see=1:corpse=8280.5,11668.5" \
  "zai:365:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:366:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:367:470:3.0:0:hit200@Base.Axe@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:368:520:3.0:0:hit250@Base.HuntingKnife@1.0@ce:see=1:corpse=8280.5,11671.1,2" \
  "zai:369:480:3.0:0:hit200,205@Base.LeadPipe@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:370:400:3.0:0:hit120@Base.BaseballBat@1.0@e:see=1:corpse=8277.5,11670.5" \
  "zai:360:600:0.6:0:force:see=1:speed=1" \
  "zai:361:900:-0.6:0:force:see=1:speed=1" \
  "zai:362:900:0:0.6:force:see=1:speed=1" \
  "zai:360:600:0.6:0:force:see=1:hurt=40:speed=1" \
  "zai:365:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1:speed=1" \
  "zai:374:600:0.6:0:force:see=1:attackers=2,8281.6,11670.5" \
  "zai:375:600:0.6:0:force:see=1:strength=1:attackers=1,8281.6,11670.5" \
  "zai:376:540:3.0:0:hit300@Base.BaseballBat@100.0@e:corpse=8280.5,11671.1"
