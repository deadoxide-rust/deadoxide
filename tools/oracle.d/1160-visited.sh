# map_visited.bin (WorldMapVisited): the real file, the original's mutators and writer, and hand-made files of the current
# and the legacy formats (tests/visited_cases.txt); args: the commands, then the save folder for the real file
sel visited && server_case visited VisitedProbe "$HERE/tests/visited_cases.txt" "$PZ_SAVE"
