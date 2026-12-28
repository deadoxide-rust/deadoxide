import java.io.File;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;

/**
 * Base of the probes that run ORIGINAL classes over an area of the isolated profile's save, headless, without booting a
 * server: "load this save area, give me the loaded IsoCell and chunks, let me redirect extra static calls (the clock,
 * a thread sleep, a file the class would write) to the probe, then call my run()". CellLoadProbe is the first user.
 *
 * <pre>
 * HOW TO MAKE A NEW SAVE-BASED CASE (the Rust half is pz-dump/save_area.rs, same shape)
 *  1. tests/original_probe/MyProbe.java: `public class MyProbe extends SaveProbeBase`. Redirected calls are
 *     `public static` methods of MyProbe taking the receiver first (as Object) and then the original's arguments; they
 *     call log("...") to write a line of the output. `args` of main are the case's arguments after the scratch dir.
 *  2. Declare the redirects in a static block, with the probe's class name as the target:
 *         static final Redirects R = new Redirects("MyProbe");
 *         static { R.add("zombie/iso/IsoChunk.setCache", "setCache", MethodTypeDesc.of(CD_void, OBJ)); }
 *     R.fixClock(1_700_000_000_000L) also pins System.currentTimeMillis() to a constant (the probe's `clock` input; the
 *     Rust side prints from the same constant). Only classes named in the `transformed` set below get their calls
 *     rewritten, so list the original classes whose outgoing calls you redirect.
 *  3. run(args): `game = gameLoader(MyProbe.class, Set.of("zombie.iso.CellLoader", ...), R);` then
 *     `Object world = bootWorld(save area bounds...)`, `Object cell = loadCell(xa, ya, width, wx, wy)` and
 *     `drainStreamer()` (CellLoadProbe.run is the worked example: it logs the cell, the chunk maps, the streamer's
 *     loops and IsoWorld.init's setChunkDirect pass). Reach into private state with get / set / call (reflection on the
 *     class the game loader holds). main() prints run(args) and exits 0.
 *  4. tools/oracle.d/NNNN-mycase.sh: `sel mycase && run_case mycase MyProbe "$PZ_SAVE" ...`. run_case compiles with
 *     -sourcepath tests/original_probe, so this file is found by javac without being named.
 *  5. The Rust side: crates/zomboid-engine/src/bin/pz-dump/cases/mycase.rs with `route`, printing the same lines. Helpers
 *     two cases share (the cell-load log host, the streamer drive) live in pz-dump/save_area.rs.
 * </pre>
 *
 * The game loader is child-first: every class except java.*, javax.*, jdk.*, sun.* and the probe classes (this one
 * included) is defined again from the jar's bytes, so the probe's statics and the game's never mix, and the classes in
 * `transformed` get their InvokeInstructions rewritten at load time (ClassFile API).
 */
public abstract class SaveProbeBase {
    protected static final StringBuilder out = new StringBuilder();
    protected static File save;
    protected static ClassLoader game;

    protected static void log(String s) { out.append(s).append('\n'); }

    public static Object get(Object o, String cls, String name) throws Exception {
        Field f = game.loadClass(cls).getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }
    public static void set(Object o, String cls, String name, Object v) throws Exception {
        Field f = game.loadClass(cls).getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }
    public static Object call(Object o, String cls, String name, Class<?>[] types, Object... args) throws Exception {
        Method m = game.loadClass(cls).getDeclaredMethod(name, types);
        m.setAccessible(true);
        return m.invoke(o, args);
    }

    /** "wx wy loadId" of an IsoChunk, the way every save probe names a chunk. */
    protected static String chunk(Object c) throws Exception {
        return get(c, "zombie.iso.IsoChunk", "wx") + " " + get(c, "zombie.iso.IsoChunk", "wy") + " "
            + get(c, "zombie.iso.IsoChunk", "loadId");
    }

    static final ClassDesc OBJ = ConstantDescs.CD_Object;
    static final List<String> used = new ArrayList<>();

    private static long fixedMillis;
    /** The target of {@link Redirects#fixClock}: System.currentTimeMillis() answers the constant. */
    public static long clockMillis() { return fixedMillis; }

    /** Calls to rewrite: owner/Class.method -> a static method of the probe class (receiver first, as Object). */
    protected static final class Redirects {
        final ClassDesc target;
        final Map<String, String> to = new TreeMap<>();
        final Map<String, MethodTypeDesc> type = new TreeMap<>();

        public Redirects(String probeClass) { this.target = ClassDesc.of(probeClass); }

        /** `key` is `zombie/iso/IsoChunk.LoadChunk` (internal owner name, '.', method name); `to` the probe's method. */
        public void add(String key, String to, MethodTypeDesc t) { this.to.put(key, to); this.type.put(key, t); }

        /** System.currentTimeMillis() -> `millis`, for the transformed classes (the original reads the wall clock). */
        public void fixClock(long millis) {
            fixedMillis = millis;
            to.put("java/lang/System.currentTimeMillis", "clockMillis");
            type.put("java/lang/System.currentTimeMillis", MethodTypeDesc.of(ConstantDescs.CD_long));
        }

        byte[] transform(byte[] bytes) {
            ClassFile cf = ClassFile.of();
            return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(MethodTransform.transformingCode((cb, ce) -> {
                if (ce instanceof InvokeInstruction ii) {
                    String key = ii.owner().asInternalName() + "." + ii.name().stringValue();
                    String t = to.get(key);
                    // overloads (LuaEventManager.triggerEvent): only the one with the redirect's arity
                    int arity = ii.typeSymbol().parameterCount() + (ii.opcode() == Opcode.INVOKESTATIC ? 0 : 1);
                    if (t != null && arity == type.get(key).parameterCount()) {
                        // a redirect of a base-class helper (clockMillis) is a call of this class, the others of the probe
                        cb.invokestatic(t.equals("clockMillis") ? ClassDesc.of("SaveProbeBase") : target, t, type.get(key));
                        used.add(key);
                        return;
                    }
                }
                cb.with(ce);
            })));
        }
    }

    /** The child-first loader over the jar the probe runs from; also stored in {@link #game}. */
    protected static ClassLoader gameLoader(Class<?> probe, Set<String> transformed, Redirects r) {
        ClassLoader app = probe.getClassLoader();
        game = new ClassLoader(app) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                if (name.startsWith("java.") || name.startsWith("javax.") || name.startsWith("jdk.") || name.startsWith("sun.")
                        || name.equals(probe.getName()) || name.equals("SaveProbeBase") || name.startsWith("SaveProbeBase$"))
                    return super.loadClass(name, resolve);
                synchronized (getClassLoadingLock(name)) {
                    Class<?> done = findLoadedClass(name);
                    if (done != null) return done;
                    try (InputStream in = app.getResourceAsStream(name.replace('.', '/') + ".class")) {
                        if (in == null) return super.loadClass(name, resolve);
                        byte[] code = in.readAllBytes();
                        if (transformed.contains(name)) code = r.transform(code);
                        return defineClass(name, code, 0, code.length);
                    } catch (java.io.IOException e) {
                        throw new ClassNotFoundException(name, e);
                    }
                }
            }
        };
        return game;
    }

    /**
     * The state a single-player Continue has when IsoWorld.init reaches the cell: Rand initialised (GameClient's static
     * init reaches ServerOptions, which draws from it; no draw of the load itself), IsoChunkMap's static grid for
     * `width` (as CalcChunkWidth left it) and the player's square (worldXa, worldYa), IsoWorld.instance.metaGrid with the
     * map's bounds in cells (the only thing isValidChunk reads). Returns IsoWorld.instance.
     */
    protected static Object bootWorld(int xa, int ya, int width, int minX, int minY, int maxX, int maxY) throws Exception {
        // 42.23: RandStandard builds its generator in its constructor (no init()); reading INSTANCE loads the class
        get(null, "zombie.core.random.RandStandard", "INSTANCE");
        set(null, "zombie.iso.IsoChunkMap", "chunkGridWidth", width);
        set(null, "zombie.iso.IsoChunkMap", "chunkWidthInTiles", width * 8);
        set(null, "zombie.iso.IsoChunkMap", "worldXa", xa);
        set(null, "zombie.iso.IsoChunkMap", "worldYa", ya);
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) uf.get(null);
        Object world = unsafe.allocateInstance(game.loadClass("zombie.iso.IsoWorld"));
        Object grid = unsafe.allocateInstance(game.loadClass("zombie.iso.IsoMetaGrid"));
        int[] bounds = {minX, minY, maxX, maxY};
        String[] names = {"minX", "minY", "maxX", "maxY"};
        for (int i = 0; i < 4; i++) set(grid, "zombie.iso.IsoMetaGrid", names[i], bounds[i]);
        set(world, "zombie.iso.IsoWorld", "metaGrid", grid);
        set(null, "zombie.iso.IsoWorld", "instance", world);
        return world;
    }

    /** CellLoader.LoadCellBinaryChunk(null, wx, wy): the new IsoCell (and its four IsoChunkMaps) as IsoWorld.init gets it. */
    protected static Object loadCell(int wx, int wy) throws Exception {
        Class<?> spr = game.loadClass("zombie.iso.sprite.IsoSpriteManager");
        return call(null, "zombie.iso.CellLoader", "LoadCellBinaryChunk", new Class<?>[]{spr, int.class, int.class}, null, wx, wy);
    }

    /** WorldStreamer.threadLoop until it is not busy (single player: jobQueue and jobList empty); the loop count. */
    protected static int drainStreamer() throws Exception {
        Object streamer = get(null, "zombie.iso.WorldStreamer", "instance");
        Class<?>[] none = new Class<?>[0];
        int loops = 0;
        while ((Boolean) call(streamer, "zombie.iso.WorldStreamer", "isBusy", none)) {
            call(streamer, "zombie.iso.WorldStreamer", "threadLoop", none);
            loops++;
        }
        return loops;
    }
}
