# msrender: the ORIGINAL MainScreenState methods of the msrender slice (renderVideo, renderNinePatchTexture(s) at fixed
# clocks over the real NinePatch*.png, preloadBackgroundTextures, Credit, render's reloading-Lua box and fade quad), the
# class reloaded with its outgoing calls redirected to the probe (natives on the path: VideoTexture's static init)
if sel msrender && gl_agent msrender; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case msrender MsRenderProbe; jvm_agent=; jvm_extra=; fi
