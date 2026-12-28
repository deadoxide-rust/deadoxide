# binktown, binkmode, binkguide: the videos of the city, game mode and survival guide screens as `bink` does the menu's
# (these files carry an audio track), two frames past the end.
if sel binktown; then ai_case binktown BinkProbe media/videos/Muldraugh.bik 443; fi
if sel binkmode; then ai_case binkmode BinkProbe media/videos/Apocalypse.bik 693; fi
if sel binkguide; then ai_case binkguide BinkProbe media/videos/survival_guide/sg_aiming.bik 98; fi
