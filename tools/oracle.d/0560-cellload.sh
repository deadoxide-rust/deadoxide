# cellload: the ORIGINAL CellLoader.LoadCellBinaryChunk(IsoSpriteManager, int, int) (new IsoCell, IsoChunkMap.setInitialPos
# and LoadChunk, WorldStreamer.addJob, its threadLoop's job order, DoChunkAlways) and IsoWorld.init's setChunkDirect pass,
# the chunk data loads redirected and logged (disk: the save has map/<wx>/<wy>.bin). Args: the save, IsoChunkMap.worldXa
# and worldYa (the save's player at 8036,11561), chunkGridWidth (19: a 1920x1080 screen), the map's cell bounds.
sel cellload && run_case cellload CellLoadProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62
# the map's corners: invalid chunks are skipped, chunks the save never wrote are brand new (chunkGridWidth 13)
sel cellload-edge && run_case cellload-edge CellLoadProbe "$PZ_SAVE" 20 15990 13 0 0 77 62
