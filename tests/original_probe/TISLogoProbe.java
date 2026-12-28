import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.Opcode;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Field;
import java.util.IdentityHashMap;
import java.util.Set;
import java.util.function.Consumer;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.textures.Texture;
import zombie.core.textures.TextureDraw;
import zombie.ui.TextManager;
import zombie.ui.UIManager;
import zombie.GameTime;
import zombie.gameStates.GameStateMachine;
import zombie.gameStates.TISLogoState;

/** Oracle probe (tools/oracle.sh tislogo): zombie.gameStates.TISLogoState.enter and update, the original's, frame by
 * frame over scripted runs. The state is allocated without its constructor (the LogoElements' getSharedTexture needs
 * the render thread; update never reads them) and its field initialisers are set as the constructor sets them.
 * GameTime.instance's fpsMultiplier is the run's (FPSTracking sets it per frame in the game). Input: zombie.input.Mouse's
 * buttonDownStates (left) and GameKeyboard's `down` (Enter 28, Space 57, Escape 1) for one frame.
 * Prints per frame: run, frame, the StateAction, stage, screenNumber, then alpha, targetAlpha and logoDisplayTime as
 * raw float bits in hex, then noRender. A run ends at Continue or after 600 frames.
 * Then the draw section: TISLogoState and its LogoElement loaded once more in a child class loader with the calls that
 * need a texture file or a GL window redirected here (java.lang.classfile), so the original constructor, enter, render,
 * renderAttribution, centerOnScreen, setBounds and exit run over scripted screen and logo sizes. A queued quad prints
 * its corners and colour (SpriteRenderer drops alpha 0), the FMOD line its DrawStringCentre arguments. */
public class TISLogoProbe {
    /** fpsMultiplier, the frame of the input (-1: none), the input (0 left, else the key) */
    static final float[][] RUNS = {{1.0f, -1, 0}, {2.37f, -1, 0}, {0.5f, -1, 0}, {1.0f, 30, 0}, {1.0f, 200, 57},
        {2.37f, 5, 1}, {1.0f, 120, 28}, {1.0f, 0, 0}};

    static Field f(String n) throws Exception {
        Field x = TISLogoState.class.getDeclaredField(n);
        x.setAccessible(true);
        return x;
    }

    public static void main(String[] a) throws Exception {
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        sun.misc.Unsafe u = (sun.misc.Unsafe) uf.get(null);
        Field kd = zombie.input.GameKeyboard.class.getDeclaredField("down");
        kd.setAccessible(true);
        // 42.23: RandStandard builds its generator in its constructor (no init())
        StringBuilder sb = new StringBuilder();
        for (int r = 0; r < RUNS.length; r++) {
            float[] run = RUNS[r];
            GameTime.instance.fpsMultiplier = run[0];
            TISLogoState s = (TISLogoState) u.allocateInstance(TISLogoState.class);
            s.alphaStep = 0.02f;
            s.logoDisplayTime = 20.0f;
            s.screenNumber = 1;
            s.stage = 0;
            s.enter();
            for (int fr = 0; fr < 600; fr++) {
                boolean[] mouse = new boolean[8];
                boolean[] keys = new boolean[256];
                if (fr == (int) run[1]) {
                    if (run[2] == 0) mouse[0] = true;
                    else keys[(int) run[2]] = true;
                }
                zombie.input.Mouse.buttonDownStates = mouse;
                kd.set(null, keys);
                GameStateMachine.StateAction act = s.update();
                sb.append(r).append(' ').append(fr).append(' ').append(act).append(' ').append(s.stage).append(' ')
                    .append(s.screenNumber).append(' ').append(Integer.toHexString(Float.floatToRawIntBits(s.alpha)))
                    .append(' ').append(Integer.toHexString(Float.floatToRawIntBits(s.targetAlpha))).append(' ')
                    .append(Integer.toHexString(Float.floatToRawIntBits(s.logoDisplayTime))).append(' ')
                    .append(f("noRender").getBoolean(s)).append('\n');
                if (act == GameStateMachine.StateAction.Continue) break;
            }
        }
        draw(u, sb);
        System.out.print(sb);
        System.exit(0);
    }

    static final String CLS = "zombie.gameStates.TISLogoState";
    static StringBuilder out;
    static sun.misc.Unsafe unsafe;
    static int screenW, screenH;
    /** logo i's {width, height, kind}: kind 0 ready, 1 not ready, 2 no texture */
    static int[][] logos;
    static int made;
    static final IdentityHashMap<Texture, int[]> TEX = new IdentityHashMap<>();
    static final IdentityHashMap<Texture, Integer> NUM = new IdentityHashMap<>();
    static final Set<String> REDIRECT = Set.of("zombie/core/textures/Texture.getSharedTexture",
        "zombie/core/textures/Texture.getWidth", "zombie/core/textures/Texture.getHeight",
        "zombie/core/textures/Texture.isReady", "zombie/core/Core.getScreenWidth", "zombie/core/Core.getScreenHeight",
        "zombie/core/Core.getOffscreenWidth", "zombie/core/Core.getOffscreenHeight", "zombie/core/Core.StartFrame",
        "zombie/core/Core.EndFrame", "zombie/core/Core.StartFrameUI", "zombie/core/Core.EndFrameUI",
        "zombie/core/SpriteRenderer.renderi", "zombie/core/SpriteRenderer.render", "zombie/IndieGL.glEnable",
        "zombie/IndieGL.glBlendFunc", "zombie/ui/TextManager.DrawStringCentre");

    public static Texture getSharedTexture(String name) throws Exception {
        int i = made++;
        out.append("NEW ").append(name).append('\n');
        if (logos[i][2] == 2) return null;
        Texture t = (Texture) unsafe.allocateInstance(Texture.class);
        TEX.put(t, logos[i]);
        NUM.put(t, i);
        return t;
    }
    public static int getWidth(Texture t) { return TEX.get(t)[0]; }
    public static int getHeight(Texture t) { return TEX.get(t)[1]; }
    public static boolean isReady(Texture t) { return TEX.get(t)[2] == 0; }
    public static int getScreenWidth(Core c) { return screenW; }
    public static int getScreenHeight(Core c) { return screenH; }
    public static int getOffscreenWidth(Core c, int i) { return screenW; }
    public static int getOffscreenHeight(Core c, int i) { return screenH; }
    public static void StartFrame(Core c) {}
    public static void EndFrame(Core c) {}
    public static boolean StartFrameUI(Core c) { return true; }
    public static void EndFrameUI(Core c) {}
    public static void glEnable(int a) {}
    public static void glBlendFunc(int a, int b) {}

    static String bits(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }

    static void quad(Texture t, float x, float y, float w, float h, float r, float g, float b, float a) {
        if (a == 0.0f) return;
        out.append("QUAD ").append(t == null ? "null" : NUM.get(t).toString()).append(' ').append(bits(x)).append(' ')
            .append(bits(y)).append(' ').append(bits(x + w)).append(' ').append(bits(y + h)).append(' ')
            .append(Integer.toHexString(zombie.core.Color.colorToABGR(r, g, b, a))).append('\n');
    }
    public static void renderi(SpriteRenderer s, Texture t, int x, int y, int w, int h, float r, float g, float b, float a,
            Consumer<TextureDraw> m) {
        quad(t, x, y, w, h, r, g, b, a);
    }
    public static void render(SpriteRenderer s, Texture t, float x, float y, float w, float h, float r, float g, float b,
            float a, Consumer<TextureDraw> m) {
        quad(t, x, y, w, h, r, g, b, a);
    }
    public static void DrawStringCentre(TextManager tm, double x, double y, String str, double r, double g, double b, double a) {
        out.append("TEXT ").append(Long.toHexString(Double.doubleToRawLongBits(x))).append(' ')
            .append(Long.toHexString(Double.doubleToRawLongBits(y))).append(' ')
            .append(Long.toHexString(Double.doubleToRawLongBits(a))).append(' ').append(str).append('\n');
    }

    static Class<?> load() throws Exception {
        ClassFile cf = ClassFile.of();
        ClassDesc probe = ClassDesc.of("TISLogoProbe");
        ClassLoader loader = new ClassLoader(TISLogoProbe.class.getClassLoader()) {
            @Override
            protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
                if (!name.startsWith(CLS)) return super.loadClass(name, resolve);
                Class<?> done = findLoadedClass(name);
                if (done != null) return done;
                byte[] bytes;
                try (InputStream in = getParent().getResourceAsStream(name.replace('.', '/') + ".class")) {
                    bytes = in.readAllBytes();
                } catch (java.io.IOException e) {
                    throw new ClassNotFoundException(name, e);
                }
                byte[] code = cf.transformClass(cf.parse(bytes), ClassTransform.transformingMethods(
                    MethodTransform.transformingCode((cb, ce) -> {
                        if (ce instanceof InvokeInstruction ii
                                && REDIRECT.contains(ii.owner().asInternalName() + "." + ii.name().stringValue())) {
                            MethodTypeDesc t = ii.typeSymbol();
                            if (ii.opcode() != Opcode.INVOKESTATIC) t = t.insertParameterTypes(0, ii.owner().asSymbol());
                            cb.invokestatic(probe, ii.name().stringValue(), t);
                            return;
                        }
                        cb.with(ce);
                    })));
                return defineClass(name, code, 0, code.length);
            }
        };
        return loader.loadClass(CLS);
    }

    static Object get(Object o, String name) throws Exception {
        Field x = o.getClass().getDeclaredField(name);
        x.setAccessible(true);
        return x.get(o);
    }

    static void set(Object o, String name, Object v) throws Exception {
        Field x = o.getClass().getDeclaredField(name);
        x.setAccessible(true);
        x.set(o, v);
    }

    static void elements(Object state) throws Exception {
        for (String n : new String[]{"logoTis", "logoFmod", "logoGa", "logoAr", "logoVb"}) {
            Object e = get(state, n);
            out.append("ELEM ").append(n).append(' ').append(get(e, "texture") != null).append(' ').append(get(e, "x"))
                .append(' ').append(get(e, "y")).append(' ').append(get(e, "width")).append(' ').append(get(e, "height"))
                .append('\n');
        }
    }

    static final int[][] SCREENS = {{1280, 720}, {1920, 1080}, {800, 600}, {3840, 2160}, {1000, 1500}, {1367, 769}};
    /** screenNumber, alpha, noRender */
    static final float[][] FRAMES = {{1, 0.5f, 0}, {1, 1.0f, 0}, {2, 0.37f, 0}, {2, 1.0f, 0}, {2, 0.0f, 0}, {2, 0.8f, 1}};
    static final int[][] SIZES = {{1024, 421}, {512, 188}, {600, 600}, {333, 1000}, {7, 3}};

    static void draw(sun.misc.Unsafe u, StringBuilder sb) throws Exception {
        unsafe = u;
        out = sb;
        Class<?> c = load();
        // kinds: all ready; one logo not ready and one missing, rotating over the screens
        for (int k = 0; k < SCREENS.length * 2; k++) {
            screenW = SCREENS[k % SCREENS.length][0];
            screenH = SCREENS[k % SCREENS.length][1];
            logos = new int[5][];
            for (int i = 0; i < 5; i++) {
                int[] size = SIZES[(i + k) % SIZES.length];
                int kind = k < SCREENS.length ? 0 : i == k % 5 ? 1 : i == (k + 2) % 5 ? 2 : 0;
                logos[i] = new int[]{size[0], size[1], kind};
            }
            TEX.clear();
            NUM.clear();
            made = 0;
            out.append("DRAW ").append(screenW).append(' ').append(screenH).append(' ').append(k).append('\n');
            Object s = c.getConstructor().newInstance();
            elements(s);
            c.getMethod("enter").invoke(s);
            out.append("ENTER ").append(UIManager.suspend).append('\n');
            for (float[] f : FRAMES) {
                set(s, "screenNumber", (int) f[0]);
                set(s, "alpha", f[1]);
                set(s, "noRender", f[2] != 0);
                out.append("FRAME ").append((int) f[0]).append(' ').append(bits(f[1])).append(' ').append(f[2] != 0).append('\n');
                c.getMethod("render").invoke(s);
                elements(s);
            }
            c.getMethod("exit").invoke(s);
            out.append("EXIT ").append(UIManager.suspend).append('\n');
        }
    }
}
