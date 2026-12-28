import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.TypeKind;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.NewObjectInstruction;
import java.lang.classfile.instruction.StackInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import zombie.characters.IsoGameCharacter;
import zombie.characters.IsoPlayer;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.raknet.UdpConnection;
import zombie.core.textures.Texture;
import zombie.core.textures.TextureDraw;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;

/** Oracle probe (tools/oracle.sh ingame): the ORIGINAL zombie.gameStates.IngameState over tests/ingame_cases.txt. The
 * class and ScreenFader run from their own bytecode, loaded once more in a child class loader with every call out of them
 * redirected here (java.lang.classfile): a void call is logged as `Class.method` (without `zombie.`; a one-argument one
 * as `name(value)`, `_` for an object), a boolean read answers the script's flag of that name, a static write is logged
 * as `name=value`, a constructor logs `new Class` and allocates without running it. The rest is listed below. Prints
 * every outgoing call, and after each command the state's fields. */
public class IngameProbe {
    static final String STATE = "zombie.gameStates.IngameState";
    static final String FADER = "zombie.ui.ScreenFader";
    static final StringBuilder out = new StringBuilder();
    static sun.misc.Unsafe unsafe;
    static Class<?> cls;
    static Object state;

    // what the stand-ins answer
    static final Map<String, Boolean> flags = new LinkedHashMap<>();
    static String fail = "";
    static final Map<String, Integer> ints = new HashMap<>();
    static final Map<String, Float> floats = new HashMap<>();
    static final Map<String, String> strings = new HashMap<>();
    static Path dir;
    static final ArrayList<zombie.ui.UIElementInterface> ui = new ArrayList<>();
    static boolean noFrameUi;
    // debug overhead
    static final Map<String, zombie.iso.IsoGridSquare> squares = new HashMap<>();
    static final Map<Object, String> squareData = new java.util.IdentityHashMap<>();
    static final Map<String, zombie.iso.IsoMetaCell> cells = new HashMap<>();
    static zombie.iso.BuildingDef building;
    static String lastCell;
    static long clock, clockStep;
    static int updatesToId, busy, current;
    static final IsoPlayer[] allocated = new IsoPlayer[4];
    static final Map<Integer, IsoChunk> chunks = new HashMap<>();
    static final Map<String, IsoChunk> grid = new HashMap<>();

    // statics read by the class
    public static IsoPlayer[] players = new IsoPlayer[4];
    public static int numPlayers, chunkGridWidth, port = 16261;
    public static String ip = "127.0.0.1";
    public static IsoChunkMap[] chunkMaps = new IsoChunkMap[0];

    static void log(String s) { out.append(s.replace(dir.toString(), "<dir>")).append('\n'); }

    static <T extends Throwable> void sneaky(Throwable t) throws T { throw (T) t; }

    public static void call(String member) {
        log(member);
        if (member.equals("network.GameClient.update") && --updatesToId <= 0 && players[current] != null) {
            players[current].onlineId = 7;
        }
        int eq = member.indexOf('=');
        if (eq > 0 && member.indexOf('(') < 0) {
            String name = member.substring(0, eq), value = member.substring(eq + 1);
            if (value.equals("true") || value.equals("false")) flags.put(name, value.equals("true"));
            ints.computeIfPresent(name, (k, v) -> Integer.parseInt(value));
            strings.computeIfPresent(name, (k, v) -> value);
        }
        if (fail.equals(member)) {
            // `catch (IOException)` needs one
            IngameProbe.<RuntimeException>sneaky(member.equals("ZomboidFileSystem.init")
                ? new java.io.IOException(member) : new RuntimeException(member));
        }
    }
    public static void call(boolean v, String name) { call(name + "(" + v + ")"); }
    public static void call(int v, String name) { call(name + "(" + v + ")"); }
    public static void call(float v, String name) { call(name + "(" + v + ")"); }
    public static void call(double v, String name) { call(name + "(" + v + ")"); }
    public static void call(long v, String name) { call(name + "(" + v + ")"); }
    public static void call(String v, String name) { call(name + "(" + v + ")"); }
    public static void call(Object v, String name) { call(name + "(" + (v instanceof String s ? s : "_") + ")"); }
    public static void set(boolean v, String name) { call(name + "=" + v); }
    public static void set(int v, String name) {
        if (name.equals("characters.IsoPlayer.numPlayers")) numPlayers = v;
        call(name + "=" + v);
    }
    public static void flagOption(Object path, boolean v) { call(path + "=" + v); }
    public static void set(float v, String name) { call(name + "=" + v); }
    public static void set(double v, String name) { call(name + "=" + v); }
    public static void set(long v, String name) { call(name + "=" + v); }
    public static void set(Object v, String name) { call(name + "=" + (v == null ? "null" : "_")); }
    public static void set(String v, String name) { call(name + "=" + v); }
    public static boolean flag(String name) {
        if (name.equals("iso.WorldStreamer.isBusy")) return busy-- > 0;
        return flags.getOrDefault(name, false);
    }
    public static boolean flag(Object path) { return flag(String.valueOf(path)); }
    public static int intOf(String name) { return ints.getOrDefault(name, 0); }
    public static float floatOf(String name) { return floats.getOrDefault(name, 0.0F); }
    public static String stringOf(String name) { return strings.getOrDefault(name, ""); }
    public static Object make(String name) throws Exception {
        if (!name.equals("core.profiling.PerformanceProfileProbe")) call("new " + name);
        return unsafe.allocateInstance(Class.forName("zombie." + name));
    }

    // players
    static int index(Object p) {
        for (int i = 0; i < 4; i++) if (p != null && players[i] == p) return i;
        return -1;
    }
    public static IsoPlayer player() { return players[current]; }
    public static zombie.inventory.ItemContainer inventory(IsoPlayer p) { return null; }
    public static void setPlayer(IsoPlayer p) {
        int i = index(p);
        if (i < 0) { call("characters.IsoPlayer.setInstance(_)"); return; }
        current = i;
        log("setInstance " + i);
    }
    public static boolean camera(IsoGameCharacter c) { log("camera " + index(c)); return true; }
    public static void startFrame(Core c, int n, boolean clear) { log("StartFrame " + n + " " + clear); }
    public static boolean startFrameUi(Core c) { log("StartFrameUI"); return !noFrameUi; }
    public static void dirty(IsoGameCharacter p, boolean v) { call("players[" + index(p) + "].dirtyRecalcGridStack=" + v); }
    public static void dirtyTime(IsoGameCharacter p, float v) { call("players[" + index(p) + "].dirtyRecalcGridStackTime=" + v); }
    // update
    public static void event(String name) { call("Lua.LuaEventManager.triggerEvent(" + name + ")"); }
    public static void event(String name, Object a) { call("Lua.LuaEventManager.triggerEvent(" + name + ", " + a + ")"); }
    public static void event(String name, Object a, Object b) {
        call("Lua.LuaEventManager.triggerEvent(" + name + ", " + a + ", " + b + ")");
    }
    public static void luaCall(String f, Object a) { call("Lua.LuaManager.call(" + f + ")"); }
    public static zombie.ui.SpeedControls speedControls() throws Exception {
        return flag("ui.UIManager.getSpeedControls")
            ? (zombie.ui.SpeedControls) unsafe.allocateInstance(zombie.ui.SpeedControls.class) : null;
    }
    public static Double fadeAlpha() { return (double) floatOf("ui.UIManager.getFadeAlpha"); }
    public static IsoGameCharacter cameraCharacter() { return players[0]; }
    public static boolean ignore(IsoChunkMap map) {
        for (int i = 0; i < chunkMaps.length; i++) if (chunkMaps[i] == map) return flag("iso.IsoChunkMap.ignore[" + i + "]");
        throw new AssertionError("unknown chunk map");
    }
    public static ArrayList<Object> serverPlayers() {
        ArrayList<Object> list = new ArrayList<>();
        if (!flag("network.GameServer.Players.isEmpty")) list.add(this_);
        return list;
    }
    static final Object this_ = new Object();
    public static zombie.audio.ObjectAmbientEmitters emitters() throws Exception {
        return (zombie.audio.ObjectAmbientEmitters) unsafe.allocateInstance(zombie.audio.ObjectAmbientEmitters.class);
    }
    public static java.util.concurrent.ForkJoinPool pool() { return null; }
    public static java.util.concurrent.CompletableFuture<Void> runAsync(Runnable r, java.util.concurrent.Executor e) {
        call("core.PZForkJoinPool.runAsync(ObjectAmbientEmitters.update)");
        return java.util.concurrent.CompletableFuture.completedFuture(null);
    }
    public static zombie.core.profiling.AbstractPerformanceProfileProbe profile(zombie.core.profiling.PerformanceProfileProbe p) {
        return null;
    }
    public static zombie.GameProfiler.ProfileArea profile(zombie.GameProfiler p, String name) { return null; }
    public static void println(java.io.PrintStream s, String line) { call("System.err.println(" + line + ")"); }
    public static Thread gameThread() { return flag("GameWindow.isGameThread") ? Thread.currentThread() : null; }
    public static String getIP(UdpConnection c) { return stringOf("core.raknet.UdpConnection.getIP"); }
    public static void createForMP(String ip, int port, String user) {
        call("savefile.SavefileThumbnail.createForMP(" + ip + ", " + port + ", " + user + ")");
    }
    public static Object checkInstance(String name) throws Exception {
        call(name + ".checkInstance");
        return unsafe.allocateInstance(Class.forName("zombie." + name));
    }
    // render
    public static ArrayList<zombie.ui.UIElementInterface> getUI() { return ui; }
    public static zombie.ui.ActionProgressBar progressBar(int n) throws Exception {
        return flag("ui.UIManager.getProgressBar(" + n + ")")
            ? (zombie.ui.ActionProgressBar) unsafe.allocateInstance(zombie.ui.ActionProgressBar.class) : null;
    }
    public static Boolean visible(zombie.ui.ActionProgressBar b) { return flag("ui.ActionProgressBar.isVisible"); }
    public static Boolean visible(zombie.ui.FPSGraph g) { return flag("ui.FPSGraph.isVisible"); }
    public static float fadeAlpha(double n) { return floatOf("ui.UIManager.getFadeAlpha(" + (int) n + ")"); }
    public static boolean keyPressed(int k) { return flag("input.GameKeyboard.isKeyPressed(" + k + ")"); }
    public static boolean keyDown(int k) { return flag("input.GameKeyboard.isKeyDown(" + k + ")"); }
    public static boolean keyPressed(Object k) { return flag("input.GameKeyboard.isKeyPressed(" + k + ")"); }
    public static boolean keyDown(Object k) { return flag("input.GameKeyboard.isKeyDown(" + k + ")"); }
    public static boolean asleep(IsoPlayer p) { return flag("players[" + index(p) + "].isAsleep"); }
    public static boolean dead(IsoPlayer p) { return flag("players[" + index(p) + "].isDead"); }
    public static zombie.core.skinnedmodel.advancedanimation.AdvancedAnimator animator(IsoPlayer p) { return null; }
    // debug overhead
    public static zombie.iso.IsoGridSquare gridSquare(zombie.iso.IsoCell c, int x, int y, int z) {
        return squares.get(x + " " + y + " " + z);
    }
    static String[] data(Object square) { return squareData.get(square).split(" "); }
    public static zombie.core.properties.PropertyContainer properties(zombie.iso.IsoGridSquare s) throws Exception {
        var c = (zombie.core.properties.PropertyContainer) unsafe.allocateInstance(zombie.core.properties.PropertyContainer.class);
        squareData.put(c, squareData.get(s));
        return c;
    }
    static boolean has(Object square, zombie.iso.SpriteDetails.IsoFlagType flag) {
        return java.util.Arrays.asList(data(square)[0].split(",")).contains(flag.toString());
    }
    public static boolean has(zombie.core.properties.PropertyContainer c, zombie.iso.SpriteDetails.IsoFlagType f) { return has((Object) c, f); }
    public static boolean has(zombie.iso.IsoGridSquare s, zombie.iso.SpriteDetails.IsoFlagType f) { return has((Object) s, f); }
    public static boolean has(zombie.iso.IsoGridSquare s, int type) { return (Long.parseLong(data(s)[1]) & 1L << type) != 0; }
    public static boolean has(zombie.iso.IsoGridSquare s, zombie.iso.SpriteDetails.IsoObjectType t) { return has(s, t.index()); }
    public static zombie.iso.areas.IsoBuilding building(zombie.iso.IsoGridSquare s) throws Exception {
        return Boolean.parseBoolean(data(s)[2])
            ? (zombie.iso.areas.IsoBuilding) unsafe.allocateInstance(zombie.iso.areas.IsoBuilding.class) : null;
    }
    public static zombie.iso.BuildingDef buildingDef(zombie.iso.areas.IsoBuilding b) { return building; }
    public static boolean streamed(zombie.iso.BuildingDef d) { return flag("iso.BuildingDef.isFullyStreamedIn"); }
    public static IsoChunkMap chunkMap(zombie.iso.IsoCell c, int i) { return chunkMaps[i]; }
    public static boolean hasCell(zombie.iso.IsoMetaGrid g, int x, int y) { return flag("iso.IsoMetaGrid.hasCell(" + x + ", " + y + ")"); }
    public static zombie.iso.IsoMetaCell cell(zombie.iso.IsoMetaGrid g, int x, int y) { return cells.get(x + " " + y); }
    public static void render(SpriteRenderer s, Texture t, float x, float y, float w, float h, float r, float g, float b,
            float a, java.util.function.Consumer<TextureDraw> m) {
        call("render " + t + " " + x + " " + y + " " + w + " " + h + " " + r + " " + g + " " + b + " " + a);
    }
    public static void renderline(SpriteRenderer s, Texture t, int x1, int y1, int x2, int y2, float r, float g, float b, float a) {
        call("renderline " + t + " " + x1 + " " + y1 + " " + x2 + " " + y2 + " " + r + " " + g + " " + b + " " + a);
    }
    public static void drawString(zombie.ui.TextManager t, double x, double y, String s, double r, double g, double b, double a) {
        call("DrawString " + x + " " + y + " " + s + " " + r + " " + g + " " + b + " " + a);
    }
    static void set(Class<?> c, Object o, String name, Object v) throws Exception {
        Field x = c.getDeclaredField(name);
        unsafe.putObject(o, unsafe.objectFieldOffset(x), v);
    }
    static void setInt(Class<?> c, Object o, String name, int v) throws Exception {
        unsafe.putInt(o, unsafe.objectFieldOffset(c.getDeclaredField(name)), v);
    }
    // enter and exit
    public static UdpConnection connection() throws Exception {
        return flag("network.GameClient.connection") ? (UdpConnection) unsafe.allocateInstance(UdpConnection.class) : null;
    }
    public static void richPresence(String status, String connect) { log("richPresence [" + status + "] [" + connect + "]"); }
    public static zombie.ui.FPSGraph fpsGraph() throws Exception {
        return flag("ui.FPSGraph.instance") ? (zombie.ui.FPSGraph) unsafe.allocateInstance(zombie.ui.FPSGraph.class) : null;
    }
    public static IsoChunk getChunk(IsoChunkMap map, int x, int y) {
        for (int i = 0; i < chunkMaps.length; i++) if (chunkMaps[i] == map) return grid.get(i + " " + x + " " + y);
        throw new AssertionError("unknown chunk map");
    }
    static int chunkId(IsoChunk c) { return chunks.entrySet().stream().filter(e -> e.getValue() == c).findFirst().get().getKey(); }
    public static void removeFromWorld(IsoChunk c) { call("iso.IsoChunk.removeFromWorld " + chunkId(c)); }
    public static void doReuseGridsquares(IsoChunk c) { call("iso.IsoChunk.doReuseGridsquares " + chunkId(c)); }
    public static java.util.HashSet<String> nullTextures() {
        call("core.textures.Texture.nullTextures.clear");
        return new java.util.HashSet<>();
    }
    public static int fmodUpdate() { call("fmod.javafmod.FMOD_System_Update"); return 0; }
    public static void logException(Throwable e) { log("exception " + (e instanceof java.io.IOException && !fail.equals(e.getMessage()) ? "io" : e.getMessage())); }
    public static long now() { return clock; }
    public static void sleep(long ms) { log("sleep " + ms); clock += Math.max(ms, clockStep); }
    public static int screenWidth(Core c) { return 1280; }
    public static int screenHeight(Core c) { return 720; }
    public static void renderi(SpriteRenderer s, Texture t, int x, int y, int w, int h, float r, float g, float b, float a,
            java.util.function.Consumer<TextureDraw> m) {
        log("renderi " + (t == null ? "null" : "tex") + " " + x + " " + y + " " + w + " " + h + " " + r + " " + g + " " + b + " " + a);
    }

    static final Map<String, String> REDIRECT = new HashMap<>();
    static {
        String[] pairs = {
            "characters/IsoPlayer.getInstance", "player", "characters/IsoPlayer.getInventory", "inventory",
            "characters/IsoPlayer.setInstance", "setPlayer", "iso/IsoCamera.setCameraCharacter", "camera",
            "core/Core.StartFrame", "startFrame", "core/Core.StartFrameUI", "startFrameUi",
            "core/znet/SteamFriends.UpdateRichPresenceConnectionInfo", "richPresence",
            "iso/IsoChunkMap.getChunk", "getChunk", "iso/IsoChunk.removeFromWorld", "removeFromWorld",
            "iso/IsoChunk.doReuseGridsquares", "doReuseGridsquares", "core/logger/ExceptionLogger.logException", "logException",
            "core/Core.getScreenWidth", "screenWidth", "core/Core.getScreenHeight", "screenHeight",
            "core/SpriteRenderer.renderi", "renderi", "Lua/LuaEventManager.triggerEvent", "event",
            "Lua/LuaManager.call", "luaCall", "ui/UIManager.getSpeedControls", "speedControls",
            "ui/UIManager.getFadeAlpha", "fadeAlpha", "iso/IsoCamera.getCameraCharacter", "cameraCharacter",
            "audio/ObjectAmbientEmitters.getInstance", "emitters", "core/PZForkJoinPool.commonPool", "pool",
            "core/profiling/PerformanceProfileProbe.profile", "profile", "GameProfiler.profile", "profile",
            "core/raknet/UdpConnection.getIP", "getIP", "savefile/SavefileThumbnail.createForMP", "createForMP",
            "ui/UIManager.getUI", "getUI", "ui/UIManager.getProgressBar", "progressBar",
            "ui/ActionProgressBar.isVisible", "visible", "ui/FPSGraph.isVisible", "visible",
            "input/GameKeyboard.isKeyPressed", "keyPressed", "input/GameKeyboard.isKeyDown", "keyDown",
            "characters/IsoPlayer.isAsleep", "asleep", "characters/IsoPlayer.isDead", "dead",
            "characters/IsoPlayer.getAdvancedAnimator", "animator", "iso/IsoCell.getGridSquare", "gridSquare",
            "iso/IsoGridSquare.getProperties", "properties", "core/properties/PropertyContainer.has", "has",
            "iso/IsoGridSquare.has", "has", "iso/IsoGridSquare.getBuilding", "building",
            "iso/areas/IsoBuilding.getDef", "buildingDef", "iso/BuildingDef.isFullyStreamedIn", "streamed",
            "iso/IsoCell.getChunkMap", "chunkMap", "iso/IsoMetaGrid.hasCell", "hasCell", "iso/IsoMetaGrid.getCell", "cell",
            "core/SpriteRenderer.render", "render", "core/SpriteRenderer.renderline", "renderline",
            "ui/TextManager.DrawString", "drawString"};
        for (int i = 0; i < pairs.length; i += 2) REDIRECT.put("zombie/" + pairs[i], pairs[i + 1]);
        REDIRECT.put("fmod/javafmod.FMOD_System_Update", "fmodUpdate");
        REDIRECT.put("java/lang/System.currentTimeMillis", "now");
        REDIRECT.put("java/lang/Thread.sleep", "sleep");
        REDIRECT.put("java/util/concurrent/CompletableFuture.runAsync", "runAsync");
        REDIRECT.put("java/io/PrintStream.println", "println");
    }
    /** static reads answered by this class's fields */
    static final Map<String, String> STATIC_FIELDS = Map.of("zombie/characters/IsoPlayer.players", "players",
        "zombie/characters/IsoPlayer.numPlayers", "numPlayers", "zombie/iso/IsoChunkMap.chunkGridWidth", "chunkGridWidth",
        "zombie/network/GameClient.ip", "ip", "zombie/network/GameClient.port", "port");
    /** static reads answered by a method */
    static final Map<String, String> STATIC_METHODS = Map.of("zombie/network/GameClient.connection", "connection",
        "zombie/ui/FPSGraph.instance", "fpsGraph", "zombie/core/textures/Texture.nullTextures", "nullTextures",
        "zombie/GameWindow.gameThread", "gameThread", "zombie/network/GameServer.Players", "serverPlayers");
    /** static objects the class only calls through: read as null */
    static final Set<String> NULL_STATICS = Set.of("zombie/iso/IsoCamera.frameState");
    /** fields read through those nulls: the null stays */
    static final Set<String> SKIPPED_FIELDS = Set.of("zombie/iso/IsoWorld.currentCell",
        "zombie/iso/IsoWorld.metaGrid", "zombie/core/Core.offscreenBuffer");

    static final ClassDesc PROBE = ClassDesc.of("IngameProbe");

    /** objects whose booleans are named by the path of fields that reached them */
    static boolean options(String owner) {
        return owner.startsWith("zombie/debug/DebugOptions") || owner.startsWith("zombie/debug/options/")
            || owner.equals("zombie/network/ServerOptions") || owner.equals("zombie/debug/BooleanDebugOption")
            || owner.startsWith("zombie/network/ServerOptions$");
    }
    static boolean own(String owner) {
        return owner.startsWith("zombie/gameStates/IngameState") || owner.startsWith("zombie/gameStates/GameState")
            || owner.startsWith("zombie/ui/ScreenFader");
    }
    static boolean game(String owner) {
        return owner.startsWith("zombie/") && !own(owner) && !owner.startsWith("zombie/util/")
            && !owner.equals("zombie/ui/UIElementInterface") && !owner.startsWith("zombie/iso/SpriteDetails/")
            && !owner.startsWith("zombie/iso/BuildingDef") && !owner.startsWith("zombie/iso/RoomDef")
            && !owner.equals("zombie/iso/IsoMetaCell")
            && !owner.equals("zombie/core/BoxedStaticValues") || owner.startsWith("fmod/") || owner.startsWith("org/lwjglx/");
    }
    static String label(String owner, String member) {
        return (owner.startsWith("zombie/") ? owner.substring(7) : owner).replace('/', '.') + "." + member;
    }
    /** what the verifier calls the type of a primitive or reference argument */
    static ClassDesc passed(ClassDesc d) {
        if (d.isPrimitive()) {
            String s = d.descriptorString();
            return s.equals("B") || s.equals("S") || s.equals("C") ? ConstantDescs.CD_int : d;
        }
        return d.descriptorString().equals("Ljava/lang/String;") ? ConstantDescs.CD_String : ConstantDescs.CD_Object;
    }
    static void pop(CodeBuilder cb, ClassDesc d) {
        if (TypeKind.from(d).slotSize() == 2) cb.pop2(); else cb.pop();
    }

    static boolean invoke(CodeBuilder cb, InvokeInstruction ii) {
        String owner = ii.owner().asInternalName(), name = ii.name().stringValue(), key = owner + "." + name;
        MethodTypeDesc t = ii.typeSymbol();
        boolean receiver = ii.opcode() != Opcode.INVOKESTATIC;
        String to = REDIRECT.get(key);
        if (to != null) {
            if (receiver) t = t.insertParameterTypes(0, ii.owner().asSymbol());
            // a KeybindId is its field's name here (the class's registry stays unloaded)
            if (t.parameterCount() == 1 && t.parameterType(0).descriptorString().equals("Lzombie/input/KeybindId;")) {
                t = t.changeParameterType(0, ConstantDescs.CD_Object);
            }
            cb.invokestatic(PROBE, to, t);
            return true;
        }
        if (!game(owner)) return false;
        // `option.getValue()` / `setValue(v)`: the option on the stack is its path
        if (options(owner) && receiver && name.equals("getValue")) {
            cb.invokestatic(PROBE, "flag", MethodTypeDesc.of(ConstantDescs.CD_boolean, ConstantDescs.CD_Object));
            return true;
        }
        if (options(owner) && receiver && name.equals("setValue")) {
            cb.invokestatic(PROBE, "flagOption",
                MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_Object, ConstantDescs.CD_boolean));
            return true;
        }
        String ret = t.returnType().descriptorString();
        List<ClassDesc> args = t.parameterList();
        if (ret.equals("V") && args.size() <= 1) {
            if (args.isEmpty()) {
                if (receiver) cb.pop();
                cb.ldc(label(owner, name));
                cb.invokestatic(PROBE, "call", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_String));
                return true;
            }
            ClassDesc a = passed(args.get(0));
            if (receiver) {
                if (TypeKind.from(a).slotSize() == 2) { cb.dup2_x1(); cb.pop2(); cb.pop(); }
                else { cb.swap(); cb.pop(); }
            }
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "call", MethodTypeDesc.of(ConstantDescs.CD_void, a, ConstantDescs.CD_String));
            return true;
        }
        if (ret.equals("Z") && args.size() <= 1) {
            for (ClassDesc a : args) pop(cb, a);
            if (receiver) cb.pop();
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "flag", MethodTypeDesc.of(ConstantDescs.CD_boolean, ConstantDescs.CD_String));
            return true;
        }
        String getter = ret.equals("I") ? "intOf" : ret.equals("F") ? "floatOf"
            : ret.equals("Ljava/lang/String;") ? "stringOf" : null;
        if (getter != null && args.isEmpty()) {
            if (receiver) cb.pop();
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, getter, MethodTypeDesc.of(t.returnType(), ConstantDescs.CD_String));
            return true;
        }
        if (!receiver && args.isEmpty() && name.equals("checkInstance")) {
            cb.ldc(label(owner, "").replaceAll("\\.$", ""));
            cb.invokestatic(PROBE, "checkInstance", MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_String));
            cb.checkcast(t.returnType());
            return true;
        }
        if (!receiver && args.isEmpty() && name.equals("getInstance")) {
            cb.aconst_null();
            return true;
        }
        return false;
    }

    static boolean field(CodeBuilder cb, FieldInstruction fi) {
        String owner = fi.owner().asInternalName(), name = fi.name().stringValue(), key = owner + "." + name;
        ClassDesc type = fi.typeSymbol();
        if (key.equals("zombie/characters/IsoPlayer.dirtyRecalcGridStack")) {
            cb.invokestatic(PROBE, "dirty", MethodTypeDesc.of(ConstantDescs.CD_void,
                ClassDesc.of("zombie.characters.IsoGameCharacter"), type));
            return true;
        }
        if (key.equals("zombie/characters/IsoPlayer.dirtyRecalcGridStackTime")) {
            cb.invokestatic(PROBE, "dirtyTime", MethodTypeDesc.of(ConstantDescs.CD_void,
                ClassDesc.of("zombie.characters.IsoGameCharacter"), type));
            return true;
        }
        if (owner.equals("zombie/input/KeybindId")) {
            cb.ldc(name);
            return true;
        }
        if (!game(owner)) return false;
        if (key.equals("zombie/iso/IsoChunkMap.ignore")) {
            cb.invokestatic(PROBE, "ignore", MethodTypeDesc.of(ConstantDescs.CD_boolean, fi.owner().asSymbol()));
            return true;
        }
        // DebugOptions.instance and ServerOptions.instance: a path of field names stands for the object
        if (options(owner) && fi.opcode() == Opcode.GETSTATIC && name.equals("instance")) {
            cb.ldc(owner.endsWith("DebugOptions") ? "DebugOptions" : "ServerOptions");
            return true;
        }
        if (options(owner) && fi.opcode() == Opcode.GETFIELD) {
            cb.checkcast(ConstantDescs.CD_String);
            cb.ldc("." + name);
            cb.invokevirtual(ConstantDescs.CD_String, "concat",
                MethodTypeDesc.of(ConstantDescs.CD_String, ConstantDescs.CD_String));
            return true;
        }
        if (fi.opcode() == Opcode.GETFIELD && type.descriptorString().equals("Z")) {
            cb.pop();
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "flag", MethodTypeDesc.of(ConstantDescs.CD_boolean, ConstantDescs.CD_String));
            return true;
        }
        if (fi.opcode() == Opcode.GETFIELD && owner.equals("zombie/iso/IsoMetaGrid") && type.descriptorString().equals("I")) {
            cb.pop();
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "intOf", MethodTypeDesc.of(ConstantDescs.CD_int, ConstantDescs.CD_String));
            return true;
        }
        if (fi.opcode() == Opcode.GETFIELD && type.descriptorString().equals("F")) {
            cb.pop();
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "floatOf", MethodTypeDesc.of(ConstantDescs.CD_float, ConstantDescs.CD_String));
            return true;
        }
        if (fi.opcode() == Opcode.GETFIELD) {
            if (key.equals("zombie/iso/IsoCell.chunkMap")) {
                cb.pop();
                cb.getstatic(PROBE, "chunkMaps", type);
                return true;
            }
            return SKIPPED_FIELDS.contains(key);
        }
        if (fi.opcode() == Opcode.PUTFIELD) {
            // a write through a null singleton
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "set", MethodTypeDesc.of(ConstantDescs.CD_void, passed(type), ConstantDescs.CD_String));
            cb.pop();
            return true;
        }
        boolean instance = name.equals("instance") || name.equals("INSTANCE") || name.equals("Instance");
        if (fi.opcode() == Opcode.PUTSTATIC && key.equals("zombie/ui/FPSGraph.instance")) {
            cb.pop();
            cb.ldc("ui.FPSGraph.instance=true");
            cb.invokestatic(PROBE, "call", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_String));
            return true;
        }
        if (fi.opcode() == Opcode.PUTSTATIC) {
            if (instance) cb.pop();
            else {
                cb.ldc(label(owner, name));
                cb.invokestatic(PROBE, "set", MethodTypeDesc.of(ConstantDescs.CD_void, passed(type), ConstantDescs.CD_String));
            }
            return true;
        }
        if (STATIC_FIELDS.containsKey(key)) cb.getstatic(PROBE, STATIC_FIELDS.get(key), type);
        else if (STATIC_METHODS.containsKey(key)) cb.invokestatic(PROBE, STATIC_METHODS.get(key), MethodTypeDesc.of(type));
        else if (type.descriptorString().equals("Z")) {
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, "flag", MethodTypeDesc.of(ConstantDescs.CD_boolean, ConstantDescs.CD_String));
        } else if (type.descriptorString().equals("I") || type.descriptorString().equals("Ljava/lang/String;")) {
            cb.ldc(label(owner, name));
            cb.invokestatic(PROBE, type.descriptorString().equals("I") ? "intOf" : "stringOf",
                MethodTypeDesc.of(type, ConstantDescs.CD_String));
        } else if (instance || NULL_STATICS.contains(key)) cb.aconst_null();
        else return false;
        return true;
    }

    static byte[] redirected(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        boolean[] dropDup = {false};
        return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            MethodTransform.transformingCode((cb, ce) -> {
                // `new X; dup; invokespecial <init>()` of a game class becomes one call to `make`
                if (ce instanceof NewObjectInstruction n && game(n.className().asInternalName())) {
                    dropDup[0] = true;
                    return;
                }
                if (dropDup[0] && ce instanceof StackInstruction s && s.opcode() == Opcode.DUP) {
                    dropDup[0] = false;
                    return;
                }
                if (ce instanceof InvokeInstruction ii && ii.name().stringValue().equals("<init>")) {
                    String owner = ii.owner().asInternalName();
                    if (game(owner)) {
                        for (int i = ii.typeSymbol().parameterCount() - 1; i >= 0; i--) pop(cb, ii.typeSymbol().parameterType(i));
                        cb.ldc(label(owner, "").replaceAll("\\.$", ""));
                        cb.invokestatic(PROBE, "make", MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_String));
                        cb.checkcast(ii.owner().asSymbol());
                        return;
                    }
                } else if (ce instanceof InvokeInstruction ii && invoke(cb, ii)) return;
                if (ce instanceof FieldInstruction fi && field(cb, fi)) return;
                // whatever is left of the game would run for real: say so
                if (ce instanceof InvokeInstruction ii && game(ii.owner().asInternalName())) {
                    System.err.println("UNHANDLED " + ii.owner().asInternalName() + "." + ii.name().stringValue()
                        + ii.type().stringValue());
                }
                if (ce instanceof FieldInstruction fi && game(fi.owner().asInternalName())) {
                    System.err.println("UNHANDLED " + fi.owner().asInternalName() + "." + fi.name().stringValue());
                }
                cb.with(ce);
            })));
    }

    static Class<?> load() throws Exception {
        ClassLoader loader = new ClassLoader(IngameProbe.class.getClassLoader()) {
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

    static Field f(String name) throws Exception {
        Field x = cls.getDeclaredField(name);
        x.setAccessible(true);
        return x;
    }
    static Object run(String name, Object... args) throws Throwable {
        Method m = args.length == 0 ? cls.getDeclaredMethod(name) : cls.getDeclaredMethod(name, int.class);
        m.setAccessible(true);
        try {
            return m.invoke(state, args);
        } catch (java.lang.reflect.InvocationTargetException e) {
            log("threw " + e.getCause().getMessage());
            if (!fail.equals(e.getCause().getMessage())) throw e.getCause();
            return null;
        }
    }

    static void fields() throws Exception {
        StringBuilder s = new StringBuilder("=");
        for (String n : new String[]{"waitMul", "numberTicks", "paused", "saveDelay", "redirectState",
                "didServerDisconnectState", "fpsKeyDown", "tickCount", "showAnimationViewer", "showAttachmentEditor",
                "showChunkDebugger", "showSpriteModelEditor", "showTileGeometryEditor", "showGlobalObjectDebugger",
                "showVehicleEditor", "showWorldMapEditor", "showSeamEditor", "loading"}) {
            Object v = f(n).get(state);
            s.append(' ').append(n.equals("redirectState") && v != null ? v.getClass().getName() : v);
        }
        log(s.toString());
    }

    static void wipe() throws Exception {
        try (var walk = Files.walk(dir)) {
            for (Path p : walk.sorted(java.util.Comparator.reverseOrder()).toList()) if (!p.equals(dir)) Files.delete(p);
        }
    }

    static void tree() throws Exception {
        try (var walk = Files.walk(dir)) {
            for (String e : walk.filter(p -> !p.equals(dir)).map(p -> {
                String name = dir.relativize(p).toString().replace('\\', '/');
                return Files.isDirectory(p) ? name + "/" : name + " " + p.toFile().length();
            }).sorted().toList()) log(e);
        }
    }

    static void reset() throws Throwable {
        flags.clear();
        fail = "";
        ints.clear();
        floats.clear();
        strings.clear();
        wipe();
        ints.put("iso.IsoChunkMap.chunkGridWidth", 0);
        ints.put("characters.IsoPlayer.numPlayers", 1);
        strings.put("core.Core.getGameMode", "Apocalypse");
        strings.put("core.Core.gameSaveWorld", "save");
        strings.put("network.GameClient.username", "user");
        strings.put("core.raknet.UdpConnection.getIP", "10.0.0.1");
        strings.put("ZomboidFileSystem.getGameModeCacheDir", dir.toString());
        clock = 1000;
        clockStep = 0;
        updatesToId = busy = current = 0;
        chunks.clear();
        grid.clear();
        chunkMaps = new IsoChunkMap[]{(IsoChunkMap) unsafe.allocateInstance(IsoChunkMap.class)};
        chunkGridWidth = 0;
        numPlayers = 1;
        for (int i = 0; i < 4; i++) players[i] = null;
        ui.clear();
        noFrameUi = false;
        squares.clear();
        squareData.clear();
        cells.clear();
        building = null;
        ints.put("core.Core.getScreenWidth", 1280);
        ints.put("core.Core.getScreenHeight", 720);
        // renderDebugOverhead2's statics
        for (String s : new String[]{"draww", "drawh", "xPos", "yPos", "offx", "offy", "zoom"}) f(s).set(null, 0.0F);
        f("waitMul").set(null, 20);
        f("loading").set(null, false);
        state = cls.getConstructor().newInstance();
    }

    public static void main(String[] a) throws Throwable {
        java.io.PrintStream stdout = System.out;
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);
        dir = Files.createTempDirectory("pz-ingame");
        cls = load();
        for (int i = 0; i < 4; i++) {
            allocated[i] = (IsoPlayer) unsafe.allocateInstance(IsoPlayer.class);
        }
        for (String line : Files.readAllLines(Path.of(a[0]), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] w = line.split(" ", 2);
            String arg = w.length > 1 ? w[1] : "";
            String[] n = arg.split(" ");
            log("> " + line);
            switch (w[0]) {
                case "reset" -> reset();
                case "flag" -> flags.put(n[0], Boolean.parseBoolean(n[1]));
                case "fail" -> fail = arg;
                case "int" -> {
                    ints.put(n[0], Integer.parseInt(n[1]));
                    if (n[0].equals("characters.IsoPlayer.numPlayers")) numPlayers = Integer.parseInt(n[1]);
                }
                case "float" -> floats.put(n[0], Float.parseFloat(n[1]));
                case "string" -> strings.put(n[0], n.length > 1 ? n[1] : "");
                case "file" -> {
                    Path file = dir.resolve(n[0]);
                    Files.createDirectories(file.getParent());
                    Files.writeString(file, "x".repeat(Integer.parseInt(n[1])));
                }
                case "tree" -> tree();
                case "set" -> {
                    Field x = f(n[0]);
                    if (x.getType() == boolean.class) x.set(state, Boolean.parseBoolean(n[1]));
                    else if (x.getType() == int.class) x.set(state, Integer.parseInt(n[1]));
                    else if (x.getType() == long.class) x.set(state, Long.parseLong(n[1]));
                    else if (x.getType() == float.class) x.set(state, Float.parseFloat(n[1]));
                    else x.set(state, n[1].equals("null") ? null : n[1].replace('_', ' '));
                }
                // ui <progress bar> <visible> <follows the world> <this player only>
                case "ui" -> {
                    int id = ui.size();
                    if (Boolean.parseBoolean(n[0])) {
                        ui.add((zombie.ui.UIElementInterface) unsafe.allocateInstance(zombie.ui.ActionProgressBar.class));
                    } else {
                        ui.add((zombie.ui.UIElementInterface) java.lang.reflect.Proxy.newProxyInstance(
                            IngameProbe.class.getClassLoader(), new Class<?>[]{zombie.ui.UIElementInterface.class},
                            (p, m, args) -> switch (m.getName()) {
                                case "isVisible" -> Boolean.valueOf(n[1]);
                                case "isFollowGameWorld" -> Boolean.valueOf(n[2]);
                                case "getRenderThisPlayerOnly" -> Integer.valueOf(n[3]);
                                case "render" -> { call("ui.UIElementInterface.render " + id); yield null; }
                                default -> throw new AssertionError(m.getName());
                            }));
                    }
                }
                case "noFrameUi" -> noFrameUi = true;
                // square <x> <y> <z> <flags|-> <type bits> <built>
                case "square" -> {
                    var s = (zombie.iso.IsoGridSquare) unsafe.allocateInstance(zombie.iso.IsoGridSquare.class);
                    squares.put(n[0] + " " + n[1] + " " + n[2], s);
                    squareData.put(s, n[3] + " " + n[4] + " " + (n.length > 5 ? n[5] : "false"));
                }
                case "noCell" -> {
                    flags.put("iso.IsoMetaGrid.hasCell(" + n[0] + ", " + n[1] + ")", true);
                    cells.remove(n[0] + " " + n[1]);
                }
                // building <cell x> <cell y> <alarmed> <x> <y> <x2> <y2>
                case "building" -> {
                    lastCell = n[0] + " " + n[1];
                    flags.put("iso.IsoMetaGrid.hasCell(" + n[0] + ", " + n[1] + ")", true);
                    var c = cells.get(lastCell);
                    if (c == null) {
                        c = (zombie.iso.IsoMetaCell) unsafe.allocateInstance(zombie.iso.IsoMetaCell.class);
                        set(zombie.iso.IsoMetaCell.class, c, "buildings", new ArrayList<>());
                        cells.put(lastCell, c);
                    }
                    var b = (zombie.iso.BuildingDef) unsafe.allocateInstance(zombie.iso.BuildingDef.class);
                    unsafe.putBoolean(b, unsafe.objectFieldOffset(zombie.iso.BuildingDef.class.getDeclaredField("alarmed")),
                        Boolean.parseBoolean(n[2]));
                    String[] bounds = {"x", "y", "x2", "y2"};
                    for (int i = 0; i < 4; i++) setInt(zombie.iso.BuildingDef.class, b, bounds[i], Integer.parseInt(n[3 + i]));
                    set(zombie.iso.BuildingDef.class, b, "rooms", new ArrayList<>());
                    set(zombie.iso.BuildingDef.class, b, "overlappedChunks", new gnu.trove.list.array.TShortArrayList());
                    c.buildings.add(b);
                    building = b;
                }
                // room <level> <x> <y> <w> <h>, in the last building
                case "room" -> {
                    var r = (zombie.iso.RoomDef) unsafe.allocateInstance(zombie.iso.RoomDef.class);
                    setInt(zombie.iso.RoomDef.class, r, "level", Integer.parseInt(n[0]));
                    var rects = new ArrayList<zombie.iso.RoomDef.RoomRect>();
                    rects.add(new zombie.iso.RoomDef.RoomRect(Integer.parseInt(n[1]), Integer.parseInt(n[2]),
                        Integer.parseInt(n[3]), Integer.parseInt(n[4])));
                    set(zombie.iso.RoomDef.class, r, "rects", rects);
                    building.rooms.add(r);
                }
                // overlap <chunk x> <chunk y>, of the last building
                case "overlap" -> {
                    building.overlappedChunks.add(Short.parseShort(n[0]));
                    building.overlappedChunks.add(Short.parseShort(n[1]));
                }
                // overhead <floor> <tile> <off x> <off y>
                case "overhead" -> cls.getMethod("renderDebugOverhead", zombie.iso.IsoCell.class, int.class, int.class,
                    int.class, int.class).invoke(null, null, Integer.parseInt(n[0]), Integer.parseInt(n[1]),
                    Integer.parseInt(n[2]), Integer.parseInt(n[3]));
                // overhead2 <floor> <zoom> <off x> <off y> <x> <y> <width> <height>
                case "overhead2" -> cls.getMethod("renderDebugOverhead2", zombie.iso.IsoCell.class, int.class, float.class,
                    int.class, int.class, float.class, float.class, int.class, int.class).invoke(null, null,
                    Integer.parseInt(n[0]), Float.parseFloat(n[1]), Integer.parseInt(n[2]), Integer.parseInt(n[3]),
                    Float.parseFloat(n[4]), Float.parseFloat(n[5]), Integer.parseInt(n[6]), Integer.parseInt(n[7]));
                case "streamed" -> cls.getMethod("debugFullyStreamedIn", int.class, int.class)
                    .invoke(state, Integer.parseInt(n[0]), Integer.parseInt(n[1]));
                // translate <value> <camera> <zoom> <offset>
                case "translate" -> {
                    StringBuilder s = new StringBuilder();
                    for (String m : new String[]{"translatePointX", "translatePointY", "invTranslatePointX", "invTranslatePointY"}) {
                        if (!s.isEmpty()) s.append(' ');
                        s.append(cls.getMethod(m, float.class, float.class, float.class, float.class).invoke(null,
                            Float.parseFloat(n[0]), Float.parseFloat(n[1]), Float.parseFloat(n[2]), Float.parseFloat(n[3])));
                    }
                    log(s.toString());
                }
                case "render" -> run("render");
                case "renderframe", "renderframetext" -> run(w[0], Integer.parseInt(arg));
                case "renderframeui" -> run("renderframeui");
                case "update" -> {
                    Object action = run("update");
                    if (action != null) log("action " + action);
                }
                case "clockStep" -> clockStep = Long.parseLong(arg);
                case "idAfter" -> updatesToId = Integer.parseInt(arg);
                case "busy" -> busy = Integer.parseInt(arg);
                case "player" -> {
                    int i = Integer.parseInt(arg);
                    allocated[i].onlineId = -1;
                    players[i] = allocated[i];
                }
                case "chunkMaps" -> {
                    chunkMaps = new IsoChunkMap[Integer.parseInt(n[0])];
                    chunkGridWidth = Integer.parseInt(n[1]);
                    ints.put("iso.IsoChunkMap.chunkGridWidth", chunkGridWidth);
                    for (int i = 0; i < chunkMaps.length; i++) {
                        chunkMaps[i] = (IsoChunkMap) unsafe.allocateInstance(IsoChunkMap.class);
                    }
                }
                // chunk <map> <x> <y> <id> <ref maps, comma separated or ->
                case "chunk" -> {
                    IsoChunk c = chunks.get(Integer.parseInt(n[3]));
                    if (c == null) {
                        c = (IsoChunk) unsafe.allocateInstance(IsoChunk.class);
                        ArrayList<IsoChunkMap> refs = new ArrayList<>();
                        if (!n[4].equals("-")) for (String r : n[4].split(",")) refs.add(chunkMaps[Integer.parseInt(r)]);
                        Field x = IsoChunk.class.getDeclaredField("refs");
                        unsafe.putObject(c, unsafe.objectFieldOffset(x), refs);
                        chunks.put(Integer.parseInt(n[3]), c);
                    }
                    grid.put(n[0] + " " + n[1] + " " + n[2], c);
                }
                case "enter", "exit", "yield", "reenter" -> run(w[0]);
                case "focusGained" -> run("onDisplayFocusGained");
                case "focusLost" -> run("onDisplayFocusLost");
                case "redirect" -> log("redirect " + run("redirectState").getClass().getName());
                default -> throw new AssertionError(line);
            }
            fields();
        }
        wipe();
        Files.delete(dir);
        stdout.print(out);
        stdout.flush();
        System.exit(0);
    }
}
