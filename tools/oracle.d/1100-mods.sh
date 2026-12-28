# mod loading over crafted mod folders in the probe's cache dir: ChooseGameInfo (mod.info, availability), the mod folders
# and their 42/42.x/common versions, ActiveMods, loadMods' order and the file map the mods' files shadow
sel mods && game_case mods ModsProbe "$HERE/tests/mods_cases.txt"
