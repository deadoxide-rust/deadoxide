# gamestates: the ORIGINAL GameStateMachine over scripted states (tests/gamestates_cases.txt) and the ORIGINAL
# TermsOfServiceState inside it (its Lua, UIManager and Core calls redirected to the probe)
sel gamestates && run_case gamestates GameStatesProbe "$HERE/tests/gamestates_cases.txt"
