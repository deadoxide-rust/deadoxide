# the sample data: the FSB5 inside the SND chunk of each data bank: header numbers and names read by the probe, stream count, frequency, channels,
# length (PCM and ms) and format of every stream from FMOD core opening the same head (sparse file in the scratch dir); the Vorbis decoder is not ported
# on Windows the native shim's printf of each sound's address (a line of digits) reaches stdout (FmodBanksProbe.createSoundQuiet)
if sel fmodsamples; then [ "$OS" = windows ] && java_filter='/^[0-9][0-9]*\r\{0,1\}$/d'; game_case fmodsamples FmodBanksProbe samples; java_filter=; fi
