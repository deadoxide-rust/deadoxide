# vehload: the ORIGINAL VehiclesDB2.loadChunk(IsoChunk) (WorldStreamerThread.loadChunk, SQLStore.loadChunk's query and
# row loop, vehicleLoaded up to getGridSquare: the BaseVehicle part is not ported) over the save's vehicles.db (every
# chunk with a row, and 0,0) and a scratch db the probe writes with edge rows; then no connection, a null chunk
sel vehload && run_case vehload VehicleLoadProbe "$PZ_SAVE" "$HERE_J/target/oracle/vehload-scratch.db"
