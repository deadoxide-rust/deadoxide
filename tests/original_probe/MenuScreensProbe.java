import java.io.PrintStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import zombie.core.SpriteRenderer;
import zombie.core.sprite.SpriteRenderState;

/** Oracle probe (tools/oracle.sh menuscreens): MenuInputProbe's run (the main menu LuaGameProbe builds, then frames
 * with the mouse and keyboard through GameKeyboard.update, UIManager.update, SpriteRenderer.prePopulating and
 * UIManager.render, 1100 ms of wall clock apart) over the script of a file, to open the main menu's screens one after
 * the other. Script lines: `x y left key dump` (UI pixels, left button 0/1, the one LWJGL key held or 0, dump 0/1);
 * `#` starts a comment; `file`, `dir` and `mtime` lines (SaveInfoProbe's escapes) seed the scratch cache before the
 * menu is built, a save for the load screen. Prints per frame its sprite counts; a frame with dump 1 also prints all its TextureDraws in
 * MenuDrawProbe's format, under `DUMP <frame>`.
 * Args: <scratch cache dir> <script file> <dir>... ; run from the game root with GlChecksAgent. */
public class MenuScreensProbe {
    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        List<int[]> script = new ArrayList<>();
        for (String line : Files.readAllLines(Path.of(a[1]))) {
            int h = line.indexOf('#');
            if (h >= 0) line = line.substring(0, h);
            line = line.trim();
            if (line.isEmpty()) continue;
            String[] p = line.split("\\s+");
            // seeds of the scratch cache, written before the menu is built: `file <path> <bytes>`, `dir <path>`,
            // `mtime <path> <millis>` (SaveInfoProbe's escapes; paths relative to the cache)
            if (p[0].equals("file")) {
                Path path = Path.of(a[0], p[1]);
                Files.createDirectories(path.getParent());
                Files.write(path, SaveInfoProbe.unescape(p[2]));
                continue;
            }
            if (p[0].equals("dir")) {
                Files.createDirectories(Path.of(a[0], p[1]));
                continue;
            }
            if (p[0].equals("mtime")) {
                new java.io.File(a[0], p[1]).setLastModified(Long.parseLong(p[2]));
                continue;
            }
            script.add(new int[]{Integer.parseInt(p[0]), Integer.parseInt(p[1]), Integer.parseInt(p[2]), Integer.parseInt(p[3]), Integer.parseInt(p[4])});
        }
        String[] rest = new String[a.length - 1];
        rest[0] = a[0];
        System.arraycopy(a, 2, rest, 1, a.length - 2);
        LuaGameProbe.init(rest);
        LuaGameProbe.clock();
        LuaBootProbe.events(LuaGameProbe::enter);
        StringBuilder sb = new StringBuilder();
        Class<?> mouse = zombie.input.Mouse.class;
        Object kcache = LuaLoadEnvProbe.field(null, zombie.input.GameKeyboard.class, "s_keyboardStateCache");
        Object[] kstates = (Object[]) LuaLoadEnvProbe.field(kcache, kcache.getClass(), "states");
        Object cache = LuaLoadEnvProbe.field(null, mouse, "s_mouseStateCache");
        for (Object ms : (Object[]) LuaLoadEnvProbe.field(cache, cache.getClass(), "states")) {
            java.lang.reflect.Field c = ms.getClass().getDeclaredField("isCreated");
            java.lang.reflect.Field b = ms.getClass().getDeclaredField("buttonDownStates");
            c.setAccessible(true);
            b.setAccessible(true);
            c.setBoolean(ms, true);
            b.set(ms, new boolean[8]);
        }
        for (int f = 0; f < script.size(); f++) {
            int[] s = script.get(f);
            LuaGameProbe.step("frame " + f, () -> {
                if (zombie.input.Mouse.buttonDownStates == null) zombie.input.Mouse.buttonDownStates = new boolean[8];
                if (zombie.input.Mouse.buttonPrevStates == null) zombie.input.Mouse.buttonPrevStates = new boolean[8];
                boolean[] down = zombie.input.Mouse.buttonDownStates;
                boolean[] prev = zombie.input.Mouse.buttonPrevStates;
                System.arraycopy(down, 0, prev, 0, down.length);
                java.util.Arrays.fill(down, false);
                down[0] = s[2] != 0;
                java.lang.reflect.Field fx = mouse.getDeclaredField("x");
                java.lang.reflect.Field fy = mouse.getDeclaredField("y");
                fx.setAccessible(true);
                fy.setAccessible(true);
                fx.setInt(null, s[0]);
                fy.setInt(null, s[1]);
                for (Object ks : kstates) {
                    java.lang.reflect.Field c = ks.getClass().getDeclaredField("isCreated");
                    java.lang.reflect.Field k = ks.getClass().getDeclaredField("keyDownStates");
                    c.setAccessible(true);
                    k.setAccessible(true);
                    c.setBoolean(ks, true);
                    boolean[] keys = new boolean[256];
                    if (s[3] != 0) keys[s[3]] = true;
                    k.set(ks, keys);
                }
                zombie.input.GameKeyboard.update();
                zombie.ui.UIManager.update();
                SpriteRenderer.instance.prePopulating();
                zombie.ui.UIManager.render();
            });
            SpriteRenderState st = SpriteRenderer.instance.states.getPopulating();
            sb.append("FRAME ").append(f).append(' ').append(st.stateUi.numSprites).append(' ').append(st.numSprites).append('\n');
            if (s[4] != 0) {
                sb.append("DUMP ").append(f).append('\n');
                MenuDrawProbe.dump(sb, "ui", st.stateUi);
                MenuDrawProbe.dump(sb, "main", st);
            }
            if (f + 1 < script.size()) Thread.sleep(1100);
        }
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
