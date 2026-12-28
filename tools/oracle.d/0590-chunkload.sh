# chunkload: the chunk DATA of that Continue window, by the ORIGINAL IsoChunk.LoadChunk(wx, wy, null) and
# loadInWorldStreamerThread inside the booted server (GameServer.server false around the calls), in the World Streamer's
# order (CellLoadProbe's log, run in the same JVM), Rand seeded 12345; printed as chunksave plus one M line per square
# (properties, hasTypes, collide/path/vision matrices). Same args as cellload.
sel chunkload && server_case chunkload ChunkLoadProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62
# the map's corner: brand-new chunks (LoadBrandNew: the 2x2 CellLoader block, worldgen, basements). Known FAIL while
# WorldGenChunk.generateChunks is not ported (trees, blending flags), so only run when named, not in `all`.
[ "$want" = chunkload-edge ] && server_case chunkload-edge ChunkLoadProbe "$PZ_SAVE" 20 15990 13 0 0 77 62
