# bullet: a bullet in a zombie of the ORIGINAL (ZombieAiProbe `rhit=`): CombatManager.processHit twice (calculateShotDirection,
# resolveHitReaction or processTargetedHit, applyBlood, createCombatData), the head's blood of applyRangeHitLocationDamage and
# IsoZombie.Hit; one under the reticle and one that is not, critical and not, from the front and from behind, on its feet, on
# the floor, drawn (a ragdoll) and not
sel bullet && server_case bullet ZombieAiProbe \
  "zai:31:120:1.5:0:force:rhit=20,11,Base.Pistol,0,0.1;50,11,Base.Pistol,0,0.1;80,11,Base.Pistol,100,0.1" \
  "zai:32:120:-3.0:0.5:force:rhit=5,11,Base.Pistol,0,0.1;40,11,Base.Pistol,50,0.1" \
  "zai:33:120:3.0:1.5:none:rhit=5,0,Base.Pistol,0,0.1;30,1,Base.Pistol,0,0.1;60,2,Base.Pistol,0,0.1;90,3,Base.Pistol,0,0.1" \
  "zai:34:120:0.5:-2.5:none:rhit=5,7,Base.Pistol2,0,0.1;30,10,Base.Pistol2,0,0.1;60,6,Base.Pistol2,100,0.1;90,11,Base.Pistol2,0,0.1" \
  "zai:35:200:1.5:0:force:ragdoll=1:rhit=20,2,Base.Pistol,0,0.1;60,11,Base.Pistol,0,0.1;100,1,Base.Pistol3,0,3.0" \
  "zai:36:200:-2.0:1.0:force:ragdoll=1:rhit=20,11,Base.Pistol,0,3.0"
