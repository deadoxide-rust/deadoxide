import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import zombie.ZomboidFileSystem;
import zombie.world.EntityInfo;
import zombie.world.ItemInfo;
import zombie.world.WorldDictionary;

/**
 * The ORIGINAL WorldDictionary.init over a save that has its WorldDictionary.bin, and scripts that differ from it: the
 * save's own file, changed through the original's classes (types taken out, unknown types and mods put in, script
 * versions changed), is written into an isolated save folder and the whole init runs over the installed game's scripts.
 * Prints, per case, the hash of the file that goes in, whether init threw, every file of the folder afterwards (name
 * with its time as T, length, hash) and the text of WorldDictionaryLog.lua, whose clock times are T.
 * Each case has the state of a process that starts: new maps, and the load lists as ScriptManager.Load left them.
 * Args: <scratch dir> <the save's WorldDictionary.bin>
 */
public final class DictionarySavedProbe {
    static final String DATA = "zombie.world.DictionaryData";

    static Field field(Class<?> c, String name) throws Exception {
        for (; c != null; c = c.getSuperclass()) {
            for (Field f : c.getDeclaredFields()) {
                if (f.getName().equals(name)) { f.setAccessible(true); return f; }
            }
        }
        throw new NoSuchFieldException(name);
    }

    @SuppressWarnings("unchecked")
    static <T> T get(Object o, String name) throws Exception { return (T) field(o.getClass(), name).get(o); }

    static void set(Object o, String name, Object v) throws Exception { field(o.getClass(), name).set(o, v); }

    static Object call(Object o, String cls, String name, Class<?>[] types, Object... args) throws Exception {
        Method m = Class.forName(cls).getDeclaredMethod(name, types);
        m.setAccessible(true);
        return m.invoke(o, args);
    }

    static List<Object> registers(String cls) throws Exception {
        Field f = field(Class.forName(cls), "registers");
        return new ArrayList<>((List<?>) f.get(null));
    }

    static Map<String, ItemInfo> itemList;
    static Map<String, EntityInfo> entityList;
    static Map<String, ItemInfo> items = new LinkedHashMap<>();
    static Map<String, EntityInfo> entities = new LinkedHashMap<>();

    /** The dictionaries of a new process, and the load lists before any init used them. */
    static void fresh() throws Exception {
        field(WorldDictionary.class, "data").set(null, null);
        for (Object r : registers("zombie.world.StringDictionary")) {
            set(r, "stringToIdMap", new HashMap<>());
            set(r, "idToStringMap", new HashMap<>());
        }
        for (Object r : registers("zombie.world.ScriptsDictionary")) {
            set(r, "namedMap", new HashMap<>());
            set(r, "idMap", new HashMap<>());
            Map<String, Object> list = get(r, "loadList");
            for (Object info : list.values()) {
                set(info, "registryId", (short) 0);
                set(info, "isLoaded", false);
                set(info, "version", 0L);
            }
        }
        for (Object script : zombie.scripting.ScriptManager.instance.getAllItems()) set(script, "registryId", (short) -1);
        for (Object script : zombie.scripting.ScriptManager.instance.getAllGameEntities()) set(script, "registryId", (short) -1);
        itemList.clear();
        for (var e : items.entrySet()) itemList.put(e.getKey(), e.getValue().copy());
        entityList.clear();
        for (var e : entities.entrySet()) entityList.put(e.getKey(), e.getValue().copy());
    }

    /** The two maps of a kind made again from the infos that stay, in id order. */
    static void refill(Object o, String byId, String byName, String nameField, java.util.function.IntPredicate remove) throws Exception {
        Map<Short, Object> old = get(o, byId);
        Map<Object, Object> ids = new HashMap<>(), names = new HashMap<>();
        for (short id : new TreeSet<>(old.keySet())) {
            if (remove.test(id)) continue;
            ids.put(id, old.get(id));
            names.put(get(old.get(id), nameField), old.get(id));
        }
        set(o, byId, ids);
        set(o, byName, names);
    }

    static void add(Object data, boolean item, String module, String name, String mod, List<String> overrides) throws Exception {
        Object info = item ? new ItemInfo() : new EntityInfo();
        short id = field(data.getClass(), "nextInfoId").getShort(data);
        field(data.getClass(), "nextInfoId").setShort(data, (short) (id + 1));
        set(info, "registryId", id);
        set(info, "moduleName", module);
        set(info, "name", name);
        set(info, "fullType", module + "." + name);
        set(info, "modId", mod);
        set(info, "isModded", !mod.equals("pz-vanilla"));
        set(info, "existsAsVanilla", mod.equals("pz-vanilla"));
        set(info, "modOverrides", overrides);
        Map<Object, Object> ids = get(data, item ? "itemIdToInfoMap" : "entityIdToInfoMap");
        Map<Object, Object> types = get(data, item ? "itemTypeToInfoMap" : "entityTypeToInfoMap");
        ids.put(id, info);
        types.put(module + "." + name, info);
    }

    static void older(Object data) throws Exception {
        refill(data, "itemIdToInfoMap", "itemTypeToInfoMap", "fullType", id -> id % 97 == 5);
        refill(data, "entityIdToInfoMap", "entityTypeToInfoMap", "fullType", id -> id % 41 == 7);
        Map<Byte, String> objects = get(data, "objectIdToNameMap");
        Map<String, Byte> objectIds = get(data, "objectNameToIdMap");
        byte last = Collections.max(objects.keySet());
        objectIds.remove(objects.remove(last));
        for (Object r : registers("zombie.world.ScriptsDictionary")) {
            refill(r, "idMap", "namedMap", "name", id -> id % 13 == 3);
            Map<Short, Object> ids = get(r, "idMap");
            for (short id : ids.keySet())
                if (id % 17 == 2) set(ids.get(id), "version", (long) get(ids.get(id), "version") + 1);
        }
    }

    static void unknown(Object data) throws Exception {
        for (String map : new String[]{"itemIdToInfoMap", "entityIdToInfoMap"}) {
            Map<Short, Object> infos = get(data, map);
            for (short id : infos.keySet()) {
                Object info = infos.get(id);
                if (id % 50 == 1) set(info, "removed", true);
                if (id % 100 == 1) set(info, "obsolete", true);
                if (id % 60 == 4) {
                    set(info, "modId", "other-mod");
                    set(info, "isModded", true);
                    set(info, "modOverrides", new ArrayList<>(List.of("pz-vanilla")));
                }
            }
        }
        add(data, true, "Base", "ZzGone", "pz-vanilla", null);
        add(data, true, "Base", "Zz.Gone", "pz-vanilla", null);
        add(data, true, "NoModule", "Axe", "my-mod", new ArrayList<>(List.of("a", "b")));
        add(data, false, "Base", "ZzGoneEntity", "é", new ArrayList<>(List.of("my-mod")));
        Map<Integer, String> sprites = get(data, "spriteIdToNameMap");
        Map<String, Integer> spriteIds = get(data, "spriteNameToIdMap");
        sprites.put(3, "x"); spriteIds.put("x", 3);
        sprites.put(70000, "y_é"); spriteIds.put("y_é", 70000);
        set(data, "nextSpriteNameId", 70001);
        Object generic = registers("zombie.world.StringDictionary").get(0);
        Constructor<?> c = Class.forName("zombie.world.DictionaryStringInfo").getDeclaredConstructor();
        c.setAccessible(true);
        Object s = c.newInstance();
        set(s, "string", "Base.foo");
        set(s, "isLoaded", true);
        Map<Object, Object> names = get(generic, "stringToIdMap"), ids = get(generic, "idToStringMap");
        names.put("Base.foo", s);
        ids.put((short) 0, s);
        set(generic, "nextId", (short) 1);
    }

    static String sha(byte[] b) throws Exception {
        return HexFormat.of().formatHex(java.security.MessageDigest.getInstance("SHA-256").digest(b));
    }

    static void delete(File f) {
        File[] l = f.listFiles();
        if (l != null) for (File c : l) delete(c);
        f.delete();
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        LuaGameProbe.init(new String[]{new File(args[0], "cache").getAbsolutePath(), "shared", "client"});
        Method m = WorldDictionary.class.getDeclaredMethod("getItemLoadList");
        m.setAccessible(true);
        itemList = (Map<String, ItemInfo>) m.invoke(null);
        m = WorldDictionary.class.getDeclaredMethod("getEntityLoadList");
        m.setAccessible(true);
        entityList = (Map<String, EntityInfo>) m.invoke(null);
        for (var e : itemList.entrySet()) items.put(e.getKey(), e.getValue().copy());
        for (var e : entityList.entrySet()) entities.put(e.getKey(), e.getValue().copy());
        zombie.core.Core.getInstance().setGameMode("Sandbox");
        zombie.core.Core.gameSaveWorld("dictionary-saved");
        zombie.erosion.ErosionGlobals.Boot(zombie.iso.sprite.IsoSpriteManager.instance);
        WorldDictionary.setIsNewGame(false);
        File dir = new File(ZomboidFileSystem.instance.getCurrentSaveDir());
        byte[] saved = Files.readAllBytes(Path.of(args[1]));
        StringBuilder out = new StringBuilder();
        for (String name : new String[]{"same", "older", "unknown", "twice", "full", "cut"}) {
            fresh();
            Constructor<?> c = Class.forName(DATA).getDeclaredConstructor();
            c.setAccessible(true);
            Object data = c.newInstance();
            call(data, DATA, "loadFromByteBuffer", new Class<?>[]{ByteBuffer.class}, ByteBuffer.wrap(saved));
            if (name.equals("older") || name.equals("full")) older(data);
            if (name.equals("unknown")) unknown(data);
            // Base.Base.Axe finds the script Base.Axe, which has its id already
            if (name.equals("twice")) add(data, true, "Base", "Base.Axe", "my-mod", null);
            if (name.equals("full")) set(data, "nextInfoId", (short) 32765);
            ByteBuffer buffer = ByteBuffer.allocate(8 << 20);
            call(data, DATA, "saveToByteBuffer", new Class<?>[]{ByteBuffer.class}, buffer);
            byte[] in = Arrays.copyOf(buffer.array(), buffer.position());
            if (name.equals("cut")) in = Arrays.copyOf(in, 5000);
            delete(dir);
            dir.mkdirs();
            Files.write(dir.toPath().resolve("WorldDictionary.bin"), in);
            fresh();
            boolean threw = false;
            try { WorldDictionary.init(); } catch (Exception e) { threw = true; }
            out.append("case ").append(name).append(' ').append(in.length).append(' ').append(sha(in)).append(" threw ").append(threw).append('\n');
            List<String> files = new ArrayList<>();
            try (var walk = Files.walk(dir.toPath())) {
                for (Path p : (Iterable<Path>) walk.filter(Files::isRegularFile)::iterator) {
                    String file = dir.toPath().relativize(p).toString().replace('\\', '/').replaceAll("_[0-9]+", "_T");
                    byte[] b = Files.readAllBytes(p);
                    if (file.endsWith("Log.lua")) {
                        String text = new String(b, StandardCharsets.UTF_8).replaceAll("-- Time: [^\\r\\n]*", "-- Time: T")
                            .replaceAll("timeStamp = \"[^\"]*\"", "timeStamp = \"T\"");
                        b = text.getBytes(StandardCharsets.UTF_8);
                        if (!file.contains("/")) out.append(text);
                    }
                    files.add(file + " " + b.length + " " + sha(b));
                }
            }
            Collections.sort(files);
            for (String f : files) out.append(f).append('\n');
        }
        result.write(out.toString().getBytes(StandardCharsets.UTF_8));
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
