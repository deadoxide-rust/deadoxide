#!/bin/sh
# Measures the site's "Menus, interface, settings" area (id `ui` in tools/gen_progress.mjs). The area is a fixed list
# of the original game's interface items below (its screens, panels, settings files and the UI plumbing under them),
# each with the oracle cases that prove it (original Java vs the Rust port, byte for byte: tools/oracle.sh) and the
# original code it stands for (L: a file or folder under media/lua, J: a class or package under ./decompiled).
# An item counts as proven only if it has checks and every one of them passes on this run; an item without any
# oracle case is unproven by definition. Two numbers come out, both written to docs/ui_measure.json (read by
# gen_progress.mjs):
#   items     proven items / all items
#   code      lines of original code of the proven items / lines of all items (the score: a big panel weighs more
#             than a small state)
# A proven item means its oracle cases are identical in the scenarios those cases run, not that every branch of its
# code is covered.
#   sh tools/measure_ui.sh                 every item
#   ITEMS="9 12" sh tools/measure_ui.sh    only those items (the others keep their previous result)
#   AREA=audio sh tools/measure_ui.sh      the "Audio" area by the same rule, into docs/audio_measure.json. There "~"
#                                          marks an item the port has written but no oracle case proves: not counted.
cd "$(dirname "$0")/.." || exit 2
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p target/oracle
AREA=${AREA:-ui}
LOG=target/oracle/measure_$AREA.log
: >"$LOG"
OUT=docs/${AREA}_measure.json

# id|name|checks (oracle case names)|original code (L: media/lua path, J: decompiled path)
ITEM_LIST='1|logo screens (TISLogoState)|tislogo|J:zombie/gameStates/TISLogoState.java
2|game state machine and terms of service|gamestates|J:zombie/gameStates/GameStateMachine.java J:zombie/gameStates/TermsOfServiceState.java L:client/ISUI/ISTermsOfServiceUI.lua
3|main menu state: startup, update, render|msstate msmain msstartup msrender|J:zombie/gameStates/MainScreenState.java
4|main menu screen: the Lua UI built, drawn and clicked|luagame menudraw menuinput|L:client/OptionScreens/MainScreen.lua J:zombie/ui/UIManager.java J:zombie/ui/UIElement.java
5|main menu background video (Bink)|bink|J:zombie/core/textures/VideoTexture.java
6|save info read by Continue and the load screen (getSaveInfo, checkSavePlayerExists)|saveinfo|J:zombie/Lua/LuaManager.java#getSaveInfo#checkSavePlayerExists
7|Continue to the loading screen|loadingqueue gameloading|J:zombie/gameStates/LoadingQueueState.java J:zombie/gameStates/GameLoadingState.java J:zombie/ui/LoadingQueueUI.java
8|in-game state control flow|ingame|J:zombie/gameStates/IngameState.java
9|settings file options.ini (Core.loadOptions, saveOptions, ConfigFile and the option classes)|options|J:zombie/config J:zombie/core/Core.java#loadOptions#saveOptions#addFakeOptionsForWriting#upgradeOptionValue
10|options screen|menuscreens|L:client/OptionScreens/MainOptions.lua L:client/OptionScreens/GameOption.lua L:client/OptionScreens/ISGameSounds.lua
11|key bindings (keys.ini, rebinding)|menuscreens|L:shared/keyBinding.lua L:client/ISUI/ISSetKeybindDialog.lua L:client/ISUI/ISDuplicateKeybindDialog.lua
12|mod and map info (ChooseGameInfo) and mod loading|mods choosegameinfo|J:zombie/gameStates/ChooseGameInfo.java
13|new game: mode, world, map, sandbox options, spawn|newgame|L:client/OptionScreens/NewGameScreen.lua L:client/OptionScreens/WorldSelect.lua L:client/OptionScreens/MapSpawnSelect.lua L:client/OptionScreens/MapsOrder.lua L:client/OptionScreens/SandboxOptions.lua
14|character creation|charcreate|L:client/OptionScreens/CharacterCreationMain.lua L:client/OptionScreens/CharacterCreationProfession.lua L:client/OptionScreens/CharacterCreationAvatar.lua
15|credits screen|menuscreens|L:client/OptionScreens/CreditsScreen.lua
16|multiplayer screens (server list, connect, coop)|-|L:client/OptionScreens/ConnectToServer.lua L:client/OptionScreens/ServerConnectPopup.lua L:client/OptionScreens/BootstrapConnectPopup.lua L:client/OptionScreens/CoopCharacterCreation.lua L:client/OptionScreens/CoopCharacterCreationMain.lua L:client/OptionScreens/CoopCharacterCreationProfession.lua L:client/OptionScreens/CoopMapSpawnSelect.lua L:client/OptionScreens/CoopOptionsScreen.lua L:client/OptionScreens/CoopUserName.lua L:client/OptionScreens/MultiplayerUI.lua L:client/OptionScreens/ServerSettingsScreen.lua L:client/OptionScreens/InviteFriends.lua L:client/OptionScreens/ISScoreboard.lua
17|fonts and text drawing|fonts|J:zombie/ui/TextManager.java J:zombie/core/fonts
18|translations|translator|J:zombie/core/Translator.java
19|XUI scripts (skins, styles, layouts) and UI texture packs|xui texturepacks|J:zombie/scripting/ui J:zombie/core/textures/TexturePackPage.java
20|in-game HUD: equipped items, speed controls, progress bar|-|J:zombie/ui/SpeedControls.java L:client/ISUI/ISEquippedItem.lua L:client/ISUI/SpeedControlsHandler.lua L:client/ISUI/ISProgressBar.lua
21|inventory and loot windows|-|L:client/ISUI/ISInventoryPage.lua L:client/ISUI/ISInventoryPane.lua L:client/ISUI/InventoryWindow L:client/ISUI/LootWindow
22|context menus: inventory, moveables and the menu itself|-|L:client/ISUI/ISContextMenu.lua L:client/ISUI/ISInventoryPaneContextMenu.lua L:client/ISUI/ISMoveableContextMenu.lua L:client/Context
23|health panel|-|L:client/XpSystem/ISUI/ISHealthPanel.lua L:client/ISUI/BodyParts J:zombie/ui/NewHealthPanel.java J:zombie/ui/UI_BodyPart.java
24|character info, skills and protection panels|-|L:client/XpSystem/ISUI/ISCharacterInfo.lua L:client/XpSystem/ISUI/ISCharacterInfoWindow.lua L:client/XpSystem/ISUI/ISCharacterScreen.lua L:client/XpSystem/ISUI/ISCharacterProtection.lua L:client/XpSystem/ISUI/ISClothingInsPanel.lua L:client/XpSystem/ISUI/ISSkillProgressBar.lua
25|building and workbench windows, the older crafting window|-|L:client/ISUI/Crafting L:client/ISUI/ISCraftingUI.lua L:client/ISUI/Building L:client/Entity/ISEntityUI.lua L:client/Entity/ISEntityUtilUI.lua L:client/Entity/ISUI/BuildRecipe L:client/Entity/ISUI/Components L:client/Entity/ISUI/Controls L:client/Entity/ISUI/Windows L:client/Entity/ISUI/ISBaseEntityWindow.lua L:client/Entity/ISUI/ISEntityBuildMenu.lua
26|world map and mini map|-|L:client/ISUI/Maps J:zombie/worldMap
27|tooltip windows|-|L:client/ISUI/ISToolTip.lua L:client/ISUI/ISToolTipInv.lua
28|in-game menus: pause, death screen, sleep, dialogs|-|L:client/ISUI/ISPostDeathUI.lua L:client/ISUI/ISSleepDialog.lua L:client/ISUI/ISModalDialog.lua L:client/ISUI/ISModalRichText.lua J:zombie/ui/ModalDialog.java
29|radial menus and gamepad UI|-|L:client/ISUI/ISRadialMenu.lua L:client/ISUI/ISFirearmRadialMenu.lua L:client/ISUI/ISEmoteRadialMenu.lua L:client/ISUI/Gamepad L:client/JoyPad J:zombie/ui/RadialMenu.java
30|load game screen (the Lua list and its buttons)|menuload|L:client/OptionScreens/LoadGameScreen.lua
31|mods screen (ModSelector, mod info, nag panel)|menuscreens|L:client/OptionScreens/ModSelector L:client/OptionScreens/ModMoreInfo.lua L:client/OptionScreens/ISModsNagPanel.lua
32|XUI skin and builder on the Lua side|-|L:client/ISUI/ISXuiSkin.lua L:client/ISUI/ISXuiBuilder.lua L:client/ISUI/ISXuiTableLayout.lua
33|crafting window: recipes, their inputs and outputs, crafting by hand|luacraft|L:client/Entity/ISUI/CraftRecipe
34|in-game HUD: mood icons, clock, action progress bar|moodlesui clock overheadtext|J:zombie/ui/MoodlesUI.java J:zombie/ui/Clock.java J:zombie/ui/ActionProgressBar.java
35|right-click menu of the world|luamenu|L:client/ISUI/ISWorldObjectContextMenu.lua
36|layout of an item tooltip|itemtooltip|J:zombie/ui/ObjectTooltip.java'

[ "$AREA" = audio ] && ITEM_LIST='1|sound scripts and the GameSounds registry|sounds|J:zombie/GameSounds.java!saveINI!loadNonBankSounds!OnReloadSound J:zombie/audio/GameSound.java J:zombie/audio/GameSoundClip.java J:zombie/scripting/objects/GameSoundScript.java
2|sound banks and events (FMOD)|fmodbanks fmodstrings fmodevents fmodsamples soundemitter|J:fmod/fmod/FMODManager.java!updateReverbPreset!initVCA!loadBank!playTest!loadTest J:fmod/fmod/FMODSoundBank.java
3|sound manager, emitters and music|soundemitter|J:zombie/SoundManager.java!dumpEventInstancesToTextFile!gatherInGameEventInstances!debugScriptSounds!setMusicWakeState!isPlayingImpactSound!PlaySoundWav!debugScriptSound!timelineMarker!playDamageSound!playDestructionSound!recordImpactSound!BlendVolume!PlayAsMusic J:zombie/BaseSoundManager.java J:fmod/fmod/FMODSoundEmitter.java!updatePositionOnly!playAmbientSound!playAmbientLoopedImpl!tickWhileStopped!countToStart!countInstances!playSoundLooped!updateEvent!releaseEventSound!releaseFileSound!sendStopSound J:fmod/fmod/FMODAudio.java J:fmod/fmod/SoundListener.java J:zombie/characters/CharacterSoundEmitter.java!getFootstepToPlay!unregister J:zombie/audio/BaseSoundEmitter.java J:zombie/audio/SoundInstanceLimiter.java J:zombie/audio/FMODParameter.java J:zombie/audio/FMODGlobalParameter.java J:zombie/audio/FMODLocalParameter.java J:zombie/audio/FMODParameterList.java J:zombie/audio/FMODParameterUtils.java
4|music intensity and threat|ambience|J:zombie/audio/MusicIntensityConfig.java!checkHealthPanel_SeeBite J:zombie/audio/MusicIntensityEvent.java J:zombie/audio/MusicIntensityEvents.java J:zombie/audio/MusicThreatConfig.java J:zombie/audio/MusicThreatStatus.java J:zombie/audio/MusicThreatStatuses.java
5|the walls, room, zone and water around the listener|ambience|J:zombie/audio/FMODAmbientWallLevelData.java!shouldAddNorth!shouldAddWest!isDoorBlocked!checkDirty!onReleased J:zombie/audio/parameters/ParameterInside.java J:zombie/audio/parameters/ParameterClosestExteriorWallDistance.java J:zombie/audio/parameters/ParameterClosestWallDistance.java J:zombie/audio/parameters/ParameterRoomSize.java J:zombie/audio/parameters/ParameterRoomType.java J:zombie/audio/parameters/ParameterRoomTypeEx.java J:zombie/audio/parameters/ParameterZone.java J:zombie/audio/parameters/ParameterZoneWaterSide.java
6|distant sounds: gunfire, house alarms, power cut|metasounds|J:zombie/AmbientStreamManager.java!updateWorldAmbiance!addBlend!handleThunderEvent!checkHaveElectricity!addAmbientEmitter!addDaytimeAmbientEmitter!getListenerPos!timelineMarker!repeatWorldSounds J:zombie/iso/Alarm.java!checkMusicIntensityEvent J:zombie/GameTime.java#doMetaEvents
7|footstep material|footstep|J:zombie/audio/parameters/ParameterFootstepMaterial.java J:zombie/audio/parameters/ParameterFootstepMaterial2.java
8|the sound of walls, trees, appliances and doors around|~|J:zombie/audio/FMODAmbientWalls.java J:zombie/audio/ObjectAmbientEmitters.java J:zombie/audio/TreeSoundManager.java
9|weather, clock and music parameters|~|J:zombie/audio/parameters/ParameterFogIntensity.java J:zombie/audio/parameters/ParameterRainIntensity.java J:zombie/audio/parameters/ParameterSnowIntensity.java J:zombie/audio/parameters/ParameterStorm.java J:zombie/audio/parameters/ParameterTemperature.java J:zombie/audio/parameters/ParameterTimeOfDay.java J:zombie/audio/parameters/ParameterWeatherEvent.java J:zombie/audio/parameters/ParameterWindIntensity.java J:zombie/audio/parameters/ParameterSeason.java J:zombie/audio/parameters/ParameterPowerSupply.java J:zombie/audio/parameters/ParameterWaterSupply.java J:zombie/audio/parameters/ParameterCameraZoom.java J:zombie/audio/parameters/ParameterCurrentZone.java J:zombie/audio/parameters/ParameterElevation.java J:zombie/audio/parameters/ParameterStreamerMode.java J:zombie/audio/parameters/ParameterMusicActionStyle.java J:zombie/audio/parameters/ParameterMusicIntensity.java J:zombie/audio/parameters/ParameterMusicLibrary.java J:zombie/audio/parameters/ParameterMusicState.java J:zombie/audio/parameters/ParameterMusicThreat.java J:zombie/audio/parameters/ParameterMusicToggleMute.java J:zombie/audio/parameters/ParameterMusicWakeState.java J:zombie/audio/parameters/ParameterMusicZombiesTargeting.java J:zombie/audio/parameters/ParameterMusicZombiesVisible.java
10|player sound parameters|~|J:fmod/fmod/FMODFootstep.java J:zombie/audio/parameters/ParameterActionProgressPercent.java J:zombie/audio/parameters/ParameterCharacterElevation.java J:zombie/audio/parameters/ParameterCharacterInside.java J:zombie/audio/parameters/ParameterCharacterMovementSpeed.java J:zombie/audio/parameters/ParameterCharacterMoving.java J:zombie/audio/parameters/ParameterCharacterOnFire.java J:zombie/audio/parameters/ParameterCharacterVoicePitch.java J:zombie/audio/parameters/ParameterCharacterVoiceType.java J:zombie/audio/parameters/ParameterDeaf.java J:zombie/audio/parameters/ParameterDragMaterial.java J:zombie/audio/parameters/ParameterEquippedBaggageContainer.java J:zombie/audio/parameters/ParameterExercising.java J:zombie/audio/parameters/ParameterFenceTypeHigh.java J:zombie/audio/parameters/ParameterFenceTypeLow.java J:zombie/audio/parameters/ParameterHardOfHearing.java J:zombie/audio/parameters/ParameterIsStashTile.java J:zombie/audio/parameters/ParameterLocalPlayer.java J:zombie/audio/parameters/ParameterMeleeHitSurface.java J:zombie/audio/parameters/ParameterMoodlePanic.java J:zombie/audio/parameters/ParameterMoodles.java J:zombie/audio/parameters/ParameterOcclusion.java J:zombie/audio/parameters/ParameterOverlapFoliageType.java J:zombie/audio/parameters/ParameterPlayerHealth.java J:zombie/audio/parameters/ParameterShoeType.java J:zombie/audio/parameters/ParameterSinkType.java J:zombie/audio/parameters/ParameterTripObstacleType.java
11|firearm loops and firearm parameters|~|J:zombie/audio/LoopedRangedWeaponSounds.java J:zombie/audio/parameters/ParameterBulletHitSurface.java J:zombie/audio/parameters/ParameterFirearmDistance.java J:zombie/audio/parameters/ParameterFirearmInside.java J:zombie/audio/parameters/ParameterFirearmRoomSize.java
12|zombie voices, steps and thumps|~|J:zombie/characters/BaseZombieSoundManager.java J:zombie/characters/ZombieFootstepManager.java J:zombie/characters/ZombieThumpManager.java J:zombie/characters/ZombieVocalsManager.java J:zombie/audio/parameters/ParameterPlayerDistance.java J:zombie/audio/parameters/ParameterZombieState.java
13|vehicles: engine, horn, siren, alarm, impacts|~|J:zombie/vehicleSound J:zombie/vehicles/VehicleHitCharacterSounds.java J:zombie/vehicles/VehicleRunOverBodySounds.java J:zombie/audio/parameters/ParameterVehicleBrake.java J:zombie/audio/parameters/ParameterVehicleEngineCondition.java J:zombie/audio/parameters/ParameterVehicleGear.java J:zombie/audio/parameters/ParameterVehicleHitLocation.java J:zombie/audio/parameters/ParameterVehicleLoad.java J:zombie/audio/parameters/ParameterVehicleRPM.java J:zombie/audio/parameters/ParameterVehicleRoadMaterial.java J:zombie/audio/parameters/ParameterVehicleSkid.java J:zombie/audio/parameters/ParameterVehicleSpeed.java J:zombie/audio/parameters/ParameterVehicleSteer.java J:zombie/audio/parameters/ParameterVehicleTireMissing.java
14|items: cooking, alarm clocks|~|J:zombie/inventory/ItemSoundManager.java
15|corpse flies|~|J:zombie/FliesSound.java
16|helicopter|~|J:zombie/iso/Helicopter.java
17|animals and fish|~|J:zombie/characters/BaseAnimalSoundManager.java J:zombie/characters/AnimalFootstepManager.java J:zombie/characters/AnimalVocalsManager.java J:zombie/characters/animals/AnimalSoundState.java J:zombie/iso/FishSplashSoundManager.java
18|craft benches, fire, radio and television sound|~|J:zombie/entity/components/sounds J:zombie/audio/parameters/ParameterBroadcastGenre.java J:zombie/audio/parameters/ParameterBroadcastVoiceType.java J:zombie/audio/parameters/ParameterDeviceVolume.java J:zombie/audio/parameters/ParameterFireSize.java
19|methods of the classes above no Rust comment cites (mostly debug and old music calls)|-|J:zombie/SoundManager.java#dumpEventInstancesToTextFile#gatherInGameEventInstances#debugScriptSounds#setMusicWakeState#isPlayingImpactSound#PlaySoundWav#debugScriptSound#timelineMarker#playDamageSound#playDestructionSound#recordImpactSound#BlendVolume#PlayAsMusic J:fmod/fmod/FMODSoundEmitter.java#updatePositionOnly#playAmbientSound#playAmbientLoopedImpl#tickWhileStopped#countToStart#countInstances#playSoundLooped#updateEvent#releaseEventSound#releaseFileSound#sendStopSound J:fmod/fmod/FMODManager.java#updateReverbPreset#initVCA#loadBank#playTest#loadTest J:zombie/characters/CharacterSoundEmitter.java#getFootstepToPlay#unregister J:zombie/AmbientStreamManager.java#updateWorldAmbiance#addBlend#handleThunderEvent#checkHaveElectricity#addAmbientEmitter#addDaytimeAmbientEmitter#getListenerPos#timelineMarker#repeatWorldSounds J:zombie/iso/Alarm.java#checkMusicIntensityEvent J:zombie/audio/MusicIntensityConfig.java#checkHealthPanel_SeeBite J:zombie/audio/FMODAmbientWallLevelData.java#shouldAddNorth#shouldAddWest#isDoorBlocked#checkDirty#onReleased J:zombie/GameSounds.java#saveINI#loadNonBankSounds#OnReloadSound'

want=" ${ITEMS:-$(echo "$ITEM_LIST" | cut -d'|' -f1 | tr '\n' ' ')} "
cargo build -q --release -p zomboid-engine || exit 1

RAN=target/oracle/measure_$AREA.ran
: >"$RAN"
result() { # result <case>: OK or FAIL (each case runs once per measurement; called in a subshell, so cached in $RAN)
  c=$1
  hit=$(grep "^$c=" "$RAN" | head -1 | cut -d= -f2)
  [ -n "$hit" ] && { echo "$hit"; return; }
  line=$(sh tools/oracle.sh "$c" 2>&1 | tee -a "$LOG" | grep -E "^(OK|FAIL) +$c\b" | tail -1)
  case "$line" in OK*) r=OK;; *) r=FAIL;; esac
  echo "$c $r" >>"$LOG"
  echo "$c=$r" >>"$RAN"
  echo $r
}

prev=$(cat "$OUT" 2>/dev/null)
item_json=""
echo "$ITEM_LIST" | {
  while IFS='|' read -r id name checks code; do
    lines=$(node tools/ui_code_lines.mjs $code)
    if [ "${want#* $id }" = "$want" ]; then
      old=$(printf '%s' "$prev" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{const j=JSON.parse(s);const f=j.items.find(f=>f.id==+process.argv[1]);if(f)process.stdout.write(JSON.stringify(f))}catch{}})' "$id")
      [ -n "$old" ] && { item_json="$item_json${item_json:+,}$old"; continue; }
    fi
    ok=true; detail=""
    if [ "$checks" = "-" ] || [ "$checks" = "~" ]; then ok=false; else
      for c in $checks; do
        r=$(result "$c")
        echo "item $id $c: $r"
        [ "$r" = OK ] || ok=false
        detail="$detail${detail:+,}{\"check\":\"$c\",\"result\":\"$r\"}"
      done
    fi
    codej=$(echo "$code" | sed 's/ /","/g')
    item_json="$item_json${item_json:+,}{\"id\":$id,\"name\":\"$name\",\"proven\":$ok,\"written\":$([ "$checks" = "-" ] && echo false || echo true),\"codeLines\":$lines,\"code\":[\"$codej\"],\"checks\":[$detail],\"date\":\"$(date -u +%Y-%m-%d)\"}"
  done
  cat >"$OUT" <<EOF
{
  "date": "$(date -u +%Y-%m-%d)",
  "platform": "$(case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) echo windows;; *) echo linux;; esac)",
  "commit": "$(git rev-parse --short HEAD)",
  "command": "$([ "$AREA" = ui ] || echo "AREA=$AREA ")sh tools/measure_ui.sh",
  "items": [$item_json]
}
EOF
}
node -e 'const j=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8"));const p=j.items.filter(f=>f.proven);const L=a=>a.reduce((s,f)=>s+f.codeLines,0);console.log("items proven:",p.length,"of",j.items.length,"; code:",L(p),"of",L(j.items),"lines =",(100*L(p)/L(j.items)).toFixed(1)+"%");for(const f of j.items)console.log(f.proven?"  OK  ":"  NO  ",f.id,f.name,f.codeLines,f.checks.length?f.checks.filter(c=>c.result!="OK").map(c=>c.check).join(" "):"(no oracle)")' "$OUT"
