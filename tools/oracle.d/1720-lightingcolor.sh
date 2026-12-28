# lightingcolor: the colour half of the ORIGINAL native Lighting64.dll (headless, through the original LightingJNI) over the
# chunk window of chunkload/cutaway: per scenario of tests/lighting_color_scenarios.txt (render settings, walk position, lights),
# getSquareLighting of the squares around the player (visibility, colour, darkMulti, target, light level, 8 corner colours and
# the lights that reach the square). See the header of tests/original_probe/LightingColorProbe.java.
sel lightingcolor && server_case lightingcolor LightingColorProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 "$HERE_J/tests/cutaway_walk.txt" "$HERE_J/tests/lighting_color_scenarios.txt"
