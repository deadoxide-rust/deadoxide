# randomizedworld: the ORIGINAL zombie.randomizedWorld stories inside the booted original: the classes IsoWorld.init puts
# in its three story lists, every instance field of fresh story objects (and of RBBasic's dead survivor stories), the
# bases' isTimeValid / getChance / getMinZoneWidth+Height, RandomizedBuildingBase.initAllRBMapChance and the zone story
# pick (RandomizedZoneStoryBase.isValidForStory, seeded Rand, a cell without chunks), scripted by
# tests/randomized_world_scenarios.txt. See the header of tests/original_probe/RandomizedWorldProbe.java.
sel randomizedworld && server_case randomizedworld RandomizedWorldProbe "$HERE_J/tests/randomized_world_scenarios.txt"
