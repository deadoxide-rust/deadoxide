# moodlesui: the mood icons at the right of the screen, over the menu's startup: zombie.ui.MoodlesUI (update, render,
# onMouseMove, wiggle) with the levels set by hand, four sizes: positions, shaking and queued TextureDraws, original vs port
if sel moodlesui && gl_agent moodlesui; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case moodlesui MoodlesUiProbe shared client; jvm_agent=; fi
