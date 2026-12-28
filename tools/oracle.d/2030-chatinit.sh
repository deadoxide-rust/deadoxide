# The start of the chat of a loading world: ChatUtility.InitAllowedChatIcons and its parsers, ChatManager.init.
if sel chatinit && gl_agent chatinit; then
  jvm_agent="$HERE_J/target/original-probe/glchecks.jar"
  rust_filter='0,/^== chat$/{/^== chat$/!d}'
  chatinit_input=$PZ_SAVE
  [ "$OS" = windows ] && chatinit_input=$(cygpath -m "$PZ_SAVE")
  game_case chatinit ChatInitProbe "$chatinit_input" "$HERE_J/tests/chatinit_lines.txt" \
    "Item_Axe,Item_axe,Item_AxeStone,Item_Apple,Item_appleRotten,Item_AppleRotten,media/textures/Item_Axe.png,Icon_music_notes,media/ui/Container_Fridge.png,media/ui/Container_Microwave.png,media/ui/Container_Freezer.png,Item_NoSuchThing"
  jvm_agent=
  rust_filter=
fi
