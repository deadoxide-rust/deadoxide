# worldinit: the ORIGINAL IsoWorld.init and readWorldVersion over tests/worldinit_cases.txt (every other call out of
# them redirected to the probe and logged with its arguments; the save's files are real, in a scratch folder)
sel worldinit && run_case worldinit WorldInitProbe "$HERE/tests/worldinit_cases.txt"
