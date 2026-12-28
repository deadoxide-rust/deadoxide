# chunkloot: the loot the ORIGINAL puts in the map's containers when a chunk joins the world
# (IsoChunk.loadGridSquareIfNeeded -> LoadGridsquarePerformanceWorkaround.LoadGridsquare -> ItemPickerJava.fillContainer),
# in 16x16 real chunks with their rooms, buildings, zombie density and neighbours, under three Region zones and the zones
# the distributions ask for. Needs the Lua distributions: pz-dump runs the game's shared and server Lua. See the header of
# tests/original_probe/ChunkLootProbe.java.
sel chunkloot && server_case chunkloot ChunkLootProbe 1024 1456 1039 1471 777 \
  Region,Louisville,8192,11648,64,64 Region,MarchRidge,8256,11648,64,64 Region,Muldraugh,8192,11712,64,32 \
  Rich,Rich,8192,11648,48,128 TrailerPark,TrailerPark,8256,11648,64,60 Poor,Poor,8256,11712,64,64
