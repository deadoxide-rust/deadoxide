# map_t.bin's GMTM header and map_ver.bin (IsoWorld.readWorldVersion, GameWindow.ReadString(DataInputStream)): the real files and the pairs the probe writes to tests/mapver_crafted
sel mapver && server_case mapver MapVerProbe "$PZ_SAVE" "$HERE/tests/mapver_crafted"
