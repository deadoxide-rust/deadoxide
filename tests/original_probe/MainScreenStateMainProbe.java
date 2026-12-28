import java.io.File;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.PrintStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.InvocationTargetException;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Map;
import java.util.Properties;
import org.lwjgl.glfw.GLFWImage;
import zombie.core.logger.LimitSizeFileOutputStream;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.core.Core;
import zombie.core.Translator;
import zombie.core.logger.LoggerManager;
import zombie.core.raknet.VoiceManager;
import zombie.debug.DebugLog;
import zombie.debug.DebugType;
import zombie.debug.LogSeverity;

/** Oracle probe (tools/oracle.sh msmain): the ORIGINAL zombie.gameStates.MainScreenState.main over the argument
 * vectors of tests/msmain_cases.txt, then main's console.txt stream (LimitSizeFileOutputStream).
 *
 * main runs from the class's own bytecode, loaded once more in a child class loader with the calls that need a window,
 * natives or that would write outside the scratch folder redirected to this probe (java.lang.classfile; the argument
 * loops, the guard, the property listing loop and every callee not listed in REDIRECT stay the original's, on the real
 * statics). Redirected and dropped: Display.init/setIcon, LocaleManager.initialise, ZipLogs.addZipFile,
 * System.setOut/setErr, RandStandard/RandLua.init, DebugLog.init, LoggerManager.init/getLogsDir, JAssImpImporter.Init,
 * printSpecs, Bullet.init, writeOutCurrentVersion, loadIcons, DebugLog.printLogLevels, StatisticManager.init.
 * Redirected and recorded: ZomboidFileSystem.setCacheDir (the string), getCacheDir (the scratch folder: console.txt goes
 * there), Core.setConsoleDotTxtSizeKB (then the original), System.getProperties (the case's prop line), DebugType
 * println/trace, DebugLog.log, DebugLog.loadDebugConfig, Attribute.init. RenderThread.init, the last call before
 * the window's try block, throws to end main there. Prints a block per case; booleans as Java prints. */
public class MainScreenStateMainProbe {
    static final String[] KEYS = {"args.server.connect", "args.server.password", "zomboid.steam"};

    static Field field(Class<?> c, String n) throws Exception {
        Field f = c.getDeclaredField(n);
        f.setAccessible(true);
        return f;
    }

    /** "\\uXXXX" escapes of the cases file (it is kept ASCII) */
    static String unescape(String s) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '\\' && i + 1 < s.length() && s.charAt(i + 1) == 'u' && hex(s, i + 2)) {
                sb.append((char) Integer.parseInt(s.substring(i + 2, i + 6), 16));
                i += 5;
            } else {
                sb.append(c);
            }
        }
        return sb.toString();
    }

    static boolean hex(String s, int i) {
        if (i + 4 > s.length()) return false;
        for (int k = i; k < i + 4; k++) {
            if (Character.digit(s.charAt(k), 16) < 0) return false;
        }
        return true;
    }

    static final String MSS = "zombie.gameStates.MainScreenState";
    static final Map<String, String> REDIRECT = new HashMap<>();
    static {
        for (String m : new String[]{"org/lwjglx/opengl/Display.init", "org/lwjglx/opengl/Display.setIcon",
                "zombie/Bootstrap.bootstrap", "zombie/core/logger/ZipLogs.addZipFile", "java/lang/System.setOut",
                "java/lang/System.setErr", "zombie/core/random/RandStandard.init", "zombie/core/random/RandLua.init",
                "zombie/debug/DebugLog.init", "zombie/core/logger/LoggerManager.init",
                "zombie/core/skinnedmodel/model/jassimp/JAssImpImporter.Init", "zombie/gameStates/MainScreenState.printSpecs",
                "zombie/core/physics/Bullet.init", "zombie/gameStates/MainScreenState.writeOutCurrentVersion",
                "zombie/debug/DebugLog.printLogLevels", "zombie/network/statistics/StatisticManager.init"}) {
            REDIRECT.put(m, null);
        }
        REDIRECT.put("zombie/core/logger/LoggerManager.getLogsDir", "logsDir");
        REDIRECT.put("zombie/gameStates/MainScreenState.loadIcons", "loadIcons");
        REDIRECT.put("zombie/ZomboidFileSystem.setCacheDir", "setCacheDir");
        REDIRECT.put("zombie/ZomboidFileSystem.getCacheDir", "getCacheDir");
        REDIRECT.put("zombie/core/Core.setConsoleDotTxtSizeKB", "setConsoleKb");
        REDIRECT.put("java/lang/System.getProperties", "getProperties");
        REDIRECT.put("zombie/debug/DebugType.println", "println");
        REDIRECT.put("zombie/debug/DebugType.trace", "trace");
        REDIRECT.put("zombie/debug/DebugType.debugln", "debugln");
        REDIRECT.put("zombie/debug/DebugLog.log", "log");
        REDIRECT.put("zombie/debug/DebugLog.loadDebugConfig", "loadDebugConfig");
        REDIRECT.put("zombie/entity/components/attributes/Attribute.init", "attributeInit");
        REDIRECT.put("zombie/core/opengl/RenderThread.init", "stop");
    }

    static final class Stop extends RuntimeException {}

    static String scratch, cacheDir, consoleString, debugcfg;
    static boolean loadedDebugConfig, attributeInited;
    static final List<String> logged = new ArrayList<>(), listed = new ArrayList<>();
    static Properties props = new Properties();

    public static String logsDir() { return scratch; }
    public static GLFWImage.Buffer loadIcons() { return null; }
    public static void setCacheDir(ZomboidFileSystem fs, String s) { cacheDir = s; }
    public static String getCacheDir(ZomboidFileSystem fs) { return scratch; }
    public static void setConsoleKb(Core core, String s) { consoleString = s; core.setConsoleDotTxtSizeKB(s); }
    public static Properties getProperties() { return props; }
    public static void println(DebugType t, String s) { listed.add("println " + s); }
    public static void trace(DebugType t, Object s) { if (String.valueOf(s).contains("=")) listed.add("trace " + s); }
    public static void debugln(DebugType t, Object s) {}
    public static void log(String s) { logged.add(s); }
    public static void loadDebugConfig(DebugLog d, String s) { loadedDebugConfig = true; debugcfg = s; }
    public static void attributeInit() { attributeInited = true; }
    public static boolean reachedRenderer;
    public static void stop() { reachedRenderer = true; }

    static byte[] transformed() throws Exception {
        byte[] bytes;
        try (InputStream in = MainScreenStateMainProbe.class.getClassLoader().getResourceAsStream("zombie/gameStates/MainScreenState.class")) {
            bytes = in.readAllBytes();
        }
        ClassFile cf = ClassFile.of();
        ClassDesc probe = ClassDesc.of("MainScreenStateMainProbe");
        boolean[] stopped = {false};
        byte[] result = cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            m -> m.methodName().equalsString("main"),
            MethodTransform.transformingCode((cb, ce) -> {
                if (ce instanceof InvokeInstruction ii) {
                    String key = ii.owner().asInternalName() + "." + ii.name().stringValue();
                    if ("stop".equals(REDIRECT.get(key))) stopped[0] = true;
                    if (REDIRECT.containsKey(key)) {
                        MethodTypeDesc t = ii.typeSymbol();
                        if (ii.opcode() != Opcode.INVOKESTATIC) t = t.insertParameterTypes(0, ii.owner().asSymbol());
                        String to = REDIRECT.get(key);
                        if (to != null) {
                            cb.invokestatic(probe, to, t);
                            if ("stop".equals(to)) cb.return_();
                        } else { // dropped: every one of these returns void
                            for (int i = t.parameterCount() - 1; i >= 0; i--) cb.pop();
                        }
                        return;
                    }
                }
                cb.with(ce);
            })));
        if (!stopped[0]) throw new IllegalStateException("missing headless stop before RenderThread.init");
        return result;
    }

    static class Loader extends ClassLoader {
        final byte[] code;
        Loader(byte[] code) { super(MainScreenStateMainProbe.class.getClassLoader()); this.code = code; }
        @Override protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
            if (!name.equals(MSS)) return super.loadClass(name, resolve);
            synchronized (getClassLoadingLock(name)) {
                Class<?> c = findLoadedClass(name);
                return c != null ? c : defineClass(name, code, 0, code.length);
            }
        }
    }

    /** main from the redirected copy; returns what ended it (null: it returned) */
    static Throwable run(Class<?> mss, String[] args) throws Exception {
        reachedRenderer = false;
        cacheDir = consoleString = debugcfg = null;
        loadedDebugConfig = attributeInited = false;
        logged.clear();
        listed.clear();
        try {
            mss.getMethod("main", String[].class).invoke(null, (Object) args);
            return reachedRenderer ? new Stop() : null;
        } catch (InvocationTargetException e) {
            return e.getCause();
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream stdout = new PrintStream(new FileOutputStream(FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        List<String> lines = Files.readAllLines(Path.of(a[0]), StandardCharsets.UTF_8);
        scratch = Files.createTempDirectory("msmain").toString();
        Class<?> mss = new Loader(transformed()).loadClass(MSS);
        StringBuilder sb = new StringBuilder();
        Field kbField = field(Core.class, "consoleDotTxtSizeKb");
        Field tsField = field(LoggerManager.class, "useTimeStampedLogFileNames");
        Field prefixField = field(LoggerManager.class, "debugLogFilePrefix");
        Field modOrderField = field(ZomboidFileSystem.class, "modFoldersOrder");
        int caseNo = 0;
        for (String line : lines) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] f = line.split("\t", -1);
            if (f[0].equals("prop")) {
                props = new Properties();
                props.setProperty(unescape(f[1]), f.length > 2 ? unescape(f[2]) : "");
                Throwable end = run(mss, new String[0]);
                if (!(end instanceof Stop)) throw new AssertionError(end);
                for (String l : listed) sb.append(l).append('\n');
                props = new Properties();
                continue;
            }
            // reset the statics main touches to their initial values
            kbField.setInt(Core.getInstance(), 5120);
            tsField.setBoolean(null, true);
            prefixField.set(null, "");
            modOrderField.set(ZomboidFileSystem.instance, null);
            for (DebugType t : DebugType.values()) t.setLogSeverity(LogSeverity.Trace); // sentinel: never set by main
            Core.safeMode = Core.safeModeForced = Core.soundDisabled = Core.antiCheats = Core.debug = false;
            Core.useViewports = Core.imGui = false;
            IsoPlayer.isTestAIMode = false;
            VoiceManager.voipDisabled = false;
            Translator.debug = false;
            for (String k : KEYS) System.clearProperty(k);
            System.clearProperty("zomboid.ConsoleDotTxtSizeKB");
            System.clearProperty("debug");
            if (!f[1].equals("-")) {
                for (String kv : f[1].split(";")) {
                    int eq = kv.indexOf('=');
                    String k = kv.substring(0, eq), v = unescape(kv.substring(eq + 1));
                    System.setProperty(k.equals("kb") ? "zomboid.ConsoleDotTxtSizeKB" : k, v);
                }
            }
            String[] args = new String[f.length - 2];
            for (int i = 2; i < f.length; i++) args[i - 2] = f[i].equals("<null>") ? null : unescape(f[i]);
            Throwable end = run(mss, args);
            String exception = null;
            if (end instanceof NullPointerException) exception = "NullPointerException";
            else if (!(end instanceof Stop)) throw new AssertionError(end);
            // ---- print ----
            sb.append("case ").append(caseNo++).append('\n');
            if (exception != null) sb.append("exception ").append(exception).append('\n');
            sb.append("consoleDotTxtSizeString=").append(consoleString).append(" consoleDotTxtSizeKB=")
                .append(Core.getInstance().getConsoleDotTxtSizeKB()).append('\n');
            sb.append("cachedir=").append(cacheDir).append('\n');
            sb.append("useTimeStampedLogFileNames=").append(LoggerManager.getUseTimeStampedLogFileNames())
                .append(" logFilePrefix=").append(LoggerManager.getDebugLogFilePrefix()).append('\n');
            sb.append("safeMode=").append(Core.safeMode).append(" safeModeForced=").append(Core.safeModeForced)
                .append(" soundDisabled=").append(Core.soundDisabled).append(" isTestAIMode=").append(IsoPlayer.isTestAIMode)
                .append(" voipDisabled=").append(VoiceManager.voipDisabled).append(" antiCheats=").append(Core.antiCheats)
                .append(" debug=").append(Core.debug).append(" useViewports=").append(Core.useViewports)
                .append(" imGui=").append(Core.imGui).append(" translatorDebug=").append(Translator.debug).append('\n');
            for (String k : KEYS) sb.append("property ").append(k).append('=').append(System.getProperty(k)).append('\n');
            sb.append("modFoldersOrder=").append(modOrderField.get(ZomboidFileSystem.instance)).append('\n');
            for (DebugType t : DebugType.values()) {
                if (t.getLogSeverity() != LogSeverity.Trace) {
                    sb.append("debugType ").append(t.name()).append(' ').append(t.getLogSeverity().name()).append('\n');
                }
            }
            sb.append("debugcfg=").append(debugcfg).append(" loadDebugConfig=").append(loadedDebugConfig)
                .append(" attributeInit=").append(attributeInited).append('\n');
            for (String l : logged) sb.append("log ").append(l).append('\n');
        }
        // main's console.txt stream at 1 KB over a fixed run of write lengths
        File console = new File(scratch, "limit.txt");
        Files.writeString(console.toPath(), "old content is truncated");
        int[] sizes = {1, 600, 423, 1, 1024, 0, 1, 2000, 1, 1023, 1};
        try (LimitSizeFileOutputStream out = new LimitSizeFileOutputStream(console, 1)) {
            for (int i = 0; i < sizes.length; i++) {
                byte[] chunk = new byte[sizes[i]];
                Arrays.fill(chunk, (byte) ('a' + i));
                out.write(chunk);
                out.flush();
                byte[] now = Files.readAllBytes(console.toPath());
                long sum = 0;
                for (byte x : now) sum += x & 255;
                sb.append("console ").append(sizes[i]).append(" -> ").append(now.length).append(' ').append(sum).append('\n');
            }
        }
        stdout.print(sb);
        stdout.flush();
        System.exit(0);
    }
}
