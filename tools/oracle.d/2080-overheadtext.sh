# overheadtext: what is over the player's head, over the menu's startup: zombie.ui.TextDrawObject (tags, line breaks,
# sizes, DrawRaw) as the halo note and as a chat line, zombie.chat.ChatElement (addChatLine, update, RenderBatch) and
# zombie.ui.ActionProgressBar (update, updateScreenPos, render): sizes, clocks and queued TextureDraws, original vs port
if sel overheadtext && gl_agent overheadtext; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case overheadtext OverheadTextProbe shared client; jvm_agent=; fi
