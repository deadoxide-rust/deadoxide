# modellights: the ORIGINAL ModelInstance.PlayerData.updateLights (the character model's ambient colour and five effect lights,
# what ModelSlotRenderData.init hands the model shader) over real squares of the chunkload/cutaway window, the square's vertex
# colours and result lights scripted by tests/model_lights_scenarios.txt. See the header of tests/original_probe/ModelLightsProbe.java.
sel modellights && server_case modellights ModelLightsProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 "$HERE_J/tests/cutaway_walk.txt" "$HERE_J/tests/model_lights_scenarios.txt"
