# every media/texturepacks/*.pack through TexturePackDevice.initMetaData; the pages of the seven UI packs GameWindow.init
# loads decoded as FileTask_LoadPackImage decodes them (ImageData with the PNGDecoder mask), then every media/ui/**/*.png
sel texturepacks && game_case texturepacks TexturePacksProbe UI,UI2,IconsMoveables,RadioIcons,ApComUI,Mechanics,WeatherFx media/ui
# the same with every page of every pack decoded (560 MB of packs, minutes): sh tools/oracle.sh texturepacks-all
[ "$want" = texturepacks-all ] && game_case texturepacks-all TexturePacksProbe all media/ui
