import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.HashMap;
import java.util.TreeSet;
import zombie.ZomboidFileSystem;
import zombie.core.Languages;
import zombie.core.Translator;
import zombie.core.textures.Texture;
import zombie.gameStates.ChooseGameInfo;

/** Oracle probe (tools/oracle.sh choosegameinfo): the ORIGINAL ChooseGameInfo standalone, cache dir <scratch>/java,
 * over the commands of tests/choosegameinfo_cases.txt: `vanilla` (getMapDetails of every folder of media/maps and
 * media/maps/challengemaps), `map D`, `mapset D` (every Map setter), `cached`, `reset`, `load IDS`, `mod ID` (every
 * Mod getter), `modset ID` (every Mod setter), `tex ID` / `notex ID` (getTexture / setTexture(null)), `origin`.
 * Headless, `Texture.getSharedTexture` of a file gives null and `getWhite` aborts the JVM (no GL context), so `put NAME`
 * / `fail NAME` place a texture without pixels (state READY / FAILURE) in `Texture.s_sharedTextureTable`, and
 * `Texture.white` is set beforehand; `pz-dump`'s host answers the same.
 * Compared with `pz-dump choosegameinfo`. Args: <scratch dir> <command file>; run from the game root. */
public class ChooseGameInfoProbe {
    static final StringBuilder sb = new StringBuilder();
    static String cache;
    static String base;

    static void line(String s) {
        sb.append(s).append('\n');
    }

    static String p(String s) {
        if (s == null) return "null";
        s = s.replace(cache, "$S").replace(base, "$G");
        StringBuilder b = new StringBuilder("\"");
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c >= 0x20 && c < 0x7f && c != '"' && c != '\\') b.append(c);
            else b.append(String.format("\\u%04x", (int) c));
        }
        return b.append('"').toString();
    }

    static String list(Collection<String> l) {
        if (l == null) return "null";
        StringBuilder b = new StringBuilder("[");
        for (String s : l) {
            if (b.length() > 1) b.append(", ");
            b.append(p(s));
        }
        return b.append(']').toString();
    }

    static String tex(Texture t) {
        return t == null ? "null" : p(t.getName());
    }

    static byte[] unescape(String s) {
        java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '\\' && i + 1 < s.length()) {
                char e = s.charAt(++i);
                switch (e) {
                    case 'n' -> out.write('\n');
                    case 't' -> out.write('\t');
                    case 'r' -> out.write('\r');
                    case '\\' -> out.write('\\');
                    case 'x' -> { out.write(Integer.parseInt(s.substring(i + 1, i + 3), 16)); i += 2; }
                    case 'u' -> { utf8(out, (char) Integer.parseInt(s.substring(i + 1, i + 5), 16)); i += 4; }
                    default -> { out.write('\\'); utf8(out, e); }
                }
            } else {
                utf8(out, c);
            }
        }
        return out.toByteArray();
    }

    static void utf8(java.io.ByteArrayOutputStream out, char c) {
        if (c < 0x80) out.write(c);
        else if (c < 0x800) { out.write(0xc0 | (c >> 6)); out.write(0x80 | (c & 0x3f)); }
        else { out.write(0xe0 | (c >> 12)); out.write(0x80 | ((c >> 6) & 0x3f)); out.write(0x80 | (c & 0x3f)); }
    }

    static void map(String dir) {
        ChooseGameInfo.Map m = ChooseGameInfo.getMapDetails(dir);
        if (m == null) {
            line("MAP " + p(dir) + " -> null");
            return;
        }
        line("MAP " + p(dir));
        line(" dir " + p(m.getDirectory()));
        line(" title " + p(m.getTitle()));
        line(" lots " + list(m.getLotDirectories()));
        line(" thumb " + tex(m.getThumbnail()) + " worldmap " + tex(m.getWorldmap()));
        line(" pyramid " + p(m.getSpawnSelectImagePyramid()));
        line(" zoom " + Float.floatToIntBits(m.getZoomX()) + " " + Float.floatToIntBits(m.getZoomY()) + " " + Float.floatToIntBits(m.getZoomS()));
        line(" demoVideo " + p(m.getDemoVideo()) + " mode " + p(m.getOnlyForGameMode() == null ? null : m.getOnlyForGameMode().toString()));
        line(" desc " + p(m.getDescription()));
        line(" fixed2x " + m.isFixed2x());
    }

    static void mod(String id) {
        ChooseGameInfo.Mod m = ChooseGameInfo.getModDetails(id);
        if (m == null) {
            line("MOD " + p(id) + " -> null");
            return;
        }
        line("MOD " + p(id));
        line(" dir " + p(m.getDir()) + " common " + p(m.getCommonDir()) + " version " + p(m.getVersionDir()));
        line(" name " + p(m.getName()) + " id " + p(m.getId()) + " desc " + p(m.getDescription()));
        String posters = "";
        for (int i = -1; i <= m.getPosterCount(); i++) posters += " " + p(m.getPoster(i));
        line(" posters " + m.getPosterCount() + posters);
        line(" require " + list(m.getRequire()) + " incompatible " + list(m.getIncompatible()));
        line(" loadAfter " + list(m.getLoadAfter()) + " loadBefore " + list(m.getLoadBefore()));
        line(" url " + p(m.getUrl()) + " author " + p(m.getAuthor()) + " modVersion " + p(m.getModVersion()));
        line(" icon " + p(m.getIcon()) + " category " + p(m.getCategory()));
        line(" versionMin " + p(m.getVersionMin() == null ? null : m.getVersionMin().toString())
            + " versionMax " + p(m.getVersionMax() == null ? null : m.getVersionMax().toString()));
        String packs = "";
        for (ChooseGameInfo.PackFile f : m.getPacks()) packs += " " + p(f.name) + ":" + f.flags;
        String defs = "";
        for (ChooseGameInfo.TileDef d : m.getTileDefs()) defs += " " + p(d.name) + ":" + d.fileNumber;
        line(" packs" + packs + " tileDefs" + defs);
        line(" source " + p(m.getSource()) + " workshop " + p(m.getWorkshopID()) + " available " + m.isAvailable());
    }

    static sun.misc.Unsafe unsafe;

    static Field field(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    static Texture fake(String name, String state) throws Exception {
        Texture t = (Texture) unsafe.allocateInstance(Texture.class);
        field(Texture.class, "name").set(t, name);
        Class<?> priv = Class.forName("zombie.asset.Asset$PRIVATE");
        Object p = unsafe.allocateInstance(priv);
        Class<?> states = Class.forName("zombie.asset.Asset$State");
        for (Object s : states.getEnumConstants()) {
            if (s.toString().equals(state)) field(priv, "currentState").set(p, s);
        }
        field(zombie.asset.Asset.class, "priv").set(t, p);
        return t;
    }

    static ArrayList<String> two(String a, String b) {
        return new ArrayList<>(Arrays.asList(a, b));
    }

    static void run(String cmd, String a1) throws Exception {
        switch (cmd) {
            case "lang" -> Translator.setLanguage(Languages.instance.getByName(a1));
            case "map" -> map(a1);
            case "put", "fail" -> {
                String name = a1.replace("$G", base);
                ((HashMap<String, Texture>) field(Texture.class, "s_sharedTextureTable").get(null))
                    .put(name, fake(name, cmd.equals("put") ? "READY" : "FAILURE"));
            }
            case "vanilla" -> {
                for (String sub : new String[]{"", "challengemaps/"}) {
                    String[] names = new File(base + "/media/maps/" + sub).list();
                    Arrays.sort(names);
                    for (String n : names) map(sub + n);
                }
            }
            case "mapset" -> {
                ChooseGameInfo.Map m = ChooseGameInfo.getMapDetails(a1);
                m.setDirectory("d");
                m.setTitle("t");
                m.setWorldmap(m.getThumbnail());
                m.setThumbnail(null);
                m.setZoomX(3.0F);
                m.setZoomY(4.0F);
                m.setZoomS(5.0F);
                m.setDemoVideo("v");
                m.setDescription("x");
                m.setFixed2x(!m.isFixed2x());
            }
            case "cached" -> {
                Field f = ChooseGameInfo.class.getDeclaredField("Maps");
                f.setAccessible(true);
                line("CACHED " + list(new TreeSet<>(((HashMap<String, ?>) f.get(null)).keySet())));
            }
            case "reset" -> ChooseGameInfo.Reset();
            case "load" -> {
                // the folders may have been listed before the crafted mods were written
                ZomboidFileSystem.instance.setModFoldersOrder("mods");
                ZomboidFileSystem.instance.resetModFolders();
                ZomboidFileSystem.instance.loadMods(new ArrayList<>(Arrays.asList(a1.split(","))));
                line("LOAD " + list(ZomboidFileSystem.instance.getModIDs()));
            }
            case "mod" -> mod(a1);
            case "modset" -> {
                ChooseGameInfo.Mod m = ChooseGameInfo.getModDetails(a1);
                m.setName("n");
                m.setDescription("d");
                m.setRequire(two("a", "b"));
                m.setIncompatible(two("c", "d"));
                m.setLoadAfter(two("e", "f"));
                m.setLoadBefore(null);
                m.setAvailable(false);
                m.setUrl("http://example.org");
                m.setUrl("https://projectzomboid.com");
                m.setAuthor("au");
                m.setModVersion("mv");
                m.setIcon("ic");
                m.setCategory("ca");
                m.addPack("pk", 7);
                m.addTileDef("td", 5);
                m.setId("renamed");
            }
            case "tex" -> {
                ChooseGameInfo.Mod m = ChooseGameInfo.getModDetails(a1);
                try {
                    line("TEX " + p(a1) + " " + tex(m.getTexture()));
                } catch (Throwable t) {
                    line("TEX " + p(a1) + " throws");
                }
            }
            case "notex" -> ChooseGameInfo.getModDetails(a1).setTexture(null);
            case "origin" -> {
                ChooseGameInfo.SpawnOrigin o = new ChooseGameInfo.SpawnOrigin(1, -2, 3, 4);
                line("ORIGIN " + o.x + " " + o.y + " " + o.w + " " + o.h);
            }
            default -> throw new IllegalArgumentException("unknown command " + cmd);
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        new File(a[0] + "/java").mkdirs();
        ZomboidFileSystem.instance.setCacheDir(a[0] + "/java");
        ZomboidFileSystem.instance.init();
        Languages.instance.init();
        // 42.23: RandStandard builds its generator in its constructor (no init())
        cache = ZomboidFileSystem.instance.getCacheDir();
        base = ZomboidFileSystem.instance.base.canonicalFile.getPath();
        Field u = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        unsafe = (sun.misc.Unsafe) u.get(null);
        field(Texture.class, "white").set(null, fake("white", "READY"));
        for (String l : Files.readAllLines(Paths.get(a[1]), StandardCharsets.UTF_8)) {
            if (l.isEmpty() || l.startsWith("#")) continue;
            String[] f = l.split("\t", -1);
            if (f[0].equals("file")) {
                Path path = Paths.get(cache, f[1]);
                Files.createDirectories(path.getParent());
                Files.write(path, unescape(f.length > 2 ? f[2] : ""));
            } else if (f[0].equals("dir")) {
                Files.createDirectories(Paths.get(cache, f[1]));
            } else {
                run(f[0], f.length > 1 ? f[1].replace("$S", cache) : "");
            }
        }
        out.print(sb);
        out.flush();
        System.exit(0);
    }
}
