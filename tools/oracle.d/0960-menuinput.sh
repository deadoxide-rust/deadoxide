# menuinput: the same menu, then 7 scripted frames with the mouse (move, click ACCEPT, hover SOLO) through the whole
# UIManager.update and render, 1100 ms apart (fades run out): the sprite counts per frame and the last frame's draws
if sel menuinput && gl_agent menuinput; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case menuinput MenuInputProbe shared client; jvm_agent=; jvm_extra=; fi
