# worlditem: items the ORIGINAL puts on the ground (IsoGridSquare.AddWorldInventoryItem, by type and with an item), the
# draws and the bytes of IsoWorldInventoryObject.save. See the header of tests/original_probe/WorldItemProbe.java.
sel worlditem && server_case worlditem WorldItemProbe "$HERE_J/tests/world_item_cases.txt"
