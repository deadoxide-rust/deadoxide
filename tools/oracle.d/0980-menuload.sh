# menuload: menuscreens' run over tests/menuload_script.txt, with one save seeded (so the menu shows LOAD): the load
# screen, its delete modal and config panel, then BACK; UTC for the save's last-played date
if sel menuload && gl_agent menuload; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; jvm_extra=-Duser.timezone=UTC; game_case menuload MenuScreensProbe "$HERE_J/tests/menuload_script.txt" shared client; jvm_agent=; jvm_extra=; fi
