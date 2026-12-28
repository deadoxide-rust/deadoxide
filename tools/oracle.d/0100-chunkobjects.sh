# not in the default run until it matches (first gap: one Rand draw for crafted_01_29, a water-collector entity)
sel chunkobjects && server_case chunkobjects ChunkObjectsProbe 1036 1460 1039 1463
# a whole cell (1,024 chunks): sh tools/oracle.sh chunkobjects-cell
[ "$want" = chunkobjects-cell ] && server_case chunkobjects ChunkObjectsProbe 1024 1440 1055 1471
