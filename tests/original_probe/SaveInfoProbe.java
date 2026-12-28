import java.io.File;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.sql.Connection;
import java.sql.Statement;
import java.util.List;
import se.krka.kahlua.vm.KahluaTable;
import zombie.Lua.LuaManager;
import zombie.ZomboidFileSystem;
import zombie.core.Core;
import zombie.modding.ActiveMods;
import zombie.util.PZSQLUtils;

/** Oracle probe (tools/oracle.sh saveinfo): the ORIGINAL LuaManager.GlobalObject.getSaveInfo and
 * checkSavePlayerExists (what the menu's Continue reads) over the saves of tests/saveinfo_cases.txt, made under
 * <scratch>/java. Compared with `pz-dump saveinfo`. Args: <scratch dir> <case file>; run from the game root. */
public class SaveInfoProbe {
    static final StringBuilder sb = new StringBuilder();

    static String p(Object o) {
        if (o == null) return "nil";
        String s = o.toString();
        StringBuilder b = new StringBuilder("\"");
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c >= 0x20 && c < 0x7f && c != '"' && c != '\\') b.append(c);
            else b.append(String.format("\\u%04x", (int) c));
        }
        return b.append('"').toString();
    }

    static String list(List<String> l) {
        StringBuilder b = new StringBuilder("[");
        for (String s : l) {
            if (b.length() > 1) b.append(", ");
            b.append(p(s));
        }
        return b.append(']').toString();
    }

    static byte[] unescape(String s) {
        java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '\\' && i + 1 < s.length()) {
                char e = s.charAt(++i);
                switch (e) {
                    case 'n' -> out.write('\n');
                    case 'r' -> out.write('\r');
                    case 'x' -> { out.write(Integer.parseInt(s.substring(i + 1, i + 3), 16)); i += 2; }
                    default -> out.write(e);
                }
            } else {
                out.write(c);
            }
        }
        return out.toByteArray();
    }

    static void info(String saveDir) {
        KahluaTable t = LuaManager.GlobalObject.getSaveInfo(saveDir);
        sb.append("info ").append(p(saveDir)).append('\n');
        for (String key : new String[] {"lastPlayed", "saveDir", "saveName", "gameMode", "mapName", "difficulty"}) {
            sb.append(' ').append(key).append(' ').append(p(t.rawget(key))).append('\n');
        }
        Double version = (Double) t.rawget("worldVersion");
        sb.append(" worldVersion ").append(version == null ? "nil" : Integer.toString(version.intValue())).append('\n');
        ActiveMods mods = (ActiveMods) t.rawget("activeMods");
        sb.append(" activeMods ").append(mods == null ? "nil" : list(mods.getMods()) + " " + list(mods.getMapOrder())).append('\n');
        sb.append(" playerAlive ").append(t.rawget("playerAlive")).append('\n');
        KahluaTable players = (KahluaTable) t.rawget("players");
        for (int i = 1; players.rawget(i) != null; i++) {
            KahluaTable pl = (KahluaTable) players.rawget(i);
            sb.append(" player ").append(((Double) pl.rawget("sqlID")).intValue()).append(' ').append(p(pl.rawget("name")))
                .append(' ').append(pl.rawget("isDead")).append('\n');
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        new File(a[0] + "/java").mkdirs();
        ZomboidFileSystem.instance.setCacheDir(a[0] + "/java");
        ZomboidFileSystem.instance.init();
        // 42.23: RandStandard builds its generator in its constructor (no init())
        String cache = ZomboidFileSystem.instance.getCacheDir();
        for (String l : Files.readAllLines(Paths.get(a[1]), StandardCharsets.UTF_8)) {
            if (l.isEmpty() || l.startsWith("#")) continue;
            String[] f = l.split("\t", -1);
            switch (f[0]) {
                case "file" -> {
                    Path path = Paths.get(cache, f[1]);
                    Files.createDirectories(path.getParent());
                    Files.write(path, unescape(f[2]));
                }
                case "dir" -> Files.createDirectories(Paths.get(cache, f[1]));
                case "sql" -> {
                    try (Connection c = PZSQLUtils.getConnection(Paths.get(cache, f[1]).toString());
                         Statement s = c.createStatement()) {
                        s.execute(f[2]);
                    }
                }
                case "mtime" -> new File(cache, f[1]).setLastModified(Long.parseLong(f[2]));
                case "info" -> info(f[1]);
                case "alive" -> {
                    Core.getInstance().setGameMode(f[1]);
                    Core.gameSaveWorld(f[2]);
                    sb.append("alive ").append(LuaManager.GlobalObject.checkSavePlayerExists()).append('\n');
                }
                default -> throw new IllegalArgumentException(l);
            }
        }
        out.print(sb);
        out.flush();
        System.exit(0);
    }
}
