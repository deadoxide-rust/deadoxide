import java.io.PrintStream;
import java.util.TreeMap;
import java.util.TreeSet;
import zombie.Lua.LuaManager;
import zombie.ZomboidFileSystem;

/**
 * luasupers: what the global `instanceof` answers for each class Lua can hold: per class with a metatable, the names
 * of LuaJavaClassExposer.typeMap (besides its own) whose class it can be assigned to.
 */
public final class LuaSupersProbe {
    public static void main(String[] a) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir(a[0]);
        ZomboidFileSystem.instance.init();
        LuaManager.init();
        var rows = new TreeMap<String, String>();
        var types = LuaManager.exposer.typeMap;
        var it = ((se.krka.kahlua.vm.KahluaTable) LuaManager.env.rawget("__classmetatables")).iterator();
        while (it.advance()) {
            if (!(it.getKey() instanceof Class<?> c)) continue;
            var names = new TreeSet<String>();
            types.forEach((name, type) -> {
                if (type != c && type.isAssignableFrom(c)) names.add(name);
            });
            if (!names.isEmpty()) rows.put(c.getName(), String.join(" ", names));
        }
        var sb = new StringBuilder();
        rows.forEach((c, names) -> sb.append(c).append(' ').append(names).append('\n'));
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
