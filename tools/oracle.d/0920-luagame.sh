if sel luagame && gl_agent luagame; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case luagame LuaGameProbe shared client; jvm_agent=; jvm_extra=; fi
