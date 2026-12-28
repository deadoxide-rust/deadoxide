import java.io.File;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.NewObjectInstruction;
import java.lang.classfile.instruction.StackInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import se.krka.kahlua.vm.KahluaThread;
import zombie.BaseAmbientStreamManager;
import zombie.BaseSoundManager;
import zombie.ChunkMapFilenames;
import zombie.GameWindow;
import zombie.SandboxOptions;
import zombie.characters.IsoGameCharacter;
import zombie.characters.IsoPlayer;
import zombie.config.StringConfigOption;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.skinnedmodel.ModelManager;
import zombie.core.skinnedmodel.population.OutfitManager;
import zombie.core.skinnedmodel.runtime.RuntimeAnimationScript;
import zombie.core.textures.Texture;
import zombie.core.textures.TextureDraw;
import zombie.debug.DebugType;
import zombie.fileSystem.FileSystem;
import zombie.gameStates.GameState;
import zombie.input.GameKeyboard;
import zombie.input.JoypadManager;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.iso.WorldStreamer;
import zombie.iso.areas.SafeHouse;
import zombie.modding.ActiveMods;
import zombie.modding.ActiveModsFile;
import zombie.network.GameClient;
import zombie.network.GameServer;
import zombie.network.ServerOptions;
import zombie.scripting.ScriptManager;
import zombie.ui.SpeedControls;
import zombie.ui.TextManager;
import zombie.ui.UIFont;

/** Oracle probe (tools/oracle.sh gameloading): the ORIGINAL zombie.gameStates.GameLoadingState over
 * tests/gameloading_cases.txt. The class and ScreenFader run from their own bytecode, loaded once more in a child class
 * loader with every call out of them redirected here (java.lang.classfile) and the singletons they only call through
 * read as null; the loading thread is made but not started. GameClient's, GameServer's, Core's, GameWindow's and
 * GameKeyboard's static fields are the real ones; UIManager's suspend, useUiFbo and UI are stand-ins. Prints every
 * outgoing call, and after each command the state's fields and the statics. */
public class GameLoadingProbe {
    static final String STATE = "zombie.gameStates.GameLoadingState";
    static final String FADER = "zombie.ui.ScreenFader";
    static StringBuilder out = new StringBuilder();
    static sun.misc.Unsafe unsafe;
    static Class<?> cls;
    static GameState state;

    // what the stand-ins answer
    static final Map<String, Boolean> flag = new LinkedHashMap<>();
    static long clock;
    static int updatesToId, newId, options, asleep = -1;
    static List<String> uiKeys = new ArrayList<>();
    static String world = "w", fail = "";
    static Path dir;
    static IsoPlayer player;

    // UIManager's statics
    public static boolean suspend, useUiFbo;
    public static ArrayList<Object> ui = new ArrayList<>();
    public static IsoPlayer[] players = new IsoPlayer[4];
    public static KahluaThread thread;

    static boolean is(String name) { return flag.getOrDefault(name, false); }
    static void log(String s) { out.append(s.replace(dir.toString(), "<dir>")).append('\n'); }
    static void maybeFail(String what) { if (fail.equals(what)) throw new RuntimeException(what); }

    // Core
    public static Core core() { return null; }
    public static void startFrame(Core c) { log("StartFrame"); }
    public static void endFrame(Core c) { log("EndFrame"); }
    public static boolean startFrameUi(Core c) { log("StartFrameUI"); return true; }
    public static void endFrameUi(Core c) { log("EndFrameUI"); }
    public static int screenWidth(Core c) { return 1280; }
    public static int screenHeight(Core c) { return 720; }
    public static void initFbos(Core c) { log("initFBOs"); }
    public static void initShaders(Core c) { log("initShaders"); }
    public static void setInitialSize() { log("setInitialSize"); }
    // 42.23: Core.gameMode is an instance field (a GameMode); the probe runs without a Core, so it keeps the mode here
    // (default as Core's: GameMode.SANDBOX) and the rewritten Core calls read and write it.
    static zombie.core.GameMode mode = zombie.core.GameMode.SANDBOX;
    public static void setGameMode(Core c, String m) { log("setGameMode " + m); mode = zombie.core.GameMode.get(zombie.scripting.objects.ResourceLocation.of(m)); }
    public static zombie.core.GameMode getGameMode(Core c) { return mode; }
    // 42.23: Core.isTutorial() (GameMode.TUTORIAL == getGameMode(), as Core does), over the probe's mode
    public static boolean isTutorial(Core c) { return mode == zombie.core.GameMode.TUTORIAL; }
    public static void setGameMode(Core c, zombie.core.GameMode m) { log("setGameMode " + m); mode = m; }
    public static boolean isNoSave(Core c) { return is("noSave"); }
    public static boolean isLastStand() { return is("lastStand"); }
    // GameClient, network
    public static void clientInit(GameClient c) { log("client.init"); }
    public static void clientUpdate(GameClient c) {
        log("client.update");
        if (--updatesToId <= 0) GameClient.instance.id = (byte) newId;
    }
    public static void sendLoginQueueDone(GameClient c, long ms) { log("sendLoginQueueDone " + ms); }
    public static void shutdown(GameClient c) { log("client.Shutdown"); }
    public static void steamShutdown() { log("steam.shutdown"); }
    public static void networkAiInit() { log("NetworkAIParams.Init"); }
    public static int udpPort(ServerOptions.IntegerServerOption o) { return 16261; }
    public static boolean trepass(ServerOptions.BooleanServerOption o) { return is("trepass"); }
    public static void suppress(boolean b) { log("suppressLuaCallbacks " + b); }
    // files and world
    public static String saveDir(zombie.ZomboidFileSystem f) { return dir.resolve(is("saveMissing") ? "none" : "save").toString(); }
    public static File fileInSave(zombie.ZomboidFileSystem f, String name) { return dir.resolve("save").resolve(name).toFile(); }
    public static String fileNameInSave(zombie.ZomboidFileSystem f, String name) { return dir.resolve("save").resolve(name).toString(); }
    public static String cacheDir(zombie.ZomboidFileSystem f) { return dir.resolve(is("cacheMissing") ? "none" : "cache").toString(); }
    public static void ensureSubdirectories(String d) { log("ensureSubdirectoriesExist " + d); }
    public static String getWorld(IsoWorld w) { return world; }
    public static void deleteSave(String name) { log("deleteSave " + name); }
    public static void createWorld(String name) { log("createWorld " + name); }
    public static void imagesReset() { log("WorldMapImages.Reset"); maybeFail("images"); }
    public static void visitedReset() { log("WorldMapVisited.Reset"); maybeFail("visited"); }
    public static void videos() { log("releaseAllVideoTextures"); maybeFail("videos"); }
    public static void filenamesClear(ChunkMapFilenames c) { log("ChunkMapFilenames.clear"); }
    public static void loadDirBase(String d) { log("LoadDirBase " + d); maybeFail("lua"); }
    public static void finishChecksum() { log("finishChecksum"); maybeFail("checksum"); }
    public static void loadedAfterLua(ScriptManager s) { log("LoadedAfterLua"); }
    public static zombie.iso.sprite.SkyBox skyBox() { log("SkyBox"); return null; }
    public static zombie.iso.IsoPuddles puddles() { log("IsoPuddles"); return null; }
    public static zombie.iso.IsoWater water() { log("IsoWater"); return null; }
    public static void calcChunkWidth() { log("CalcChunkWidth"); }
    public static void losInit(int w, int h) { log("LosUtil.init " + w + " " + h); }
    public static void setIsNewGame(boolean b) { log("setIsNewGame " + b); }
    public static boolean loadingClothing(OutfitManager m) { return is("clothing"); }
    public static void debugOutfits(OutfitManager m) { log("debugOutfits"); }
    public static boolean loadingAnimations(ModelManager m) { return is("animations"); }
    public static ArrayList<RuntimeAnimationScript> runtimeScripts(ScriptManager s) {
        log("runtimeAnimationScripts.exec");
        return new ArrayList<>();
    }
    public static boolean streamerBusy(WorldStreamer w) { return is("busy"); }
    public static boolean hasWork(FileSystem f) { return is("fsWork"); }
    // input, sound, time, process
    public static boolean mouseDown(int b) { return is("mouse") && b == 0; }
    public static boolean keyDownRaw(int k) { return is("esc") && k == 1; }
    public static boolean aPressed(JoypadManager.Joypad p) { return is("pad"); }
    public static void purge(BaseSoundManager s) { log("sound.Purge"); }
    public static void music(BaseSoundManager s, String name) { log("music " + name); }
    public static void stopMusic(BaseSoundManager s, String name) { log("stopMusic " + name); }
    public static long uiSound(BaseSoundManager s, String name) { log("uiSound " + name); return 0; }
    public static void ambientInit(BaseAmbientStreamManager a) { log("ambient.init"); }
    public static long now() { return clock; }
    public static void sleep(long ms) { log("sleep " + ms); clock += ms; }
    public static void exit(int code) { log("System.exit " + code); }
    public static void start(Thread t) { log("start " + t.getName()); }
    // text
    public static String getText(String key, Object[] args) {
        if (key.equals("UI_Loading")) return "T:Loading...";
        return "T:" + key + (args.length == 0 ? "" : java.util.Arrays.toString(args));
    }
    public static Map<String, String> getUi() {
        Map<String, String> m = new LinkedHashMap<>();
        for (String k : uiKeys) m.put(k, k);
        return m;
    }
    public static int measure(TextManager t, UIFont f, String s) { return s.length() * 7; }
    public static void loadingText(String s) { log("DoLoadingText " + s); }
    // log, Lua, UI
    public static void debugLog(String s) { log("log " + s); }
    public static void detailed(DebugType t, String s) { log((t == DebugType.General ? "general " : "detailed ") + s); }
    public static void logException(Throwable e) { log("exception " + (e instanceof java.io.IOException ? "io" : e.getMessage())); }
    public static void runQueued() { log("RunQueuedEvents"); }
    public static void event(String name) { log("event " + name); }
    public static void event(String name, Object a, Object b) { log("event " + name + " " + a); }
    public static void eventReset() { log("LuaEventManager.Reset"); }
    public static void luaCall(String f, Object a) { log("lua " + f); }
    public static void uiClear(ArrayList<?> l) { log("UI.clear"); }
    public static void uiInit() { log("UIManager.init"); }
    public static void fadeBeforeUi(int p, boolean b) { log("setFadeBeforeUI " + p + " " + b); }
    public static void fadeOut(double p, double s) { log("FadeOut " + p + " " + s); }
    public static void fadeTime(double p, double t) { log("setFadeTime " + p + " " + t); }
    public static SpeedControls speedControls() { return null; }
    public static void gameSpeed(SpeedControls s, int v) { log("SetCurrentGameSpeed " + v); }
    public static void renderi(SpriteRenderer s, Texture t, int x, int y, int w, int h, float r, float g, float b, float a,
            java.util.function.Consumer<TextureDraw> m) {
        log("renderi " + (t == null ? "null" : "tex") + " " + x + " " + y + " " + w + " " + h + " " + r + " " + g + " " + b + " " + a);
    }
    // player
    public static IsoPlayer getPlayer() { return player; }
    public static void setPlayer(IsoPlayer p) { log("clear player"); player = p; }
    public static void follow(IsoGameCharacter c) { log("camera " + (c != null)); }
    public static IsoGridSquare square(IsoPlayer p) { return null; }
    public static SafeHouse safehouse(IsoGridSquare s, String user, boolean b) {
        log("isSafeHouse " + user + " " + b);
        return is("safehouse") ? safeHouse : null;
    }
    static SafeHouse safeHouse;
    public static int safeX(SafeHouse s) { return 100; }
    public static int safeY(SafeHouse s) { return 200; }
    public static float setX(IsoPlayer p, float x) { log("setX " + x); return x; }
    public static float setY(IsoPlayer p, float y) { log("setY " + y); return y; }
    public static boolean isAsleep(IsoPlayer p) { return asleep >= 0; }
    public static int index(IsoPlayer p) { return asleep; }
    // render
    static final Map<String, Integer> LINE = Map.of("NewSmall", 15, "Small", 13, "Medium", 21, "NewMedium", 23,
        "NewLarge", 31, "Intro", 91);
    static String font;
    static float multiplier = 1.6F, timeDelta = 0.5F;
    static List<Integer> rand = new ArrayList<>();
    public static zombie.GameTime gameTime() { return null; }
    public static float multiplier(zombie.GameTime t) { return multiplier; }
    public static float timeDelta(zombie.GameTime t) { return timeDelta; }
    public static float thirtyFps(zombie.GameTime t) { return multiplier / 1.6F; }
    public static int fontHeight(TextManager t, UIFont f) { return LINE.get(f.name()) + 2; }
    public static zombie.core.fonts.AngelCodeFont font(TextManager t, UIFont f) { font = f.name(); return null; }
    public static int lineHeight(zombie.core.fonts.AngelCodeFont f) { return LINE.get(font); }
    public static void drawString(TextManager t, UIFont f, double x, double y, String s, double r, double g, double b, double a) {
        log("DrawString " + f + " " + x + " " + y + " [" + s + "] " + r + " " + g + " " + b + " " + a);
    }
    public static void drawCentre(TextManager t, UIFont f, double x, double y, String s, double r, double g, double b, double a) {
        log("DrawStringCentre " + f + " " + x + " " + y + " [" + s + "] " + r + " " + g + " " + b + " " + a);
    }
    public static void renderRect(SpriteRenderer s, Texture t, float x, float y, float w, float h, float r, float g, float b,
            float a, java.util.function.Consumer<TextureDraw> m) {
        log("render " + t + " " + x + " " + y + " " + w + " " + h + " " + r + " " + g + " " + b + " " + a);
    }
    static Texture texture;
    public static Texture sharedTexture(String path) { log("getSharedTexture " + path); maybeFail("texture"); return is("noTexture") ? null : texture; }
    public static int textureWidth(Texture t) { return 43; }
    public static int textureHeight(Texture t) { return 45; }
    public static zombie.core.textures.AnimatedTexture animated(String path) { log("animated " + path); return null; }
    public static boolean ready(zombie.core.textures.AnimatedTexture t) { return !is("notReady"); }
    public static int animatedWidth(zombie.core.textures.AnimatedTexture t) { return 120; }
    public static int animatedHeight(zombie.core.textures.AnimatedTexture t) { return 217; }
    public static void renderAnimated(zombie.core.textures.AnimatedTexture t, int x, int y, int w, int h, float r, float g,
            float b, float a) {
        log("renderAnimated " + x + " " + y + " " + w + " " + h + " " + r + " " + g + " " + b + " " + a);
    }
    public static int speed(SandboxOptions.EnumSandboxOption o) { return is("sprinters") ? 1 : 2; }
    public static int randNext(int n) { log("Rand.Next " + n); return rand.remove(0); }
    public static boolean randNextBool(int n) { log("Rand.NextBool " + n); return rand.remove(0) != 0; }
    public static zombie.core.raknet.UdpConnection.ConnectionType connectionType(zombie.core.raknet.UdpConnection c) {
        var types = zombie.core.raknet.UdpConnection.ConnectionType.values();
        for (var type : types) {
            if (type.name().equals("Steam") == is("steam")) return type;
        }
        throw new AssertionError();
    }
    public static boolean joypadsEmpty(ArrayList<?> l) { return !is("joypadList"); }
    public static boolean getDebug(Core c) { return Core.debug; }
    public static int buttonStyle(Core c) { return is("ps4") ? 2 : 1; }
    public static void uiRender() { log("UIManager.render"); }
    public static void modsRenderUi() { log("ActiveMods.renderUI"); }

    // the loading thread
    public static int savedWorldVersion;
    static int stall;
    public static void waitLock(Object lock) throws Exception {
        log("wait " + lock);
        log("action " + state.update());
        if (--stall <= 0) {
            flag.remove("clothing");
            flag.remove("animations");
            flag.remove("fsWork");
        }
    }
    public static String modeDir(zombie.ZomboidFileSystem f) { return dir.resolve("mode").toString(); }
    public static void vehicleTextures() { log("LoadAllVehicleTextures"); maybeFail("vehicles"); }
    public static void requestData(GameClient c) { log("GameLoadingRequestData"); maybeFail("request"); }
    public static zombie.ui.TutorialManager newTutorial() { log("new TutorialManager"); maybeFail("tutorial"); return null; }
    public static zombie.GameTime newGameTime() { log("new GameTime"); maybeFail("gametime"); return null; }
    public static void setGameTime(zombie.GameTime t) {}
    public static zombie.iso.weather.ClimateManager newClimate() { log("new ClimateManager"); maybeFail("climate"); return null; }
    public static void setClimate(zombie.iso.weather.ClimateManager c) {}
    public static String getSpawnRegion(IsoWorld w) { log("getSpawnRegion"); return "region"; }
    public static IsoWorld newWorld() { log("new IsoWorld"); maybeFail("newworld"); return null; }
    public static void setSpawnRegion(IsoWorld w, String r) { log("setSpawnRegion " + r); }
    public static void threadCrash(int i) { log("testThreadCrash " + i); maybeFail("crash"); }
    public static void worldInit(IsoWorld w) { log("IsoWorld.init"); maybeFail("world"); }
    public static void serverObjects() { log("SGlobalObjects.initSystems"); maybeFail("sobjects"); }
    public static void clientObjects() { log("CGlobalObjects.initSystems"); maybeFail("cobjects"); }
    public static void pickerInit(zombie.iso.IsoObjectPicker p) { log("IsoObjectPicker.Init"); maybeFail("picker"); }
    public static void tutorialInit(zombie.ui.TutorialManager t) { log("TutorialManager.init"); maybeFail("tutorialinit"); }
    public static void quests(zombie.ui.TutorialManager t) { log("CreateQuests"); }
    public static void save(boolean b) { log("save " + b); maybeFail("save"); }
    public static void chatIcons() { log("InitAllowedChatIcons"); maybeFail("icons"); }
    public static zombie.chat.ChatManager chat() { return null; }
    public static void chatInit(zombie.chat.ChatManager c, boolean b, IsoPlayer p) { log("chat.init " + b); maybeFail("chat"); }
    public static void startMeshes() { log("startLoadingPhysicsMeshes"); maybeFail("meshes"); }
    public static Texture sharedTexture(String path, int flags) {
        log("getSharedTexture " + path + " " + flags);
        maybeFail("texture");
        return null;
    }
    public static void fboLoaded(zombie.iso.fboRenderChunk.FBORenderChunkManager m) { log("fbo.gameLoaded"); maybeFail("fbo"); }
    public static void initMeshes() { log("initPhysicsMeshes"); maybeFail("physics"); }
    public static void tableStories() { log("initStories"); maybeFail("stories"); }
    public static void visitPlayers(java.util.function.Consumer<?> c) { log("visitAllPlayers"); maybeFail("players"); }

    // mods and sandbox
    public static ActiveMods byId(String id) { return null; }
    public static void missingMods(ActiveMods m) { log("checkMissingMods"); }
    public static void missingMaps(ActiveMods m) { log("checkMissingMaps"); }
    public static void loadedMods(ActiveMods m) { log("setLoadedMods"); }
    public static boolean writeMods(ActiveModsFile f, String path, ActiveMods m) { log("write " + path); return true; }
    public static SandboxOptions sandbox() { return null; }
    public static int numOptions(SandboxOptions s) { return options; }
    public static SandboxOptions.SandboxOption option(SandboxOptions s, int i) {
        return (SandboxOptions.SandboxOption) Proxy.newProxyInstance(GameLoadingProbe.class.getClassLoader(),
            new Class<?>[]{SandboxOptions.SandboxOption.class}, (p, m, args) -> switch (m.getName()) {
                case "getShortName" -> "Opt" + i;
                case "asConfigOption" -> new StringConfigOption("o", "value" + i, 64);
                default -> throw new AssertionError(m.getName());
            });
    }

    static final Map<String, String> REDIRECT = new java.util.HashMap<>();
    static {
        String z = "zombie/";
        String[] pairs = {
            "core/Core.getInstance", "core", "core/Core.StartFrame", "startFrame", "core/Core.EndFrame", "endFrame",
            "core/Core.StartFrameUI", "startFrameUi", "core/Core.EndFrameUI", "endFrameUi",
            "core/Core.getScreenWidth", "screenWidth", "core/Core.getScreenHeight", "screenHeight",
            "core/Core.initFBOs", "initFbos", "core/Core.initShaders", "initShaders",
            "core/Core.setInitialSize", "setInitialSize", "core/Core.setGameMode", "setGameMode",
            "core/Core.getGameMode", "getGameMode", "core/Core.isNoSave", "isNoSave",
            "core/Core.isLastStand", "isLastStand", "core/Core.isTutorial", "isTutorial",
            "network/GameClient.init", "clientInit", "network/GameClient.update", "clientUpdate",
            "network/GameClient.sendLoginQueueDone", "sendLoginQueueDone", "network/GameClient.Shutdown", "shutdown",
            "core/znet/SteamUtils.shutdown", "steamShutdown", "network/NetworkAIParams.Init", "networkAiInit",
            "network/ServerOptions$IntegerServerOption.getValue", "udpPort",
            "network/ServerOptions$BooleanServerOption.getValue", "trepass",
            "core/znet/ServerBrowser.setSuppressLuaCallbacks", "suppress",
            "ZomboidFileSystem.getCurrentSaveDir", "saveDir", "ZomboidFileSystem.getFileInCurrentSave", "fileInSave",
            "ZomboidFileSystem.getFileNameInCurrentSave", "fileNameInSave", "ZomboidFileSystem.getCacheDir", "cacheDir",
            "savefile/SavefileNaming.ensureSubdirectoriesExist", "ensureSubdirectories",
            "iso/IsoWorld.getWorld", "getWorld", "Lua/LuaManager$GlobalObject.deleteSave", "deleteSave",
            "Lua/LuaManager$GlobalObject.createWorld", "createWorld", "worldMap/WorldMapImages.Reset", "imagesReset",
            "worldMap/WorldMapVisited.Reset", "visitedReset", "Lua/LuaManager.releaseAllVideoTextures", "videos",
            "ChunkMapFilenames.clear", "filenamesClear", "Lua/LuaManager.LoadDirBase", "loadDirBase",
            "Lua/LuaManager.finishChecksum", "finishChecksum", "scripting/ScriptManager.LoadedAfterLua", "loadedAfterLua",
            "iso/sprite/SkyBox.getInstance", "skyBox", "iso/IsoPuddles.getInstance", "puddles",
            "iso/IsoWater.getInstance", "water", "iso/IsoChunkMap.CalcChunkWidth", "calcChunkWidth",
            "iso/LosUtil.init", "losInit", "world/WorldDictionary.setIsNewGame", "setIsNewGame",
            "core/skinnedmodel/population/OutfitManager.isLoadingClothingItems", "loadingClothing",
            "core/skinnedmodel/population/OutfitManager.debugOutfits", "debugOutfits",
            "core/skinnedmodel/ModelManager.isLoadingAnimations", "loadingAnimations",
            "scripting/ScriptManager.getAllRuntimeAnimationScripts", "runtimeScripts",
            "iso/WorldStreamer.isBusy", "streamerBusy", "fileSystem/FileSystem.hasWork", "hasWork",
            "input/Mouse.isButtonDown", "mouseDown", "input/GameKeyboard.isKeyDownRaw", "keyDownRaw",
            "input/JoypadManager$Joypad.isAPressed", "aPressed", "BaseSoundManager.Purge", "purge",
            "BaseSoundManager.setMusicState", "music", "BaseSoundManager.stopMusic", "stopMusic",
            "BaseSoundManager.playUISound", "uiSound", "BaseAmbientStreamManager.init", "ambientInit",
            "core/Translator.getText", "getText", "core/Translator.getUI", "getUi", "ui/TextManager.MeasureStringX", "measure",
            "GameWindow.DoLoadingText", "loadingText", "debug/DebugLog.log", "debugLog",
            "debug/DebugType.println", "detailed", "core/logger/ExceptionLogger.logException", "logException",
            "Lua/LuaEventManager.RunQueuedEvents", "runQueued", "Lua/LuaEventManager.triggerEvent", "event",
            "Lua/LuaEventManager.Reset", "eventReset", "Lua/LuaManager.call", "luaCall", "ui/UIManager.init", "uiInit",
            "ui/UIManager.setFadeBeforeUI", "fadeBeforeUi", "ui/UIManager.FadeOut", "fadeOut",
            "ui/UIManager.setFadeTime", "fadeTime", "ui/UIManager.getSpeedControls", "speedControls",
            "ui/SpeedControls.SetCurrentGameSpeed", "gameSpeed", "core/SpriteRenderer.renderi", "renderi",
            "characters/IsoPlayer.getInstance", "getPlayer", "characters/IsoPlayer.setInstance", "setPlayer",
            "iso/IsoCamera.SetCharacterToFollow", "follow", "characters/IsoPlayer.getCurrentSquare", "square",
            "iso/areas/SafeHouse.isSafeHouse", "safehouse", "iso/areas/SafeHouse.getX", "safeX",
            "iso/areas/SafeHouse.getY", "safeY", "characters/IsoPlayer.setX", "setX", "characters/IsoPlayer.setY", "setY",
            "characters/IsoPlayer.isAsleep", "isAsleep", "characters/IsoPlayer.getIndex", "index",
            "modding/ActiveMods.getById", "byId", "modding/ActiveMods.checkMissingMods", "missingMods",
            "modding/ActiveMods.checkMissingMaps", "missingMaps", "modding/ActiveMods.setLoadedMods", "loadedMods",
            "modding/ActiveModsFile.write", "writeMods", "Lua/LuaManager$GlobalObject.getSandboxOptions", "sandbox",
            "SandboxOptions.getNumOptions", "numOptions", "SandboxOptions.getOptionByIndex", "option",
            "GameTime.getInstance", "gameTime", "GameTime.getMultiplierInMenu", "multiplier",
            "GameTime.getTimeDeltaInMenu", "timeDelta", "GameTime.getThirtyFPSMultiplierInMenu", "thirtyFps",
            "ui/TextManager.getFontHeight", "fontHeight", "ui/TextManager.getFontFromEnum", "font",
            "core/fonts/AngelCodeFont.getLineHeight", "lineHeight", "ui/TextManager.DrawString", "drawString",
            "ui/TextManager.DrawStringCentre", "drawCentre", "core/SpriteRenderer.render", "renderRect",
            "core/textures/Texture.getSharedTexture", "sharedTexture", "core/textures/Texture.getWidth", "textureWidth",
            "core/textures/Texture.getHeight", "textureHeight", "core/textures/AnimatedTextures.getTexture", "animated",
            "core/textures/AnimatedTexture.isReady", "ready", "core/textures/AnimatedTexture.getWidth", "animatedWidth",
            "core/textures/AnimatedTexture.getHeight", "animatedHeight",
            "core/textures/AnimatedTexture.render", "renderAnimated",
            "SandboxOptions$EnumSandboxOption.getValue", "speed", "core/random/Rand.Next", "randNext",
            "core/random/Rand.NextBool", "randNextBool", "core/raknet/UdpConnection.getConnectionType", "connectionType",
            "core/Core.getDebug", "getDebug", "core/Core.getOptionControllerButtonStyle", "buttonStyle",
            "ui/UIManager.render", "uiRender", "modding/ActiveMods.renderUI", "modsRenderUi",
            "ZomboidFileSystem.getGameModeCacheDir", "modeDir", "vehicles/BaseVehicle.LoadAllVehicleTextures", "vehicleTextures",
            "network/GameClient.GameLoadingRequestData", "requestData", "GameTime.setInstance", "setGameTime",
            "iso/weather/ClimateManager.setInstance", "setClimate", "iso/IsoWorld.getSpawnRegion", "getSpawnRegion",
            "iso/IsoWorld.setSpawnRegion", "setSpawnRegion", "debug/DebugOptions.testThreadCrash", "threadCrash",
            "iso/IsoWorld.init", "worldInit", "globalObjects/SGlobalObjects.initSystems", "serverObjects",
            "globalObjects/CGlobalObjects.initSystems", "clientObjects", "iso/IsoObjectPicker.Init", "pickerInit",
            "ui/TutorialManager.init", "tutorialInit", "ui/TutorialManager.CreateQuests", "quests",
            "GameWindow.save", "save", "chat/ChatUtility.InitAllowedChatIcons", "chatIcons",
            "chat/ChatManager.getInstance", "chat", "chat/ChatManager.init", "chatInit",
            "core/physics/Bullet.startLoadingPhysicsMeshes", "startMeshes",
            "iso/fboRenderChunk/FBORenderChunkManager.gameLoaded", "fboLoaded",
            "core/physics/Bullet.initPhysicsMeshes", "initMeshes",
            "randomizedWorld/randomizedBuilding/TableStories/RBTableStoryBase.initStories", "tableStories",
            "characters/IsoPlayer.visitAllPlayers", "visitPlayers"};
        for (int i = 0; i < pairs.length; i += 2) REDIRECT.put(z + pairs[i], pairs[i + 1]);
        REDIRECT.put("java/lang/System.currentTimeMillis", "now");
        REDIRECT.put("java/lang/System.exit", "exit");
        REDIRECT.put("java/lang/Thread.sleep", "sleep");
        REDIRECT.put("java/lang/Thread.start", "start");
        REDIRECT.put("java/util/ArrayList.clear", "uiClear");
        REDIRECT.put("java/util/ArrayList.isEmpty", "joypadsEmpty");
        REDIRECT.put("java/lang/Object.wait", "waitLock");
    }

    /** singletons the class only calls methods on: read as null */
    static final List<String> NULL_STATICS = List.of("zombie/ChunkMapFilenames.instance", "zombie/scripting/ScriptManager.instance",
        "zombie/SoundManager.instance", "zombie/AmbientStreamManager.instance", "zombie/iso/IsoWorld.instance",
        "zombie/core/skinnedmodel/ModelManager.instance", "zombie/core/skinnedmodel/population/OutfitManager.instance",
        "zombie/iso/WorldStreamer.instance", "zombie/ui/TextManager.instance", "zombie/core/SpriteRenderer.instance",
        "zombie/GameWindow.fileSystem", "zombie/GameTime.instance", "zombie/SandboxOptions.instance",
        "zombie/input/JoypadManager.instance", "zombie/ui/TutorialManager.instance", "zombie/iso/IsoObjectPicker.Instance",
        "zombie/iso/fboRenderChunk/FBORenderChunkManager.instance");
    /** objects the thread constructs: the constructor is a stand-in that answers null */
    static final Map<String, String> FAKE_NEW = Map.of("zombie/ui/TutorialManager", "newTutorial",
        "zombie/GameTime", "newGameTime", "zombie/iso/weather/ClimateManager", "newClimate",
        "zombie/iso/IsoWorld", "newWorld");
    /** fields read through those nulls: the null stays */
    static final List<String> SKIPPED_FIELDS = List.of("zombie/SandboxOptions.lore",
        "zombie/SandboxOptions$ZombieLore.speed", "zombie/input/JoypadManager.joypadList");
    /** statics replaced by this class's fields */
    static final Map<String, String> STATICS = Map.of(
        "zombie/iso/IsoWorld.savedWorldVersion", "savedWorldVersion",
        "zombie/ui/UIManager.suspend", "suspend", "zombie/ui/UIManager.useUiFbo", "useUiFbo", "zombie/ui/UIManager.UI", "ui",
        "zombie/characters/IsoPlayer.players", "players", "zombie/Lua/LuaManager.thread", "thread",
        "zombie/Lua/LuaManager.debugthread", "thread");

    static byte[] redirected(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        ClassDesc probe = ClassDesc.of("GameLoadingProbe");
        boolean[] dropDup = {false};
        return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            MethodTransform.transformingCode((cb, ce) -> {
                // `new X; dup; invokespecial <init>` of a faked X becomes one call to its stand-in
                if (ce instanceof NewObjectInstruction n && FAKE_NEW.containsKey(n.className().asInternalName())) {
                    dropDup[0] = true;
                    return;
                }
                if (dropDup[0] && ce instanceof StackInstruction s && s.opcode() == Opcode.DUP) {
                    dropDup[0] = false;
                    return;
                }
                if (ce instanceof InvokeInstruction ii && ii.name().stringValue().equals("<init>")
                        && FAKE_NEW.containsKey(ii.owner().asInternalName())) {
                    cb.invokestatic(probe, FAKE_NEW.get(ii.owner().asInternalName()), MethodTypeDesc.of(ii.owner().asSymbol()));
                    return;
                }
                if (ce instanceof InvokeInstruction ii && !ii.name().stringValue().equals("<init>")) {
                    String to = REDIRECT.get(ii.owner().asInternalName() + "." + ii.name().stringValue());
                    if (to != null) {
                        MethodTypeDesc t = ii.typeSymbol();
                        if (ii.opcode() != Opcode.INVOKESTATIC) t = t.insertParameterTypes(0, ii.owner().asSymbol());
                        cb.invokestatic(probe, to, t);
                        return;
                    }
                }
                if (ce instanceof FieldInstruction fi) {
                    String key = fi.owner().asInternalName() + "." + fi.name().stringValue();
                    if (fi.opcode() == Opcode.GETSTATIC && NULL_STATICS.contains(key)) {
                        cb.aconst_null();
                        return;
                    }
                    if (fi.opcode() == Opcode.GETFIELD && SKIPPED_FIELDS.contains(key)) return;
                    if (fi.opcode() == Opcode.PUTSTATIC && NULL_STATICS.contains(key)) {
                        cb.pop();
                        return;
                    }
                    String to = STATICS.get(key);
                    if (to != null) {
                        cb.fieldAccess(fi.opcode(), probe, to, fi.typeSymbol());
                        return;
                    }
                }
                cb.with(ce);
            })));
    }

    static Class<?> load() throws Exception {
        ClassLoader loader = new ClassLoader(GameLoadingProbe.class.getClassLoader()) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                String outer = name.split("\\$")[0];
                if (!outer.equals(STATE) && !outer.equals(FADER)) return super.loadClass(name, resolve);
                Class<?> done = findLoadedClass(name);
                if (done != null) return done;
                try (InputStream in = getParent().getResourceAsStream(name.replace('.', '/') + ".class")) {
                    byte[] code = redirected(in.readAllBytes());
                    return defineClass(name, code, 0, code.length);
                } catch (java.io.IOException e) {
                    throw new ClassNotFoundException(name, e);
                }
            }
        };
        return loader.loadClass(STATE);
    }

    static Field f(Class<?> c, String name) throws Exception {
        Field x = c.getDeclaredField(name);
        x.setAccessible(true);
        return x;
    }
    static Object get(String name) throws Exception { return f(cls, name).get(state); }
    static void set(String name, Object v) throws Exception { f(cls, name).set(state, v); }

    static void fields() throws Exception {
        StringBuilder s = new StringBuilder("=");
        for (String n : new String[]{"newGame", "startTime", "worldVersionError", "unexpectedError", "gameLoadingString",
                "playerWrongIP", "showedUI", "showedClickToSkip", "playerCreated", "done", "convertingWorld",
                "convertingFileCount", "convertingFileMax", "waitForAssetLoadingToFinish1",
                "waitForAssetLoadingToFinish2", "time", "forceDone", "text", "width", "stage", "clickToSkipAlpha",
                "clickToSkipFadeIn", "progressFadeStartMs", "quickTipsList", "quickTipsListJoke", "quickTipsTimer",
                "quickTipsText", "loadingDotTick", "loadingDot"}) {
            // the tip lists are null until enter makes them; the port's start empty
            Object v = get(n);
            s.append(' ').append(v == null && n.startsWith("quickTipsList") ? "[]" : v);
        }
        Object fader = get("screenFader");
        s.append(" | ").append(fader.getClass().getMethod("getAlpha").invoke(fader))
            .append(' ').append(fader.getClass().getMethod("isFading").invoke(fader));
        s.append(" | ").append(GameWindow.loadedAsClient).append(' ').append(GameWindow.okToSaveOnExit)
            .append(' ').append(GameWindow.serverDisconnected).append(' ').append(Core.gameSaveWorld())
            .append(' ').append(String.valueOf(mode)).append(' ').append(GameKeyboard.noEventsWhileLoading)
            .append(' ').append(suspend).append(' ').append(useUiFbo).append(' ').append(get("loader") != null);
        log(s.toString());
        Path ini = dir.resolve("cache").resolve("latestSave.ini");
        if (Files.exists(ini)) {
            log("latestSave.ini " + Files.readString(ini).replace("\r", "\\r").replace("\n", "\\n"));
            Files.delete(ini);
        }
    }

    static void reset() throws Exception {
        state = (GameState) cls.getConstructor().newInstance();
        Object fader = FADERS.getDeclaredConstructor().newInstance();
        Field stat = f(cls, "screenFader");
        unsafe.putObject(unsafe.staticFieldBase(stat), unsafe.staticFieldOffset(stat), fader);
        Object[][] statics = {{"newGame", true}, {"startTime", 0L}, {"worldVersionError", false}, {"unexpectedError", false},
            {"gameLoadingString", ""}, {"playerWrongIP", false}, {"showedUI", false}, {"showedClickToSkip", false},
            {"playerCreated", false}, {"done", false}, {"convertingWorld", false}, {"convertingFileCount", -1},
            {"convertingFileMax", -1}, {"loader", null}};
        for (Object[] v : statics) set((String) v[0], v[1]);
        flag.clear();
        clock = 1000;
        updatesToId = 0;
        newId = 0;
        options = 0;
        asleep = -1;
        uiKeys = new ArrayList<>();
        world = "w";
        fail = "";
        player = null;
        suspend = useUiFbo = false;
        GameClient.client = false;
        GameClient.username = "user";
        GameClient.instance.connected = false;
        GameClient.instance.id = -1;
        GameServer.server = false;
        Core.gameSaveWorld("save");
        mode = zombie.core.GameMode.APOCALYPSE;
        Core.tutorial = false;
        Core.debug = false;
        GameWindow.loadedAsClient = false;
        GameWindow.okToSaveOnExit = false;
        GameWindow.serverDisconnected = false;
        GameKeyboard.noEventsWhileLoading = false;
        GameWindow.kickReason = null;
        zombie.iso.WorldConverter.convertingVersion = 0;
        multiplier = 1.6F;
        timeDelta = 0.5F;
        rand = new ArrayList<>();
        savedWorldVersion = 249;
        stall = 0;
        // 42.23: PerformanceSettings.fboRenderChunk is gone (always on), so the old non-FBO path cannot be chosen
        Files.deleteIfExists(dir.resolve("save").resolve("map_ver.bin"));
    }

    static Class<?> FADERS;

    public static void main(String[] a) throws Throwable {
        java.io.PrintStream stdout = System.out;
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);
        // 42.23: RandStandard builds its generator in its constructor (no init())
        dir = Files.createTempDirectory("pz-gameloading");
        Files.createDirectories(dir.resolve("save"));
        Files.createDirectories(dir.resolve("cache"));
        cls = load();
        FADERS = cls.getClassLoader().loadClass(FADER);
        thread = (KahluaThread) unsafe.allocateInstance(KahluaThread.class);
        GameWindow.activatedJoyPad = (JoypadManager.Joypad) unsafe.allocateInstance(JoypadManager.Joypad.class);
        safeHouse = (SafeHouse) unsafe.allocateInstance(SafeHouse.class);
        IsoPlayer somePlayer = (IsoPlayer) unsafe.allocateInstance(IsoPlayer.class);
        texture = (Texture) unsafe.allocateInstance(Texture.class);
        for (String line : Files.readAllLines(Path.of(a[0]), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] w = line.split(" ");
            log("> " + line);
            switch (w[0]) {
                case "reset" -> reset();
                case "flag" -> flag.put(w[1], Boolean.parseBoolean(w[2]));
                case "client" -> GameClient.client = Boolean.parseBoolean(w[1]);
                case "connected" -> GameClient.instance.connected = Boolean.parseBoolean(w[1]);
                case "id" -> { updatesToId = Integer.parseInt(w[1]); newId = Integer.parseInt(w[2]); }
                case "server" -> GameServer.server = Boolean.parseBoolean(w[1]);
                case "tutorial" -> Core.tutorial = Boolean.parseBoolean(w[1]);
                case "debug" -> Core.debug = Boolean.parseBoolean(w[1]);
                case "saveName" -> Core.gameSaveWorld(w.length > 1 ? w[1] : "");
                case "gameMode" -> mode = zombie.core.GameMode.get(zombie.scripting.objects.ResourceLocation.of(w[1]));
                case "world" -> world = w[1];
                case "serverDisconnected" -> GameWindow.serverDisconnected = Boolean.parseBoolean(w[1]);
                case "useUiFbo" -> useUiFbo = Boolean.parseBoolean(w[1]);
                case "mapver" -> Files.write(dir.resolve("save").resolve("map_ver.bin"), new byte[0]);
                case "fail" -> fail = w[1];
                case "ui" -> uiKeys = List.of(w[1].split(","));
                case "options" -> options = Integer.parseInt(w[1]);
                case "asleep" -> asleep = Integer.parseInt(w[1]);
                case "player" -> player = somePlayer;
                case "clock" -> clock += Long.parseLong(w[1]);
                case "set" -> {
                    Field x = f(cls, w[1]);
                    if (x.getType() == boolean.class) set(w[1], Boolean.parseBoolean(w[2]));
                    else if (x.getType() == int.class) set(w[1], Integer.parseInt(w[2]));
                    else if (x.getType() == float.class) set(w[1], Float.parseFloat(w[2]));
                    else set(w[1], w[2]);
                }
                case "kickReason" -> GameWindow.kickReason = w[1];
                case "convertingVersion" -> zombie.iso.WorldConverter.convertingVersion = Integer.parseInt(w[1]);
                case "multiplier" -> multiplier = Float.parseFloat(w[1]);
                case "timeDelta" -> timeDelta = Float.parseFloat(w[1]);
                case "rand" -> { for (String n : w[1].split(",")) rand.add(Integer.parseInt(n)); }
                case "render" -> state.render();
                case "savedWorldVersion" -> savedWorldVersion = Integer.parseInt(w[1]);
                case "fbo" -> { } // 42.23: PerformanceSettings.fboRenderChunk is gone (always on)
                case "stall" -> stall = Integer.parseInt(w[1]);
                case "run" -> {
                    ((Thread) get("loader")).run();
                    Path mode = dir.resolve("mode");
                    log("mode dir " + Files.isDirectory(mode));
                    Files.deleteIfExists(mode);
                }
                case "enter" -> state.enter();
                case "update" -> log("action " + state.update());
                case "exit" -> state.exit();
                case "sendDone" -> cls.getMethod("SendDone").invoke(null);
                case "done" -> cls.getMethod("Done").invoke(null);
                case "redirect" -> log("redirect " + state.redirectState().getClass().getName());
                default -> throw new AssertionError(line);
            }
            fields();
        }
        stdout.print(out);
        stdout.flush();
        System.exit(0);
    }
}
