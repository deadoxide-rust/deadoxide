# Original GameWindow.save's map_ver.bin write into a fresh, isolated save folder.
sel newgamesave && game_case newgamesave NewGameSaveProbe "$PZ_SAVE/WorldDictionary.bin" "$PZ_SAVE/players.db"
