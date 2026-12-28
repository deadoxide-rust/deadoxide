# The loading steps before and inside IsoWorld.init that have a state of their own: VehiclesDB2.init, LosUtil, TutorialManager,
# Core.initFBOs, IsoWater, IsoPuddles, SkyBox and the vehicle skins' textures (LoadingStepsProbe).
sel loadingsteps && game_case loadingsteps LoadingStepsProbe "$HERE_J/tests/loading_steps_dbs.sql"
