# menuscreens: menuinput's run over tests/menuscreens_script.txt, opening the main menu's screens (load, new game,
# options, mods, credits) one after the other: the sprite counts per frame and every TextureDraw of the marked frames
if sel menuscreens && gl_agent menuscreens; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case menuscreens MenuScreensProbe "$HERE_J/tests/menuscreens_script.txt" shared client; jvm_agent=; jvm_extra=; fi
