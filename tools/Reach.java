// Reach map of one method of the game, read from projectzomboid.jar's bytecode (the ClassFile API of JDK 24+): every
// method it reaches, depth first in call order, each expanded once, with what matters for a literal port marked on
// the way. A planning aid for porting a slice, not an oracle: virtual calls are resolved statically (see --self).
//
//   java tools/Reach.java <Class.method>[:<descriptor part>] [--self <class>] [--depth N] [--jar <path>]
//        [--expand <pkg,pkg>] [--stop <pkg,pkg>] [--summary]
// --expand: the packages whose methods are followed (default zombie, se.krka); --stop: packages within them that are
// not (default zombie.debug, zombie.core.profiling; `--stop ''` follows everything).
//   java tools/Reach.java 'zombie.characters.IsoSurvivor.<init>:SurvivorDesc'
//
// Lines (indent = depth):
//   [P] / [ ] <class>.<name><descriptor> <n>B   a method reached the first time: ported (a Rust doc comment cites
//                                              `<class>.<name>`, overloads not told apart) or not; n = bytecode size
//   = <class>.<name>                           reached again (expanded above)
//   RAND <call>                                a draw of zombie.core.random (Rand.Next...): its order matters
//   EVENT "<name>"                             LuaEventManager.triggerEvent* with that constant name (Lua runs there)
//   LUA <call>                                 a call into Lua (LuaManager.caller, KahluaThread.pcall*)
//   STATIC <class>.<field>                     a putstatic: state outside the object
//   NATIVE/GL <call>                           a native method or an org.lwjgl call (needs a window or a library)
//   ~                                          (suffix) resolved from --self rather than the declared owner
//   ! <reason>                                 not expanded (abstract, interface without default, not in the jar)
// --summary prints only the totals and the unported methods by size.
import java.io.IOException;
import java.lang.reflect.AccessFlag;
import java.lang.classfile.*;
import java.lang.classfile.constantpool.*;
import java.lang.classfile.instruction.*;
import java.nio.file.*;
import java.util.*;
import java.util.regex.*;
import java.util.stream.*;
import java.util.zip.ZipFile;

public class Reach {
    static ZipFile jar;
    static final Map<String, ClassModel> classes = new HashMap<>();
    static final Set<String> ported = new HashSet<>();
    static final Set<String> seen = new HashSet<>();
    static final Map<String, Integer> unported = new LinkedHashMap<>();
    static int reached, portedCount;
    static List<String> expand = List.of("zombie/", "se/krka/");
    static List<String> stop = List.of("zombie/debug/", "zombie/core/profiling/");
    static String self;
    static int maxDepth = Integer.MAX_VALUE;
    static boolean summary;
    static final StringBuilder out = new StringBuilder();

    static ClassModel cls(String internal) {
        return classes.computeIfAbsent(internal, n -> {
            try {
                var e = jar.getEntry(n + ".class");
                if (e == null) return null;
                return ClassFile.of().parse(jar.getInputStream(e).readAllBytes());
            } catch (IOException ex) {
                return null;
            }
        });
    }

    static String dotted(String internal) { return internal.replace('/', '.'); }

    /** Whether a Rust doc comment cites this method (`zombie.a.B.m`, inner classes with '.' or '$'). */
    static boolean isPorted(String owner, String name) {
        String c = dotted(owner).replace('$', '.');
        if (name.equals("<init>")) {
            String simple = c.substring(c.lastIndexOf('.') + 1);
            return ported.contains(c + ".<init>") || ported.contains(c + "(") || ported.contains(c + "." + simple);
        }
        return ported.contains(c + "." + name);
    }

    static boolean isSubclass(String sub, String sup) {
        for (String c = sub; c != null; ) {
            if (c.equals(sup)) return true;
            ClassModel m = cls(c);
            if (m == null) return false;
            c = m.superclass().map(s -> s.asInternalName()).orElse(null);
        }
        return false;
    }

    /** The implementation of name+desc looked up from `start` through its superclasses, then the interfaces of the
     * whole chain (default methods), breadth first. */
    static String[] resolve(String start, String name, String desc) {
        Deque<String> ifaces = new ArrayDeque<>();
        boolean jdk = false;
        for (String c = start; c != null; ) {
            ClassModel m = cls(c);
            if (m == null) { // java.lang.Object, Enum, ArrayList...: not in the jar
                jdk = !c.equals("java/lang/Object");
                break;
            }
            for (MethodModel mm : m.methods())
                if (mm.methodName().equalsString(name) && mm.methodType().equalsString(desc)) return new String[]{c, "ok"};
            m.interfaces().forEach(i -> ifaces.add(i.asInternalName()));
            c = m.superclass().map(s -> s.asInternalName()).orElse(null);
        }
        Set<String> done = new HashSet<>();
        while (!ifaces.isEmpty()) {
            String i = ifaces.poll();
            if (!done.add(i)) continue;
            MethodModel mm = method(i, name, desc);
            if (mm != null && mm.findAttribute(Attributes.code()).isPresent()) return new String[]{i, "ok"};
            ClassModel m = cls(i);
            if (m != null) m.interfaces().forEach(x -> ifaces.add(x.asInternalName()));
        }
        return new String[]{start, jdk ? "jdk" : null};
    }

    static MethodModel method(String owner, String name, String desc) {
        ClassModel m = cls(owner);
        if (m == null) return null;
        for (MethodModel mm : m.methods())
            if (mm.methodName().equalsString(name) && mm.methodType().equalsString(desc)) return mm;
        return null;
    }

    static boolean expandable(String owner) {
        return expand.stream().anyMatch(owner::startsWith) && stop.stream().noneMatch(owner::startsWith);
    }

    static void line(int depth, String s) {
        if (!summary) out.append("  ".repeat(depth)).append(s).append('\n');
    }

    static void visit(String owner, String name, String desc, int depth, boolean viaSelf) {
        String key = owner + "." + name + desc;
        String shown = dotted(owner) + "." + name;
        if (!seen.add(key)) {
            line(depth, "= " + shown + (viaSelf ? " ~" : ""));
            return;
        }
        MethodModel mm = method(owner, name, desc);
        if (mm == null) {
            line(depth, "! " + shown + desc + " not in the jar");
            return;
        }
        var code = mm.findAttribute(Attributes.code());
        boolean p = isPorted(owner, name);
        reached++;
        if (p) portedCount++;
        int size = code.map(c -> c.codeLength()).orElse(0);
        if (!p) unported.put(shown + desc, size);
        String flags = mm.flags().has(AccessFlag.NATIVE) ? " NATIVE" : "";
        line(depth, (p ? "[P] " : "[ ] ") + shown + desc + " " + size + "B" + flags + (viaSelf ? " ~" : ""));
        if (code.isEmpty() || depth >= maxDepth) {
            if (code.isEmpty() && !mm.flags().has(AccessFlag.NATIVE)) line(depth + 1, "! abstract");
            return;
        }
        String lastString = null;
        for (CodeElement e : code.get()) {
            if (e instanceof ConstantInstruction ci && ci.constantValue() instanceof String s) {
                lastString = s;
                continue;
            }
            if (e instanceof FieldInstruction fi && fi.opcode() == Opcode.PUTSTATIC) {
                line(depth + 1, "STATIC " + dotted(fi.owner().asInternalName()) + "." + fi.name().stringValue());
                continue;
            }
            if (!(e instanceof InvokeInstruction ii)) continue;
            String o = ii.owner().asInternalName(), n = ii.name().stringValue(), d = ii.type().stringValue();
            String call = dotted(o) + "." + n;
            if (o.startsWith("zombie/core/random/")) {
                line(depth + 1, "RAND " + call + d);
                continue;
            }
            if (o.equals("zombie/Lua/LuaEventManager") && n.startsWith("triggerEvent")) {
                line(depth + 1, "EVENT \"" + lastString + "\"");
                continue;
            }
            if ((o.startsWith("se/krka/kahlua/integration/LuaCaller") || o.equals("se/krka/kahlua/vm/KahluaThread"))
                && (n.startsWith("pcall") || n.startsWith("protectedCall") || n.equals("call"))) {
                line(depth + 1, "LUA " + call);
                continue;
            }
            if (o.startsWith("org/lwjgl")) {
                line(depth + 1, "GL " + call);
                continue;
            }
            if (!expandable(o)) continue;
            String start = o;
            boolean bySelf = false;
            boolean virtual = ii.opcode() == Opcode.INVOKEVIRTUAL || ii.opcode() == Opcode.INVOKEINTERFACE;
            if (virtual && self != null && !o.equals(self) && isSubclass(self, o)) {
                start = self;
                bySelf = true;
            }
            String[] r = ii.opcode() == Opcode.INVOKESPECIAL && n.equals("<init>") ? new String[]{o, "ok"} : resolve(start, n, d);
            if (r[1] == null) {
                line(depth + 1, "! " + call + d + " (no implementation found from " + dotted(start) + ")");
                continue;
            }
            if (r[1].equals("jdk")) continue; // inherited from a JDK class (java.util.ArrayList.get, Enum.ordinal)
            bySelf = bySelf && !r[0].equals(o);
            visit(r[0], n, d, depth + 1, bySelf);
        }
    }

    public static void main(String[] a) throws Exception {
        if (a.length == 0) {
            System.err.println("usage: java tools/Reach.java <Class.method>[:<descriptor part>] [--self C] [--depth N] [--jar P] [--expand a.b,c.d] [--summary]");
            System.exit(2);
        }
        Path repo = Path.of(".").toAbsolutePath().normalize();
        Path jarPath = repo.getParent().resolve("projectzomboid.jar");
        String target = a[0];
        for (int i = 1; i < a.length; i++) {
            switch (a[i]) {
                case "--self" -> self = a[++i].replace('.', '/');
                case "--depth" -> maxDepth = Integer.parseInt(a[++i]);
                case "--jar" -> jarPath = Path.of(a[++i]);
                case "--expand" -> expand = Arrays.stream(a[++i].split(",")).map(s -> s.replace('.', '/')).toList();
                case "--stop" -> stop = Arrays.stream(a[++i].split(",")).filter(x -> !x.isEmpty()).map(x -> x.replace('.', '/')).toList();
                case "--summary" -> summary = true;
                default -> throw new IllegalArgumentException(a[i]);
            }
        }
        jar = new ZipFile(jarPath.toFile());
        // the ported set: Java symbols cited by Rust comments (as tools/class_ledger.mjs reads them)
        Pattern cite = Pattern.compile("//[/!]?\\s*((?:zombie|se\\.krka)\\.[A-Za-z0-9_.$<>]+\\(?)");
        try (Stream<Path> files = Files.walk(repo.resolve("crates"))) {
            for (Path f : files.filter(x -> x.toString().endsWith(".rs")).toList()) {
                Matcher m = cite.matcher(Files.readString(f));
                while (m.find()) {
                    String s = m.group(1).replace('$', '.');
                    ported.add(s.endsWith(".") ? s.substring(0, s.length() - 1) : s);
                    if (s.endsWith("(")) ported.add(s);
                }
            }
        }
        String spec = target, descPart = "";
        int colon = target.indexOf(':');
        if (colon >= 0) {
            spec = target.substring(0, colon);
            descPart = target.substring(colon + 1);
        }
        int dot = spec.lastIndexOf('.');
        String owner = spec.substring(0, dot).replace('.', '/'), name = spec.substring(dot + 1);
        ClassModel cm = cls(owner);
        if (cm == null) throw new IllegalArgumentException("no class " + owner + " in " + jarPath);
        final String dp = descPart;
        List<MethodModel> cands = cm.methods().stream()
            .filter(m -> m.methodName().equalsString(name) && m.methodType().stringValue().contains(dp)).toList();
        if (cands.size() != 1) {
            System.err.println(cands.size() + " candidates; add :<part of the descriptor>:");
            cm.methods().stream().filter(m -> m.methodName().equalsString(name))
                .forEach(m -> System.err.println("  " + m.methodType().stringValue()));
            System.exit(2);
        }
        if (self == null && !cands.get(0).flags().has(AccessFlag.STATIC)) self = owner;
        visit(owner, name, cands.get(0).methodType().stringValue(), 0, false);
        int total = unported.values().stream().mapToInt(Integer::intValue).sum();
        out.append("SUMMARY reached ").append(reached).append(" methods, ").append(portedCount)
            .append(" cited by the port, ").append(unported.size()).append(" not (").append(total).append(" bytecode bytes)\n");
        if (summary)
            unported.entrySet().stream().sorted((x, y) -> y.getValue() - x.getValue())
                .forEach(e -> out.append("  ").append(e.getValue()).append("B ").append(e.getKey()).append('\n'));
        System.out.print(out);
    }
}
