# metasounds: the ORIGINAL sounds from beyond the player over the recording stand-in of FMOD (2100-soundemitter.sh): the
# random ambients and the day's gunfire of GameTime.update/doMetaEvents, AmbientStreamManager's one-shot ambients, power cut
# and doAlarm, Alarm.update, the sounds of ThunderStorm, getNearestBuilding, BuildingDef.getClosestPoint and
# isRuralExtraFussy, over 8000 random commands around the save's player. Not covered: the timeline marker that cuts the
# power (a native callback, PLACEHOLDER in the port), the helicopter, the lightning on the screen, more than one player.
sel metasounds && soundemitter_case metasounds MetaSoundsProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 \
  "$HERE_J/target/oracle/fmodtable.txt" 8000 8016 11540 8066 11580 \
  TownZone,Town,8034,11554,8,12 TrailerPark,,8040,11540,10,8 Region,General,8016,11540,12,40 Region,Muldraugh,8030,11540,30,20 \
  NoPower,,8050,11560,10,10
