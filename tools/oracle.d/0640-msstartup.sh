# msstartup: MainScreenState's static startup helpers, the original's by reflection, in a scratch cache dir:
# writeOutCurrentVersion (version.txt, the Bullet native's version), onExceptionThrown_TryDeleteOptionsFile,
# loadIcons per os.name (pixel CRC32 of the stb-decoded icons), wmic's parser against a fake WMIC.bat put first on
# PATH (tests/msstartup_wmic types <component>.txt), printSpecs's format strings. The probe has LWJGL extract its natives to target/oracle.
if sel msstartup; then
  msstartup_path=$PATH; PATH="$HERE/tests/msstartup_wmic:$PATH"
  # Linux: the FileNotFoundException reason is strerror in the process locale, and Rust prints it in English
  LC_ALL=C.UTF-8; export LC_ALL
  game_case msstartup MsStartupProbe "$HERE/tests/msstartup_wmic"
  unset LC_ALL
  PATH=$msstartup_path
fi
