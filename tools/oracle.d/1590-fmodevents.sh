# the event and parameter records: per event the sustain flag, length (ms) and parameters (name, id, flags) the API reports, the global
# parameter list and FMODManager's parameter table (globalIndex); the id of a parameter no event uses is UNKNOWN on both sides
sel fmodevents && game_case fmodevents FmodBanksProbe events
