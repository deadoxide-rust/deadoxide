# A new character's inventory as IsoPlayer.save writes it (the Dressup of the menu's worn clothing, then SpawnItems.OnNewGame): ItemContainer.save's
# bytes, the saved indexes of the worn items and the hands, over 40 seeds of the game's generator. The probe writes the menu descriptor's worn
# visuals to the scratch folder, which the port reads (its path is the case's argument) to dress the same items.
sel newgamedress && server_case newgamedress NewGameDressProbe "$HERE/target/oracle/pz-oracle-newgamedress"
