# Funções Java que os scripts Lua chamam e o port ainda não tem

Medida de 2026-12-27, jogo 42.23, ramo `feat/funcoes-lua`. **Só foi compilado**: nenhum teste nem oráculo rodou sobre
o que este ramo portou, então nada aqui diz "igual ao original".

## Como medir de novo

```sh
sh tools/oracle.sh luaexpose        # a lista do original, uma vez por versão do jogo
cargo build --release -p zomboid-engine --bin pz-dump && target/release/pz-dump luaapi > target/oracle/luaapi.txt
python tools/lua_api_missing.py --tsv target/oracle/missing.tsv
python tools/lua_api_doc.py target/oracle/missing.tsv     # refaz as tabelas; o texto acima da marca fica
```

## Quanto faltava e quanto falta

Pares classe + método distintos. "Em jogo" exclui `DebugUIs`, testes, tutorial e editores.

| | No começo (em jogo) | Agora (em jogo) |
|---|---|---|
| Funções globais | 349 (232) | 263 (146) |
| Métodos estáticos | 242 (108) | 193 (59) |
| Métodos de objeto | 1331 (721) | 1015 (411) |

Parte da queda são funções só de rede que agora respondem o que o original responde fora de um servidor
(`single_player.rs`): nada, falso ou vazio.

## O que a medida não vê

- **Chamada dinâmica**: `obj[nome](obj)`, `pcall(f)`, nome montado em texto.
- **Mods**: só os scripts do próprio jogo são lidos.
- **O dono da chamada é adivinhado** pelo tipo da variável. Quando ele erra para uma classe-pai, aparece um "falso
  alarme"; quando não acha dono, a linha fica como `?`.
- **Responder não é estar certo**: um método despachado que ainda dá "not ported" num caso especial, ou que devolve um
  valor fixo, conta como feito. Esses casos estão marcados `NOT PORTED` ou `PLACEHOLDER` no código:
  `grep -rn "PLACEHOLDER\|NOT PORTED" crates/zomboid-engine/src/zombie/lua --include=*.rs`.
- **Classe sem entrada em `exposed_table.rs`** responde no despacho mas o Lua não a alcança. Emendadas neste ramo:
  FluidUtil, IsoDirectionSet, IsoChunkMap, ClothingPatchFabricType, PlayerCraftHistory, Position3D, BuildingDef,
  java.lang.Math, AttachedItems, IsoCarBatteryCharger, SeatingManager. Entre as globais, 9 do 42.23 ainda não têm
  linha na tabela (lista e ping de servidores, `getCallingModId`, `sendDebugRemoveItemFromContainer`,
  `isPlayerProfileReceived`). As classes que já estavam na tabela não foram conferidas uma a uma.

## Portado com uma parte de fora (neste ramo)

| Função | O que falta |
|---|---|
| `InventoryItem.doBuildingStash` | marca o mapa como lido e o prédio como "a encher"; encher o prédio (`StashSystem.doBuildingStash`) falta |
| `IsoFire.new(cell, square)`, `AttachAnim` | cria o fogo permanente da fogueira; sem o calor (`IsoHeatSource`) e sem o deslocamento de 2 pixels |
| `IsoWindow.ToggleWindow` | alarme da casa e música |
| `WeaponHit` em janela e porta | janela com barricada e mãos nuas |
| corda de lençol | recusada quando falta um dos quadrados abaixo |
| `addFluid`/`emptyFluid` | objeto que tira a água de outro (poças, encanamento) |
| `transferFluidTo` | a poça que sobra no chão |
| `setOverlaySprite` | a cor da camada na cena |
| `switchLight` | os outros objetos do mesmo móvel de vários quadrados |
| moscas do quadrado | PLACEHOLDER: guardadas, ainda não desenhadas |
| `removeErosionObject` (trepadeira) | sai do quadrado, mas não dos dados de erosão da cena |
| `getIgnoreMovement`, `isOnBed` | PLACEHOLDER: falso, falta o estado da animação |
| `setReading` | guardado; a simulação do corpo ainda não lê (tédio e estresse durante a leitura) |
| `setAutoWalk`/`isAutoWalk` | PLACEHOLDER: guardado; o corpo que anda não lê |
| `climb` | a escada (só a corda de lençol) |
| `climbOverFence` | cerca que entorta (`BentFences.checkDamageHoppableFence`) |
| `climbThroughWindow`/`Frame` | cair onde não há piso; moldura sem janela com móvel atrás |
| `smashCarWindow` | o boneco vira para o carro uma vez, não a cada quadro |
| `faceThisObject` | outros personagens |
| `Nutrition.setWeight` | o que um peso abaixo de 35 faz à saúde |
| `getDotWithForwardDirection` | usa a direção do personagem, não o ângulo do corpo desenhado |
| `loadPresetFile` | arquivos de versão anterior à 6 |
| `ScriptManager.getRecipe` | devolve nil: os scripts do jogo não têm bloco `recipe`; um mod pode ter |
| cocho: `setMaxWater`, `setMaxFeed`, `setDef` | PLACEHOLDER: os números vêm da definição do sprite; outros, de um mod, são ignorados |
| manequim | o que ele veste responde e muda; faltam a roupa sorteada de um manequim nunca salvo (`initOutfit`), a direção de um item sem manequim dentro e o desenho sob o cursor de móveis (PLACEHOLDER) |
| `ItemContainer.getBestWeapon(desc)` | PLACEHOLDER: o nível de ameaça conta como no máximo 2 (a lista de zumbis perto não está no motor) |
| `IsoObject.getNew` | com `bShareTilesWithMap` verdadeiro |
| barba e cabelo por fazer | a escolha fica no visual do menu; o cliente ainda grava `body_visuals` vazio (`new_game_save.rs`) |
| `IsoDeadBody.setX/setY/setZ` | corpo de pessoa (só o de animal é movido) |
| carregador de bateria | o cliente ainda não desenha o carregador nem a bateria |
| fluido das entidades do mapa | sorteado, mas a ordem entre os outros sorteios do chunk não foi conferida; filtro de fluido é recusado |

<!-- tabelas: tools/lua_api_doc.py -->

## Resumo por estado

| Estado | Chamada em jogo | Só fora do jogo |
|---|---|---|
| falso alarme | 63 | 13 |
| fora: depuração | 134 | 842 |
| fora: multijogador | 241 | 0 |
| não portada | 178 | 0 |

## Funções globais

| Classe | Método | Chamadas em jogo / todas | Quem chama | Estado | Motivo |
|---|---|---|---|---|---|
| `_G` | `getServerOptions` | 56 / 59 | ISVehicleMenu, ISPerkLog, ISUserPanelUI +24 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `require` | 26 / 35 | WorldGen, Biomes, WorldMapEditor +15 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `_G` | `renderLine` | 24 / 24 | DiggingUtil | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `_G` | `SendCommandToServer` | 19 / 54 | ISScoreboard, ISPlayerStatsUI, ISChat +25 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getDebugOptions` | 13 / 48 | ISComponentsTabPanel, ISEntityWindow, ISContextMenu +15 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `serverFileExists` | 9 / 9 | ServerSettingsScreen, SpawnRegions | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `queueKeyEvent` | 7 / 7 | ISOnScreenKeyboard | não portada | teclado na tela, área de transferência e navegador: pedem o sistema operacional, no cliente |
| `_G` | `addAreaHighlightForPlayer` | 6 / 9 | ISAddDesignationAnimalZoneUI, ISBuildingRoomsEditor_ToolAddRect, ISBuildingRoomsEditor_ToolRemoveRect +1 | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `_G` | `setPlayerJoypad` | 6 / 6 | ISJoyPadListBox, JoyPadSetup, CoopCharacterCreation | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `getHostByName` | 5 / 5 | BootstrapConnectPopup, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `openUrl` | 5 / 5 | ISTermsOfServiceUI, MainScreen, ModInfoPanelParam +1 | não portada | teclado na tela, área de transferência e navegador: pedem o sistema operacional, no cliente |
| `_G` | `sendWarManagerUpdate` | 5 / 5 | ISWarManagerUI, ISWorldObjectContextMenu | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `steamReleaseInternetServersRequest` | 5 / 5 | MultiplayerUI, ISMPEnterPassword, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `activateSteamOverlayToWorkshopItem` | 4 / 4 | WorkshopSubmitScreen, MissedModsPanel, ModInfoPanelParam | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `backToSinglePlayer` | 4 / 4 | CharacterCreationProfession, ConnectToServer, MapSpawnSelect +1 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getEditVehicleState` | 4 / 4 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `isValidSteamID` | 4 / 4 | BootstrapConnectPopup, InviteFriends, ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `reactivateJoypadAfterResetLua` | 4 / 4 | ServerSettingsScreen, MultiplayerUI, NewGameScreen | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `stopSendSecretKey` | 4 / 4 | ISMPEditAccount, ISMPEnterPassword, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `updateAccountToAccountList` | 4 / 4 | ISMPEditAccount, ISMPEnterPassword, CharacterCreationMain +1 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `addServerToAccountList` | 3 / 3 | ISMPEditServer, ISMPEnterServerPwd, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `detectBadWords` | 3 / 3 | ISMPEditServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `forceDisconnect` | 3 / 3 | ConnectToServer, ServerWorkshopItemScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getControllerGUID` | 3 / 3 | GameOptionControllerTab, MainScreen | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `getFakeAttacker` | 3 / 3 | ClientCommands, ISAnimalContextMenu | não portada | é da máquina de estados da animação e do combate, que estão no cliente (zomboid-client, fora desta tarefa) |
| `_G` | `getMapFoldersForMod` | 3 / 3 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionChangeTag` | 3 / 3 | ISFactionUI, ISCreateFactionTagUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `steamRequestServerDetails` | 3 / 3 | MultiplayerUI, BootstrapConnectPopup | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `updateServerToAccountList` | 3 / 3 | MultiplayerUI, ISMPEditServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `InvMngGetItem` | 2 / 2 | ISPlayerStatsManageInvUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `SyncXp` | 2 / 2 | ISPlayerStatsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `acceptFactionInvite` | 2 / 2 | ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `acceptSafehouseInvite` | 2 / 2 | ISSafehouseUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `addVehicle` | 2 / 5 | SpawnItems, DebugContextMenu, ISSpawnVehicleUI +1 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `connectToServerStateCallback` | 2 / 2 | ServerWorkshopItemScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `doKeyPress` | 2 / 2 | ISChat | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `getCurrentUserProfileName` | 2 / 2 | ConnectToServer, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getCurrentUserSteamID` | 2 / 2 | CoopOptionsScreen, ISLogSystem | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getFriendsList` | 2 / 2 | InviteFriends | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getPublicServersList` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getPublicServersListUpdates` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getRenderer` | 2 / 2 | ISBuildingBlueprintManager, GridSquareSelector | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `getSteamScoreboard` | 2 / 2 | ISScoreboard | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `isShowConnectionInfo` | 2 / 2 | ISVersionWaterMark, ISUserPanelUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `isShowServerInfo` | 2 / 2 | ISVersionWaterMark, ISUserPanelUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `isValidUserName` | 2 / 2 | CoopOptionsScreen, CoopUserName | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `queueCharEvent` | 2 / 2 | ISOnScreenKeyboard | não portada | teclado na tela, área de transferência e navegador: pedem o sistema operacional, no cliente |
| `_G` | `reloadServerLuaFile` | 2 / 2 | SpawnRegions | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `reloadSoundFiles` | 2 / 2 | ISGameSounds, MainOptions | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `_G` | `saveControllerSettings` | 2 / 2 | ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `sendFactionRemoveMember` | 2 / 2 | ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionStatsChange` | 2 / 2 | ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseChangeMember` | 2 / 4 | ISSafehouseUI, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `serverConnect` | 2 / 2 | ConnectToServer, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `serverConnectCoop` | 2 / 2 | ConnectToServer, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `steamRequestInternetServersCount` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `InvMngRemoveItem` | 1 / 1 | ISPlayerStatsManageInvUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `activateSteamOverlayToWorkshop` | 1 / 1 | WorkshopSubmitScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `activateSteamOverlayToWorkshopUser` | 1 / 1 | WorkshopSubmitScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `addAccountToAccountList` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `addTicket` | 1 / 2 | ISTicketsUI, ISAdminTicketsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `addUserlog` | 1 / 1 | ISPlayerStatsUserlogUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `addWarningPoint` | 1 / 2 | ISPlayerStatsUI, ISUsersList | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `canModifyPlayerScoreboard` | 1 / 1 | ISScoreboard | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `checkPlayerCanUseChat` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `checkServerName` | 1 / 1 | CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `cloneItemType` | 1 / 1 | ScriptItemInterface | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `connectionManagerLog` | 1 / 1 | ConnectToServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `createNewScriptItem` | 1 / 1 | ScriptItemInterface | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `createQRCodeTex` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `deleteAccountToAccountList` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `deleteDatabase` | 1 / 1 | CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `deletePlayerFromDatabase` | 1 / 1 | CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `deleteServerToAccountList` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `focusOnTab` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `generateSecretKey` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getAnimalChunk` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `getBreakModGameVersion` | 1 / 1 | ModListPanel | não portada | aviso de mod antigo na lista de mods |
| `_G` | `getCameraOffX` | 1 / 1 | ISCoordConversion | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `_G` | `getCameraOffY` | 1 / 1 | ISCoordConversion | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `_G` | `getClientUsername` | 1 / 1 | MapSpawnSelect | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getMPStatus` | 1 / 1 | ISVersionWaterMark | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getServerPingUpdates` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getSteamAvatarFromSteamID` | 1 / 1 | ISScoreboard | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getSteamProfileNameFromSteamID` | 1 / 1 | ISScoreboard | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getSteamWorkshopItemIDs` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getSteamWorkshopStagedItems` | 1 / 1 | WorkshopSubmitScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getStreamModeActive` | 1 / 1 | ISScoreboard | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getTickets` | 1 / 2 | ISTicketsUI, ISAdminTicketsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `getWars` | 1 / 1 | ISWarManagerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `haveAccess` | 1 / 1 | ConnectToServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `invalidateLighting` | 1 / 1 | buildRecipeCode | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `_G` | `inviteFriend` | 1 / 1 | InviteFriends | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `isPlayerProfileReceived` | 1 / 1 | ConnectToServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `isSteamServerBrowserEnabled` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `proceedFactionMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `proceedPM` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `processAdminChatMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `processGeneralMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `processSafehouseMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `processSayMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `processShoutMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `profanityFilterCheck` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `querySteamWorkshopItemDetails` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `reloadVehicles` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `removeUserlog` | 1 / 1 | ISPlayerStatsUserlogUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `requestPublicServersList` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `revertToKeyboardAndMouse` | 1 / 1 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `savePublicServerPings` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionChangeOwner` | 1 / 1 | ISFactionAddPlayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionChangeTitle` | 1 / 1 | ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionCreate` | 1 / 1 | ISCreateFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionDisband` | 1 / 1 | ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendFactionInvite` | 1 / 1 | ISFactionAddPlayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendGoogleAuth` | 1 / 1 | ConnectToServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendPersonalColor` | 1 / 1 | MainOptions | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendRequestInventory` | 1 / 1 | ISPlayerStatsManageInvUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseChangeOwner` | 1 / 1 | ISSafehouseAddPlayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseChangeRespawn` | 1 / 2 | ISSafehouseUI, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseChangeTitle` | 1 / 2 | ISSafehouseUI, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseClaim` | 1 / 1 | ISWorldObjectContextMenu | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseInvite` | 1 / 1 | ISSafehouseAddPlayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSafehouseRelease` | 1 / 2 | ISSafehouseUI, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sendSecretKey` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `setJoypadIgnoreAim` | 1 / 1 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `setJoypadIgnoreAimUntilCentered` | 1 / 1 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `_G` | `setMinMaxZombiesPerChunk` | 1 / 1 | ChallengeData | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `_G` | `setShowConnectionInfo` | 1 / 1 | ISUserPanelUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `setShowServerInfo` | 1 / 1 | ISUserPanelUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `showVehicleEditor` | 1 / 2 | ISVehicleMenu, ISDebugMenu | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `showWrongChatTabMessage` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `sortBrowserList` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `spawnpointsExistsForMod` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `steamGetInternetServerDetails` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `steamRequestInternetServersList` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `steamRequestServerRules` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `tradingUISendAddItem` | 1 / 1 | ISTradingUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `tradingUISendRemoveItem` | 1 / 1 | ISTradingUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `updateChatSettings` | 1 / 1 | ISChat | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `updatePingToServer` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `updateVisiblePingToServer` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `_G` | `writeLog` | 1 / 1 | ISLogSystem | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `zpopClearZombies` | 1 / 1 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `zpopNewRenderer` | 1 / 1 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `zpopSpawnNow` | 1 / 1 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `zpopSpawnTimeToZero` | 1 / 1 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `_G` | `InvMngUpdateItem` | 0 / 1 | ISItemEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addAreaHighlight` | 0 / 3 | ISAddNonPvpZoneUI, ISAddSafeZoneUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addRole` | 0 / 1 | ISRolesList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addVariableToSyncList` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addZombieSitting` | 0 / 2 | Trailer2_LimpWPScenario | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addZombiesEating` | 0 / 1 | Trailer2_LimpWPScenario | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addZombiesInBuilding` | 0 / 3 | Trailer2_PoliceScenario | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `addZombiesInOutfitArea` | 0 / 21 | Trailer3Scenario_GasStation, Trailer3Scenario_Roadtrip, Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `banUnbanUserAction` | 0 / 4 | ISUsersList, ISBannedIPViewer, ISBannedSteamIDViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `checkStringPattern` | 0 / 2 | ISItemsListTable | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `clearPVPEvents` | 0 / 1 | ISPVPLogToolUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `createRandomDeadBody` | 0 / 13 | Trailer3Scenario_Roadtrip, Trailer3Scenario, Trailer2Scenario | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `createZombie` | 0 / 4 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `debugFullyStreamedIn` | 0 / 1 | StreamMapWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `deleteRole` | 0 / 1 | ISRolesList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `doLuaDebuggerAction` | 0 / 3 | DebugToolstrip | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `drawOverheadMap` | 0 / 1 | StreamMapWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `endHelicopter` | 0 / 1 | ISGameDebugPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `endTextFileInput` | 0 / 1 | SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getAllRecipes` | 0 / 2 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getAnimationViewerState` | 0 / 9 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getAttachmentEditorState` | 0 / 4 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getBannedIPs` | 0 / 1 | ISBannedIPViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getBannedSteamIDs` | 0 / 1 | ISBannedSteamIDViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getCallframeTop` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getCapabilities` | 0 / 1 | ISModalEditRole | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getClassField` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getClassFieldVal` | 0 / 5 | ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getClassFunction` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getClassSimpleName` | 0 / 5 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getCoroutineCallframeStack` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getCoroutineObjStack` | 0 / 4 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getCoroutineTop` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getCurrentCoroutine` | 0 / 2 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getFMODEventPathList` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getFilenameOfCallframe` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getFilenameOfClosure` | 0 / 3 | LuaThreadWindow, ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getFirstLineOfClosure` | 0 / 3 | LuaThreadWindow, ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getFunctionsForFile` | 0 / 1 | SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getGameFilesTextInput` | 0 / 1 | SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getGameLocal` | 0 / 1 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getGameRemote` | 0 / 1 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getIsoEntitiesDebug` | 0 / 1 | ISEntityInstancesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLineNumber` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLoadedLua` | 0 / 1 | LuaFileBrowser | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLoadedLuaCount` | 0 / 1 | LuaFileBrowser | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLocalVarCount` | 0 / 2 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLocalVarName` | 0 / 2 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLocalVarStack` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLocalVarStackIndex` | 0 / 1 | LuaThreadWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLuaDebuggerErrorCount` | 0 / 2 | DebugErrorsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getLuaDebuggerErrors` | 0 / 1 | DebugErrorsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getMapDirectoryTable` | 0 / 1 | ISSpawnPointsEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getMethodParameter` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getMethodParameterCount` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getMinimumWorldLevel` | 0 / 1 | FireBrushUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getNetworkLocal` | 0 / 1 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getNetworkRemote` | 0 / 1 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getNumClassFields` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getNumClassFunctions` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getPerformanceLocal` | 0 / 1 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getPerformanceRemote` | 0 / 1 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getPlayerFromUsername` | 0 / 4 | ISAddSafeZoneUI, ISMiniScoreboardUI, ISUsersList +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getPlayerInfo` | 0 / 1 | InterpolationPlayerPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getSeamEditorState` | 0 / 6 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getShortenedFilename` | 0 / 2 | LuaFileBrowser, SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getSpriteModelEditorState` | 0 / 15 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getTileGeometryState` | 0 / 17 | TileGeometryEditor, TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getUsers` | 0 / 1 | ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getVehicleZoneAt` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `getZombieInfo` | 0 / 1 | InterpolationPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `hasBreakpoint` | 0 / 1 | SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `hasDataBreakpoint` | 0 / 4 | ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `hasDataReadBreakpoint` | 0 / 4 | ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `isCurrentExecutionPoint` | 0 / 1 | SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `isoRegionsRenderer` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `javaListRemoveAt` | 0 / 1 | SeamEditorUI_SeamTileList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `lineSeparator` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `moveRole` | 0 / 2 | ISRolesList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `networkUserAction` | 0 / 5 | ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `reloadEntitiesDebug` | 0 / 1 | ISEntityInstancesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `reloadEntityDebug` | 0 / 1 | ISEntityViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `reloadEntityFromScriptDebug` | 0 / 1 | ISEntityViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `reloadEntityScripts` | 0 / 1 | ISEntityInstancesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `reloadScripts` | 0 / 1 | ISScriptsDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `reloadXui` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `removeAllVehicles` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `removeTicket` | 0 / 1 | ISAdminTicketsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `requestPVPEvents` | 0 / 1 | ISPVPLogToolUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `requestRoles` | 0 / 1 | ISAdminPanelUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `requestUsers` | 0 / 2 | ISAdminPanelUI, ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `sendDebugRemoveItemFromContainer` | 0 / 1 | ISRemoveItemTool | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `sendDebugStory` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `sendPlayerNutrition` | 0 / 1 | ISStatsAndBody | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `sendPlayerStat` | 0 / 1 | ISStatsAndBody | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `sendSafezoneClaim` | 0 / 2 | ISAddSafeZoneUI, MultiplayerZoneEditorMode_Safehouse | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `setDefaultRoleFor` | 0 / 8 | ISRolesList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `setPuddles` | 0 / 1 | Trailer3Scenario_Arrival | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `setZoomLevels` | 0 / 1 | Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `setupRole` | 0 / 1 | ISModalEditRole | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `showWorldMapEditor` | 0 / 1 | ISDebugMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `spawnHorde` | 0 / 4 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `tabToX` | 0 / 12 | ObjectViewer, LuaThreadWindow, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `teleportPlayers` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `teleportToHimUserAction` | 0 / 1 | ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `teleportUserAction` | 0 / 1 | ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `testHelicopter` | 0 / 1 | ISGameDebugPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `toggleBreakOnChange` | 0 / 2 | ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `toggleBreakOnRead` | 0 / 2 | ObjectViewer, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `toggleBreakpoint` | 0 / 1 | SourceWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `toggleStatisticsTransmission` | 0 / 2 | ISStatisticsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `translatePointXInOverheadMapToWindow` | 0 / 2 | StreamMapWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `translatePointXInOverheadMapToWorld` | 0 / 4 | StreamMapWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `translatePointYInOverheadMapToWindow` | 0 / 2 | StreamMapWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `translatePointYInOverheadMapToWorld` | 0 / 4 | StreamMapWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `useStaticErosionRand` | 0 / 10 | Multiplayer, Trailer1Scenario, Trailer2_LimpWPScenario +7 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `_G` | `viewedTicket` | 0 / 1 | ISAdminTicketsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |

## Métodos estáticos

| Classe | Método | Chamadas em jogo / todas | Quem chama | Estado | Motivo |
|---|---|---|---|---|---|
| `org.joml.Vector2f` | `new` | 3 / 14 | EditVehicleState, WorldMapEditorMode_Streets, TileGeometryEditor_Tools +2 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `GameSounds` | `saveINI` | 2 / 2 | ISGameSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `GameSounds` | `getCategories` | 1 / 2 | ISGameSounds, AnimationClipViewer | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `GameSounds` | `getSoundsInCategory` | 1 / 2 | ISGameSounds, AnimationClipViewer | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `GameSounds` | `isPreviewPlaying` | 1 / 1 | ISGameSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `GameSounds` | `previewSound` | 1 / 1 | ISGameSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `GameSounds` | `stopPreview` | 1 / 1 | ISGameSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `ai.states.PlayerSitOnGroundState` | `instance` | 1 / 1 | ISJoystickButtonRadialMenu | não portada | sentar em móvel: getAdjacentPosition pede os quadros da animação e o modelo, e o estado PlayerSitOnFurnitureState é do cliente |
| `characters.CharacterInputBindingSet` | `createNewFromCurrent` | 1 / 1 | gamepadBinding | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `characters.CharacterJoypadAxis2dBinding` | `fromString` | 1 / 1 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `characters.CharacterJoypadButtonBinding` | `allBindings` | 1 / 1 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `characters.CharacterJoypadButtonBinding` | `fromString` | 1 / 1 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `characters.Faction` | `isAlreadyInFaction` | 4 / 4 | ISUserPanelUI, ISFactionAddPlayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `canCreateFaction` | 3 / 3 | ISUserPanelUI, ISCreateFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `getPlayerFaction` | 2 / 2 | ISFactionUI, ISUserPanelUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `factionExist` | 1 / 1 | ISCreateFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `tagExist` | 1 / 1 | ISCreateFactionTagUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.IsoPlayer` | `getAllSavedPlayers` | 1 / 1 | ISJoyPadListBox | não portada | segundo jogador na mesma tela, teclado na tela e escolha de outro personagem: pedem controle ou outro jogador |
| `characters.IsoPlayer` | `getCoopPVP` | 1 / 1 | Player | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.IsoPlayer` | `setCoopPVP` | 1 / 1 | Player | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `core.Clipboard` | `setClipboard` | 4 / 6 | ISVersionWaterMark, WorldMapEditor, MainScreen +3 | não portada | teclado na tela, área de transferência e navegador: pedem o sistema operacional, no cliente |
| `core.Core` | `getMyDocumentFolder` | 1 / 1 | WorkshopSubmitScreen | não portada | teclado na tela, área de transferência e navegador: pedem o sistema operacional, no cliente |
| `core.stash.StashSystem` | `doStashItem` | 1 / 2 | ClientCommands, StashDebug | fora: depuração | ferramenta de administrador (ClientCommands.debugAction, StashDebug) |
| `core.znet.SteamWorkshopItem` | `getAllowedTags` | 1 / 1 | WorkshopSubmitScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `entity.GameEntityFactory` | `AddComponent` | 1 / 1 | ClientCommands | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `entity.GameEntityFactory` | `RemoveComponentType` | 1 / 1 | ClientCommands | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `gizmo.Gizmos` | `getInstance` | 4 / 4 | ISExtendedPlacementUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `globalObjects.CGlobalObjectSystem` | `new` | 5 / 5 | CCampfireSystem, CFarmingSystem, CFeedingTroughSystem +2 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `globalObjects.SGlobalObjectSystem` | `new` | 5 / 5 | SCampfireSystem, SFarmingSystem, SFeedingTroughSystem +2 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `input.JoypadAxis1d` | `getAxisCount` | 4 / 4 | ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `input.JoypadAxis1d` | `fromIndex` | 3 / 3 | ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `input.JoypadButton` | `fromIndex` | 4 / 4 | JoyPadSetup, ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `input.JoypadButton` | `isButtonDown` | 2 / 2 | JoyPadSetup | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `input.JoypadButton` | `getButtonCount` | 1 / 1 | ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `inventory.ItemPickerJava` | `keyNamerBuilding` | 1 / 2 | ClientCommands, DebugContextMenu | fora: depuração | ferramenta de administrador (ClientCommands.debugAction, StashDebug) |
| `inventory.RecipeManager` | `getNumberOfTimesRecipeCanBeDone` | 7 / 9 | ISLightSourceRadialMenu, ISInventoryPaneContextMenu, RecipeTests | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `getAvailableItemsNeeded` | 4 / 5 | ISInventoryPaneContextMenu, ISCraftAction, RecipeTests | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `GetMovableRecipeTool` | 2 / 2 | ISInventoryPaneContextMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `IsRecipeValid` | 2 / 4 | ISInventoryPaneContextMenu, ISCraftAction, RecipeTests | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `PerformMakeItem` | 2 / 4 | ISMoveableSpriteProps, ISCraftAction, RecipeTests | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `getUniqueRecipeItems` | 2 / 2 | ISLightSourceRadialMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `getAvailableItemsAll` | 1 / 2 | ISInventoryPaneContextMenu, RecipeTests | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `inventory.RecipeManager` | `getSourceItemsNeeded` | 1 / 1 | ISCraftAction | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `iso.IsoGridSquare` | `getNew` | 1 / 1 | buildRecipeCode | não portada | faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código) |
| `iso.areas.NonPvpZone` | `getNonPvpZone` | 1 / 1 | ISEquippedItem | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `isSafeHouse` | 8 / 8 | ISBuildUtil, ISInventoryTransferAction, ISBuildIsoEntity +4 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `hasSafehouse` | 4 / 4 | ISUserPanelUI, ISSafehouseUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getSafehouseList` | 3 / 11 | MapSpawnSelect, ISSafehouseUI, MultiplayerZoneEditorMode_Safehouse +3 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `new` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.PVPLogTool` | `logKill` | 2 / 2 | ISKillAnimal, ISKillAnimalInInventory | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `new` | 1 / 1 | ISMPEditServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `new` | 3 / 3 | CoopOptionsScreen, ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `scripting.objects.ModelAttachment` | `new` | 1 / 2 | EditVehicleState, AttachmentEditorUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.ui.XuiManager` | `GetLayout` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiManager` | `GetSkin` | 1 / 1 | ISEntityBuildMenu | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `text.templating.ReplaceProviderCharacter` | `new` | 2 / 2 | TemplateReplacers | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `ui.RadialProgressBar` | `new` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `vehicles.UI3DScene` | `new` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.WorldMapVisitedServer` | `getInstance` | 3 / 3 | ClientCommands, ISReadABook | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `fmod.fmod.FMODDebugEventPlayer` | `new` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `se.krka.kahlua.vm.KahluaUtil` | `identityHashCode` | 0 / 1 | ObjectViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `se.krka.kahlua.vm.KahluaUtil` | `rawTostring2` | 0 / 14 | ObjectViewer, LuaThreadWindow, WatchWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `Lua.MapObjects` | `debugLoadChunk` | 0 / 3 | MapObjectTests, TimedActionsTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `ai.states.ZombieOnGroundState` | `instance` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.Faction` | `getFactions` | 0 / 3 | ISFactionsList, ISAdminPanelUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getInstance` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Clipboard` | `getClipboard` | 0 / 2 | ISTeleportDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Colors` | `GetColorNames` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `UnfocusActiveTextEntryBox` | 0 / 4 | ISTeleportDebugUI, ISItemsListTable, ISItemsListViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `isDevMode` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Translator` | `loadFiles` | 0 / 2 | DebugContextMenu, ISDebugMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `new` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugCSVExport` | `doCSV` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugCSVExportFirearms` | `doCSV` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugCSVExportFluidContainers` | `doCSV` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugCSVExportMoveableTiles` | `doCSV` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `getDebugTypes` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `getLogSeverityForSelectedProfile` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `getProfileAliases` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `getProfileNames` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `getSelectedProfileName` | 0 / 3 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `invokeProfile` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `invokeSelectedProfile` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `log` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `updateSelectedProfile` | 0 / 2 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `updateSelectedProfileAll` | 0 / 2 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugLog` | `writeConfigFile` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.LogSeverity` | `getValueList` | 0 / 2 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.objects.ObjectDebuggerLua` | `AllocList` | 0 / 5 | ISEntityViewPanel, ISFluidViewPanel, ISScriptViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.objects.ObjectDebuggerLua` | `GetLines` | 0 / 5 | ISEntityViewPanel, ISFluidViewPanel, ISScriptViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.objects.ObjectDebuggerLua` | `ReleaseList` | 0 / 5 | ISEntityViewPanel, ISFluidViewPanel, ISScriptViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeValueType` | `IsNumeric` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.crafting.recipe.CraftRecipeManager` | `debugPrintTagManagerLines` | 0 / 1 | ISCraftRecipeTagsDebugPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.crafting.recipe.CraftRecipeManager` | `getRecipesForTag` | 0 / 1 | ISCraftRecipeTagsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.crafting.recipe.CraftRecipeManager` | `getTagGroups` | 0 / 1 | ISCraftRecipeQueriesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.crafting.recipe.CraftRecipeSort` | `alphaNumeric` | 0 / 1 | ISCraftRecipeIconsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.fluids.Fluid` | `getAllFluidItemsDebug` | 0 / 1 | ISFluidItemsViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.fluids.Fluid` | `getAllFluids` | 0 / 3 | ISFluidCategoriesViewPanel, ISFluidMixerViewPanel, ISFluidOverviewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.fluids.FluidCategory` | `getList` | 0 / 1 | ISFluidCategoriesViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.fluids.FluidContainer` | `CreateContainer` | 0 / 1 | ISFluidMixerViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `erosion.ErosionMain` | `ChunkLoaded` | 0 / 1 | DebugDemoTime | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `erosion.ErosionMain` | `LoadGridsquare` | 0 / 4 | TimedActionsTests, DebugDemoTime | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `input.Mouse` | `getXA` | 0 / 1 | ISRolesList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `input.Mouse` | `getYA` | 0 / 1 | ISRolesList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `input.Mouse` | `setCursorVisible` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.ItemPickerJava` | `doRollItem` | 0 / 2 | ISLootStressTestUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.ItemPickerJava` | `getItemContainer` | 0 / 2 | ISLootStressTestUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `Enable` | 0 / 3 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `GetColorForLine` | 0 / 1 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `GetLines` | 0 / 1 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `GetSaveDir` | 0 / 1 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `IsEnabled` | 0 / 2 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `SaveToFile` | 0 / 1 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `getMonitorID` | 0 / 2 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.recipemanager.RecipeMonitor` | `getRecipe` | 0 / 1 | ISRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `parseDistributions` | 0 / 1 | ISServerSandboxOptionsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `addNonPvpZone` | 0 / 4 | MultiplayerZoneEditorMode_NonPVP, ISAddNonPvpZoneUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getAllZones` | 0 / 9 | MultiplayerZoneEditorMode_NonPVP, ISPvpZonePanel, ISAddNonPvpZoneUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getZoneByTitle` | 0 / 1 | ISAddNonPvpZoneUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `removeNonPvpZone` | 0 / 4 | MultiplayerZoneEditorMode_NonPVP, ISPvpZonePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.SafeHouse` | `getSafehouseOverlapping` | 0 / 3 | MultiplayerZoneEditorMode_Safehouse | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegions` | `getDataChunk` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegions` | `getLogger` | 0 / 2 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegions` | `getSquareFlags` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateColorInfo` | `writeColorInfoConfig` | 0 / 1 | ClimateColorsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getWindNoiseBase` | 0 / 1 | WindDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getWindNoiseFinal` | 0 / 1 | WindDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getWindTickFinal` | 0 / 1 | WindDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `Clear` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `getDebugDraw` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `getFlare` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `getFlareCount` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `getFlareID` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `launchFlare` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares` | `setDebugDraw` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getAlphaCircleAlpha` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getAlphaCircleRad` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getBaseAlpha` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getBottomAlphaHeight` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getColorB` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getColorG` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getColorR` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getMaxXOffset` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getMaxYOffset` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getMinXOffset` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getOctaves` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getRenderEveryXRow` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getRenderXRowsFromCenter` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getSecondLayerAlpha` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `getTopAlphaHeight` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `isDrawDebugColors` | 0 / 2 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `isEnableEditing` | 0 / 2 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `isHighQuality` | 0 / 2 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `isRenderCurrentLayerOnly` | 0 / 2 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `isRenderEndOnly` | 0 / 2 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `isRenderOnlyOneRow` | 0 / 2 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setAlphaCircleAlpha` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setAlphaCircleRad` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setBaseAlpha` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setBottomAlphaHeight` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setColorB` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setColorG` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setColorR` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setDrawDebugColors` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setEnableEditing` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setHighQuality` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setMaxXOffset` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setMaxYOffset` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setMinXOffset` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setOctaves` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setRenderCurrentLayerOnly` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setRenderEndOnly` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setRenderEveryXRow` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setRenderOnlyOneRow` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setRenderXRowsFromCenter` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setSecondLayerAlpha` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fog.ImprovedFog` | `setTopAlphaHeight` | 0 / 1 | NewFogDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `new` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `network.PVPLogTool` | `getEvents` | 0 / 1 | ISPVPLogToolUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `network.ServerOptions` | `getInstance` | 0 / 3 | ISServerOptions | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase` | `removeAllVehiclesOnZone` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptType` | `GetEnumListLua` | 0 / 1 | ISScriptsDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiManager` | `GetCombinedScripts` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiManager` | `GetLayoutScript` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiManager` | `GetStyleScript` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `getInstance` | 0 / 22 | SeamEditorUI_TileList2, SeamEditorUI, SeamEditorUI_SeamTileList +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `spriteModel.SpriteModelManager` | `getInstance` | 0 / 2 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `getInstance` | 0 / 14 | TileGeometryEditor_TileList2, TileGeometryEditor_EditMode, TileGeometryEditor_TileList +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `getInstance` | 0 / 18 | TileGeometryEditor_EditMode, TileGeometryEditor, TileGeometryEditor_TileList +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileGeometryManager` | `getInstance` | 0 / 12 | TileGeometryEditor_EditMode, SeamEditorUI, TileGeometryEditor +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `ui.UIManager` | `getLastPicked` | 0 / 1 | DebugChunkState_ObjectPickerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `ui.UIManager` | `isShowLuaDebuggerOnError` | 0 / 1 | DebugToolstrip | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `ui.UIManager` | `setShowLuaDebuggerOnError` | 0 / 1 | DebugToolstrip | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |

## Métodos de objeto

| Classe | Método | Chamadas em jogo / todas | Quem chama | Estado | Motivo |
|---|---|---|---|---|---|
| `java.lang.String` | `gsub` | 83 / 112 | ISPrintMediaTextPanel, ISRichTextPanel, WorkshopSubmitScreen +29 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `len` | 29 / 30 | ISLcdBar, ISChat, ISRadioInteractions +11 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `contains` | 20 / 20 | ISCutHair, Vehicles, ISWorldObjectContextMenu +7 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `lower` | 14 / 15 | CharacterCreationMain, ISComboBox, ISLcdBar +3 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `split` | 6 / 6 | ISLiteratureUI, MainScreen, MapSpawnSelect | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `trim` | 3 / 3 | ISDuplicateKeybindDialog, ISSetKeybindDialog | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `match` | 2 / 7 | forageSystem, ISMoveableSpriteProps, SeamEditorUI +4 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.HashMap` | `put` | 6 / 6 | Vehicles | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.HashMap` | `size` | 4 / 8 | ISUIWriteJournal, ISDesignationAnimalZoneUI, ISHutchMenu +2 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.HashMap` | `clear` | 3 / 3 | ClientCommands, ISInventoryPage | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.HashMap` | `get` | 3 / 7 | Vehicles, SeamEditorUI, TileGeometryEditor | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.HashMap` | `values` | 1 / 1 | ISDesignationAnimalZoneUI | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.LinkedList` | `get` | 7 / 7 | ISInventoryPaneContextMenu, ISFixAction, ISFixVehiclePartAction | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.LinkedList` | `size` | 3 / 3 | ISInventoryPaneContextMenu | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `contains` | 5 / 5 | ISHandcraftAction, ISDisassembleMenu, ISPickUpGroundCoverItem +1 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `clear` | 4 / 5 | CharacterCreationProfession, CoopCharacterCreation, SurvivorSwap +2 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `add` | 3 / 3 | SurvivorSwap, ISAttachAnimalToPlayer, ISAttachAnimalToTree | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `isEmpty` | 3 / 3 | ISAnimalContextMenu, ISAttachAnimalToTree, ISReadABook | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `indexOf` | 2 / 2 | buildRecipeCode | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `remove` | 2 / 2 | ISAttachAnimalToPlayer, ISPickupAnimal | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.List` | `set` | 2 / 2 | buildRecipeCode | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.util.Stack` | `get` | 1 / 1 | ISInventoryPaneContextMenu | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector2f` | `x` | 7 / 10 | EditVehicleState, TileGeometryEditor_EditMode | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `org.joml.Vector2f` | `y` | 7 / 10 | EditVehicleState, TileGeometryEditor_EditMode | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `org.joml.Vector2f` | `set` | 4 / 4 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `org.joml.Vector2f` | `add` | 2 / 2 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `org.joml.Vector3f` | `setComponent` | 9 / 23 | EditVehicleState, TileGeometryEditor_Tools, TileGeometryEditor_SceneTiles | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector3f` | `get` | 8 / 8 | ISVehicleSeatUI | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector3f` | `add` | 4 / 7 | EditVehicleState, TileGeometryEditor_Tools, SpriteModelEditor | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector3f` | `mul` | 4 / 7 | EditVehicleState, TileGeometryEditor_Tools, SpriteModelEditor | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector3f` | `set` | 4 / 7 | EditVehicleState, SpriteModelEditor, TileGeometryEditor_EditMode | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `SandboxOptions` | `saveGameFile` | 1 / 1 | SandboxOptions | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `audio.GameSound` | `getMasterName` | 2 / 2 | ISGameSoundVolumeControl | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `audio.GameSound` | `getName` | 2 / 3 | ISGameSounds, AnimationClipViewer | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `audio.GameSound` | `getUserVolume` | 1 / 1 | ISGameSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `audio.GameSound` | `setUserVolume` | 1 / 1 | ISGameSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `buildingRooms.BREBuilding` | `createRoom` | 2 / 2 | ISBuildingRoomsEditor_ToolAddRect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `buildingRooms.BRERoom` | `addRectangle` | 3 / 3 | ISBuildingRoomsEditor_ToolAddRect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `buildingRooms.BRERoom` | `removeRectangle` | 1 / 1 | ISBuildingRoomsEditor_ToolRemoveRect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `buildingRooms.BuildingRoomsEditor` | `canAddRoomRectangle` | 3 / 3 | ISBuildingRoomsEditor_ToolAddRect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `buildingRooms.BuildingRoomsEditor` | `setHighlightRectForDeletion` | 2 / 2 | ISBuildingRoomsEditor_ToolRemoveRect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `buildingRooms.BuildingRoomsEditor` | `createBuilding` | 1 / 1 | ISBuildingRoomsEditor_ToolAddRect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.BodyDamage.Thermoregulator` | `reset` | 1 / 1 | ISClothingInsPanel | fora: depuração | botão -reset- que só aparece no modo de depuração |
| `characters.CharacterInputBindingSet` | `setBindingsToCurrent` | 1 / 1 | gamepadBinding | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `characters.CharacterJoypadButtonBinding` | `addBinding` | 1 / 1 | CharacterJoypadBindingUIRow | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `characters.CheatType` | `getTooltip` | 1 / 1 | ISVersionWaterMark | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `getTag` | 2 / 2 | ISCreateFactionTagUI, ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `setTag` | 2 / 2 | ISCreateFactionTagUI, ISFactionUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.Faction` | `canCreateTag` | 1 / 1 | ISCreateFactionTagUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.IsoGameCharacter` | `getWornItems` | 14 / 14 | MannequinSwitchOutfit, MannequinWearAll | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `getInventory` | 6 / 6 | ISMoveableSpriteProps | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `setHealth` | 4 / 4 | ISMoveableSpriteProps | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `isMovablesCheat` | 3 / 3 | ISMoveableSpriteProps | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `getHealth` | 2 / 2 | ISMoveableSpriteProps | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `isOnFire` | 2 / 2 | FireFighting, ISPutOutFire | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `StopBurning` | 1 / 1 | ISPutOutFire | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `getBaseForceOpenChance` | 1 / 1 | ISForceOpen | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `isInvincible` | 1 / 1 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoPlayer` | `getLastHitCharacter` | 6 / 6 | OnBreak | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `characters.IsoPlayer` | `teleportTo` | 4 / 15 | ISInventoryPaneContextMenu, ISMiniMap, ISWorldMap +11 | não portada | não há pedido à cena para mudar o jogador de lugar; só mapa com trapaça |
| `characters.IsoPlayer` | `climbDown` | 2 / 2 | ISClimbLadderAction, ISClimbSheetRopeAction | não portada | é da máquina de estados da animação e do combate, que estão no cliente (zomboid-client, fora desta tarefa) |
| `characters.IsoPlayer` | `isSaveFileInUse` | 1 / 1 | ISJoyPadListBox | não portada | segundo jogador na mesma tela, teclado na tela e escolha de outro personagem: pedem controle ou outro jogador |
| `characters.IsoPlayer` | `setClothingItem_Back` | 1 / 12 | SpawnItems, RecipeTests, Trailer2_LimpWPScenario +8 | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `characters.IsoPlayer` | `setClothingItem_Feet` | 1 / 2 | AReallyCDDAy, RecipeTests | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `characters.IsoPlayer` | `setClothingItem_Legs` | 1 / 2 | AReallyCDDAy, RecipeTests | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `characters.IsoPlayer` | `setClothingItem_Torso` | 1 / 2 | AReallyCDDAy, RecipeTests | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `characters.IsoPlayer` | `setFemale` | 1 / 13 | SurvivorSwap, FenrisScenario, Trailer1Scenario +10 | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `characters.IsoPlayer` | `setOutlineHighlight` | 1 / 4 | ISPickCharacterCursor, ISDebugAnimationTextUI | não portada | segundo jogador na mesma tela, teclado na tela e escolha de outro personagem: pedem controle ou outro jogador |
| `characters.IsoPlayer` | `setOutlineHighlightCol` | 1 / 2 | ISPickCharacterCursor, ISDebugAnimationTextUI | não portada | segundo jogador na mesma tela, teclado na tela e escolha de outro personagem: pedem controle ou outro jogador |
| `characters.IsoPlayer` | `setSpeakColourInfo` | 1 / 1 | MainOptions | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.IsoZombie` | `getAttachedItem` | 4 / 4 | OnBreak | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `characters.IsoZombie` | `getLastHitPart` | 1 / 1 | OnBreak | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `characters.IsoZombie` | `reportEvent` | 1 / 1 | OnBreak | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `characters.IsoZombie` | `setAttachedItem` | 1 / 1 | OnBreak | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `characters.MoveDeltaModifiers` | `setMaxTurnDelta` | 2 / 2 | ISClimbOverFence, ISClimbThroughWindow | não portada | é da máquina de estados da animação e do combate, que estão no cliente (zomboid-client, fora desta tarefa) |
| `characters.Safety` | `isToggleAllowed` | 1 / 1 | Player | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.SurvivorDesc` | `dressInNamedOutfit` | 1 / 1 | CharacterCreationMain | não portada | roupa pronta por nome na criação (opção All Clothes Unlocked): a montagem da roupa só existe dentro do sorteio dos zumbis (zombie_outfits.rs) |
| `characters.animals.AnimalChunk` | `addTracksStr` | 5 / 5 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.AnimalChunk` | `getVirtualAnimals` | 2 / 2 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.AnimalChunk` | `deleteTracks` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.AnimalChunk` | `getAnimalsTracks` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.IsoAnimal` | `addDebugBucketOfMilk` | 2 / 2 | ISAnimalContextMenu, ClientCommands | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.IsoAnimal` | `playSoundDebug` | 1 / 1 | ISAnimalContextMenu | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.IsoAnimal` | `sendImmediateToClients` | 1 / 1 | ButcheringUtil | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `characters.animals.VirtualAnimal` | `forceEat` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.VirtualAnimal` | `forceRest` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.VirtualAnimal` | `forceStopEat` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.VirtualAnimal` | `forceWakeUp` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.VirtualAnimal` | `isEating` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `characters.animals.VirtualAnimal` | `isSleeping` | 1 / 1 | ISWorldMap | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `chat.ChatMessage` | `getTextWithPrefix` | 3 / 3 | ISChat, ISAlert | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `chat.ChatMessage` | `isShowAuthor` | 1 / 1 | ISAlert | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `config.ConfigOption` | `getValueAsString` | 12 / 17 | ServerSettingsScreen, SandboxOptions, ISMiniMap +4 | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `config.ConfigOption` | `isValidString` | 2 / 3 | SandboxOptions, ServerSettingsScreen, ISServerSandboxOptionsUI | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `config.EnumConfigOption` | `getNumValues` | 2 / 3 | ServerSettingsScreen, ISServerOptionsChange | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `config.StringConfigOption` | `getSplitCSVList` | 1 / 1 | forageSystem | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `core.Core` | `getOffscreenWidth` | 4 / 4 | ISWeather | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `core.Core` | `getAccountUsed` | 3 / 3 | CharacterCreationMain | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `core.Core` | `setAccountUsed` | 2 / 2 | CharacterCreationMain, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `core.Core` | `setForceSnow` | 2 / 2 | WinterIsComing | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `core.Core` | `setNoSave` | 2 / 2 | ISMPEnterPassword, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `core.Core` | `setAnimalCheat` | 1 / 2 | ISAnimalContextMenu, DebugContextMenu | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `core.SpriteRenderer` | `render` | 1 / 1 | GridSquareSelector | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `core.SpriteRenderer` | `renderPoly` | 1 / 1 | ISBuildingBlueprintManager | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `core.SpriteRenderer` | `renderRect` | 1 / 1 | ISBuildingBlueprintManager | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `core.znet.SteamUGCDetails` | `getFileSize` | 1 / 1 | ServerWorkshopItemScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `core.znet.SteamWorkshopItem` | `getFolderName` | 1 / 1 | WorkshopSubmitScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `debug.DebugOptions` | `getBoolean` | 12 / 30 | ISComponentsTabPanel, ISEntityWindow, ISContextMenu +13 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `debug.DebugOptions` | `getOptionByName` | 1 / 1 | ISVehicleMechanics | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `entity.ComponentType` | `CreateComponent` | 1 / 1 | ClientCommands | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `entity.GameEntity` | `getSquare` | 1 / 1 | ISWorldObjectContextMenu | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `entity.components.crafting.BaseCraftingLogic` | `updateFloorContainer` | 1 / 1 | ISBuildingObject | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `entity.components.resources.ResourceEnergy` | `getEnergyRatio` | 4 / 4 | ISEnergyBar | não portada | o port não tem recurso de energia nem de fluido nas entidades |
| `entity.components.resources.ResourceFluid` | `getGameEntity` | 2 / 2 | ISFluidContainer, ISFluidUtil | não portada | o port não tem recurso de energia nem de fluido nas entidades |
| `entity.components.resources.ResourceFluid` | `getFluidContainer` | 1 / 1 | ISFluidContainer | não portada | o port não tem recurso de energia nem de fluido nas entidades |
| `gizmo.Gizmos` | `setGizmo` | 2 / 2 | ISExtendedPlacementUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `gizmo.Gizmos` | `getRotateGizmo` | 1 / 1 | ISExtendedPlacementUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `gizmo.Gizmos` | `getTranslateGizmo` | 1 / 1 | ISExtendedPlacementUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `input.JoypadAxis1d` | `getDeadZone` | 3 / 3 | ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `input.JoypadAxis1d` | `setDeadZone` | 2 / 2 | ISControllerTestPanel | não portada | controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre |
| `inventory.InventoryItem` | `getUsingPlayer` | 2 / 2 | ISEntityUI | não portada | tela de entidade aberta a partir de um item na mão; a dos objetos do mapa responde |
| `inventory.InventoryItem` | `setTexture` | 2 / 2 | ServerCommands | não portada | caso raro ou de depuração do item (ver NOT PORTED no código) |
| `inventory.InventoryItem` | `removeFromWorld` | 1 / 1 | ISGrabItemAction | não portada | caso raro ou de depuração do item (ver NOT PORTED no código) |
| `inventory.ItemContainer` | `setCapacity` | 1 / 1 | SCampfireGlobalObject | não portada | fogueira e cocho: o recipiente do sprite já existe; na fogueira o original nem chega aqui (ItemContainer.new com 5 argumentos falha) |
| `inventory.types.InventoryContainer` | `generateLoot` | 2 / 2 | TheBunker | não portada | só cenário de desafio (TheBunker) |
| `iso.BuildingDef` | `getRooms` | 2 / 2 | BuildingHelper | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.IsoCell` | `getFreeTile` | 2 / 2 | BuildingHelper | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.IsoCell` | `getHeight` | 2 / 2 | ISTableLayout, ISWidgetRecipesPanel | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoCell` | `getWidth` | 2 / 2 | ISTableLayout, ISWidgetRecipesPanel | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoCell` | `getChunkMap` | 1 / 1 | ChunkReader | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.IsoChunk` | `getGridSquare` | 1 / 1 | ChunkReader | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.IsoChunkMap` | `getChunk` | 1 / 1 | ChunkReader | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.IsoChunkMap` | `getWidthInTiles` | 1 / 1 | ChunkReader | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.IsoGridSquare` | `AddStairs` | 1 / 1 | ISWoodenStairs | não portada | faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código) |
| `iso.IsoMovingObject` | `getContainer` | 7 / 7 | ISInventoryPage, ISButtonPrompt, ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `getCurrentSquare` | 4 / 4 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `getID` | 2 / 2 | ISRadioAndTvMenu, ISMoveableCursor | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `getModData` | 2 / 2 | ISBuryCorpse | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `getSquare` | 2 / 2 | ISObjectClickHandler, ISBuryCorpse | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoObject` | `setContainer` | 2 / 2 | ISFeedingTroughMenu, SCampfireGlobalObject | não portada | fogueira e cocho: o recipiente do sprite já existe; na fogueira o original nem chega aqui (ItemContainer.new com 5 argumentos falha) |
| `iso.IsoObject` | `setDoRender` | 2 / 2 | ISMoveableCursor | não portada | faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código) |
| `iso.IsoObject` | `isDestroyed` | 1 / 1 | ISObjectClickHandler | não portada | faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código) |
| `iso.RoomDef` | `getProceduralSpawnedContainer` | 4 / 4 | ISInventoryPage, ClientCommands | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `iso.areas.IsoBuilding` | `removeZombies` | 2 / 2 | TheBunker | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.areas.IsoBuilding` | `getRandomRoomExcluding` | 1 / 1 | AReallyCDDAy | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.areas.IsoBuilding` | `turnOffLightsAndUnplug` | 1 / 1 | TheBunker | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.areas.IsoRoom` | `forceAlarm` | 1 / 1 | 28MinutesLater | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.areas.IsoRoom` | `getLightSwitches` | 1 / 2 | TheBunker, DebugChunkState_SquarePanel | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.areas.IsoRoom` | `getRandomSquare` | 1 / 1 | AReallyCDDAy | não portada | só cenário de desafio, ou código que o jogo não alcança |
| `iso.areas.SafeHouse` | `getTitle` | 2 / 5 | ISSafehouseAddPlayerUI, MultiplayerZoneEditorMode_Safehouse, ISSafehousesList | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `isRespawnInSafehouse` | 2 / 3 | ISSafehouseUI, MapSpawnSelect, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `playerAllowed` | 2 / 2 | ISDestroyCursor, ISDestroyStuffAction | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `alreadyHaveSafehouse` | 1 / 1 | ISSafehouseAddPlayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getDatetimeCreatedStr` | 1 / 1 | ISSafehouseUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getH` | 1 / 1 | MapSpawnSelect | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getHitPoints` | 1 / 1 | ISSafehouseUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getOwner` | 1 / 2 | MapSpawnSelect, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getPlayers` | 1 / 1 | MapSpawnSelect | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getW` | 1 / 1 | MapSpawnSelect | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getX` | 1 / 4 | MapSpawnSelect, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.areas.SafeHouse` | `getY` | 1 / 4 | MapSpawnSelect, MultiplayerZoneEditorMode_Safehouse | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.objects.IsoDeadBody` | `getWornItems` | 14 / 14 | MannequinSwitchOutfit, MannequinWearAll | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.IsoDeadBody` | `getObjectIDAsLong` | 1 / 1 | ISButcherAnimal | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `iso.objects.IsoFeedingTrough` | `sendSyncEntity` | 4 / 4 | ClientCommands | não portada | recipiente e campos do cocho: o port os tira da definição do sprite; sendSyncEntity é só de rede |
| `iso.objects.IsoFeedingTrough` | `setContainer` | 1 / 1 | ClientCommands | não portada | recipiente e campos do cocho: o port os tira da definição do sprite; sendSyncEntity é só de rede |
| `iso.objects.IsoLightSwitch` | `createLightSource` | 1 / 1 | ISMoveableSpriteProps | não portada | faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código) |
| `iso.objects.IsoMannequin` | `setMannequinScriptName` | 1 / 3 | ClientCommands, DebugContextMenu | fora: depuração | só o comando de depuração mannequinCreateItem chama |
| `iso.objects.IsoWaveSignal` | `getDeviceData` | 3 / 3 | ISMoveablesAction, ISMoveableSpriteProps | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.IsoWaveSignal` | `getSpriteConfig` | 3 / 3 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.IsoWaveSignal` | `getSquare` | 2 / 2 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.IsoWaveSignal` | `getContainer` | 1 / 1 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.IsoWaveSignal` | `getX` | 1 / 1 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.IsoWaveSignal` | `getY` | 1 / 1 | ISObjectClickHandler | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.objects.interfaces.BarricadeAble` | `getNorth` | 1 / 1 | MOBarricade | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.sprite.IsoSprite` | `setName` | 1 / 1 | TransactionProcessor | não portada | faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código) |
| `iso.weather.ClimateManager` | `getThunderStorm` | 2 / 4 | ClientCommands, Trailer3Scenario_Roadtrip | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.weather.ClimateManager` | `triggerWinterIsComingStorm` | 2 / 2 | WinterIsComing | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.weather.ThunderStorm` | `triggerThunderEvent` | 2 / 4 | ClientCommands, Trailer3Scenario_Roadtrip | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.worldgen.WorldGenParams` | `setMaxXCell` | 1 / 1 | WorldSelect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.worldgen.WorldGenParams` | `setMaxYCell` | 1 / 1 | WorldSelect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.worldgen.WorldGenParams` | `setMinXCell` | 1 / 1 | WorldSelect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `iso.worldgen.WorldGenParams` | `setMinYCell` | 1 / 1 | WorldSelect | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `network.Account` | `getPlayerFirstAndLastName` | 4 / 4 | ISMPSelectAccount, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `setLastLogonNow` | 4 / 4 | ISMPEditAccount, ISMPEnterPassword, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `getUserName` | 3 / 3 | ISMPEditAccount, ISMPSelectAccount, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `encryptPwd` | 2 / 2 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `getLastLogon` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `getTimePlayed` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `setAuthType` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `setPlayerFirstAndLastName` | 1 / 1 | CharacterCreationMain | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `setSavePwd` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `setUseSteamRelay` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Account` | `setUserName` | 1 / 1 | ISMPEditAccount | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.DBTicket` | `getAnswer` | 4 / 9 | ISTicketsUI, ISAdminTicketsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.DBTicket` | `getMessage` | 2 / 4 | ISTicketsUI, ISAdminTicketsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.DBTicket` | `getAuthor` | 1 / 2 | ISTicketsUI, ISAdminTicketsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.DBTicket` | `getTicketID` | 1 / 5 | ISTicketsUI, ISAdminTicketsUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getPort` | 21 / 21 | MultiplayerUI, ISMPEditAccount, ISMPEditServer +3 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getServerPassword` | 9 / 9 | MultiplayerUI, ISMPEditAccount, ISMPEnterPassword +1 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getAccounts` | 7 / 7 | ISMPSelectAccount, ISMPEditAccount, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setMods` | 5 / 5 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getIp2` | 4 / 4 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setResponded` | 4 / 4 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `isPasswordProtected` | 3 / 3 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setServerPassword` | 3 / 3 | ISMPEditServer, ISMPEnterServerPwd | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getDisplayAddress` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getLocalIP` | 2 / 2 | ISMPEnterPassword, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getServerLoadingScreen` | 2 / 2 | ISMPEnterPassword, MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setLastWipe` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setMaxPlayers` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setPasswordProtected` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setPort` | 2 / 2 | ISMPEditServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setVersion` | 2 / 2 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getDisplayIp` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getDisplayPort` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getLastWipe` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getLastWipeDate` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getMapName` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `getSteamId` | 1 / 1 | BootstrapConnectPopup | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `isHosted` | 1 / 1 | BootstrapConnectPopup | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `isPublic` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `isResponded` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setFeatured` | 1 / 1 | MultiplayerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setIp` | 1 / 1 | ISMPEditServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Server` | `setName` | 1 / 1 | ISMPEditServer | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerOptions` | `getBoolean` | 38 / 41 | ISVehicleMenu, ISPerkLog, ISUserPanelUI +16 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerOptions` | `getInteger` | 13 / 13 | ISChat, ISInventoryPaneContextMenu, ISUserPanelUI +6 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerOptions` | `getOption` | 6 / 6 | SpawnItems, CoopOptionsScreen, MapSpawnSelect +1 | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getServerOptions` | 19 / 19 | ServerSettingsScreen, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getSandboxOptions` | 6 / 6 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getName` | 4 / 4 | CoopOptionsScreen, ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getErrorMsg` | 3 / 3 | CoopOptionsScreen, ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `isValid` | 3 / 3 | CoopOptionsScreen, ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `loadFiles` | 3 / 3 | ServerSettingsScreen, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `addSpawnRegion` | 2 / 2 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `saveFiles` | 2 / 2 | CoopOptionsScreen, ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `clearSpawnRegions` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `deleteFiles` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `duplicateFiles` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getNumSpawnRegions` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getSpawnRegionFile` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `getSpawnRegionName` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettings` | `saveSpawnPointsFile` | 1 / 1 | ServerSettingsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.ServerSettingsManager` | `isValidNewName` | 10 / 10 | ServerSettingsScreen, CoopOptionsScreen | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.Userlog` | `getIssuedBy` | 2 / 2 | ISPlayerStatsUI, ISPlayerStatsUserlogUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.WarManager$State` | `name` | 3 / 3 | ISEquippedItem | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.WarManager$War` | `getState` | 3 / 3 | ISEquippedItem | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.WarManager$War` | `getDefender` | 2 / 2 | ISWarManagerUI | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.WarManager$War` | `getTime` | 1 / 1 | ISEquippedItem | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `network.fields.ContainerID` | `getContainerType` | 3 / 3 | TransactionProcessor | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `popman.ZombiePopulationRenderer` | `setWallFollowerEnd` | 2 / 2 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `popman.ZombiePopulationRenderer` | `setWallFollowerStart` | 1 / 1 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `popman.ZombiePopulationRenderer` | `wallFollowerMouseMove` | 1 / 1 | ZombiePopulationWindow | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `radio.StorySounds.EventSound` | `getDataPoints` | 2 / 2 | ISSLEvent, ISSLFrame | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `radio.StorySounds.SLSoundManager` | `getStorySounds` | 1 / 1 | ISSLSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `radio.StorySounds.StorySound` | `getName` | 1 / 1 | ISSLSounds | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `radio.StorySounds.StorySoundEvent` | `getEventSounds` | 2 / 2 | ISSLEvent, ISSLFrame | não portada | tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som |
| `randomizedWorld.RandomizedWorldBase` | `addVehicle` | 1 / 1 | TopOfTheWorld | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.ScriptManager` | `getAllVehicleScripts` | 2 / 4 | EditVehicleState, ISVehicleMenu, AttachmentEditorUI +1 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.ScriptManager` | `getAllPhysicsShapes` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.ScriptManager` | `getGameSound` | 1 / 1 | ISReloadWeaponAction | não portada | é da máquina de estados da animação e do combate, que estão no cliente (zomboid-client, fora desta tarefa) |
| `scripting.ScriptManager` | `getMannequinScript` | 1 / 1 | ClientCommands | fora: depuração | só o comando de depuração mannequinCreateItem chama |
| `scripting.ScriptManager` | `getModelScript` | 1 / 7 | EditVehicleState, SpriteModelEditor, AttachmentEditorUI +1 | fora: depuração | ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração) |
| `scripting.entity.GameEntityScript` | `getComponentScriptFor` | 1 / 4 | ISEntityBuildMenu, ISEntityScriptsPanel, ISEntityViewPanel | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.entity.components.crafting.CraftRecipe` | `setProp1` | 2 / 2 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.entity.components.crafting.CraftRecipe` | `generateDebugText` | 1 / 1 | ISInventoryPaneContextMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.entity.components.crafting.CraftRecipe` | `setProp2` | 1 / 1 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.entity.components.ui.UiConfigScript` | `getEntityStyle` | 1 / 1 | ISEntityBuildMenu | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.entity.components.ui.UiConfigScript` | `getXuiSkinName` | 1 / 1 | ISEntityBuildMenu | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.objects.BaseScriptObject` | `getScriptObjectFullType` | 3 / 5 | ISCraftInventoryPanel, ISCraftInputItems, ISScriptsDebugWindow | fora: depuração | painel de administrador, opção de depuração ou tela de teste do controle |
| `scripting.objects.BaseScriptObject` | `getObsolete` | 1 / 1 | forageSystem | não portada | caso raro ou de depuração do item (ver NOT PORTED no código) |
| `scripting.objects.Item` | `canBeForaged` | 1 / 2 | ISInventoryPaneContextMenu, ISItemsListTable | fora: depuração | painel de administrador, opção de depuração ou tela de teste do controle |
| `scripting.objects.Item` | `canSpawnAsLoot` | 1 / 2 | ISInventoryPaneContextMenu, ISItemsListTable | fora: depuração | painel de administrador, opção de depuração ou tela de teste do controle |
| `scripting.objects.Item` | `getModule` | 1 / 1 | ISInventoryPaneContextMenu | não portada | caso raro ou de depuração do item (ver NOT PORTED no código) |
| `scripting.objects.Item` | `isCraftRecipeProduct` | 1 / 2 | ISInventoryPaneContextMenu, ISItemsListTable | fora: depuração | painel de administrador, opção de depuração ou tela de teste do controle |
| `scripting.objects.MannequinScript` | `getName` | 1 / 3 | ClientCommands, DebugContextMenu | fora: depuração | só o comando de depuração mannequinCreateItem chama |
| `scripting.objects.MannequinScript` | `isFemale` | 1 / 1 | ClientCommands | fora: depuração | só o comando de depuração mannequinCreateItem chama |
| `scripting.objects.ModelAttachment` | `getBone` | 1 / 2 | EditVehicleState, AttachmentEditorUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.ModelAttachment` | `setBone` | 1 / 2 | EditVehicleState, AttachmentEditorUI | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.MovableRecipe` | `setTool` | 2 / 2 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.MovableRecipe` | `setResult` | 1 / 1 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.MovableRecipe` | `setSource` | 1 / 1 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.MovableRecipe` | `setXpPerk` | 1 / 1 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.PhysicsShapeScript` | `getScriptObjectFullType` | 1 / 1 | EditVehicleState | fora: depuração | painel de administrador, opção de depuração ou tela de teste do controle |
| `scripting.objects.Recipe` | `getName` | 4 / 4 | ISLightSourceRadialMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe` | `findSource` | 3 / 3 | ISLightSourceRadialMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe` | `getResult` | 3 / 3 | ISLightSourceRadialMenu, ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe` | `getSource` | 1 / 3 | ISLightSourceRadialMenu, RecipeTests | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe$Result` | `getFullType` | 2 / 2 | ISLightSourceRadialMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe$Result` | `getModule` | 1 / 1 | ISMoveableSpriteProps | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe$Source` | `isDestroy` | 2 / 2 | ISLightSourceRadialMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.Recipe$Source` | `isKeep` | 1 / 1 | ISLightSourceRadialMenu | não portada | sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração |
| `scripting.objects.VehicleScript` | `getShadowExtents` | 6 / 6 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.VehicleScript` | `getShadowOffset` | 6 / 6 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.VehicleScript` | `addPhysicsShape` | 3 / 3 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.VehicleScript` | `setModelScale` | 2 / 2 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.VehicleScript` | `removePhysicsShape` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.VehicleScript` | `toBullet` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.objects.VehicleScript$PhysicsShape` | `getPhysicsShapeScript` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `scripting.ui.VectorPosAlign` | `getXmod` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.VectorPosAlign` | `getYmod` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiReference` | `getLayout` | 2 / 2 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiReference` | `getDynamic` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiReference` | `getReferenceLayout` | 1 / 2 | ISXuiBuilder, XuiDebugWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getVector` | 9 / 10 | ISXuiBuilder, XuiDebugLayoutWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getHsbFactor` | 4 / 4 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getXuiKey` | 4 / 4 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getMargin` | 2 / 2 | ISXuiBuilder, ISXuiTableLayout | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getPadding` | 2 / 2 | ISXuiBuilder, ISXuiTableLayout | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getTextAlign` | 2 / 2 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getPosAlign` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript` | `getXuiUUID` | 1 / 4 | ISXuiBuilder, XuiDebugWindow, XuiDebugLayoutWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiBoolean` | `value` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiColor` | `getB` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiColor` | `getG` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiColor` | `getR` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiColor` | `value` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiSpacing` | `isBottomPercent` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiSpacing` | `isLeftPercent` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiSpacing` | `isRightPercent` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiSpacing` | `isTopPercent` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiString` | `value` | 2 / 2 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiTextAlign` | `value` | 2 / 2 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `getH` | 6 / 6 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `getX` | 6 / 6 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `getY` | 6 / 6 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `getW` | 5 / 5 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `ishPercent` | 3 / 4 | ISXuiBuilder, XuiDebugLayoutWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `iswPercent` | 3 / 4 | ISXuiBuilder, XuiDebugLayoutWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `isxPercent` | 2 / 2 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVector` | `isyPercent` | 2 / 2 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiScript$XuiVectorPosAlign` | `value` | 1 / 1 | ISXuiBuilder | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiTableScript` | `getColumnCount` | 1 / 3 | ISXuiBuilder, XuiDebugWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `scripting.ui.XuiTableScript` | `getRowCount` | 1 / 3 | ISXuiBuilder, XuiDebugWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `text.templating.ReplaceProviderCharacter` | `addKey` | 1 / 1 | TemplateReplacers | não portada | OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente |
| `ui.AtomUI` | `setScaleX` | 5 / 5 | PrintMedia, Node, BuildUI +1 | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `setScaleY` | 5 / 5 | PrintMedia, Node, BuildUI +1 | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `getLuaAbsolutePosition` | 3 / 3 | FishWindow, Window, testUI | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `addNode` | 2 / 2 | Meta | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `getLuaLocalPosition` | 2 / 2 | testUI | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `removeNode` | 1 / 1 | Inventory | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `setPivotX` | 1 / 1 | Node | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUI` | `setPivotY` | 1 / 1 | Node | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUIText` | `setAutoWidth` | 3 / 3 | PrintMedia, FishWindow | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUITexture` | `animPause` | 1 / 1 | testUI | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUITexture` | `animPlay` | 1 / 1 | testUI | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUITexture` | `setAnimValues` | 1 / 1 | Texture | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.AtomUITexture` | `setSlice9` | 1 / 1 | Texture | não portada | biblioteca de telas XUI/Atom: sem as classes de estilo no port |
| `ui.Clock` | `getWidth` | 1 / 1 | ISButtonPrompt | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `ui.Clock` | `getX` | 1 / 1 | ISButtonPrompt | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `ui.Clock` | `getY` | 1 / 1 | ISButtonPrompt | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `ui.Clock` | `isVisible` | 1 / 1 | ISButtonPrompt | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `ui.RadialProgressBar` | `getTexture` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `getValue` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setAnchorBottom` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setAnchorLeft` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setAnchorRight` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setAnchorTop` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setColor` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setHeight` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setTexture` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setValue` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setWidth` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setX` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.RadialProgressBar` | `setY` | 1 / 1 | ISRadialProgressBar | fora: multijogador | só o botão de segurança do PvP (ISEquippedItem) cria essa barra |
| `ui.TextManager` | `CentreStringYOffset` | 1 / 1 | ISControllerTestPanel | fora: depuração | painel de administrador, opção de depuração ou tela de teste do controle |
| `ui.TextManager` | `getAllFonts` | 1 / 1 | WorldMapEditorMode_Style | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `clearVariable` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `clearVariables` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `getCharacter` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `getVariable` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `reportEvent` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `setAnimSetName` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UI3DModel` | `setVariable` | 1 / 1 | ISUI3DModel | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `ui.UIElement` | `EndOutline` | 1 / 1 | ISUIElement | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `ui.UIElement` | `StartOutline` | 1 / 1 | ISUIElement | não portada | desenho: o pedido à tela não existe na camada do Lua |
| `ui.UITextBox2` | `onTextChange` | 1 / 1 | ISOnScreenKeyboard | não portada | segundo jogador na mesma tela, teclado na tela e escolha de outro personagem: pedem controle ou outro jogador |
| `vehicles.BaseVehicle` | `damageObjects` | 1 / 1 | VehicleCommands | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `vehicles.BaseVehicle` | `getDebugZ` | 1 / 1 | ISVehicleAngles | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.BaseVehicle` | `setDebugZ` | 1 / 1 | ISVehicleAngles | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.EditVehicleState` | `fromLua0` | 2 / 2 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.EditVehicleState` | `fromLua1` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.EditVehicleState` | `setTable` | 1 / 1 | EditVehicleState | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `fromLua1` | 2 / 2 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `uiToScene` | 2 / 7 | EditVehicleState, SpriteModelEditor, TileGeometryEditor_Tools +1 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `fromLua0` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `fromLua2` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `fromLua6` | 1 / 6 | EditVehicleState, AnimationClipViewer, AttachmentEditorUI +2 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `fromLua7` | 1 / 3 | EditVehicleState, SpriteModelEditor, TileGeometryEditor | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `fromLua9` | 1 / 5 | EditVehicleState, AnimationClipViewer, AttachmentEditorUI +2 | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setAnchorBottom` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setAnchorLeft` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setAnchorRight` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setAnchorTop` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setHeight` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setWidth` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setX` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `vehicles.UI3DScene` | `setY` | 1 / 1 | ISUI3DScene | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.UIWorldMapV1` | `getDataFileByIndex` | 2 / 2 | WorldMapEditorMode_DataFiles | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.WorldMapVisitedServer` | `setKnownInSquares` | 2 / 2 | ClientCommands, ISReadABook | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `worldMap.WorldMapVisitedServer` | `forget` | 1 / 1 | ClientCommands | fora: multijogador | só servidor, cliente de rede, Steam ou tela de administração |
| `worldMap.streets.EditStreetV1` | `addPoint` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetV1` | `getNumPoints` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetsV1` | `setStreetData` | 2 / 2 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetsV1` | `addStreet` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetsV1` | `createEditorStreet` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetsV1` | `freeEditorStreet` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetsV1` | `removeStreet` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.EditStreetsV1` | `splitStreet` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.WorldMapStreetsV1` | `getEditorAPI` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `worldMap.streets.WorldMapStreetsV1` | `getStreetDataByRelativeFileName` | 1 / 1 | WorldMapEditorMode_Streets | fora: depuração | editor, ferramenta de desenvolvedor ou trapaça |
| `fmod.fmod.FMODDebugEventPlayer` | `clearParameterValue` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `getParameterCount` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `getParameterName` | 0 / 3 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `getParameterValue` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `initParameterValues` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `isGlobalParameter` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `play` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `setDurationMillis` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `setFollowPlayer` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `fmod.fmod.FMODDebugEventPlayer` | `setLoop` | 0 / 1 | ISFMODEventPlayerPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `java.lang.String` | `sub` | 0 / 3 | LuaThreadWindow | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `java.lang.String` | `upper` | 0 / 4 | ISUsersList | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector3f` | `equals` | 0 / 1 | TileGeometryEditor_EditMode | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `org.joml.Vector3f` | `sub` | 0 / 1 | SpriteModelEditor | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `ai.MapKnowledge` | `setKnownBlockedDoor` | 0 / 2 | AdminContextMenu, DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicIntensityEvent` | `getId` | 0 / 1 | ISMusicIntensityEventsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicIntensityEvents` | `clear` | 0 / 1 | ISMusicIntensityEventsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicIntensityEvents` | `getEventByIndex` | 0 / 1 | ISMusicIntensityEventsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicIntensityEvents` | `getEventCount` | 0 / 1 | ISMusicIntensityEventsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicIntensityEvents` | `getIntensity` | 0 / 1 | ISMusicIntensityEventsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicThreatConfig` | `getStatusIdByIndex` | 0 / 1 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicThreatStatus` | `getId` | 0 / 1 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicThreatStatus` | `getIntensity` | 0 / 1 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicThreatStatuses` | `getIntensity` | 0 / 1 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicThreatStatuses` | `getStatusByIndex` | 0 / 1 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `audio.MusicThreatStatuses` | `getStatusCount` | 0 / 1 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.AttachedItems.AttachedItem` | `getItem` | 0 / 1 | ISAttachedItemsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.AttachedItems.AttachedItems` | `get` | 0 / 1 | ISAttachedItemsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.BodyDamage` | `AddGeneralHealth` | 0 / 1 | ISStatsAndBody | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.BodyDamage` | `IncreasePanic` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.Thermoregulator` | `getNode` | 0 / 1 | ThermoDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.Thermoregulator$ThermalNode` | `getName` | 0 / 1 | ThermoDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.Thermoregulator$ThermalNode` | `hasDownstream` | 0 / 1 | ThermoDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.Thermoregulator$ThermalNode` | `hasUpstream` | 0 / 1 | ThermoDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.BodyDamage.Thermoregulator$ThermalNode` | `isCore` | 0 / 1 | ThermoDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.Faction` | `getName` | 0 / 1 | ISFactionsList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoGameCharacter` | `getCurrentState` | 0 / 4 | DebugChunkState_ObjectProperties | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `getOutfitName` | 0 / 1 | SpawnRateChecker | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoGameCharacter` | `isAnimal` | 0 / 1 | DebugContextMenu | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `characters.IsoPlayer` | `Dressup` | 0 / 1 | DebugScenarios | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `calculateBaseSpeed` | 0 / 1 | ISRunningDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `canHearAll` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `canSeeAll` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `canUseLootLog` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `canUseLootZed` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `checkZonesInterception` | 0 / 1 | ISAddNonPvpZoneUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `forgetRecipes` | 0 / 1 | ISDebugMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getAnimationDebug` | 0 / 1 | ISDebugAnimationTextUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getDebugMonitor` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getMapKnowledge` | 0 / 2 | AdminContextMenu, DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getMovingObjectIndex` | 0 / 1 | ISDebugAnimationTextUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getMusicIntensityEvents` | 0 / 3 | ISMusicIntensityEventsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getMusicThreatStatuses` | 0 / 2 | ISMusicThreatStatusPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `getRunSpeedModifier` | 0 / 1 | ISRunningDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isAlwaysDayCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isAnimalExtraValuesCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isCanUseBrushTool` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isFarmingCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isFastMoveCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isGhostMode` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isHealthCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isInvincible` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isSeeNonPvpZone` | 0 / 1 | ISPvpZonePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isTimedActionInstantCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isUnlimitedEndurance` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isWearingNightVisionGoggles` | 0 / 3 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `isZombiesDontAttack` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAllowRun` | 0 / 6 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAllowSprint` | 0 / 4 | Steps, Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAlwaysDayCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAnimRecorderActive` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAnimalCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAnimalExtraValuesCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAuthorizeMeleeAction` | 0 / 18 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setAuthorizeShoveStomp` | 0 / 4 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setBumpType` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCanHearAll` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCanSeeAll` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCanShout` | 0 / 3 | Steps, Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCanUseBrushTool` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCanUseLootLog` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCanUseLootZed` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setCurrent` | 0 / 1 | TimedActionsTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setDebugMonitor` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setDescriptor` | 0 / 1 | DebugScenarios | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setDir` | 0 / 16 | Steps, ISSpawnVehicleUI, LotsaZombies | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setFarmingCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setFastMoveCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setFishingCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setGhostMode` | 0 / 10 | DebugContextMenu, FenrisScenario, Trailer2_LimpWPScenario +7 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setGodMod` | 0 / 2 | FenrisScenario, ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setHealth` | 0 / 1 | DebugDemoTime | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setHealthCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setIgnoreAimingInput` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setIgnoreAutoVault` | 0 / 11 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setIgnoreContextKey` | 0 / 30 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setIgnoreInputsForDirection` | 0 / 34 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setInvincible` | 0 / 4 | DebugContextMenu, Trailer2_LimpWPScenario, Steps +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setInvisible` | 0 / 2 | FenrisScenario, ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setLastZ` | 0 / 2 | ISFastTeleportMove | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setMovablesCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setNoClip` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setSeeNonPvpZone` | 0 / 4 | ISAddNonPvpZoneUI, ISPvpZonePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setSprinting` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setTimedActionInstantCheat` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setUnlimitedAmmo` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setUnlimitedCarry` | 0 / 4 | AiteronScenario, PatrickScenario, ISAdminPowerUI +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setUnlimitedEndurance` | 0 / 3 | ISAdminPowerUI, Steps, Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setWearingNightVisionGoggles` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setX` | 0 / 4 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setY` | 0 / 4 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setZ` | 0 / 2 | ISFastTeleportMove | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setZombieKills` | 0 / 3 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoPlayer` | `setZombiesDontAttack` | 0 / 1 | ISAdminPowerUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `DoZombieInventory` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `addBlood` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `dressInNamedOutfit` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `dressInRandomOutfit` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `getAttachedItems` | 0 / 2 | ISAttachedItemsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `getVisual` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `isCanCrawlUnderVehicle` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `isFakeDead` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `isFemale` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `isUseless` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `knockDown` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `removeAttachedItem` | 0 / 1 | ISAttachedItemsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `removeFromSquare` | 0 / 5 | Steps, DebugContextMenu, ISSpawnHordeUI +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `removeFromWorld` | 0 / 5 | Steps, DebugContextMenu, ISSpawnHordeUI +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `resetModelNextFrame` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setAlwaysKnockedDown` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setCanCrawlUnderVehicle` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setCanWalk` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setDressInRandomOutfit` | 0 / 4 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setForceEatingAnimation` | 0 / 6 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setImmortalTutorialZombie` | 0 / 7 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setNoTeeth` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setOnlyJawStab` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `setUseless` | 0 / 7 | Steps, DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.IsoZombie` | `toggleCrawling` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.NetworkUser` | `getUsername` | 0 / 2 | ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.NetworkUser` | `isOnline` | 0 / 1 | ISUsersList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.animals.AnimalDefinitions` | `canBeSkeleton` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `characters.animals.datas.AnimalData` | `getDebugBehaviorString` | 0 / 1 | ISAnimalBehaviorDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.BooleanConfigOption` | `getValue` | 0 / 6 | IsoRegionsWindow, AnimationClipViewer, SeamEditorUI +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.ConfigOption` | `getName` | 0 / 6 | IsoRegionsWindow, AnimationClipViewer, SeamEditorUI +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.ConfigOption` | `getType` | 0 / 2 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.ConfigOption` | `setValueFromObject` | 0 / 1 | ISServerOptions | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.DoubleConfigOption` | `getValue` | 0 / 6 | IsoRegionsWindow, AnimationClipViewer, SeamEditorUI +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.IntegerConfigOption` | `getValue` | 0 / 6 | IsoRegionsWindow, AnimationClipViewer, SeamEditorUI +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `config.StringConfigOption` | `getValue` | 0 / 6 | IsoRegionsWindow, AnimationClipViewer, SeamEditorUI +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `countMissing3DItems` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `debugOutputMissingCLothingSpawn` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `debugOutputMissingItemSpawn` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `isDisplayPlayerModel` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `setBlinkingMoodle` | 0 / 3 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `setCollideZombies` | 0 / 4 | Steps, Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `setDisplayPlayerModel` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.Core` | `setFlashIsoCursor` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `IsDirty` | 0 / 2 | ISAnimDebugMonitor, ISAnimLoggerOutput | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `IsDirtyFloatList` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getFilter` | 0 / 10 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getFloatNames` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getLogString` | 0 / 2 | ISAnimDebugMonitor, ISAnimLoggerOutput | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getSelectedVarFloatList` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getSelectedVarMaxFloat` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getSelectedVarMinFloat` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getSelectedVariable` | 0 / 2 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `getSelectedVariableFloat` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `isDoTickStamps` | 0 / 2 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `setDoTickStamps` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `setFilter` | 0 / 8 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.advancedanimation.debug.AnimatorDebugMonitor` | `setSelectedVariable` | 0 / 1 | ISAnimDebugMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.visual.HumanVisual` | `removeBlood` | 0 / 1 | ISDebugBlood | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.skinnedmodel.visual.HumanVisual` | `setBlood` | 0 / 1 | ISDebugBlood | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.textures.Texture` | `getMask` | 0 / 2 | TileGeometryEditor, TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `core.textures.Texture` | `isMaskSet` | 0 / 2 | TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.BooleanDebugOption` | `getName` | 0 / 2 | DebugOptionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.BooleanDebugOption` | `getValue` | 0 / 1 | DebugOptionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugOptions` | `getOptionByIndex` | 0 / 1 | DebugOptionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugOptions` | `getOptionCount` | 0 / 1 | DebugOptionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugOptions` | `save` | 0 / 3 | ISCharacterDebugUI, DebugOptionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugOptions` | `setBoolean` | 0 / 13 | ISCharacterDebugUI, ISFilmingToolsUI, ISEntityInstancesPanel +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugType` | `getLogSeverity` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `debug.DebugType` | `setLogSeverity` | 0 / 1 | DebugLogSettings | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.GameEntity` | `getEntityDisplayName` | 0 / 2 | ISEntityInstancesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.GameEntity` | `getEntityFullTypeDebug` | 0 / 2 | ISEntityInstancesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.GameEntity` | `isMeta` | 0 / 1 | ISEntityInstancesPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeContainer` | `getAttribute` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeContainer` | `getKey` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeContainer` | `size` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeType` | `getTranslateKey` | 0 / 3 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeType` | `getValueType` | 0 / 3 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.attributes.AttributeType$Numeric` | `hasBounds` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.crafting.CraftRecipeMonitor` | `GetLines` | 0 / 1 | ISCraftRecipeMonitor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `entity.components.fluids.Fluid` | `isVanilla` | 0 / 3 | ISFluidCategoriesViewPanel, ISFluidMixerViewPanel, ISFluidOverviewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AnimationViewerState` | `fromLua0` | 0 / 1 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AnimationViewerState` | `fromLua1` | 0 / 1 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AnimationViewerState` | `getBoolean` | 0 / 8 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AnimationViewerState` | `getOptionByIndex` | 0 / 1 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AnimationViewerState` | `getOptionCount` | 0 / 1 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AnimationViewerState` | `setTable` | 0 / 1 | AnimationClipViewer | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AttachmentEditorState` | `fromLua0` | 0 / 2 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AttachmentEditorState` | `fromLua1` | 0 / 1 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.AttachmentEditorState` | `setTable` | 0 / 1 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SeamEditorState` | `fromLua0` | 0 / 1 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SeamEditorState` | `getBoolean` | 0 / 2 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SeamEditorState` | `getOptionByIndex` | 0 / 1 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SeamEditorState` | `getOptionCount` | 0 / 1 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SeamEditorState` | `setTable` | 0 / 1 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `fromLua0` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `fromLua1` | 0 / 3 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `fromLua3` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `fromLua4` | 0 / 4 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `getBoolean` | 0 / 3 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `getOptionByIndex` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `getOptionCount` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.SpriteModelEditorState` | `setTable` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `fromLua0` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `fromLua1` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `fromLua2` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `getBoolean` | 0 / 13 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `getOptionByIndex` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `getOptionCount` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `gameStates.TileGeometryState` | `setTable` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.InventoryItem` | `allowRandomTint` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.InventoryItem` | `createAndStoreDefaultDeadBody` | 0 / 1 | ISItemsListTable | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.InventoryItem` | `getAttributes` | 0 / 2 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.InventoryItem` | `getClass` | 0 / 1 | DebugChunkStateUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.InventoryItem` | `getIconsForTexture` | 0 / 3 | ISItemsListTable | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.InventoryItem` | `getLootType` | 0 / 2 | ISItemsListTable | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.ItemContainer` | `emptyIt` | 0 / 1 | Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.types.Clothing` | `fullyRestore` | 0 / 1 | ISItemEditPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.types.HandWeapon` | `setMaxRange` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `inventory.types.WeaponPart` | `setMaxRange` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BentFences` | `isUnbentObject` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BentFences` | `resetFence` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BentFences` | `unbendFence` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BrokenFences` | `isBreakableObject` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BuildingDef` | `getIDString` | 0 / 2 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BuildingDef` | `getRoom` | 0 / 3 | Trailer2_PoliceScenario | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.BuildingDef` | `isAlarmed` | 0 / 2 | DebugChunkState_SquarePanel, DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.ContainerOverlays` | `getUnderlyingSpriteNames` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.ILockableDoor` | `setLockedByKey` | 0 / 8 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoCell` | `getLightSourceAt` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoCell` | `getObjectListForLua` | 0 / 3 | DebugContextMenu, FenrisScenario | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoCell` | `getOrCreateGridSquare` | 0 / 1 | ISAddSafeZoneUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoCell` | `getProcessItems` | 0 / 4 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoCell` | `getWeatherFX` | 0 / 4 | WeatherFXDebug, DailyValuesDebug, PlayerClimateDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoChunk` | `addSurvivorInHorde` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `RemoveTileObjectErosionNoRecalc` | 0 / 1 | Trailer3Scenario_Building | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getAdjacentPathSquare` | 0 / 8 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getCollideMatrix` | 0 / 27 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getIsoWorldRegion` | 0 / 2 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getPathMatrix` | 0 / 27 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getPlayer` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getPuddlesInGround` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getRoofHideBuilding` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getRoomIDString` | 0 / 2 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getTargetDarkMulti` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getVertLight` | 0 / 8 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getVisionMatrix` | 0 / 27 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `getZombie` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `hasFenceInVicinity` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoGridSquare` | `switchLight` | 0 / 3 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoLightSource` | `getLocalToBuilding` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoLightSource` | `isActive` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoLightSource` | `isHydroPowered` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoMetaGrid` | `getAssociatedBuildingAt` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoMetaGrid` | `getRoomAt` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoMovingObject` | `getClass` | 0 / 2 | DebugChunkStateUI | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `getType` | 0 / 2 | DebugChunkStateUI | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `isAnimationRecorderActive` | 0 / 1 | DebugContextMenu | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `isCrawling` | 0 / 1 | DebugContextMenu | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `removeFromSquare` | 0 / 1 | TimedActionsTests | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoMovingObject` | `removeFromWorld` | 0 / 1 | TimedActionsTests | falso alarme | a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde |
| `iso.IsoObject` | `getAlpha` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoObject` | `getClass` | 0 / 1 | DebugChunkStateUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoObject` | `getOverlaySpriteColor` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoObject` | `getScriptName` | 0 / 1 | SpawnRateChecker | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoObject` | `setBlink` | 0 / 3 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoObject` | `setOutlineHlBlink` | 0 / 2 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoObject` | `setOutlineThickness` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoPuddles` | `getFloatMax` | 0 / 1 | PuddlesControl | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoPuddles` | `getPuddlesFloat` | 0 / 1 | PuddlesControl | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoPuddles$PuddlesFloat` | `getName` | 0 / 1 | PuddlesControl | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWaterGeometry` | `getFlow` | 0 / 1 | FishingDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getAllTiles` | 0 / 4 | SeamEditorUI, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getAllTilesName` | 0 / 7 | SeamEditorUI, TileGeometryEditor, ISTilesPickerDebugUI +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getClimateManager` | 0 / 5 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getRBBasic` | 0 / 4 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getRandomizedBuildingList` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getRandomizedVehicleStoryList` | 0 / 3 | DebugContextMenu, DebugChunkState_VehicleStoryPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getRandomizedZoneList` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.IsoWorld` | `getTileImageNames` | 0 / 1 | BrushToolChooseTileUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `getID` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `getName` | 0 / 2 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `getX` | 0 / 1 | SpawnRateChecker | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `getX2` | 0 / 1 | SpawnRateChecker | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `getY` | 0 / 1 | SpawnRateChecker | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `getY2` | 0 / 1 | SpawnRateChecker | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.RoomDef` | `isExplored` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `getAnimationName` | 0 / 4 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `getRotate` | 0 / 5 | TileGeometryEditor_EditMode, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `getRuntimeString` | 0 / 2 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `getScale` | 0 / 5 | TileGeometryEditor_EditMode, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `getTranslate` | 0 / 8 | TileGeometryEditor_EditMode, SpriteModelEditor, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `parseRuntimeString` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `setAnimationName` | 0 / 2 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `setAnimationTime` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.SpriteModel` | `setRuntimeString` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.TileOverlays` | `getUnderlyingSpriteNames` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.WorldMarkers` | `addDirectionArrow` | 0 / 2 | ISSpawnHordeUI, ISTilesPickerDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.WorldMarkers` | `addGridSquareMarker` | 0 / 2 | ISSpawnHordeUI, ISTilesPickerDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.WorldMarkers$DirectionArrow` | `remove` | 0 / 2 | ISSpawnHordeUI, ISTilesPickerDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.WorldMarkers$GridSquareMarker` | `remove` | 0 / 2 | ISSpawnHordeUI, ISTilesPickerDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.WorldMarkers$GridSquareMarker` | `setScaleCircleTexture` | 0 / 2 | ISSpawnHordeUI, ISTilesPickerDebugUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.IsoBuilding` | `getID` | 0 / 2 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.IsoBuilding` | `getRandomRoom` | 0 / 1 | SpawnRateChecker | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getTitle` | 0 / 3 | MultiplayerZoneEditorMode_NonPVP, ISPvpZonePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getX` | 0 / 5 | MultiplayerZoneEditorMode_NonPVP | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getX2` | 0 / 3 | MultiplayerZoneEditorMode_NonPVP | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getY` | 0 / 5 | MultiplayerZoneEditorMode_NonPVP | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.NonPvpZone` | `getY2` | 0 / 3 | MultiplayerZoneEditorMode_NonPVP | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.SafeHouse` | `getX2` | 0 / 1 | MultiplayerZoneEditorMode_Safehouse | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.SafeHouse` | `getY2` | 0 / 1 | MultiplayerZoneEditorMode_Safehouse | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsLogger` | `getLogs` | 0 / 1 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsLogger` | `isDirtyUI` | 0 / 1 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsLogger` | `unsetDirtyUI` | 0 / 1 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsLogger$IsoRegionLog` | `getColor` | 0 / 1 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsLogger$IsoRegionLog` | `getStr` | 0 / 1 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsLogger$IsoRegionLog` | `getType` | 0 / 1 | IsoRegionLogWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `editRotate` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getActiveEditKind` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getChunkRegion` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getEditOptionByIndex` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getEditOptionCount` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getZLevel` | 0 / 2 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getZLevelOptionByIndex` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `getZLevelOptionCount` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `hasChunkRegion` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `isEditingEnabled` | 0 / 4 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `isHasSelected` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `recalcSurroundings` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `setEditOption` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `setEditSquareCoord` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `setSelectedWorld` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `setZLevelOption` | 0 / 1 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.IsoRegionsRenderer` | `unsetSelected` | 0 / 3 | IsoRegionsWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.data.DataChunk` | `selectedHasFlags` | 0 / 7 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.data.DataChunk` | `setSelectedFlags` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getChunkBorderSquaresCnt` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getDebugConnectedNeighborCopy` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getID` | 0 / 3 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getIsEnclosed` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getIsoWorldRegion` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getRoofCnt` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getSquareSize` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoChunkRegion` | `getzLayer` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `getDebugConnectedNeighborCopy` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `getDebugIsoChunkRegionCopy` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `getID` | 0 / 2 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `getRoofCnt` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `getSquareSize` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `isEnclosed` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.areas.isoregion.regions.IsoWorldRegion` | `size` | 0 / 1 | IsoRegionDetails | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoCurtain` | `ToggleDoorSilent` | 0 / 2 | Trailer2Scenario, Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoDeadBody` | `reanimateNow` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoDeadBody` | `setCrawling` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoDoor` | `ToggleDoorSilent` | 0 / 1 | Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoDoor` | `addRandomBarricades` | 0 / 1 | Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoDoor` | `getThumpSound` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoDoor` | `setLocked` | 0 / 3 | Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoFire` | `getEnergy` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoFireplace` | `setLit` | 0 / 1 | TimedActionsTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoThumpable` | `ToggleDoorSilent` | 0 / 1 | Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoWindow` | `addBarricadesDebug` | 0 / 10 | Trailer3Scenario, Trailer2Scenario, Tutorial1 +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoWindow` | `addBrokenGlass` | 0 / 1 | Steps | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoWindow` | `setPermaLocked` | 0 / 2 | DebugContextMenu, Tutorial1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.objects.IsoWindow` | `setSmashed` | 0 / 2 | DebugContextMenu, TimedActionsTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSprite` | `getTextureForCurrentFrame` | 0 / 2 | DebugChunkStateUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteGrid` | `getSpriteGridPosZ` | 0 / 2 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteInstance` | `getAlpha` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteInstance` | `getTintB` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteInstance` | `getTintG` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteInstance` | `getTintR` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteInstance` | `isCopyTargetAlpha` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.sprite.IsoSpriteInstance` | `isMultiplyObjectAlpha` | 0 / 1 | DebugChunkState_ObjectProperties | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateColorInfo` | `setTo` | 0 / 1 | PopupColorEdit | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateForecaster$DayForecast` | `getName` | 0 / 1 | ForecasterDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `execute_Simulation` | 0 / 2 | ClimDebuggersPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getAmbient` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getBoolMax` | 0 / 1 | ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getClimateBool` | 0 / 5 | ISAdmPanelClimate, ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getClimateColor` | 0 / 12 | ISAdmPanelClimate, ClimateOptionsDebug, PopupColorEdit | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getClimateFloat` | 0 / 83 | ISAdmPanelClimate, PopupColorEdit, ClimateOptionsDebug +15 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getColorMax` | 0 / 1 | ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getCurrentDay` | 0 / 2 | ClimateDebug, WeatherPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getDesaturation` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getEnabledSimulation` | 0 / 4 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getFloatMax` | 0 / 1 | ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getGlobalLightInternal` | 0 / 1 | DailyValuesDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getMaxWindspeedKph` | 0 / 4 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getSeasonColor` | 0 / 1 | ClimateColorsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `getViewDistance` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `launchFlare` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setAmbient` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setDayLightStrength` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setDesaturation` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setEnabledFxUpdate` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setEnabledSimulation` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setNightStrength` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `setViewDistance` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `stopWeatherAndThunder` | 0 / 16 | ISGameDebugPanel, AiteronScenario, FenrisScenario +13 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitClientChangeAdminVars` | 0 / 1 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitGenerateWeather` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitRequestAdminVars` | 0 / 1 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitStopWeather` | 0 / 2 | ISGameDebugPanel, ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitTriggerBlizzard` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitTriggerStorm` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `transmitTriggerTropical` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `triggerCustomWeather` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `triggerCustomWeatherStage` | 0 / 6 | WeatherFXDebug, ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager` | `triggerKateBobIntroStorm` | 0 / 2 | Trailer3Scenario, Trailer3Scenario_Roadtrip | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateBool` | `getAdminValue` | 0 / 1 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateBool` | `getName` | 0 / 1 | ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateBool` | `isEnableAdmin` | 0 / 1 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateBool` | `setAdminValue` | 0 / 2 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateBool` | `setEnableAdmin` | 0 / 1 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateColor` | `getAdminValue` | 0 / 4 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateColor` | `getName` | 0 / 1 | ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateColor` | `setAdminValueExterior` | 0 / 2 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateColor` | `setAdminValueInterior` | 0 / 2 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateColor` | `setEnableAdmin` | 0 / 2 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `getAdminValue` | 0 / 7 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `getName` | 0 / 1 | ClimateOptionsDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `isEnableAdmin` | 0 / 17 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `setAdminValue` | 0 / 18 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `setEnableAdmin` | 0 / 21 | ISAdmPanelClimate | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `setEnableOverride` | 0 / 14 | AiteronScenario, FenrisScenario, Multiplayer +11 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$ClimateFloat` | `setOverride` | 0 / 14 | AiteronScenario, FenrisScenario, Multiplayer +11 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$DayInfo` | `getDay` | 0 / 4 | ClimateDebug, WeatherPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$DayInfo` | `getHour` | 0 / 4 | ClimateDebug, WeatherPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$DayInfo` | `getMonth` | 0 / 4 | ClimateDebug, WeatherPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ClimateManager$DayInfo` | `getYear` | 0 / 4 | ClimateDebug, WeatherPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ThunderStorm` | `getClouds` | 0 / 2 | ThunderDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ThunderStorm$ThunderCloud` | `getCurrentX` | 0 / 2 | ThunderDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ThunderStorm$ThunderCloud` | `getCurrentY` | 0 / 2 | ThunderDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ThunderStorm$ThunderCloud` | `getRadius` | 0 / 5 | ThunderDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.ThunderStorm$ThunderCloud` | `isRunning` | 0 / 1 | ThunderDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getCloudColor` | 0 / 1 | DailyValuesDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getCurrentStageID` | 0 / 2 | WeatherPeriodDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getCurrentStrength` | 0 / 1 | DailyValuesDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getDuration` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getFrontType` | 0 / 1 | ForecasterDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getStageProgress` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getTotalProgress` | 0 / 1 | ISAdmPanelWeather | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `getTotalStrength` | 0 / 1 | ForecasterDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod` | `isRunning` | 0 / 16 | ISAdmPanelWeather, AiteronScenario, FenrisScenario +12 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WeatherPeriod$WeatherStage` | `getStageID` | 0 / 1 | ForecasterDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getColorPlayer` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getDistModPlayer` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getId` | 0 / 2 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getIntensity` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getIntensityPlayer` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getLerpPlayer` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getLifeTime` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getMaxLifeTime` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getOutColorPlayer` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getPercent` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getRange` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getWindSpeed` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getX` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.WorldFlares$Flare` | `getY` | 0 / 1 | WorldFlaresDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `getPrecipitationIsSnow` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `isDebugBounds` | 0 / 3 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `setCloudIntensity` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `setDebugBounds` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `setFogIntensity` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `setPrecipitationIntensity` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `setWindAngleIntensity` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.weather.fx.IsoWeatherFX` | `setWindIntensity` | 0 / 1 | WeatherFXDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.VehicleZone` | `getName` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.VehicleZone` | `getType` | 0 / 1 | DebugChunkState_SquarePanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `setH` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `setPickedXForZoneStory` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `setPickedYForZoneStory` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `setW` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `setX` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `iso.zones.Zone` | `setY` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `network.DBTicket` | `isViewed` | 0 / 2 | ISAdminTicketsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `network.DBTicket` | `setViewed` | 0 / 1 | ISAdminTicketsUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `network.ServerOptions` | `getPublicOptions` | 0 / 1 | ISServerOptions | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.StorySounds.SLSoundManager` | `getLuaDebug` | 0 / 1 | StorySoundDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioChannel` | `getCurrentScript` | 0 / 4 | RadioScriptDebugger, ZomboidRadioDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `GetGUID` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `GetName` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getBroadcastList` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getExitOptions` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getLoopMax` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getLoopMin` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getStartDay` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getStartDayStamp` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript` | `getValidAirBroadcastDebug` | 0 / 1 | ZomboidRadioDebug | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript$ExitOption` | `getChance` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript$ExitOption` | `getScriptname` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `radio.scripting.RadioScript$ExitOption` | `getStartDelay` | 0 / 1 | RadioScriptDebugger | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RBBasic` | `doProfessionStory` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RBBasic` | `doRandomDeadSurvivorStory` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RBBasic` | `getName` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RBBasic` | `getSurvivorProfession` | 0 / 3 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RBBasic` | `getSurvivorStories` | 0 / 6 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RBBasic` | `isValid` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedBuilding.RandomizedBuildingBase` | `randomizeBuilding` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedDeadSurvivor.RandomizedDeadSurvivorBase` | `getDebugLine` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedDeadSurvivor.RandomizedDeadSurvivorBase` | `getName` | 0 / 2 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedDeadSurvivor.RandomizedDeadSurvivorBase` | `isValid` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase` | `getDebugLine` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase` | `getName` | 0 / 2 | DebugChunkState_VehicleStoryPanel, DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase` | `isValid` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase` | `randomizeVehicleStory` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase` | `getDebugLine` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase` | `getName` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase` | `isValid` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase` | `randomizeZoneStory` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptManager` | `getAllGameEntities` | 0 / 1 | ISEntityScriptsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptManager` | `getAllMannequinScripts` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptManager` | `getAllModelScripts` | 0 / 2 | AttachmentEditorUI, SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptManager` | `getRandomVehicleScript` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptManager` | `getScriptsForType` | 0 / 1 | ISScriptsDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptManager` | `getSpriteModel` | 0 / 5 | TileGeometryEditor_EditMode, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptType` | `getScriptTag` | 0 / 2 | ISScriptsDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ScriptType` | `isTemplate` | 0 / 1 | ISScriptsDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.entity.GameEntityScript` | `getDisplayNameDebug` | 0 / 2 | ISEntityScriptsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.entity.GameEntityScript` | `getScriptObjectFullType` | 0 / 2 | ISEntityScriptsPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.BaseScriptObject` | `getScriptLines` | 0 / 3 | ISEntityViewPanel, ISFluidViewPanel, ISScriptViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.BaseScriptObject` | `getScriptObjectName` | 0 / 2 | ISScriptsDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Item` | `getCount` | 0 / 1 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Item` | `getItemType` | 0 / 1 | ISFluidItemsViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Item` | `getScriptObjectFullType` | 0 / 1 | ISFluidItemsViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Item` | `getScriptObjectName` | 0 / 1 | ISFluidItemsViewPanel | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.ModelAttachment` | `getId` | 0 / 2 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.ModelScript` | `getAttachment` | 0 / 1 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.ModelScript` | `getAttachmentCount` | 0 / 2 | AttachmentEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.ModelScript` | `getFullType` | 0 / 4 | AttachmentEditorUI, SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.ModelScript` | `isStatic` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Newspaper` | `getIssues` | 0 / 3 | ISDebugMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Recipe` | `getModule` | 0 / 1 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Recipe` | `getOriginalname` | 0 / 2 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Recipe$Source` | `getItems` | 0 / 2 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.objects.Recipe$Source` | `getOnlyItem` | 0 / 2 | RecipeTests | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiScript` | `getScriptType` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiScript` | `getXuiCustomDebug` | 0 / 3 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiScript` | `getXuiLayoutName` | 0 / 9 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `scripting.ui.XuiScript` | `isAnyStyle` | 0 / 1 | XuiDebugWindow | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `getMasterTileName` | 0 / 5 | SeamEditorUI_TileList2, SeamEditorUI_TileList | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `getTileJoinBelowE` | 0 / 3 | SeamEditorUI, SeamEditorUI_SeamTileList, SeamEditorUI_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `getTileJoinBelowS` | 0 / 3 | SeamEditorUI, SeamEditorUI_SeamTileList, SeamEditorUI_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `getTileJoinE` | 0 / 3 | SeamEditorUI, SeamEditorUI_SeamTileList, SeamEditorUI_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `getTileJoinS` | 0 / 3 | SeamEditorUI, SeamEditorUI_SeamTileList, SeamEditorUI_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `isMasterTile` | 0 / 2 | SeamEditorUI_TileList, SeamEditorUI_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `setTileProperty` | 0 / 2 | SeamEditorUI_TileList, SeamEditorUI_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seams.SeamManager` | `write` | 0 / 1 | SeamEditorUI | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `addTilePosition` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `getTilePositionID` | 0 / 2 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `getTilePositionProperty` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `getTilePositionTranslate` | 0 / 3 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `hasTilePositionWithID` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `mergeAfterEditing` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `removeTilePosition` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `setTilePositionProperty` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `seating.SeatingManager` | `write` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `spriteModel.SpriteModelManager` | `getModIDs` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `spriteModel.SpriteModelManager` | `initSprites` | 0 / 1 | SpriteModelEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `fileExists` | 0 / 2 | TileGeometryEditor, TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `getTexture` | 0 / 2 | TileGeometryEditor, TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `getTileset` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `isEmpty` | 0 / 6 | TileGeometryEditor_TileList, TileGeometryEditor_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `replacePixels` | 0 / 1 | TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `setMinPixel` | 0 / 2 | TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `setPixel` | 0 / 2 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `setPixels` | 0 / 2 | TileGeometryEditor_TileList, TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTexture` | `updateGPUTexture` | 0 / 4 | TileGeometryEditor_EditMode, TileGeometryEditor_TileList, TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `assignDepthTextureToSprite` | 0 / 1 | TileGeometryEditor_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `assignTileName` | 0 / 1 | TileGeometryEditor_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `clearAssignedTileName` | 0 / 2 | TileGeometryEditor_TileList, TileGeometryEditor_TileList2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `getAssignedTileName` | 0 / 8 | TileGeometryEditor_TileList2, TileGeometryEditor_EditMode, TileGeometryEditor_TileList +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `initSprites` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureAssignmentManager` | `save` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `getTexture` | 0 / 9 | TileGeometryEditor_EditMode, TileGeometryEditor_TileList, TileGeometryEditor +2 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `getTextureFromTileName` | 0 / 5 | TileGeometryEditor_TileList2, TileGeometryEditor, TileGeometryEditor_EditMode +1 | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `initSprites` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `loadTilesetPixelsIfNeeded` | 0 / 1 | TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `mergeAfterEditing` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileDepthTextureManager` | `saveTileset` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileGeometryManager` | `getModIDs` | 0 / 2 | SeamEditorUI, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileGeometryManager` | `getTileProperty` | 0 / 5 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileGeometryManager` | `initSpriteProperties` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TileGeometryManager` | `setTileProperty` | 0 / 4 | TileGeometryEditor_EditMode, TileGeometryEditor_Tools | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `tileDepth.TilesetDepthTexture` | `recalculateShadowDepth` | 0 / 1 | TileGeometryEditor_EditMode | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `ui.TextManager` | `DrawString` | 0 / 5 | DebugDemoTime | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `vehicles.BaseVehicle` | `onHitLandmine` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `vehicles.BaseVehicle` | `onJump` | 0 / 1 | DebugContextMenu | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `vehicles.UI3DScene` | `sceneToUIX` | 0 / 18 | SpriteModelEditor, TileGeometryEditor_Tools, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
| `vehicles.UI3DScene` | `sceneToUIY` | 0 / 16 | SpriteModelEditor, TileGeometryEditor_Tools, TileGeometryEditor | fora: depuração | só telas de depuração, testes, tutorial ou editor chamam |
