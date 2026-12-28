# itemcreate: the Rand draws of the ORIGINAL InventoryItemFactory.CreateItem(short) (the creation every item load of a chunk
# starts with) for every registry id, on a worker thread as the World Streamer's loads run, a counting java.util.Random(id)
# per id; the port's InventoryItemFactory::create_draws over the save's WorldDictionary.bin
sel itemcreate && server_case itemcreate ItemCreateProbe "$PZ_SAVE"
