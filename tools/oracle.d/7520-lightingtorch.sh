# lightingtorch: the torches of the ORIGINAL native Lighting64.dll (LightingJNI.updateTorch: flashlights and headlights),
# with the probe, the save and the window of lightingcolor: per scenario of tests/lighting_torch_scenarios.txt,
# getSquareLighting of the squares around the player. Covers cones and none, both branches of `focusing`, two torches, a torch
# with lamps (more than five lights on a square), walls, another level and a torch outside the window. Does NOT cover how the
# game fills the torches in (TorchInfo.set of a player or a vehicle) nor addTempLight.
sel lightingtorch && server_case lightingtorch LightingColorProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 "$HERE_J/tests/cutaway_walk.txt" "$HERE_J/tests/lighting_torch_scenarios.txt"
