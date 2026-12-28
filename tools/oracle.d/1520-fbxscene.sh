# the same for every .fbx of media/models_X and media/textures (2032 files, binary and ASCII): the port of assimp's FBX importer
# (FBXConverter: meshes, the $AssimpFbx$ chain nodes, skins, materials, animations). fbxscene: the importer alone (+mat also prints every
# material property: key, semantic, index, type, data); fbxmodelscene/fbxanimscene: after the game's own flags (TriangulateProcess,
# JoinIdenticalVertices, LimitBoneWeights, OptimizeMeshes, RemoveRedundantMaterials, FindInstances, MakeLeftHanded)
sel fbxscene && ai_case fbxscene AiSceneProbe none+mat fbx media/models_X media/textures
