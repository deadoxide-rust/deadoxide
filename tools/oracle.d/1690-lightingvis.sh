# lightingvis: the ORIGINAL native Lighting64.dll (headless, through the original LightingJNI) over the chunk window of
# chunkload/cutaway: visibility flags (seen / canSee / couldSee) per square for a player walking tests/cutaway_walk.txt, then
# the player inputs of the library (LightingJNI.updatePlayer over a live IsoPlayer: tests/lighting_vis_players.txt).
# See the header of tests/original_probe/LightingVisProbe.java.
sel lightingvis && server_case lightingvis LightingVisProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 "$HERE_J/tests/cutaway_walk.txt" "$HERE_J/tests/lighting_vis_players.txt"
