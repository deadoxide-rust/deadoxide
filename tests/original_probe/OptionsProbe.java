import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.stream.Stream;
import zombie.MovingObjectUpdateScheduler;
import zombie.ZomboidFileSystem;
import zombie.config.ConfigOption;
import zombie.core.Core;
import zombie.core.PerformanceSettings;
import zombie.input.JoypadManager;
import zombie.ui.TextManager;
import zombie.ui.UIFont;

/** Oracle probe (tools/oracle.sh options): the ORIGINAL zombie.core.Core.loadOptions (with the saveOptions it ends
 * with) over each case file of tests/options_cases (an options.ini written by hand: see its README). Per case, in a
 * fresh scratch cache dir: the case's text becomes `<cache>/options.ini`; a case named `*.saves.ini` also gets the
 * old game-mode folders Sandbox (with a file) and Survival (empty) for handleNewSaveFolderFormat. (No case runs
 * without an options.ini: initOptionsINI asks GLFW for the display modes and copies the game's mods folder.) A new Core per case; the statics loadOptions writes (Core.width/height,
 * PerformanceSettings, MovingObjectUpdateScheduler, TextManager.currentCodeFont, JoypadManager's active controllers)
 * are set back to their initialisers before each case. Printed: the return value, what loadOptions printed on
 * System.out (only the "LightingFPS set to" lines: DebugLog's lines carry the scratch path), Core's loadedOptions,
 * version, width, height, the PerformanceSettings values, iPerfSkybox/iPerfPuddles/perfReflections, the offscreen
 * buffer's autoZoom, the active controllers in set order, the scheduler, the code font, every option (`options` then
 * `fakeOptions`) as `type name=value`, the options.ini written back (line by line, CR shown as \r), and the files
 * under the cache dir.
 * Args: <scratch base dir> <cases dir>; run from the game root. */
public class OptionsProbe {
    static Object field(Object o, Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void setStatic(Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(null, v);
    }

    static void deleteTree(Path p) throws Exception {
        if (!Files.exists(p)) return;
        try (Stream<Path> s = Files.walk(p)) {
            List<Path> l = new ArrayList<>(s.toList());
            l.sort(Comparator.reverseOrder());
            for (Path q : l) Files.delete(q);
        }
    }

    @SuppressWarnings("unchecked")
    public static void main(String[] a) throws Exception {
        Path base = Path.of(a[0]);
        File[] cases = new File(a[1]).listFiles((d, n) -> n.endsWith(".ini"));
        Arrays.sort(cases, Comparator.comparing(File::getName));
        StringBuilder out = new StringBuilder();
        PrintStream realOut = System.out;
        for (File c : cases) {
            String name = c.getName();
            Path dir = base.resolve(name.substring(0, name.length() - 4)).toAbsolutePath();
            deleteTree(dir);
            Files.createDirectories(dir);
            Files.copy(c.toPath(), dir.resolve("options.ini"));
            if (name.endsWith(".saves.ini")) {
                Files.createDirectories(dir.resolve("Sandbox").resolve("world1"));
                Files.writeString(dir.resolve("Sandbox").resolve("world1").resolve("map_ver.bin"), "x");
                Files.createDirectories(dir.resolve("Survival"));
            }
            ZomboidFileSystem.instance.setCacheDir(dir.toString());
            Core.width = 1280;
            Core.height = 720;
            PerformanceSettings.setLockFPS(60);
            PerformanceSettings.instance.setFramerateUncapped(false);
            PerformanceSettings.waterQuality = 0;
            PerformanceSettings.puddlesQuality = 0;
            PerformanceSettings.lightingFps = 15;
            PerformanceSettings.fogQuality = 0;
            PerformanceSettings.viewConeOpacity = 3;
            MovingObjectUpdateScheduler.instance.setEnabled(true);
            TextManager.instance.currentCodeFont = UIFont.CodeSmall;
            JoypadManager.instance.activeControllerGuids.clear();
            Core core = new Core();
            ByteArrayOutputStream buf = new ByteArrayOutputStream();
            System.setOut(new PrintStream(buf, true, StandardCharsets.UTF_8));
            boolean r;
            String thrown = null;
            try {
                r = core.loadOptions();
            } catch (Throwable e) {
                r = false;
                thrown = e.getClass().getName();
            } finally {
                System.setOut(realOut);
            }
            out.append("CASE ").append(name).append('\n');
            out.append("RETURN ").append(r).append(thrown == null ? "" : " THREW " + thrown).append('\n');
            for (String line : buf.toString(StandardCharsets.UTF_8).split("\n")) {
                if (line.startsWith("LightingFPS")) out.append("OUT ").append(line).append('\n');
            }
            out.append("LOADED ").append(field(core, Core.class, "loadedOptions")).append(" VERSION ").append(core.version)
                .append(" WIDTH ").append(Core.width).append(" HEIGHT ").append(Core.height).append('\n');
            out.append("PERF fog ").append(PerformanceSettings.fogQuality).append(" viewCone ").append(PerformanceSettings.viewConeOpacity)
                .append(" lock ").append(PerformanceSettings.getLockFPS()).append(" uncapped ").append(PerformanceSettings.instance.isFramerateUncapped())
                .append(" water ").append(PerformanceSettings.waterQuality).append(" puddles ").append(PerformanceSettings.puddlesQuality)
                .append(" lighting ").append(PerformanceSettings.lightingFps).append('\n');
            out.append("CORE skybox ").append(field(core, Core.class, "iPerfSkybox")).append(" puddles ").append(field(core, Core.class, "iPerfPuddles"))
                .append(" reflections ").append(field(core, Core.class, "perfReflections")).append('\n');
            boolean[] az = core.offscreenBuffer.autoZoom;
            out.append("AUTOZOOM ").append(az[0]).append(' ').append(az[1]).append(' ').append(az[2]).append(' ').append(az[3]).append('\n');
            out.append("GUIDS ").append(String.join("|", JoypadManager.instance.activeControllerGuids)).append('\n');
            out.append("TIERED ").append(MovingObjectUpdateScheduler.instance.isEnabled()).append('\n');
            out.append("CODEFONT ").append(TextManager.instance.currentCodeFont.name()).append('\n');
            List<ConfigOption> all = new ArrayList<>((List<ConfigOption>) field(core, Core.class, "options"));
            all.addAll((List<ConfigOption>) field(core, Core.class, "fakeOptions"));
            for (ConfigOption o : all) out.append("O ").append(o.getType()).append(' ').append(o.getName()).append('=').append(o.getValueAsString()).append('\n');
            Path ini = dir.resolve("options.ini");
            if (Files.exists(ini)) {
                String text = new String(Files.readAllBytes(ini), StandardCharsets.UTF_8);
                out.append("FILE ").append(text.length()).append(" chars\n");
                for (String line : text.split("\n", -1)) out.append("F ").append(line.replace("\r", "\\r")).append('\n');
            } else {
                out.append("FILE none\n");
            }
            // sorted as Strings with '/' (Path's own order is case-insensitive on Windows)
            List<String> files = new ArrayList<>();
            try (Stream<Path> s = Files.walk(dir)) {
                for (Path p : s.toList()) {
                    if (p.equals(dir)) continue;
                    files.add(dir.relativize(p).toString().replace('\\', '/') + (Files.isDirectory(p) ? "/" : ""));
                }
            }
            files.sort(null);
            for (String f : files) out.append("D ").append(f).append('\n');
        }
        realOut.print(out);
        realOut.flush();
    }
}
