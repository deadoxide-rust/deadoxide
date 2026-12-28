# FMOD sound banks (E64): the game's own FMODManager.init() headless (natives of this OS, game root as cwd) loads the four
# banks media/sound/banks/{ZomboidSound.strings,ZomboidMusic,ZomboidSound,ZomboidSoundMP}.bank; the probe prints what the
# Studio API reports (FmodBanksProbe <mode>), pz-dump the same from a parse of the bank files, which are RE'd (no FMOD source)
sel fmodbanks && game_case fmodbanks FmodBanksProbe banks
