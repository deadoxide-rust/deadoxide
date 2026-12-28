# chunkcontainers: the item containers the ORIGINAL CellLoader gives the map objects of 16x16 real Muldraugh chunks
# (IsoObject.createContainersFromSpriteProperties, the IsoBarbecue / IsoFireplace constructors) and the ones the same call
# in IsoObject.addToWorld adds. See the header of tests/original_probe/ChunkContainersProbe.java.
sel chunkcontainers && server_case chunkcontainers ChunkContainersProbe 1024 1456 1039 1471
