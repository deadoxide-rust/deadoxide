import java.io.File;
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
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.Set;

/** Oracle probe (tools/oracle.sh worldinit): the ORIGINAL zombie.iso.IsoWorld.init over tests/worldinit_cases.txt.
 * IsoWorld runs from its own bytecode, loaded once more in a child class loader. Its fields and its methods `init` and
 * `readWorldVersion` are real; every other call out of them (the game's classes, the IsoWorld methods the port has
 * elsewhere, Kahlua) is redirected here: logged as `Class.method(arg, ...)` (the package without `zombie.`; a String
 * argument as is, a number or boolean as Java prints it, an enum by name, null as `null`, any other object as `_`), a
 * non-void one with ` -> value`; a static or a field of a null object read is logged the same way, a write as
 * `name=value`; a constructor logs `new Class` and allocates without running it. The answers come from the case
 * script; the save's files are real, in a scratch folder. `ServerOptions`, `DebugOptions` and `SandboxOptions` are
 * named by the path of fields that reached them. After each `init`, the world's fields. */
public class WorldInitProbe {
    static final String WORLD = "zombie.iso.IsoWorld";
    static final StringBuilder out = new StringBuilder();
    static sun.misc.Unsafe unsafe;
    static Class<?> cls;
    static Object world;
    static Path dir;

    // what the stand-ins answer
    static final Map<String, Object> answers = new HashMap<>();
    static final Set<String> objects = new HashSet<>();
    static final Map<String, Object> arrays = new HashMap<>();
    static String fail = "";
    static long clock;
    static final ByteBuffer slice = ByteBuffer.allocate(1 << 16);

    static void log(String s) { out.append(s.replace(dir.toString().replace('\\', '/'), "<dir>").replace(dir.toString(), "<dir>")).append('\n'); }

    static <T extends Throwable> void sneaky(Throwable t) throws T { throw (T) t; }

    static String show(Object v) {
        if (v == null) return "null";
        if (v instanceof String || v instanceof Boolean || v instanceof Number || v instanceof Character) return String.valueOf(v);
        if (v instanceof Enum<?> e) return e.name();
        if (v instanceof File f) return f.getPath().replace('\\', '/');
        return "_";
    }

    static void failIf(String label) {
        if (fail.equals(label)) WorldInitProbe.<RuntimeException>sneaky(new RuntimeException(label));
    }

    static Object answer(String full, String base) {
        if (answers.containsKey(full)) return answers.get(full);
        return answers.get(base);
    }

    /** every redirected call: a[0] is the receiver when `receiver` (a String when it is an options path) */
    public static Object any(Object[] a, String owner, String name, String ret, boolean receiver) throws Exception {
        String base = receiver && a[0] instanceof String path ? path + "." + name : owner + "." + name;
        StringBuilder full = new StringBuilder(base);
        int from = receiver ? 1 : 0;
        if (a.length > from) {
            full.append('(');
            for (int i = from; i < a.length; i++) full.append(i > from ? ", " : "").append(show(a[i]));
            full.append(')');
        }
        String label = full.toString();
        Object v = value(label, base, ret);
        log(ret.equals("V") ? label : label + " -> " + show(v));
        failIf(label);
        failIf(base);
        return v;
    }

    static Object value(String label, String base, String ret) throws Exception {
        Object given = answer(label, base);
        switch (ret) {
            case "V": return null;
            case "Z": return given != null ? (Boolean) given : Boolean.FALSE;
            case "I", "B", "S", "C": return given != null ? (Integer) given : Integer.valueOf(0);
            case "J": return given != null ? Long.valueOf((Integer) given) : Long.valueOf(0);
            case "F": return given != null ? Float.valueOf((Integer) given) : Float.valueOf(0);
            case "D": return given != null ? Double.valueOf((Integer) given) : Double.valueOf(0);
            case "Ljava/lang/String;": return given != null ? given : "";
            case "Ljava/io/File;": return base.equals("ZomboidFileSystem.getFileInCurrentSave")
                ? new File(dir.toFile(), label.substring(base.length() + 1, label.length() - 1)) : null;
            case "Ljava/util/ArrayList;", "Ljava/util/List;", "Ljava/util/Collection;": return new ArrayList<>();
            case "Ljava/util/Set;", "Ljava/util/HashSet;": return new HashSet<>();
        }
        if (ret.startsWith("[")) return array(label, ret);
        if (!ret.startsWith("L")) throw new AssertionError(ret);
        Class<?> c = Class.forName(ret.substring(1, ret.length() - 1).replace('/', '.'), false, WorldInitProbe.class.getClassLoader());
        if (c.isEnum()) {
            Object[] all = c.getEnumConstants();
            return given != null ? all[(Integer) given] : all[0];
        }
        if (objects.contains(base) || objects.contains(label)) return unsafe.allocateInstance(c);
        return null;
    }

    static Object array(String label, String desc) throws Exception {
        Object a = arrays.get(label);
        if (a == null) {
            Class<?> c = Class.forName(desc.replace('/', '.'), false, WorldInitProbe.class.getClassLoader());
            a = java.lang.reflect.Array.newInstance(c.getComponentType(), 4);
            arrays.put(label, a);
        }
        return a;
    }

    // statics and fields of other classes
    public static Object read(String label, String desc) throws Exception {
        Object v = value(label, label, desc);
        if (desc.length() == 1 || desc.equals("Ljava/lang/String;")) log(label + " -> " + show(v));
        return v;
    }
    public static Object readObject(String label, String desc) throws Exception {
        if (desc.equals("Ljava/nio/ByteBuffer;")) return slice;
        if (desc.equals("Ljava/lang/Object;")) return new Object();
        return value(label, label, desc);
    }
    public static void write(Object v, String label) {
        log(label + "=" + show(v));
        if (v instanceof String || v instanceof Boolean || v instanceof Integer) answers.put(label, v);
        else if (v instanceof Number n) answers.put(label, n.intValue());
    }
    public static Object make(String name) throws Exception {
        log("new " + name);
        return unsafe.allocateInstance(Class.forName("zombie." + name));
    }
    public static Object same(Object o) { return o; }
    public static long now() { return clock; }
    public static void sleep(long ms) { log("sleep " + ms); clock += ms; }

    static final Map<String, String> REDIRECT = Map.of("java/lang/System.currentTimeMillis", "now",
        "java/lang/Thread.sleep", "sleep", "java/util/Objects.requireNonNull", "same");
    /** the IsoWorld methods that run for real */
    static final Set<String> REAL = Set.of("init", "readWorldVersion");
    /** game code that runs for real: plain arithmetic and the stream read */
    static final Set<String> PASS = Set.of("zombie/core/math/PZMath", "zombie/GameWindow.ReadString");

    static final ClassDesc PROBE = ClassDesc.of("WorldInitProbe");
    static final ClassDesc OBJS = ConstantDescs.CD_Object.arrayType();

    static boolean options(String owner) {
        return owner.startsWith("zombie/debug/DebugOptions") || owner.startsWith("zombie/debug/options/")
            || owner.startsWith("zombie/network/ServerOptions") || owner.equals("zombie/debug/BooleanDebugOption")
            || owner.startsWith("zombie/SandboxOptions");
    }
    static boolean game(String owner) {
        return (owner.startsWith("zombie/") || owner.startsWith("se/krka/") || owner.startsWith("fmod/")
            || owner.startsWith("org/lwjglx/"));
    }
    static boolean passes(String owner, String name) {
        return PASS.contains(owner) || PASS.contains(owner + "." + name);
    }
    static String label(String owner, String member) {
        return (owner.startsWith("zombie/") ? owner.substring(7) : owner).replace('/', '.') + (member.isEmpty() ? "" : "." + member);
    }

    static void box(CodeBuilder cb, TypeKind k) {
        switch (k) {
            case BOOLEAN -> cb.invokestatic(ClassDesc.of("java.lang.Boolean"), "valueOf", MethodTypeDesc.ofDescriptor("(Z)Ljava/lang/Boolean;"));
            case BYTE, SHORT, CHAR, INT -> cb.invokestatic(ClassDesc.of("java.lang.Integer"), "valueOf", MethodTypeDesc.ofDescriptor("(I)Ljava/lang/Integer;"));
            case LONG -> cb.invokestatic(ClassDesc.of("java.lang.Long"), "valueOf", MethodTypeDesc.ofDescriptor("(J)Ljava/lang/Long;"));
            case FLOAT -> cb.invokestatic(ClassDesc.of("java.lang.Float"), "valueOf", MethodTypeDesc.ofDescriptor("(F)Ljava/lang/Float;"));
            case DOUBLE -> cb.invokestatic(ClassDesc.of("java.lang.Double"), "valueOf", MethodTypeDesc.ofDescriptor("(D)Ljava/lang/Double;"));
            default -> { }
        }
    }
    static void unbox(CodeBuilder cb, ClassDesc t) {
        String d = t.descriptorString();
        ClassDesc number = ClassDesc.of("java.lang.Number");
        switch (d) {
            case "V" -> cb.pop();
            case "Z" -> { cb.checkcast(ClassDesc.of("java.lang.Boolean")); cb.invokevirtual(ClassDesc.of("java.lang.Boolean"), "booleanValue", MethodTypeDesc.ofDescriptor("()Z")); }
            case "I", "B", "S", "C" -> { cb.checkcast(number); cb.invokevirtual(number, "intValue", MethodTypeDesc.ofDescriptor("()I")); }
            case "J" -> { cb.checkcast(number); cb.invokevirtual(number, "longValue", MethodTypeDesc.ofDescriptor("()J")); }
            case "F" -> { cb.checkcast(number); cb.invokevirtual(number, "floatValue", MethodTypeDesc.ofDescriptor("()F")); }
            case "D" -> { cb.checkcast(number); cb.invokevirtual(number, "doubleValue", MethodTypeDesc.ofDescriptor("()D")); }
            default -> cb.checkcast(t);
        }
    }

    /** the arguments (and the receiver) on the stack into an Object[], then `any` */
    static void redirect(CodeBuilder cb, String owner, String name, MethodTypeDesc t, boolean receiver) {
        List<ClassDesc> ps = t.parameterList();
        int[] slots = new int[ps.size()];
        for (int i = ps.size() - 1; i >= 0; i--) {
            TypeKind k = TypeKind.from(ps.get(i));
            slots[i] = cb.allocateLocal(k);
            cb.storeLocal(k, slots[i]);
        }
        int self = -1;
        if (receiver) {
            self = cb.allocateLocal(TypeKind.REFERENCE);
            cb.astore(self);
        }
        cb.loadConstant(ps.size() + (receiver ? 1 : 0));
        cb.anewarray(ConstantDescs.CD_Object);
        int at = 0;
        if (receiver) {
            cb.dup(); cb.loadConstant(at++); cb.aload(self); cb.aastore();
        }
        for (int i = 0; i < ps.size(); i++) {
            TypeKind k = TypeKind.from(ps.get(i));
            cb.dup(); cb.loadConstant(at++); cb.loadLocal(k, slots[i]); box(cb, k); cb.aastore();
        }
        cb.ldc(label(owner, ""));
        cb.ldc(name);
        cb.ldc(t.returnType().descriptorString());
        cb.loadConstant(receiver ? 1 : 0);
        cb.invokestatic(PROBE, "any", MethodTypeDesc.of(ConstantDescs.CD_Object, OBJS, ConstantDescs.CD_String,
            ConstantDescs.CD_String, ConstantDescs.CD_String, ConstantDescs.CD_boolean));
        unbox(cb, t.returnType());
    }

    static boolean invoke(CodeBuilder cb, InvokeInstruction ii) {
        String owner = ii.owner().asInternalName(), name = ii.name().stringValue();
        MethodTypeDesc t = ii.typeSymbol();
        boolean receiver = ii.opcode() != Opcode.INVOKESTATIC;
        String to = REDIRECT.get(owner + "." + name);
        if (to != null) {
            if (to.equals("same")) {
                // Objects.requireNonNull(x): x stays
                if (t.parameterCount() != 1) throw new AssertionError(t);
                return true;
            }
            cb.invokestatic(PROBE, to, t);
            return true;
        }
        if (owner.equals("zombie/iso/IsoWorld") && REAL.contains(name)) return false;
        if (!game(owner) || passes(owner, name)) return false;
        redirect(cb, owner, name, t, receiver);
        return true;
    }

    static boolean field(CodeBuilder cb, FieldInstruction fi) {
        String owner = fi.owner().asInternalName(), name = fi.name().stringValue();
        ClassDesc type = fi.typeSymbol();
        String d = type.descriptorString();
        if (owner.equals("zombie/iso/IsoWorld") || !game(owner) || PASS.contains(owner)) return false;
        boolean prim = d.length() == 1 || d.equals("Ljava/lang/String;");
        switch (fi.opcode()) {
            case GETSTATIC -> {
                if (options(owner) && name.equals("instance")) {
                    cb.ldc(owner.contains("DebugOptions") ? "DebugOptions" : owner.contains("SandboxOptions") ? "SandboxOptions" : "ServerOptions");
                    return true;
                }
                if (!prim && d.equals("L" + owner + ";") && !name.equalsIgnoreCase("instance")) return false; // an enum constant
                cb.ldc(label(owner, name));
                cb.ldc(d);
                cb.invokestatic(PROBE, prim ? "read" : "readObject", MethodTypeDesc.of(ConstantDescs.CD_Object,
                    ConstantDescs.CD_String, ConstantDescs.CD_String));
                unbox(cb, type);
                return true;
            }
            case GETFIELD -> {
                if (options(owner)) {
                    cb.checkcast(ConstantDescs.CD_String);
                    cb.ldc("." + name);
                    cb.invokevirtual(ConstantDescs.CD_String, "concat", MethodTypeDesc.of(ConstantDescs.CD_String, ConstantDescs.CD_String));
                    if (!d.startsWith("L") || d.equals("Ljava/lang/String;")) throw new AssertionError("option field " + name);
                    return true;
                }
                cb.pop();
                cb.ldc(label(owner, name));
                cb.ldc(d);
                cb.invokestatic(PROBE, prim ? "read" : "readObject", MethodTypeDesc.of(ConstantDescs.CD_Object,
                    ConstantDescs.CD_String, ConstantDescs.CD_String));
                unbox(cb, type);
                return true;
            }
            case PUTSTATIC, PUTFIELD -> {
                TypeKind k = TypeKind.from(type);
                box(cb, k);
                cb.ldc(label(owner, name));
                cb.invokestatic(PROBE, "write", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_Object, ConstantDescs.CD_String));
                if (fi.opcode() == Opcode.PUTFIELD) cb.pop();
                return true;
            }
            default -> throw new AssertionError(fi);
        }
    }

    static byte[] redirected(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        boolean[] dropDup = {false};
        return cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
            m -> REAL.contains(m.methodName().stringValue()),
            MethodTransform.transformingCode((cb, ce) -> {
                // `new X; dup; invokespecial <init>(...)` of a game class becomes one call to `make`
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
                        for (int i = ii.typeSymbol().parameterCount() - 1; i >= 0; i--) {
                            if (TypeKind.from(ii.typeSymbol().parameterType(i)).slotSize() == 2) cb.pop2(); else cb.pop();
                        }
                        cb.ldc(label(owner, ""));
                        cb.invokestatic(PROBE, "make", MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_String));
                        cb.checkcast(ii.owner().asSymbol());
                        return;
                    }
                } else if (ce instanceof InvokeInstruction ii && invoke(cb, ii)) return;
                if (ce instanceof FieldInstruction fi && field(cb, fi)) return;
                cb.with(ce);
            })));
    }

    static Class<?> load() throws Exception {
        ClassLoader loader = new ClassLoader(WorldInitProbe.class.getClassLoader()) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                if (!name.split("\\$")[0].equals(WORLD)) return super.loadClass(name, resolve);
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
        return loader.loadClass(WORLD);
    }

    static Field f(String name) throws Exception {
        Field x = cls.getDeclaredField(name);
        x.setAccessible(true);
        return x;
    }

    static void fields() throws Exception {
        StringBuilder s = new StringBuilder("=");
        for (String n : new String[]{"randomizedBuildingList", "randomizedVehicleStoryList", "randomizedZoneList"}) {
            s.append(' ').append(((List<?>) f(n).get(world)).size());
        }
        s.append(' ').append(f("hydroPowerOn").get(world));
        s.append(' ').append(f("currentCell").get(world) == null ? "nocell" : "cell");
        for (String n : new String[]{"savedWorldVersion", "worldX", "worldY"}) s.append(' ').append(f(n).get(null));
        log(s.toString());
    }

    static void wipe() throws Exception {
        try (var walk = Files.walk(dir)) {
            for (Path p : walk.sorted(java.util.Comparator.reverseOrder()).toList()) if (!p.equals(dir)) Files.delete(p);
        }
    }

    static void reset() throws Exception {
        answers.clear();
        objects.clear();
        arrays.clear();
        fail = "";
        clock = 1000;
        wipe();
        answers.put("ZomboidFileSystem.getCurrentSaveDir", "<save>");
        world = unsafe.allocateInstance(cls);
        for (String n : new String[]{"randomizedBuildingList", "randomizedVehicleStoryList", "randomizedZoneList",
                "survivorDescriptors", "tileImages"}) {
            Field x = f(n);
            if (x.getType().isAssignableFrom(ArrayList.class)) x.set(world, new ArrayList<>());
            else x.set(world, x.getType().getDeclaredConstructor().newInstance());
        }
        f("savedWorldVersion").set(null, -1);
        f("worldX").set(null, 0);
        f("worldY").set(null, 0);
    }

    public static void main(String[] a) throws Throwable {
        java.io.PrintStream stdout = System.out;
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);
        dir = Files.createTempDirectory("pz-worldinit");
        cls = load();
        for (String line : Files.readAllLines(Path.of(a[0]), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] w = line.split(" ", 2);
            String arg = w.length > 1 ? w[1] : "";
            String[] n = arg.split(" ");
            log("> " + line);
            switch (w[0]) {
                case "reset" -> reset();
                case "flag" -> answers.put(n[0], Boolean.parseBoolean(n[1]));
                case "int" -> answers.put(n[0], Integer.parseInt(n[1]));
                case "string" -> answers.put(n[0], n.length > 1 ? arg.substring(n[0].length() + 1) : "");
                case "object" -> objects.add(arg);
                case "fail" -> fail = arg;
                // player0: IsoPlayer.players[0] is a player (the one a server sends a client)
                case "player0" -> ((Object[]) array("characters.IsoPlayer.players", "[Lzombie/characters/IsoPlayer;"))[0] =
                    unsafe.allocateInstance(zombie.characters.IsoPlayer.class);
                // file <name> <hex bytes>
                case "file" -> Files.write(dir.resolve(n[0]), n.length > 1 ? HexFormat.of().parseHex(n[1]) : new byte[0]);
                case "init" -> {
                    Method m = cls.getDeclaredMethod("init");
                    m.setAccessible(true);
                    try {
                        m.invoke(world);
                    } catch (java.lang.reflect.InvocationTargetException e) {
                        Throwable c = e.getCause();
                        log("threw " + c.getClass().getName() + (c.getMessage() == null ? "" : ": " + c.getMessage()));
                    }
                    fields();
                }
                default -> throw new AssertionError(line);
            }
        }
        wipe();
        Files.delete(dir);
        stdout.print(out);
        stdout.flush();
        System.exit(0);
    }
}
