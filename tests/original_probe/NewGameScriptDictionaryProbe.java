import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.Map;
import zombie.ZomboidFileSystem;
import zombie.core.random.RandStandard;
import zombie.scripting.ScriptManager;
import zombie.world.WorldDictionary;

/** WorldDictionary's real item load list, registered by the original ScriptManager.Load. */
public final class NewGameScriptDictionaryProbe extends SaveProbeBase {
    public static void main(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        game = NewGameScriptDictionaryProbe.class.getClassLoader();
        LuaGameProbe.init(new String[]{new File(args[0], "cache").getAbsolutePath(), "shared", "client"});
        Method getItems = WorldDictionary.class.getDeclaredMethod("getItemLoadList");
        getItems.setAccessible(true);
        @SuppressWarnings("unchecked")
        Map<String, ?> items = (Map<String, ?>)getItems.invoke(null);
        Class<?> dc = Class.forName("zombie.world.DictionaryData");
        Constructor<?> ctor = dc.getDeclaredConstructor();
        ctor.setAccessible(true);
        Object data = ctor.newInstance();
        Method reset = dc.getDeclaredMethod("reset");
        reset.setAccessible(true);
        reset.invoke(data);
        for (String name : new String[]{"zombie.world.StringDictionary", "zombie.world.ScriptsDictionary"}) {
            Method m = Class.forName(name).getDeclaredMethod("reset");
            m.setAccessible(true);
            m.invoke(null);
        }
        Method parse = dc.getDeclaredMethod("parseInfoLoadList", Map.class);
        parse.setAccessible(true);
        parse.invoke(data, items);
        ByteBuffer buffer = ByteBuffer.allocate(8 * 1024 * 1024);
        Method save = dc.getDeclaredMethod("saveToByteBuffer", ByteBuffer.class);
        save.setAccessible(true);
        save.invoke(data, buffer);
        byte[] bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        result.println("dictionary scripts " + items.size() + " " + bytes.length + " "
            + java.util.HexFormat.of().formatHex(bytes));
        Method getEntities = WorldDictionary.class.getDeclaredMethod("getEntityLoadList");
        getEntities.setAccessible(true);
        @SuppressWarnings("unchecked")
        Map<String, ?> entities = (Map<String, ?>)getEntities.invoke(null);
        parse.invoke(data, entities);
        buffer.clear();
        save.invoke(data, buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        result.println("dictionary entities " + entities.size() + " " + bytes.length + " "
            + java.util.HexFormat.of().formatHex(bytes));
        zombie.core.Core.getInstance().setGameMode("Sandbox");
        zombie.core.Core.gameSaveWorld("dictionary-scripts");
        new File(ZomboidFileSystem.instance.getCurrentSaveDir()).mkdirs();
        zombie.erosion.ErosionGlobals.Boot(zombie.iso.sprite.IsoSpriteManager.instance);
        Method collect = WorldDictionary.class.getDeclaredMethod("collectObjectNames");
        collect.setAccessible(true);
        collect.invoke(null);
        @SuppressWarnings("unchecked")
        java.util.List<String> names = (java.util.List<String>)get(null, "zombie.world.WorldDictionary", "objNameLoadList");
        Object objects = ctor.newInstance();
        reset.invoke(objects);
        Method parseObjects = dc.getDeclaredMethod("parseObjectNameLoadList", java.util.List.class);
        parseObjects.setAccessible(true);
        parseObjects.invoke(objects, names);
        buffer.clear();
        save.invoke(objects, buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        result.println("dictionary objects " + names.size() + " " + bytes.length + " "
            + java.util.HexFormat.of().formatHex(bytes));
        parseObjects.invoke(data, names);
        buffer.clear();
        save.invoke(data, buffer);
        bytes = java.util.Arrays.copyOf(buffer.array(), buffer.position());
        result.println("dictionary combined " + bytes.length + " "
            + java.util.HexFormat.of().formatHex(bytes));
        // The ORIGINAL full WorldDictionary.init (fresh data: new game), then the files it wrote.
        zombie.world.WorldDictionary.init();
        File dictDir = new File(ZomboidFileSystem.instance.getCurrentSaveDir());
        byte[] full = java.nio.file.Files.readAllBytes(new File(dictDir, "WorldDictionary.bin").toPath());
        result.println("dictionary full " + full.length + " " + java.util.HexFormat.of().formatHex(full));
        // The log carries wall-clock times (a comment and the info record): both are replaced by "T" before hashing.
        for (String f : new String[]{"WorldDictionaryReadable.lua", "WorldDictionaryLog.lua"}) {
            File file = new File(dictDir, f);
            String text = file.exists() ? new String(java.nio.file.Files.readAllBytes(file.toPath()), java.nio.charset.StandardCharsets.UTF_8) : "";
            text = text.replaceAll("-- Time: [^\\r\\n]*", "-- Time: T").replaceAll("timeStamp = \"[^\"]*\"", "timeStamp = \"T\"");
            byte[] bytes8 = text.getBytes(java.nio.charset.StandardCharsets.UTF_8);
            result.println(f + " " + bytes8.length + " " + java.util.HexFormat.of().formatHex(
                java.security.MessageDigest.getInstance("SHA-256").digest(bytes8)));
        }
    }
}
