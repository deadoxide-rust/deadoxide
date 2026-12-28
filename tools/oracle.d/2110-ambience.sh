# ambience: the ORIGINAL parameters of the ambience (ParameterInside with its flood fill, NearestWalls, room size and tone, the
# zones around, the water side), which walls and openings pass sound (FMODAmbientWallLevelData) on every square around the
# save's player, and the music's MusicIntensityEvents and MusicThreatStatuses over random events. Not covered: the
# parameters of the weather and the clock, water nearby (the area has none), the emitters of FMODAmbientWalls and
# ObjectAmbientEmitters.
sel ambience && server_case ambience AmbienceProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 8016 11540 8066 11580 \
  DeepForest,,7940,11500,60,60 FarmLand,,8060,11530,30,20 BirchForest,,8030,11590,20,10 Nav,,8000,11545,70,6 \
  Vegitation,,8040,11555,10,10 TownZone,Town,8034,11554,8,12 TrailerPark,,7990,11560,20,20
