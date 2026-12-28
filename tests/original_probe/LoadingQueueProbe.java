import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.TreeMap;
import java.util.function.Consumer;
import zombie.BaseSoundManager;
import zombie.GameWindow;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.raknet.UdpConnection;
import zombie.core.textures.Texture;
import zombie.core.textures.TextureDraw;
import zombie.debug.DebugType;
import zombie.debug.LogSeverity;
import zombie.gameStates.GameState;
import zombie.gameStates.MainScreenState;
import zombie.input.JoypadManager;
import zombie.network.ConnectionManager;
import zombie.network.GameClient;

/** Oracle probe (tools/oracle.sh loadingqueue): the ORIGINAL zombie.gameStates.LoadingQueueState over
 * tests/loadingqueue_cases.txt. The class runs from its own bytecode, loaded once more in a child class loader with the
 * network, joypad, keyboard, sound, log and GL calls redirected here (java.lang.classfile) and with a stand-in
 * LoadingQueueUI that logs its calls; GameClient's client, connection and connected are the real fields. Prints every
 * outgoing call, and after each command the state's fields and GameClient's. */
public class LoadingQueueProbe {
    static final String CLS = "zombie.gameStates.LoadingQueueState";
    static final String UI = "zombie.ui.LoadingQueueUI";
    static StringBuilder out = new StringBuilder();
    static sun.misc.Unsafe unsafe;
    static Class<?> cls;
    static GameState state;
    static boolean padDown, esc, sendThrows;

    static final Map<String, String> REDIRECT = Map.ofEntries(
        Map.entry("zombie/input/JoypadManager$Joypad.isAPressed", "isAPressed"),
        Map.entry("zombie/BaseSoundManager.setMusicState", "setMusicState"),
        Map.entry("zombie/network/GameClient.sendLoginQueueRequest", "sendLoginQueueRequest"),
        Map.entry("zombie/debug/DebugType.printException", "printException"),
        Map.entry("zombie/debug/DebugType.warn", "warn"),
        Map.entry("zombie/input/GameKeyboard.isKeyDownRaw", "isKeyDownRaw"),
        Map.entry("zombie/core/raknet/UdpConnection.forceDisconnect", "forceDisconnect"),
        Map.entry("zombie/network/ConnectionManager.process", "process"),
        Map.entry("zombie/core/Core.StartFrame", "startFrame"),
        Map.entry("zombie/core/Core.EndFrame", "endFrame"),
        Map.entry("zombie/core/Core.StartFrameUI", "startFrameUi"),
        Map.entry("zombie/core/Core.EndFrameUI", "endFrameUi"),
        Map.entry("zombie/core/Core.getScreenWidth", "screenWidth"),
        Map.entry("zombie/core/Core.getScreenHeight", "screenHeight"),
        Map.entry("zombie/core/SpriteRenderer.renderi", "renderi"),
        Map.entry("zombie/gameStates/MainScreenState.renderBackground", "renderBackground"),
        Map.entry("zombie/ui/UIManager.render", "uiRender"),
        Map.entry("zombie/modding/ActiveMods.renderUI", "activeModsRenderUi"));

    static void log(String s) { out.append(s).append('\n'); }

    public static boolean isAPressed(JoypadManager.Joypad p) { return padDown; }
    public static void setMusicState(BaseSoundManager s, String name) { log("music " + name); }
    public static void sendLoginQueueRequest(GameClient c) {
        log("send");
        if (sendThrows) throw new RuntimeException("no queue");
    }
    public static void printException(DebugType t, Throwable e, String m, LogSeverity s) { log("exception " + e.getMessage()); }
    public static void warn(DebugType t, Object m) { log("warn " + m); }
    public static boolean isKeyDownRaw(int key) { return esc && key == 1; }
    public static void forceDisconnect(UdpConnection c, String reason) { log("disconnect " + reason); }
    public static void process(ConnectionManager c) { log("process"); }
    public static void startFrame(Core c) { log("StartFrame"); }
    public static void endFrame(Core c) { log("EndFrame"); }
    public static boolean startFrameUi(Core c) { log("StartFrameUI"); return true; }
    public static void endFrameUi(Core c) { log("EndFrameUI"); }
    public static int screenWidth(Core c) { return 1280; }
    public static int screenHeight(Core c) { return 720; }
    public static void renderi(SpriteRenderer s, Texture t, int x, int y, int w, int h, float r, float g, float b, float a,
            Consumer<TextureDraw> m) {
        log("renderi " + t + " " + x + " " + y + " " + w + " " + h + " " + r + " " + g + " " + b + " " + a);
    }
    public static void renderBackground(MainScreenState s) { log("renderBackground"); }
    public static void uiRender() { log("UIManager.render"); }
    public static void activeModsRenderUi() { log("ActiveMods.renderUI"); }
    public static void uiPanelRender() { log("ui.render"); }
    public static void uiPlace(int place) { log("ui.setPlaceInQueue " + place); }
    public static void uiInfo(HashMap<String, Object> info) { log("ui.setServerInformation " + new TreeMap<>(info)); }

    /** zombie.ui.LoadingQueueUI's stand-in: its three calls log */
    static byte[] standInUi() {
        ClassDesc probe = ClassDesc.of("LoadingQueueProbe");
        MethodTypeDesc none = MethodTypeDesc.ofDescriptor("()V");
        MethodTypeDesc place = MethodTypeDesc.ofDescriptor("(I)V");
        MethodTypeDesc info = MethodTypeDesc.ofDescriptor("(Ljava/util/HashMap;)V");
        return ClassFile.of().build(ClassDesc.of(UI), cb -> cb.withFlags(ClassFile.ACC_PUBLIC)
            .withMethodBody("<init>", none, ClassFile.ACC_PUBLIC, c -> c.aload(0)
                .invokespecial(ClassDesc.of("java.lang.Object"), "<init>", none).return_())
            .withMethodBody("render", none, ClassFile.ACC_PUBLIC, c -> c.invokestatic(probe, "uiPanelRender", none).return_())
            .withMethodBody("setPlaceInQueue", place, ClassFile.ACC_PUBLIC,
                c -> c.iload(1).invokestatic(probe, "uiPlace", place).return_())
            .withMethodBody("setServerInformation", info, ClassFile.ACC_PUBLIC,
                c -> c.aload(1).invokestatic(probe, "uiInfo", info).return_()));
    }

    static byte[] redirected(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        ClassDesc probe = ClassDesc.of("LoadingQueueProbe");
        return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            MethodTransform.transformingCode((cb, ce) -> {
                if (ce instanceof InvokeInstruction ii) {
                    String to = REDIRECT.get(ii.owner().asInternalName() + "." + ii.name().stringValue());
                    if (to != null) {
                        MethodTypeDesc t = ii.typeSymbol();
                        if (ii.opcode() != Opcode.INVOKESTATIC) t = t.insertParameterTypes(0, ii.owner().asSymbol());
                        cb.invokestatic(probe, to, t);
                        return;
                    }
                }
                cb.with(ce);
            })));
    }

    static Class<?> load() throws Exception {
        ClassLoader loader = new ClassLoader(LoadingQueueProbe.class.getClassLoader()) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                if (!name.equals(CLS) && !name.equals(UI)) return super.loadClass(name, resolve);
                Class<?> done = findLoadedClass(name);
                if (done != null) return done;
                byte[] code;
                if (name.equals(UI)) {
                    code = standInUi();
                } else {
                    try (InputStream in = getParent().getResourceAsStream(name.replace('.', '/') + ".class")) {
                        code = redirected(in.readAllBytes());
                    } catch (java.io.IOException e) {
                        throw new ClassNotFoundException(name, e);
                    }
                }
                return defineClass(name, code, 0, code.length);
            }
        };
        return loader.loadClass(CLS);
    }

    static Object field(String name) throws Exception {
        Field f = cls.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(state);
    }

    static void fields() throws Exception {
        log("= " + field("cancel") + " " + field("done") + " " + field("placeInQueue") + " " + field("aButtonDown") + " "
            + GameClient.client + " " + (GameClient.connection != null) + " " + GameClient.instance.connected);
    }

    public static void main(String[] a) throws Throwable {
        java.io.PrintStream stdout = System.out;
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);
        // 42.23: RandStandard builds its generator in its constructor (no init())
        cls = load();
        UdpConnection connection = (UdpConnection) unsafe.allocateInstance(UdpConnection.class);
        GameWindow.activatedJoyPad = (JoypadManager.Joypad) unsafe.allocateInstance(JoypadManager.Joypad.class);
        for (String line : Files.readAllLines(Path.of(a[0]), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] f = line.split(" ");
            log("> " + line);
            switch (f[0]) {
                case "reset" -> {
                    state = (GameState) cls.getConstructor().newInstance();
                    for (String n : new String[]{"cancel", "done", "placeInQueue"}) {
                        Field x = cls.getDeclaredField(n);
                        x.setAccessible(true);
                        if (n.equals("placeInQueue")) x.setInt(null, -1);
                        else x.setBoolean(null, false);
                    }
                    GameClient.client = false;
                    GameClient.connection = null;
                    GameClient.instance.connected = false;
                    padDown = esc = sendThrows = false;
                }
                case "client" -> GameClient.client = Boolean.parseBoolean(f[1]);
                case "connection" -> GameClient.connection = Boolean.parseBoolean(f[1]) ? connection : null;
                case "connected" -> GameClient.instance.connected = Boolean.parseBoolean(f[1]);
                case "pad" -> padDown = f[1].equals("down");
                case "esc" -> esc = Boolean.parseBoolean(f[1]);
                case "send" -> sendThrows = f[1].equals("throw");
                case "enter" -> state.enter();
                case "update" -> log("action " + state.update());
                case "render" -> state.render();
                case "redirect" -> log("redirect " + state.redirectState().getClass().getName());
                case "immediate" -> cls.getMethod("onConnectionImmediate").invoke(null);
                case "place" -> {
                    HashMap<String, Object> info = new HashMap<>();
                    String[] kv = f[2].split("=");
                    info.put(kv[0], kv[1]);
                    cls.getMethod("onPlaceInQueue", int.class, HashMap.class).invoke(null, Integer.parseInt(f[1]), info);
                }
                default -> throw new AssertionError(line);
            }
            fields();
        }
        stdout.print(out);
        stdout.flush();
        System.exit(0);
    }
}
