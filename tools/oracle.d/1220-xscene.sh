# every .x of media/models_X and media/anims_X imported by the native assimp with NO post-processing step, as an aiScene
# (meshes, bones, nodes, animation channels): the port of XFileImporter (the game's own steps follow in xmodelscene/animscene)
sel xscene && ai_case xscene AiSceneProbe none x media/models_X media/anims_X
