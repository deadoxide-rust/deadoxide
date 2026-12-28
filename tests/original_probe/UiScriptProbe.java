import java.io.PrintStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import org.lwjglx.input.KeyCodes;
import org.lwjglx.input.Keyboard;
import zombie.Lua.LuaManager;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.sprite.SpriteRenderState;
import zombie.input.GameKeyboard;
import zombie.input.Mouse;

/** Oracle probe (tools/oracle.sh textentry, printmedia): the main menu LuaGameProbe builds, then a script file that
 * runs Lua over it and plays frames as MenuScreensProbe does, each followed by Core.updateKeyboard as
 * Core.DoFrameReady does, 1100 ms of wall clock apart. Script lines (`#` starts a comment line):
 *   `lua <code>`: the chunk's results, tostring'ed, or its error, as `LUA <values>`;
 *   `frame <x> <y> <left 0/1> <wheel> <dump 0/1> [event]...`: an event is `+<n>` / `-<n>` (the LWJGL key goes down,
 *   up; it stays held between frames), `*<n>` (a repeat of it) or `=<text>` (typed characters, `_` for a space).
 * Prints, with dump 1, a frame's TextureDraws in MenuDrawProbe's format, without their numbers and the fields their
 * type leaves as the slot's last user did. The text AtomUI draws
 * under SDFShader prints as `TEXT <uniforms>` and a `GLYPH <corners> <colour>` each: the port queues a text as one
 * entry. The shader cannot compile without a window: its program and uniform numbers are made up here.
 * Args: <scratch cache dir> <script file> <dir>... ; run from the game root with GlChecksAgent. */
public class UiScriptProbe {
    static Object field(Object o, String name) throws Exception {
        java.lang.reflect.Field f = o.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void set(Object o, Class<?> c, String name, Object value) throws Exception {
        java.lang.reflect.Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, value);
    }

    static String lua(String code) throws Exception {
        se.krka.kahlua.vm.LuaClosure f = se.krka.kahlua.luaj.compiler.LuaCompiler.loadstring(code, "script", LuaManager.env);
        Object[] r = LuaManager.thread.pcall(f, new Object[0]);
        StringBuilder sb = new StringBuilder("LUA");
        for (int i = 0; i < r.length; i++) {
            if (i == 0 && Boolean.TRUE.equals(r[0])) continue;
            if (i > 1 && !Boolean.TRUE.equals(r[0])) break; // the stack trace
            sb.append(' ').append(se.krka.kahlua.vm.KahluaUtil.tostring(r[i], LuaManager.thread));
        }
        return sb.append('\n').toString();
    }

    static final int SDF = 7777;

    /** TextManager.sdfShader as a compile would leave it */
    static void sdfShader() throws Exception {
        Object shader = zombie.ui.TextManager.sdfShader;
        try {
            zombie.ui.TextManager.sdfShader.getID(); // makes shaderProgramSpecific; its compile fails
        } catch (RuntimeException e) { }
        Object program = zombie.core.opengl.ShaderProgram.createShaderProgram("sdf", false, false, false);
        set(program, program.getClass(), "shaderId", SDF);
        set(program, program.getClass(), "compileFailed", true);
        java.lang.reflect.Field f = zombie.core.opengl.Shader.class.getDeclaredField("shaderProgramSpecific");
        f.setAccessible(true);
        set(f.get(shader), f.get(shader).getClass(), "shaderProgram", program);
        set(shader, zombie.core.opengl.Shader.class, "shaderProgramInitialized", true);
        String[] uniforms = {"sdfThreshold", "sdfShadow", "sdfOutlineThick", "sdfOutlineColor"};
        for (int i = 0; i < 4; i++) set(shader, shader.getClass(), uniforms[i], i);
    }

    /** Every item's clothing XML, read at once as the port does: the file queue stays behind textures that need a window */
    static void clothing() throws Exception {
        var manager = zombie.core.skinnedmodel.population.ClothingItemAssetManager.instance;
        var done = manager.getClass().getDeclaredMethod("onFileTaskFinished", zombie.core.skinnedmodel.population.ClothingItem.class, Object.class);
        done.setAccessible(true);
        var fs = zombie.GameWindow.fileSystem;
        for (zombie.scripting.objects.Item item : zombie.scripting.ScriptManager.instance.getAllItems()) {
            var asset = item.getClothingItemAsset();
            if (asset == null || asset.isReady()) continue;
            var task = new zombie.asset.FileTask_ParseXML(zombie.core.skinnedmodel.population.ClothingItemXML.class, asset.getPath().getPath(), r -> { }, fs);
            done.invoke(manager, asset, task.call());
        }
    }

    static void hex(StringBuilder sb, float... values) {
        for (float v : values) sb.append(' ').append(Integer.toHexString(Float.floatToRawIntBits(v)));
    }

    static void dump(StringBuilder sb, String list, zombie.core.sprite.GenericSpriteRenderState s) {
        float[] uniforms = new float[7];
        boolean text = false;
        boolean head = false;
        for (int i = 0; i < s.numSprites; i++) {
            zombie.core.textures.TextureDraw d = s.sprite[i];
            String type = d.type.toString();
            if (type.equals("ShaderUpdate") && d.a == SDF) {
                uniforms[d.b] = d.u0;
                if (d.b == 3) {
                    uniforms[4] = d.u1;
                    uniforms[5] = d.u2;
                    uniforms[6] = d.u3;
                }
            } else if (type.equals("StartShader") && (d.a == SDF || text)) {
                text = d.a == SDF;
                head = text;
            } else if (text) {
                if (head) hex(sb.append("TEXT ").append(list), uniforms);
                if (head) sb.append('\n');
                head = false;
                hex(sb.append("GLYPH"), d.x0, d.y0, d.x1, d.y1, d.x2, d.y2, d.x3, d.y3);
                sb.append(' ').append(Integer.toHexString(d.col0)).append('\n');
            } else {
                sb.append("DRAW ").append(list).append(' ').append(type).append(' ').append(d.tex == null || !type.equals("glDraw") ? "-" : d.tex.getName());
                int[] ints = {d.col0, d.col1, d.col2, d.col3};
                if (type.equals("glDraw")) {
                    hex(sb, d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3, d.u0, d.u1, d.u2, d.u3, d.v0, d.v1, d.v2, d.v3);
                } else {
                    ints = switch (type) {
                        case "glEnable", "glDisable", "glClear", "glStencilMask", "glAlphaFunc" -> new int[]{d.a};
                        case "glStencilFunc", "glStencilOp", "glColorMask" -> new int[]{d.a, d.b, d.c};
                        default -> new int[]{d.a, d.b, d.c, d.d};
                    };
                    if (type.equals("glColorMask")) hex(sb, d.x0);
                    if (type.equals("glAlphaFunc")) hex(sb, d.f1);
                }
                for (int c : ints) sb.append(' ').append(Integer.toHexString(c));
                sb.append(' ').append(s.style[i] == null ? "-" : s.style[i].getClass().getSimpleName()).append('\n');
            }
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        List<String> script = new ArrayList<>();
        for (String line : Files.readAllLines(Path.of(a[1]))) {
            if (!line.isBlank() && !line.startsWith("#")) script.add(line.trim());
        }
        String[] rest = new String[a.length - 1];
        rest[0] = a[0];
        System.arraycopy(a, 2, rest, 1, a.length - 2);
        LuaGameProbe.init(rest);
        LuaGameProbe.clock();
        LuaBootProbe.events(LuaGameProbe::enter);
        StringBuilder sb = new StringBuilder();
        Object[] kstates = (Object[]) field(LuaLoadEnvProbe.field(null, GameKeyboard.class, "s_keyboardStateCache"), "states");
        boolean[] held = new boolean[256];
        for (Object ks : kstates) {
            set(ks, ks.getClass(), "isCreated", true);
            set(ks, ks.getClass(), "keyDownStates", held);
        }
        for (Object ms : (Object[]) field(LuaLoadEnvProbe.field(null, Mouse.class, "s_mouseStateCache"), "states")) {
            set(ms, ms.getClass(), "isCreated", true);
            set(ms, ms.getClass(), "buttonDownStates", new boolean[8]);
        }
        Mouse.buttonDownStates = new boolean[8];
        Mouse.buttonPrevStates = new boolean[8];
        clothing();
        sdfShader();
        int frame = 0;
        for (String line : script) {
            if (line.startsWith("lua ")) {
                sb.append(lua(line.substring(4)));
                continue;
            }
            String[] p = line.split("\\s+");
            LuaGameProbe.step(line, () -> {
                // Input.poll: the events nobody reads are dropped
                if (!Core.getInstance().isDoingTextEntry()) {
                    while (Keyboard.next()) { }
                }
                System.arraycopy(Mouse.buttonDownStates, 0, Mouse.buttonPrevStates, 0, 8);
                Mouse.buttonDownStates[0] = p[3].equals("1");
                set(null, Mouse.class, "x", Integer.parseInt(p[1]));
                set(null, Mouse.class, "y", Integer.parseInt(p[2]));
                Mouse.wheelDelta = Integer.parseInt(p[4]);
                for (int i = 6; i < p.length; i++) {
                    char kind = p[i].charAt(0);
                    String what = p[i].substring(1);
                    if (kind == '=') {
                        for (char c : what.replace('_', ' ').toCharArray()) GameKeyboard.getEventQueue().addCharEvent(c);
                        continue;
                    }
                    int key = Integer.parseInt(what);
                    held[key] = kind != '-';
                    GameKeyboard.getEventQueue().addKeyEvent(KeyCodes.toGlfwKey(key), kind == '-' ? 0 : kind == '+' ? 1 : 2);
                }
                GameKeyboard.update();
                zombie.ui.UIManager.update();
                SpriteRenderer.instance.prePopulating();
                zombie.ui.UIManager.render();
                Core.getInstance().updateKeyboard();
            });
            SpriteRenderState st = SpriteRenderer.instance.states.getPopulating();
            sb.append("FRAME ").append(frame).append('\n');
            if (p[5].equals("1")) {
                dump(sb, "ui", st.stateUi);
                dump(sb, "main", st);
            }
            frame++;
            Thread.sleep(1100);
        }
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
