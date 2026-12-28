# ingame: the ORIGINAL IngameState and ScreenFader over tests/ingame_cases.txt (every call out of them redirected to the
# probe)
sel ingame && run_case ingame IngameProbe "$HERE/tests/ingame_cases.txt"
