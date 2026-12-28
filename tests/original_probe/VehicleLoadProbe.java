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
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.Statement;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** Oracle probe (tools/oracle.sh vehload): the ORIGINAL zombie.vehicles.VehiclesDB2.loadChunk(IsoChunk) as the World
 * Streamer calls it: WorldStreamerThread.loadChunk, SQLStore.loadChunk(IsoChunk, consumer) (its query, its row loop,
 * VehicleBuffer.setBytes(InputStream), the serialise / class-id test, its catch) and WorldStreamerThread.vehicleLoaded
 * up to `chunk.getGridSquare`, where the probe cuts it (the BaseVehicle part is not ported). Redirected and logged:
 * the consumer call (the VehicleBuffer it gets: id, wx, wy, x and y as float bits, worldVersion, inMeta, the data's
 * length and Arrays.hashCode), getGridSquare's arguments (then a probe exception ends vehicleLoaded; the consumer
 * redirect swallows it so the row loop goes on as it would after a vehicle), and SQLStore's ExceptionLogger.logException
 * (the exception). Every other class is loaded child-first from the jar with the same bytes; the chunks are allocated
 * without their constructor, with wx and wy set; SQLStore.conn is set by the probe (init/create are not run).
 * Args: <save dir> <scratch db>: the save's vehicles.db (read-only) for every chunk that has a row, ordered, and chunk
 * 0,0; then a scratch db the probe writes with edge rows (serialise 0, another class id, a 1-byte blob, a NULL blob,
 * squares west of the chunk, a NULL inMeta); then no connection; then a null chunk. */
public class VehicleLoadProbe {
    static final StringBuilder out = new StringBuilder();
    static ClassLoader game;

    static void log(String s) { out.append(s).append('\n'); }

    static Object get(Object o, String cls, String name) throws Exception {
        Field f = game.loadClass(cls).getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }
    static void set(Object o, String cls, String name, Object v) throws Exception {
        Field f = game.loadClass(cls).getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    public static class Cut extends RuntimeException {
        Cut() { super("probe cut", null, false, false); }
    }

    // the redirected calls
    static final String VB = "zombie.vehicles.VehiclesDB2$VehicleBuffer";
    public static void accept(Object consumer, Object chunk, Object buffer) throws Exception {
        ByteBuffer bb = (ByteBuffer) get(buffer, VB, "bb");
        int h = 1;
        for (int i = 0; i < bb.limit(); i++) h = 31 * h + bb.get(i);
        log("row " + get(buffer, VB, "id") + " " + get(buffer, VB, "wx") + " " + get(buffer, VB, "wy") + " "
            + Integer.toHexString(Float.floatToRawIntBits((Float) get(buffer, VB, "x"))) + " "
            + Integer.toHexString(Float.floatToRawIntBits((Float) get(buffer, VB, "y"))) + " "
            + get(buffer, VB, "worldVersion") + " " + get(buffer, VB, "inMeta") + " " + bb.limit() + " " + h);
        Method m = game.loadClass("zombie.vehicles.VehiclesDB2$ThrowingBiConsumer").getDeclaredMethod("accept", Object.class, Object.class);
        m.setAccessible(true);
        try {
            m.invoke(consumer, chunk, buffer);
            log("vehicleLoaded returned");
        } catch (InvocationTargetException e) {
            if (!(e.getCause() instanceof Cut)) throw (Exception) e.getCause();
        }
    }
    public static void gridSquare(Object chunk, int x, int y, int z) {
        log("square " + x + " " + y + " " + z);
        throw new Cut();
    }
    public static void exception(Throwable t) { log("exception " + t.getClass().getName()); }

    static final ClassDesc PROBE = ClassDesc.of("VehicleLoadProbe");
    static final ClassDesc OBJ = ConstantDescs.CD_Object;
    static final Set<String> TRANSFORMED = Set.of("zombie.vehicles.VehiclesDB2$SQLStore", "zombie.vehicles.VehiclesDB2$WorldStreamerThread");
    static final List<String> used = new ArrayList<>();

    static byte[] transform(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            m -> m.methodName().stringValue().equals("loadChunk") || m.methodName().stringValue().equals("vehicleLoaded"),
            MethodTransform.transformingCode((cb, ce) -> {
                if (ce instanceof InvokeInstruction ii) {
                    String key = ii.owner().asInternalName() + "." + ii.name().stringValue();
                    int arity = ii.typeSymbol().parameterCount() + (ii.opcode() == Opcode.INVOKESTATIC ? 0 : 1);
                    if (key.equals("zombie/vehicles/VehiclesDB2$ThrowingBiConsumer.accept") && arity == 3) {
                        cb.invokestatic(PROBE, "accept", MethodTypeDesc.of(ConstantDescs.CD_void, OBJ, OBJ, OBJ));
                        used.add(key);
                        return;
                    }
                    if (key.equals("zombie/iso/IsoChunk.getGridSquare") && arity == 4) {
                        cb.invokestatic(PROBE, "gridSquare", MethodTypeDesc.of(ConstantDescs.CD_void, OBJ, ConstantDescs.CD_int, ConstantDescs.CD_int, ConstantDescs.CD_int));
                        cb.aconst_null();
                        used.add(key);
                        return;
                    }
                    if (key.equals("zombie/core/logger/ExceptionLogger.logException") && arity == 1) {
                        cb.invokestatic(PROBE, "exception", MethodTypeDesc.of(ConstantDescs.CD_void, ClassDesc.of("java.lang.Throwable")));
                        used.add(key);
                        return;
                    }
                }
                cb.with(ce);
            })));
    }

    static Connection connect(File db, boolean readOnly) throws Exception {
        Class<?> cfgC = game.loadClass("org.sqlite.SQLiteConfig");
        Object cfg = cfgC.getConstructor().newInstance();
        cfgC.getMethod("setReadOnly", boolean.class).invoke(cfg, readOnly);
        return (Connection) cfgC.getMethod("createConnection", String.class).invoke(cfg, "jdbc:sqlite:" + db.getAbsolutePath());
    }

    static Object chunk(int wx, int wy) throws Exception {
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        Object c = ((sun.misc.Unsafe) uf.get(null)).allocateInstance(game.loadClass("zombie.iso.IsoChunk"));
        set(c, "zombie.iso.IsoChunk", "wx", wx);
        set(c, "zombie.iso.IsoChunk", "wy", wy);
        return c;
    }

    static void load(Object chunk) throws Exception {
        if (chunk == null) log("chunk null");
        else log("chunk " + get(chunk, "zombie.iso.IsoChunk", "wx") + " " + get(chunk, "zombie.iso.IsoChunk", "wy"));
        Object db = get(null, "zombie.vehicles.VehiclesDB2", "instance");
        game.loadClass("zombie.vehicles.VehiclesDB2").getMethod("loadChunk", game.loadClass("zombie.iso.IsoChunk")).invoke(db, chunk);
    }

    static void row(PreparedStatement p, int id, int wx, int wy, double x, double y, Integer inMeta, int version, byte[] data) throws Exception {
        p.setInt(1, id);
        p.setInt(2, wx);
        p.setInt(3, wy);
        p.setDouble(4, x);
        p.setDouble(5, y);
        if (inMeta == null) p.setNull(6, java.sql.Types.INTEGER); else p.setInt(6, inMeta);
        p.setInt(7, version);
        p.setBytes(8, data);
        p.executeUpdate();
    }

    public static void main(String[] a) throws Throwable {
        File save = new File(a[0]);
        File synth = new File(a[1]);
        ClassLoader app = VehicleLoadProbe.class.getClassLoader();
        game = new ClassLoader(app) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                if (name.startsWith("java.") || name.startsWith("javax.") || name.startsWith("jdk.") || name.startsWith("sun.")
                        || name.startsWith("VehicleLoadProbe")) return super.loadClass(name, resolve);
                synchronized (getClassLoadingLock(name)) {
                    Class<?> done = findLoadedClass(name);
                    if (done != null) return done;
                    try (InputStream in = app.getResourceAsStream(name.replace('.', '/') + ".class")) {
                        if (in == null) return super.loadClass(name, resolve);
                        byte[] code = in.readAllBytes();
                        if (TRANSFORMED.contains(name)) code = transform(code);
                        return defineClass(name, code, 0, code.length);
                    } catch (java.io.IOException e) {
                        throw new ClassNotFoundException(name, e);
                    }
                }
            }
        };
        Object db = get(null, "zombie.vehicles.VehiclesDB2", "instance");
        Object store = get(get(db, "zombie.vehicles.VehiclesDB2", "worldStreamer"), "zombie.vehicles.VehiclesDB2$WorldStreamerThread", "store");
        String sql = "zombie.vehicles.VehiclesDB2$SQLStore";

        // the save's vehicles.db
        log("db save");
        try (Connection conn = connect(new File(save, "vehicles.db"), true)) {
            set(store, sql, "conn", conn);
            List<int[]> chunks = new ArrayList<>();
            try (Statement s = conn.createStatement(); ResultSet rs = s.executeQuery("SELECT DISTINCT wx, wy FROM vehicles ORDER BY wx, wy")) {
                while (rs.next()) chunks.add(new int[]{rs.getInt(1), rs.getInt(2)});
            }
            chunks.add(new int[]{0, 0});
            for (int[] c : chunks) load(chunk(c[0], c[1]));
        }

        // the scratch db: SQLStore.create's table, edge rows
        synth.delete();
        try (Connection conn = connect(synth, false)) {
            try (Statement stat = conn.createStatement()) {
                stat.executeUpdate("CREATE TABLE vehicles (id   INTEGER PRIMARY KEY NOT NULL,wx    INTEGER,wy    INTEGER,x    FLOAT,y    FLOAT,inMeta BOOLEAN NULL DEFAULT FALSE,worldversion    INTEGER,data BLOB);");
                stat.executeUpdate("CREATE INDEX ivwx ON vehicles (wx);");
                stat.executeUpdate("CREATE INDEX ivwy ON vehicles (wy);");
            }
            try (PreparedStatement p = conn.prepareStatement("INSERT INTO vehicles (id, wx, wy, x, y, inMeta, worldversion, data) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")) {
                row(p, 1, 5000, 5000, 40003.7, 40006.2, 1, 241, new byte[]{1, 33, 7, 7, 7});
                row(p, 2, 5000, 5000, 40001.5, 40001.5, 0, 241, new byte[]{0, 33, 1});
                row(p, 3, 5000, 5000, 40001.5, 40001.5, 0, 241, new byte[]{1, 34, 1});
                row(p, 4, 5000, 5000, 40002.5, 40002.5, 0, 241, new byte[]{1});
                row(p, 5, 5000, 5000, 40002.5, 40002.5, 0, 241, new byte[]{1, 33, 9});
                row(p, 6, 5001, 5000, 40008.25, 40000.0, 0, 240, new byte[]{1, 33, 2, -5});
                row(p, 7, 5001, 5000, 40009.0, 40001.0, 0, 240, null);
                row(p, 8, 5001, 5000, 40009.0, 40001.0, 0, 240, new byte[]{1, 33});
                row(p, 9, 5002, 5000, 40015.5, 40007.99, null, 239, new byte[]{1, 33, -128, 127});
                row(p, 10, 5002, 5000, 40014.5, 39999.0, 1, 239, new byte[]{-1, 33});
                row(p, 11, 5002, 5000, 40024.0, 40008.0, 0, 239, new byte[]{1, 33, 0});
            }
        }
        log("db synthetic");
        try (Connection conn = connect(synth, true)) {
            set(store, sql, "conn", conn);
            for (int wx = 5000; wx <= 5003; wx++) load(chunk(wx, 5000));
            load(null);
        }
        log("db none");
        set(store, sql, "conn", null);
        load(chunk(5000, 5000));
        System.err.println("redirects used: " + used);
        System.out.print(out);
        System.out.flush();
        System.exit(0);
    }
}
