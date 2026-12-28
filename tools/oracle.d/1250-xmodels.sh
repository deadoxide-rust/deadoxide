# what the game's own Java does with those scenes (ProcessedAiScene.process: ImportedSkeleton, ImportedSkinnedMesh,
# ImportedStaticMesh): the models in Normal and StaticMesh mode, by mesh name, all meshes, and skinned to another skeleton;
# the animations as AnimationOnly, with the .fbx scale/rotation modifiers, and skinned to a skeleton. Skeleton (bone indices,
# hierarchy, bind/inverse/skin matrices), every clip's keyframes, vertex arrays, elements, bounds and transforms, section digests
sel xmodels && ai_case xmodels ProcessedSceneProbe Normal,StaticMesh,Normal:last,StaticMesh:all,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x mesh x media/models_X
