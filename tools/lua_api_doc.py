#!/usr/bin/env python3
"""docs/LUA_API_FALTANDO.md: what `tools/lua_api_missing.py --tsv PATH` found missing, with the reason of each.

  python tools/lua_api_missing.py --tsv target/oracle/missing.tsv && python tools/lua_api_doc.py target/oracle/missing.tsv

The text above the mark in the document is written by hand and kept; the tables below it are made anew.
"""
import collections, pathlib, re, sys

DOC = pathlib.Path(__file__).resolve().parent.parent / "docs/LUA_API_FALTANDO.md"
MARK = "<!-- tabelas: tools/lua_api_doc.py -->"

# (pattern over "Class.method", state, reason); the first that matches
RULES = [
    (r"^java\.lang\.String\.|^_G\.require$|List\.(contains|clear|add|isEmpty|indexOf|remove|set|get|size)$|HashMap\.|\.Stack\.|Vector3f\.|Clock\.|IsoCell\.get(Width|Height)$|ConfigOption\.(getValueAsString|isValidString)|isActivated$|getSplitCSVList|GlobalObjectSystem\.new$|IsoGameCharacter\.|IsoMovingObject\.|IsoWaveSignal\.|BaseCraftingLogic\.|GameEntity\.getSquare|BarricadeAble|IsoDeadBody\.getWornItems",
     "falso alarme", "a medida errou o dono da chamada: classe-pai, texto ou tabela do Lua, ou a lista que o port devolve com outra classe; a classe de verdade responde"),
    (r"\.network\.|zombie\.chat|WarManager|SafeHouse|Safehouse|Faction|DBTicket|Userlog|PVPLog|NonPvp|[sS]team|Workshop|_G\.\w*([sS]erver|Chat|Message|Trading|Account|Ticket|Wars|Friend|SecretKey|Scoreboard|Ping|InvMng|GoogleAuth|PersonalColor|RequestInventory|WarningPoint|BadWords|profanity|HostByName|Disconnect|MPStatus|ConnectionInfo|PlayerProfile|UserName|Username|proceedPM|StreamMode|QRCode|deleteDatabase|PlayerFromDatabase|SyncXp|ClientUsername|connectionManager|UserProfile|focusOnTab|haveAccess|MapFoldersForMod|spawnpointsExists|sortBrowser)|Account(Used)?$|setNoSave|CoopPVP|ContainerID|ChatMessage|Safety\.|WorldMapVisited|getObjectIDAsLong|updateFloorContainer|setSpeakColourInfo|CheatType|damageObjects|EnumConfigOption|backToSingle|tradingUI|rejectMedical|sendImmediateToClients",
     "fora: multijogador", "só servidor, cliente de rede, Steam ou tela de administração"),
    (r"IsoPlayer\.(climb|canClimb|hop|smash|DoAttack|setDoGrapple|setDoContinueGrapple|throwGrappled|pickUpCorpse|findClosestCorpse|forceOpenWindow|isDoShove|isAttackStarted|isAuthorize|setRangedWeaponEmpty|startAttackLoop|addWorldSound|get\w*Corpse)|setMaxTurnDelta|getGameSound|getFakeAttacker",
     "não portada", "é da máquina de estados da animação e do combate, que estão no cliente (zomboid-client, fora desta tarefa)"),
    (r"getLastHit|IsoZombie\.|ReplaceProvider", "não portada", "OnBreak: a arma quebrada presa no zumbi é do combate, que está no cliente"),
    (r"Seating|SitOn", "não portada", "sentar em móvel: getAdjacentPosition pede os quadros da animação e o modelo, e o estado PlayerSitOnFurnitureState é do cliente"),
    (r"IsoMannequin|MannequinScript", "fora: depuração", "só o comando de depuração mannequinCreateItem chama"),
    (r"RadialProgressBar", "fora: multijogador", "só o botão de segurança do PvP (ISEquippedItem) cria essa barra"),
    (r"Thermoregulator", "fora: depuração", "botão -reset- que só aparece no modo de depuração"),
    (r"getUsingPlayer", "não portada", "tela de entidade aberta a partir de um item na mão; a dos objetos do mapa responde"),
    (r"ItemContainer\.setCapacity|IsoObject\.setContainer", "não portada", "fogueira e cocho: o recipiente do sprite já existe; na fogueira o original nem chega aqui (ItemContainer.new com 5 argumentos falha)"),
    (r"objects\.Item\.(canBeForaged|canSpawnAsLoot|isCraftRecipeProduct)|getScriptObjectFullType|CentreStringYOffset", "fora: depuração", "painel de administrador, opção de depuração ou tela de teste do controle"),
    (r"InventoryContainer\.generateLoot", "não portada", "só cenário de desafio (TheBunker)"),
    (r"Recipe(Manager|\$|\.)|MovableRecipe", "não portada", "sistema antigo de receitas (bloco `recipe`): os scripts do jogo não têm nenhum; faria falta só a mods. Se for CraftRecipe, só edição e texto de depuração"),
    (r"dressInNamedOutfit", "não portada", "roupa pronta por nome na criação (opção All Clothes Unlocked): a montagem da roupa só existe dentro do sorteio dos zumbis (zombie_outfits.rs)"),
    (r"StashSystem|keyNamerBuilding", "fora: depuração", "ferramenta de administrador (ClientCommands.debugAction, StashDebug)"),
    (r"Xui|AtomUI|UiConfigScript|VectorPosAlign|getComponentScriptFor", "não portada", "biblioteca de telas XUI/Atom: sem as classes de estilo no port"),
    (r"GameSound|SLSoundManager|StorySound|EventSound|reloadSoundFiles", "não portada", "tela de volume por som: o botão só existe com SystemDisabler.enableAdvancedSoundOptions, falso no jogo; as outras são ferramentas de som"),
    (r"Joypad|Controller|CharacterInput|revertToKeyboard|doKeyPress", "não portada", "controle: a leitura e as ligações do controle não existem no port; sem controle ligado a tela não abre"),
    (r"queue(Key|Char)Event|Clipboard|openUrl|MyDocumentFolder", "não portada", "teclado na tela, área de transferência e navegador: pedem o sistema operacional, no cliente"),
    (r"teleportTo", "não portada", "não há pedido à cena para mudar o jogador de lugar; só mapa com trapaça"),
    (r"EditVehicleState|VehicleScript|PhysicsShape|ModelAttachment|Vector2f|getAllVehicleScripts|EditStreet|WorldMapStreets|UIWorldMap|BuildingRooms|BRE|Gizmo|WorldGenParams|DebugZ|UI3D|zpop|ZombiePopulationRenderer|showVehicleEditor|reloadVehicles|DebugOption|generateDebugText|SpriteRenderer|getRenderer|createNewScriptItem|cloneItemType|getAllFonts|IsoChunk|playSoundDebug|getChunkMap|addDebugBucket|setAnimalCheat|VirtualAnimal|AnimalChunk|getAnimalChunk|writeLog|addVehicle|ThunderStorm|triggerWinter",
     "fora: depuração", "editor, ferramenta de desenvolvedor ou trapaça"),
    (r"IsoBuilding|IsoRoom|setForceSnow|setMinMaxZombies|getOffscreenWidth|getFreeTile|BuildingDef|setClothingItem_",
     "não portada", "só cenário de desafio, ou código que o jogo não alcança"),
    (r"ResourceEnergy|ResourceFluid", "não portada", "o port não tem recurso de energia nem de fluido nas entidades"),
    (r"getAllSavedPlayers|isSaveFileInUse|onTextChange|setOutlineHighlight", "não portada", "segundo jogador na mesma tela, teclado na tela e escolha de outro personagem: pedem controle ou outro jogador"),
    (r"GameEntityFactory|CreateComponent|saveGameFile|getProceduralSpawned|getModelScript|SurvivorSwap|setFemale", "fora: depuração", "ferramenta de desenvolvedor ou de cenário (saveGameFile devolve falso sem o modo de depuração)"),
    (r"getBreakModGameVersion", "não portada", "aviso de mod antigo na lista de mods"),
    (r"FeedingTrough", "não portada", "recipiente e campos do cocho: o port os tira da definição do sprite; sendSyncEntity é só de rede"),
    (r"IsoObject\.|IsoSprite\.|IsoLightSwitch|IsoBarricade|IsoGridSquare|IsoDeadBody", "não portada", "faltam no objeto do mundo do port; sem efeito pronto na cena (ver NOT PORTED no código)"),
    (r"InventoryItem|ItemContainer|InventoryContainer|AlarmClock|scripting\.objects\.Item\.|BaseScriptObject", "não portada", "caso raro ou de depuração do item (ver NOT PORTED no código)"),
    (r"_G\.(renderLine|addAreaHighlight|invalidateLighting|getCameraOff)|UIElement|CentreString", "não portada", "desenho: o pedido à tela não existe na camada do Lua"),
]


def main():
    rows = [r.rstrip("\n").split("\t") for r in open(sys.argv[1], encoding="utf-8")]
    lost = [r + [""] * (8 - len(r)) for r in rows if r[3] == "--"]
    out, count = [], collections.Counter()
    tables = {"G": "Funções globais", "S": "Métodos estáticos", "M": "Métodos de objeto"}
    for kind, title in tables.items():
        out += [f"\n## {title}\n", "| Classe | Método | Chamadas em jogo / todas | Quem chama | Estado | Motivo |", "|---|---|---|---|---|---|"]
        for r in sorted((r for r in lost if r[0] == kind), key=lambda r: (int(r[4]) == 0, r[1], -int(r[4]), r[2])):
            name = f"{r[1]}.{r[2]}"
            if r[1] == "?":
                state, why = "sem dono", "a medida não achou a classe do objeto; pode ser uma destas, que não respondem: " + r[6].replace(";", ", ")[:90]
            else:
                hit = next(((s, w) for p, s, w in RULES if re.search(p, name)), None)
                if int(r[4]) == 0 and not (hit and hit[0] == "falso alarme"):
                    hit = ("fora: depuração", "só telas de depuração, testes, tutorial ou editor chamam")
                state, why = hit or ("FALTA", "não portada; sem impedimento levantado")
            count[state, int(r[4]) > 0] += 1
            callers = [c.split("/")[-1].removesuffix(".lua") for c in r[7].split(";") if c]
            more = f" +{len(callers) - 3}" if len(callers) > 3 else ""
            out.append(f"| `{r[1].removeprefix('zombie.')}` | `{r[2]}` | {r[4]} / {r[5]} | {', '.join(callers[:3])}{more} | {state} | {why} |")
    summary = ["\n## Resumo por estado\n", "| Estado | Chamada em jogo | Só fora do jogo |", "|---|---|---|"]
    for state in sorted({s for s, _ in count}):
        summary.append(f"| {state} | {count[state, True]} | {count[state, False]} |")
    old = DOC.read_text(encoding="utf-8") if DOC.exists() else MARK
    text = old.split(MARK)[0] + MARK + "\n" + "\n".join(summary + out) + "\n"
    DOC.write_text(text, encoding="utf-8", newline="\n")
    print("\n".join(summary))


if __name__ == "__main__":
    main()
