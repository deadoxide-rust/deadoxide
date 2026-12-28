# bink: the menu video through the game's own Bink SDK (libbink64.so, VideoTexture's JNI natives, headless): the RGBA
# of every frame as its FNV-1a digest; the port's decoder (zomboid_engine::native::bink::video) over the same file.
if sel bink; then ai_case bink BinkProbe media/videos/title_screen_background.bik 1800; fi
