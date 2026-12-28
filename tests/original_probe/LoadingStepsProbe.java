import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.PrintStream;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.sql.Connection;
import java.sql.ResultSet;
import java.sql.Statement;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** Oracle probe (tools/oracle.sh loadingsteps): what ORIGINAL loading steps of GameLoadingState and IsoWorld.init leave.
 * VehiclesDB2.init over a missing save folder and the databases of tests/loading_steps_dbs.sql, each twice (schema,
 * journal, rows, usedIds, seenChunks, the logged vehicle lines, whether an exception was logged); LosUtil.init;
 * WorldDictionary.setIsNewGame; ServerBrowser.setSuppressLuaCallbacks; the fields of `new TutorialManager()`;
 * Core.initFBOs / supportsFBO without a render context; the constructors of IsoWater, IsoPuddles and SkyBox and their
 * apply...Quality for each setting; BaseVehicle.LoadAllVehicleTextures: for every vehicle script the names asked of
 * Texture.getSharedTexture in order and each skin's textures.
 * Only RenderThread is changed: what it would queue for the render context is dropped, so the GL programs, frame
 * buffers and `apiId` are NOT covered (nor which shader name is asked). Every texture asked for is given (an empty
 * Texture put in the shared bucket), so nothing is read from media/textures. Args: <scratch dir> <sql file>. */
public class LoadingStepsProbe extends SaveProbeBase {
    static final Redirects R = new Redirects("LoadingStepsProbe");
    static {
        String t = "zombie/core/opengl/RenderThread.queueInvokeOnRenderContext";
        R.add(t, "dropped", MethodTypeDesc.of(ConstantDescs.CD_void, OBJ));
        R.add("zombie/core/opengl/RenderContextQueueItem.waitUntilFinished", "noWait",
            MethodTypeDesc.of(ConstantDescs.CD_void, OBJ, OBJ));
    }
    public static void dropped(Object item) { }
    public static void noWait(Object item, Object condition) { }

    static final ByteArrayOutputStream console = new ByteArrayOutputStream();
    static final String VDB = "zombie.vehicles.VehiclesDB2";

    /** What the original logged to its console since the last call. */
    static String logged() {
        String text = console.toString(StandardCharsets.UTF_8);
        console.reset();
        return text;
    }

    static String ints(Object trove) throws Exception {
        int[] a = (int[]) trove.getClass().getMethod("toArray").invoke(trove);
        Arrays.sort(a);
        return Arrays.toString(a);
    }

    static void database(File dir, String name) throws Exception {
        Class<?> core = game.loadClass("zombie.core.Core");
        core.getMethod("gameSaveWorld", String.class).invoke(null, name);
        for (int pass = 1; pass <= 2; pass++) {
            Constructor<?> c = game.loadClass(VDB).getDeclaredConstructor();
            c.setAccessible(true);
            Object db = c.newInstance();
            logged();
            game.loadClass(VDB).getMethod("init").invoke(db);
            String text = logged();
            log("db " + name + " init " + pass);
            for (String line : text.split("\r?\n")) {
                int at = line.indexOf("> vehicle ");
                if (at >= 0) log("log " + line.substring(at + 2).replaceAll("\\.?\\s*$", ""));
            }
            log("exception " + text.contains("SQLiteException"));
            Object main = get(db, VDB, "main");
            log("used " + ints(get(main, VDB + "$MainThread", "usedIds")));
            log("seen " + ints(get(main, VDB + "$MainThread", "seenChunks")));
            Object store = get(get(db, VDB, "worldStreamer"), VDB + "$WorldStreamerThread", "store");
            Connection conn = (Connection) get(store, VDB + "$SQLStore", "conn");
            dump(conn);
            // as the game's later writes do
            conn.commit();
            call(store, VDB + "$SQLStore", "Reset", new Class<?>[0]);
        }
    }

    static void dump(Connection conn) throws Exception {
        try (Statement s = conn.createStatement()) {
            for (String sql : new String[]{
                "SELECT type || ' ' || name || ' ' || sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name",
                "PRAGMA journal_mode",
                "SELECT id || ' ' || quote(wx) || ' ' || quote(wy) || ' ' || quote(inMeta) || ' ' || typeof(x) || ' ' || typeof(y)"
                    + " || ' ' || quote(data) FROM vehicles ORDER BY id"}) {
                try (ResultSet rs = s.executeQuery(sql)) {
                    while (rs.next()) log("row " + rs.getString(1));
                } catch (java.sql.SQLException e) {
                    log("row error");
                }
            }
        }
    }

    static final List<String> asked = new ArrayList<>();
    static final Map<Object, String> names = new IdentityHashMap<>();
    static sun.misc.Unsafe unsafe;

    /** The shared bucket's table: has every texture asked for. */
    static final class Every extends HashMap<Path, Object> {
        @Override public boolean containsKey(Object key) {
            String name = key.toString().replace('\\', '/');
            if (!super.containsKey(key)) {
                try {
                    Object t = unsafe.allocateInstance(game.loadClass("zombie.core.textures.Texture"));
                    put((Path) key, t);
                    names.put(t, name);
                } catch (Exception e) {
                    throw new RuntimeException(e);
                }
            }
            asked.add(name);
            return true;
        }
    }

    static void forget() throws Exception {
        ((Map<?, ?>) get(null, "zombie.core.textures.Texture", "s_sharedTextureTable")).clear();
        asked.clear();
    }

    static String name(Object texture) { return texture == null ? "null" : names.get(texture); }

    static Object make(String cls) throws Exception {
        Constructor<?> c = game.loadClass(cls).getDeclaredConstructor();
        c.setAccessible(true);
        return c.newInstance();
    }

    static String text(Object v) throws Exception {
        if (v == null) return "null";
        String c = v.getClass().getName();
        if (c.equals("org.joml.Vector2f")) return "[" + f(v, "x") + ", " + f(v, "y") + "]";
        if (c.equals("org.joml.Vector3f")) return "[" + f(v, "x") + ", " + f(v, "y") + ", " + f(v, "z") + "]";
        if (c.equals("zombie.core.Color")) return "[" + f(v, "r") + ", " + f(v, "g") + ", " + f(v, "b") + ", " + f(v, "a") + "]";
        return v.toString();
    }
    static Object f(Object v, String n) throws Exception { return v.getClass().getField(n).get(v); }

    static void fields(Object o, String cls, String... list) throws Exception {
        for (String n : list) log(n + " " + text(get(o, cls, n)));
    }

    static void fbos() throws Exception {
        String core = "zombie.core.Core";
        Object c = game.loadClass(core).getMethod("getInstance").invoke(null);
        Object buffer = get(c, core, "offscreenBuffer");
        String mt = buffer.getClass().getName();
        Object made = unsafe.allocateInstance(game.loadClass("zombie.core.textures.TextureFBO"));
        // zoom option, safeMode, supportsFbo with the buffer's textures made
        for (int i = 0; i < 8; i++) {
            set(buffer, mt, "current", made);
            set(buffer, mt, "zoomEnabled", (i & 1) != 0);
            set(null, core, "safeMode", (i & 2) != 0);
            set(c, core, "supportsFbo", (i & 4) != 0);
            Object r = call(c, core, "supportsFBO", new Class<?>[0]);
            log("supportsFBO " + i + " " + r + " " + get(buffer, mt, "zoomEnabled") + " " + get(null, core, "safeMode") + " "
                + get(c, core, "supportsFbo"));
        }
        for (int i = 0; i < 4; i++) {
            game.loadClass(core).getMethod("setOptionZoom", boolean.class).invoke(c, (i & 1) != 0);
            set(null, core, "safeMode", (i & 2) != 0);
            set(null, core, "safeModeForced", true);
            set(c, core, "supportsFbo", true);
            logged();
            game.loadClass(core).getMethod("initFBOs").invoke(c);
            String line = logged();
            log("initFBOs forced " + i + " " + get(buffer, mt, "zoomEnabled") + " " + get(null, core, "safeMode") + " "
                + line.substring(line.indexOf("SafeMode")).replaceAll("[.\\s]+$", ""));
        }
        set(null, core, "safeMode", false);
        set(null, core, "safeModeForced", false);
    }

    static void water() throws Exception {
        String cls = "zombie.iso.IsoWater", perf = "zombie.core.PerformanceSettings";
        for (int q = 0; q < 4; q++) {
            forget();
            set(null, cls, "isShaderEnable", false);
            set(null, perf, "waterQuality", q);
            Object w = make(cls);
            log("IsoWater " + q + " " + asked + " " + name(get(w, cls, "texBottom")));
            fields(w, cls, "isShaderEnable", "waterParamWindInt");
        }
    }

    static void puddles() throws Exception {
        String cls = "zombie.iso.IsoPuddles", perf = "zombie.core.PerformanceSettings";
        Object core = game.loadClass("zombie.core.Core").getMethod("getInstance").invoke(null);
        for (int p = 0; p < 4; p++)
            for (int q = 0; q < 3; q++) {
                forget();
                set(null, cls, "isShaderEnable", false);
                set(null, perf, "puddlesQuality", q);
                core.getClass().getMethod("setPerfPuddles", int.class).invoke(core, p);
                Object w = make(cls);
                log("IsoPuddles " + p + " " + q + " " + asked + " " + name(get(w, cls, "texHm")));
                fields(w, cls, "isShaderEnable", "leakingPuddlesInTheRoom", "puddlesParamWindInt");
                Object[] floats = (Object[]) get(w, cls, "climateFloats");
                for (Object o : floats) {
                    String c = cls + "$PuddlesFloat";
                    log("float " + get(o, c, "id") + " " + get(o, c, "name") + " " + get(o, c, "finalValue") + " "
                        + get(o, c, "isAdminOverride") + " " + get(o, c, "adminValue"));
                }
            }
    }

    static void sky() throws Exception {
        String cls = "zombie.iso.sprite.SkyBox";
        forget();
        Object s = make(cls);
        log("SkyBox " + asked + " " + name(get(s, cls, "texAm")) + " " + name(get(s, cls, "texPm")));
        fields(s, cls, "skyBoxTime", "skyBoxParamSunLight", "skyBoxParamSunColor", "skyBoxParamSkyHColour",
            "skyBoxParamSkyLColour", "skyBoxParamCloudLight", "skyBoxParamCloudCount", "skyBoxParamCloudSize",
            "skyBoxParamFog", "skyBoxParamStars", "skyBoxParamWind", "skyBoxParamWindInt");
    }

    static void vehicles() throws Exception {
        Object manager = game.loadClass("zombie.scripting.ScriptManager").getField("instance").get(null);
        game.loadClass("zombie.core.physics.Bullet").getMethod("init").invoke(null);
        manager.getClass().getMethod("Load").invoke(manager);
        String cls = "zombie.scripting.objects.VehicleScript";
        List<Object> scripts = new ArrayList<>((List<?>) manager.getClass().getMethod("getAllVehicleScripts").invoke(manager));
        java.util.function.Function<Object, String> full = s -> {
            try { return (String) s.getClass().getMethod("getFullName").invoke(s); } catch (Exception e) { throw new RuntimeException(e); }
        };
        scripts.sort(java.util.Comparator.comparing(full));
        log("scripts " + scripts.size());
        Class<?> bv = game.loadClass("zombie.vehicles.BaseVehicle");
        for (Object s : scripts) {
            forget();
            bv.getMethod("LoadVehicleTextures", game.loadClass(cls)).invoke(null, s);
            log("script " + full.apply(s));
            for (String a : asked) log("asked " + a);
            for (Object skin : (List<?>) get(s, cls, "skins")) {
                StringBuilder sb = new StringBuilder("skin");
                for (String n : new String[]{"textureData", "textureDataMask", "textureDataDamage1Overlay", "textureDataDamage1Shell",
                    "textureDataDamage2Overlay", "textureDataDamage2Shell", "textureDataLights", "textureDataRust", "textureDataShadow"})
                    sb.append(' ').append(name(get(skin, cls + "$Skin", n)));
                log(sb.toString());
            }
        }
    }

    public static void main(String[] args) throws Exception {
        PrintStream stdout = System.out;
        PrintStream cap = new PrintStream(console, true, StandardCharsets.UTF_8);
        System.setOut(cap);
        System.setErr(cap);
        // an original's System.exit would lose what it printed
        Runtime.getRuntime().addShutdownHook(new Thread(() -> stdout.println("EXIT\n" + out + console)));
        try {
            run(args);
        } catch (Throwable t) {
            stdout.println(console.toString(StandardCharsets.UTF_8));
            t.printStackTrace(stdout);
            stdout.flush();
            Runtime.getRuntime().halt(1);
        }
        stdout.write(out.toString().getBytes(StandardCharsets.UTF_8));
        stdout.flush();
        Runtime.getRuntime().halt(0);
    }

    static void run(String[] args) throws Exception {
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);
        gameLoader(LoadingStepsProbe.class, Set.of("zombie.core.opengl.RenderThread"), R);
        Object fs = game.loadClass("zombie.ZomboidFileSystem").getField("instance").get(null);
        fs.getClass().getMethod("setCacheDir", String.class).invoke(fs, args[0]);
        fs.getClass().getMethod("init").invoke(fs);
        Object log = game.loadClass("zombie.debug.DebugLog").getMethod("getInstance").invoke(null);
        log.getClass().getMethod("init").invoke(log);
        Class<?> core = game.loadClass("zombie.core.Core");
        core.getMethod("setGameMode", String.class).invoke(core.getMethod("getInstance").invoke(null), "Sandbox");
        File saves = new File(args[0], "Saves/Sandbox");

        // PZSQLUtils.init without its copy of the native library into the game folder
        Class.forName("org.sqlite.JDBC", true, game);
        database(saves, "absent");
        String name = null;
        Connection conn = null;
        List<String> made = new ArrayList<>();
        for (String line : Files.readAllLines(Path.of(args[1]))) {
            if (line.startsWith("-- ")) {
                if (conn != null) conn.close();
                name = line.substring(3).trim();
                File dir = new File(saves, name);
                dir.mkdirs();
                conn = (Connection) game.loadClass("zombie.util.PZSQLUtils").getMethod("getConnection", String.class)
                    .invoke(null, new File(dir, "vehicles.db").getAbsolutePath());
                made.add(name);
            } else if (!line.isBlank()) {
                try (Statement s = conn.createStatement()) { s.execute(line); }
            }
        }
        conn.close();
        for (String n : made) database(saves, n);

        String los = "zombie.iso.LosUtil";
        fields(null, los, "sizeX", "sizeY", "sizeZ");
        for (int[] wh : new int[][]{{104, 104}, {199, 201}, {200, 1000}, {0, -8}}) {
            game.loadClass(los).getMethod("init", int.class, int.class).invoke(null, wh[0], wh[1]);
            log("LosUtil " + wh[0] + " " + wh[1]);
            fields(null, los, "sizeX", "sizeY", "sizeZ");
        }
        String tm = "zombie.ui.TutorialManager";
        Object tutorial = make(tm);
        fields(tutorial, tm, "active", "activeControlZombies", "targetZombies", "stage", "doorsLocked", "barricadeCount",
            "stealControl", "alarmTime", "profanityFilter", "timer", "alarmTickTime", "doneFirstSleep", "wifeKilledByEarl",
            "warnedHammer", "triggerFire", "canDragWife", "allowSleep", "skipped", "doGunnutDeadTalk", "millingTune");
        fbos();
        Object bucket = game.loadClass("zombie.core.bucket.BucketManager").getMethod("Shared").invoke(null);
        set(bucket, "zombie.core.bucket.Bucket", "textures", new Every());
        water();
        puddles();
        sky();
        vehicles();
    }
}
