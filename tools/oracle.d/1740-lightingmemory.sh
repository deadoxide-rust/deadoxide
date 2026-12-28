# lightingmemory: the explored-area memory of the ORIGINAL native Lighting64.dll (headless, through the original LightingJNI),
# over the chunk window of lightingcolor: the player turns away and walks on (tests/vision_memory_walk.txt), and after every
# pose (3 frames, the DLL state carried over) getSquareLighting of the squares around the player: the seen / canSee / couldSee
# bits, darkMulti, targetDarkMulti and the eight corner colours. A square that was seen has to stay seen (and bright) after
# the player looks away; a square never seen stays dark. Same probe and same Rust path as lightingcolor, other poses.
sel lightingmemory && server_case lightingmemory LightingColorProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 "$HERE_J/tests/vision_memory_walk.txt" "$HERE_J/tests/vision_memory_scenarios.txt"
