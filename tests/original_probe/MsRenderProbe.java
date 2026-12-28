import java.io.BufferedInputStream;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.PrintStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.function.Consumer;
import zombie.GameTime;
import zombie.asset.AssetPath;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.fonts.AngelCodeFont;
import zombie.core.textures.AnimatedTexture;
import zombie.core.textures.ImageData;
import zombie.core.math.PZMath;
import zombie.core.sprite.GenericSpriteRenderState;
import zombie.core.textures.NinePatchTexture;
import zombie.core.textures.TextureDraw;
import zombie.core.textures.TextureID;
import zombie.core.textures.Texture;
import zombie.core.textures.VideoTexture;
import zombie.gameStates.MainScreenState;
import zombie.input.JoypadManager;
import zombie.ui.ScreenFader;
import zombie.ui.TextManager;
import zombie.ui.UIFont;

/** Oracle probe (tools/oracle.sh msrender): the ORIGINAL zombie.gameStates.MainScreenState methods the msrender slice
 * ports, run headless. The class's own bytecode is loaded once more in a child class loader with the calls it makes
 * OUT of the class redirected to this probe (java.lang.classfile, same instruction sizes; MainScreenState's own code,
 * PZMath.lerp, Math.sin/cos, NinePatchTexture.getSharedTexture/isReady/getMinWidth/getMinHeight, VideoTexture.isValid
 * stay the original's): System.currentTimeMillis (the probe's clock), NinePatchTexture.render, VideoTexture.getOrCreate
 * and RenderFrame, Core.getInstance and its frame calls and screen size, SpriteRenderer.instance.renderi, IndieGL,
 * UIManager, TextManager, GameWindow.drawReloadingLua, ActiveMods, JoypadManager, ScreenFader, GameTime, Texture /
 * AnimatedTextures loads and TextureID.useCompression. The redirected calls are recorded with their arguments.
 * The NinePatchTextures are the original class (a subclass only to reach the protected constructor) filled by the
 * original setImageData from the real media/ui/NinePatch*.png (its GL upload part throws or queues without a context:
 * caught; the patch sizes are set before it). Credit is the original inner class (no redirect needed).
 * Floats and doubles print as raw bits in hex. Args: <scratch dir> (unused); run from the game root (natives on
 * java.library.path: VideoTexture's static init loads Bink), with GlChecksAgent. */
public class MsRenderProbe {
    static final String MSS = "zombie.gameStates.MainScreenState";
    static final ClassDesc PROBE = ClassDesc.of("MsRenderProbe");
    static final Map<String, String> REDIRECT = new HashMap<>();
    static final StringBuilder rec = new StringBuilder();
    static final Map<Object, String> names = new IdentityHashMap<>();
    static long now;
    static int screenW, screenH, measure, lineHeight;
    static boolean reloading, useCompression, uiFbo;
    static Texture black;

    static void r(String owner, String name, String to) { REDIRECT.put(owner + "." + name, to); }

    static {
        r("java/lang/System", "currentTimeMillis", "now");
        r("zombie/core/textures/NinePatchTexture", "render(FFFF)V", "nptRender");
        r("zombie/core/textures/VideoTexture", "getOrCreate", "videoGetOrCreate");
        r("zombie/core/textures/VideoTexture", "RenderFrame", "videoRenderFrame");
        r("zombie/core/Core", "getInstance", "coreGetInstance");
        r("zombie/core/Core", "getScreenWidth", "coreW");
        r("zombie/core/Core", "getScreenHeight", "coreH");
        r("zombie/core/Core", "StartFrame", "coreNop");
        r("zombie/core/Core", "EndFrame", "coreNop");
        r("zombie/core/Core", "EndFrameUI", "coreNop");
        r("zombie/core/Core", "StartFrameUI", "coreStartFrameUI");
        r("zombie/core/Core", "debug", "coreDebug");
        r("zombie/core/SpriteRenderer", "instance", "srInstance");
        r("zombie/core/SpriteRenderer", "renderi", "renderi");
        r("zombie/GameTime", "instance", "gameTime");
        r("zombie/GameTime", "getMultipliedSecondsSinceLastUpdate", "gtSecs");
        r("zombie/ui/UIManager", "useUiFbo", "uiFbo");
        r("zombie/ui/UIManager", "render", "uiRender");
        r("zombie/ui/UIManager", "getBlack", "uiGetBlack");
        r("zombie/ui/UIManager", "DrawTexture", "uiDrawTexture");
        r("zombie/IndieGL", "glBlendFunc", "glBlendFunc");
        r("zombie/GameWindow", "drawReloadingLua", "reloading");
        r("zombie/ui/TextManager", "instance", "tmInstance");
        r("zombie/ui/TextManager", "MeasureStringX", "measureX");
        r("zombie/ui/TextManager", "font", "tmFont");
        r("zombie/ui/TextManager", "DrawStringCentre", "drawStringCentre");
        r("zombie/core/fonts/AngelCodeFont", "getLineHeight", "lineHeight");
        r("zombie/modding/ActiveMods", "renderUI", "activeModsRenderUI");
        r("zombie/input/JoypadManager", "instance", "joypad");
        r("zombie/input/JoypadManager", "renderUI", "joypadRenderUI");
        r("zombie/ui/ScreenFader", "startFadeFromBlack", "faderStart");
        r("zombie/ui/ScreenFader", "isFading", "faderIsFading");
        r("zombie/ui/ScreenFader", "update", "faderNop");
        r("zombie/ui/ScreenFader", "render", "faderNop");
        r("zombie/gameStates/MainScreenState", "renderBackground", "renderBackground");
        r("zombie/core/textures/Texture", "getSharedTexture(Ljava/lang/String;)Lzombie/core/textures/Texture;", "getShared");
        r("zombie/core/textures/Texture", "getSharedTexture(Ljava/lang/String;I)Lzombie/core/textures/Texture;", "getSharedFlags");
        r("zombie/core/textures/AnimatedTextures", "getTexture", "animGetTexture");
        r("zombie/core/textures/TextureID", "useCompression", "useCompression");
    }

    static String b(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }
    static String d(double v) { return Long.toHexString(Double.doubleToRawLongBits(v)); }
    static String n(Object o) { return o == null ? "null" : names.getOrDefault(o, "?"); }

    // ---- the redirect targets (public static, the original call's receiver first) ----
    public static long now() { return now; }
    public static void nptRender(NinePatchTexture t, float x, float y, float w, float h) {
        rec.append("render ").append(n(t)).append(' ').append(b(x)).append(' ').append(b(y)).append(' ').append(b(w)).append(' ').append(b(h)).append('\n');
    }
    public static VideoTexture videoGetOrCreate(String f, int w, int h) {
        rec.append("getOrCreate ").append(f).append(' ').append(w).append(' ').append(h).append('\n');
        return null;
    }
    public static void videoRenderFrame(VideoTexture v) { rec.append("RenderFrame ").append(n(v)).append('\n'); }
    public static Core coreGetInstance() { return null; }
    public static int coreW(Core c) { return screenW; }
    public static int coreH(Core c) { return screenH; }
    public static void coreNop(Core c) {}
    public static boolean coreStartFrameUI(Core c) { return true; }
    public static boolean coreDebug() { return false; }
    public static SpriteRenderer srInstance() { return null; }
    public static void renderi(SpriteRenderer s, Texture t, int x, int y, int w, int h, float r, float g, float bl, float a, Consumer<?> c) {
        rec.append("renderi ").append(n(t)).append(' ').append(x).append(' ').append(y).append(' ').append(w).append(' ').append(h)
            .append(' ').append(b(r)).append(' ').append(b(g)).append(' ').append(b(bl)).append(' ').append(b(a)).append('\n');
    }
    public static GameTime gameTime() { return null; }
    public static float gtSecs(GameTime g) { return 0.0f; }
    public static boolean uiFbo() { return uiFbo; }
    public static void uiFbo(boolean v) { uiFbo = v; }
    public static void uiRender() { rec.append("UIManager.render\n"); }
    public static Texture uiGetBlack() { return black; }
    public static void uiDrawTexture(Texture t, double x, double y, double w, double h, double a) {
        rec.append("DrawTexture ").append(n(t)).append(' ').append(d(x)).append(' ').append(d(y)).append(' ').append(d(w)).append(' ').append(d(h)).append(' ').append(d(a)).append('\n');
    }
    public static void glBlendFunc(int a, int c) {}
    public static boolean reloading() { return reloading; }
    public static TextManager tmInstance() { return null; }
    public static int measureX(TextManager t, UIFont f, String s) {
        rec.append("MeasureStringX ").append(f).append(' ').append(s).append('\n');
        return measure;
    }
    public static AngelCodeFont tmFont(TextManager t) { return null; }
    public static int lineHeight(AngelCodeFont f) { return lineHeight; }
    public static void drawStringCentre(TextManager t, double x, double y, String s, double r, double g, double bl, double a) {
        rec.append("DrawStringCentre ").append(d(x)).append(' ').append(d(y)).append(' ').append(s).append(' ').append(d(r))
            .append(' ').append(d(g)).append(' ').append(d(bl)).append(' ').append(d(a)).append('\n');
    }
    public static void activeModsRenderUI() {}
    public static JoypadManager joypad() { return null; }
    public static void joypadRenderUI(JoypadManager j) {}
    public static void faderStart(ScreenFader f) {}
    public static boolean faderIsFading(ScreenFader f) { return false; }
    public static void faderNop(ScreenFader f) {}
    public static void renderBackground(Object mss) { rec.append("renderBackground\n"); }
    public static Texture getShared(String p) { rec.append("getSharedTexture ").append(p).append('\n'); return null; }
    public static Texture getSharedFlags(String p, int flags) {
        rec.append("getSharedTexture ").append(p).append(' ').append(flags).append('\n');
        return null;
    }
    public static AnimatedTexture animGetTexture(String p) { rec.append("AnimatedTextures.getTexture ").append(p).append('\n'); return null; }
    public static boolean useCompression() { return useCompression; }

    // ---- the redirected copy of MainScreenState ----
    static byte[] transformed() throws Exception {
        byte[] bytes;
        try (InputStream in = MsRenderProbe.class.getClassLoader().getResourceAsStream("zombie/gameStates/MainScreenState.class")) {
            bytes = in.readAllBytes();
        }
        ClassFile cf = ClassFile.of();
        ClassModel cm = cf.parse(bytes);
        ClassDesc self = ClassDesc.of(MSS);
        return cf.transformClass(cm, ClassTransform.transformingMethodBodies((cb, ce) -> {
            if (ce instanceof InvokeInstruction ii) {
                String owner = ii.owner().asInternalName();
                String to = REDIRECT.get(owner + "." + ii.name().stringValue() + ii.type().stringValue());
                if (to == null) to = REDIRECT.get(owner + "." + ii.name().stringValue());
                if (to != null) {
                    MethodTypeDesc t = ii.typeSymbol();
                    if (ii.opcode() != Opcode.INVOKESTATIC) {
                        ClassDesc recv = ii.owner().asSymbol();
                        t = t.insertParameterTypes(0, recv.equals(self) ? ConstantDescs.CD_Object : recv);
                    }
                    cb.invokestatic(PROBE, to, t);
                    return;
                }
            } else if (ce instanceof FieldInstruction fi) {
                String to = REDIRECT.get(fi.owner().asInternalName() + "." + fi.name().stringValue());
                if (to != null) {
                    ClassDesc ft = fi.typeSymbol();
                    MethodTypeDesc t = switch (fi.opcode()) {
                        case GETSTATIC -> MethodTypeDesc.of(ft);
                        case PUTSTATIC -> MethodTypeDesc.of(ConstantDescs.CD_void, ft);
                        case GETFIELD -> MethodTypeDesc.of(ft, fi.owner().asSymbol());
                        default -> throw new IllegalStateException("putfield redirect " + fi);
                    };
                    cb.invokestatic(PROBE, to, t);
                    return;
                }
            }
            cb.with(ce);
        }));
    }

    static class Loader extends ClassLoader {
        final byte[] code;
        Loader(byte[] code) { super(MsRenderProbe.class.getClassLoader()); this.code = code; }
        @Override protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
            if (!name.equals(MSS)) return super.loadClass(name, resolve);
            synchronized (getClassLoadingLock(name)) {
                Class<?> c = findLoadedClass(name);
                return c != null ? c : defineClass(name, code, 0, code.length);
            }
        }
    }

    /** NinePatchTexture's constructor is protected: this subclass only reaches it (Asset state EMPTY; isDefered is
     * what makes isReady true without the asset manager). */
    static class Npt extends NinePatchTexture {
        Npt(String path, boolean ready) { super(new AssetPath(path), null); isDefered = ready; }
    }

    static Field field(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }


    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        sun.misc.Unsafe u = (sun.misc.Unsafe) uf.get(null);
        StringBuilder sb = new StringBuilder();

        // Credit: the original inner class's constructor, with null textures and with two distinct ones
        Texture ta = (Texture) u.allocateInstance(Texture.class), tb = (Texture) u.allocateInstance(Texture.class);
        names.put(ta, "A");
        names.put(tb, "B");
        MainScreenState outer = (MainScreenState) u.allocateInstance(MainScreenState.class);
        Constructor<MainScreenState.Credit> cc = MainScreenState.Credit.class.getDeclaredConstructor(MainScreenState.class, Texture.class, Texture.class);
        for (Texture[] tt : new Texture[][]{{null, null}, {ta, tb}}) {
            MainScreenState.Credit c = cc.newInstance(outer, tt[0], tt[1]);
            sb.append("CREDIT ").append(n(c.title)).append(' ').append(n(c.name)).append(' ').append(c.disappearDelay).append(' ')
                .append(b(c.nameAlpha)).append(' ').append(b(c.nameAppearDelay)).append(' ').append(b(c.nameTargetAlpha)).append(' ')
                .append(b(c.titleAlpha)).append(' ').append(b(c.titleTargetAlpha)).append('\n');
        }

        Class<?> mss = new Loader(transformed()).loadClass(MSS);

        // preloadBackgroundTextures, with TextureID.useCompression false and true
        Method preload = mss.getDeclaredMethod("preloadBackgroundTextures");
        for (boolean comp : new boolean[]{false, true}) {
            useCompression = comp;
            rec.setLength(0);
            preload.invoke(null);
            for (String line : rec.toString().split("\n")) sb.append("PRELOAD ").append(comp).append(' ').append(line).append('\n');
        }

        // NinePatchTexture.setImageData over the real files, then the shared table renderNinePatchTexture reads
        Field fw = field(NinePatchTexture.class, "widths"), fh = field(NinePatchTexture.class, "heights");
        @SuppressWarnings("unchecked")
        HashMap<String, NinePatchTexture> shared = (HashMap<String, NinePatchTexture>) field(NinePatchTexture.class, "s_sharedTextures").get(null);
        @SuppressWarnings("unchecked")
        HashSet<String> nulls = (HashSet<String>) field(NinePatchTexture.class, "s_nullTextures").get(null);
        for (int i = 1; i <= 4; i++) {
            String p = "media/ui/NinePatch" + i + ".png";
            Npt npt = new Npt(p, true);
            ImageData img;
            try (InputStream in = new BufferedInputStream(new FileInputStream(p))) {
                img = new ImageData(in, false);
            }
            try {
                npt.setImageData(img);
            } catch (Throwable t) {
                System.err.println("setImageData " + p + ": " + t);
            }
            names.put(npt, p);
            shared.put(p, npt);
            int[] w = (int[]) fw.get(npt), h = (int[]) fh.get(npt);
            sb.append("NINEPATCH ").append(p);
            for (int v : w) sb.append(' ').append(v);
            sb.append(" |");
            for (int v : h) sb.append(' ').append(v);
            sb.append(" min ").append(npt.getMinWidth()).append(' ').append(npt.getMinHeight()).append('\n');
        }
        Npt notReady = new Npt("media/ui/NotReady.png", false);
        names.put(notReady, "media/ui/NotReady.png");
        shared.put("media/ui/NotReady.png", notReady);
        nulls.add("media/ui/Missing.png");

        Object st = u.allocateInstance(mss);
        long[] clocks = {0L, 1L, 750L, 1178L, 2356L, 4712L, 9425L, 123456789L, 1700000000000L, 1765000000000L, 1765432109876L, 9007199254740993L};
        Method npts = mss.getDeclaredMethod("renderNinePatchTextures");
        npts.setAccessible(true);
        for (long ms : clocks) {
            now = ms;
            rec.setLength(0);
            npts.invoke(st);
            sb.append("NPTS ").append(ms).append('\n').append(rec);
        }
        Method npt1 = mss.getDeclaredMethod("renderNinePatchTexture", String.class, float.class, float.class);
        npt1.setAccessible(true);
        String[] paths = {"media/ui/Missing.png", "media/ui/NotReady.png", "media/ui/NinePatch3.png", "media/ui/NinePatch1.png"};
        float[][] xys = {{3.25f, -7.5f}, {-100.0f, 0.0f}, {1.0e7f, 2.0f}};
        for (String p : paths) {
            for (float[] xy : xys) {
                for (long ms : new long[]{2356L, 1765432109876L}) {
                    now = ms;
                    rec.setLength(0);
                    float ret = (Float) npt1.invoke(st, p, xy[0], xy[1]);
                    sb.append("NPT ").append(p).append(' ').append(b(xy[0])).append(' ').append(b(xy[1])).append(' ').append(ms)
                        .append(" -> ").append(b(ret)).append('\n').append(rec);
                }
            }
        }

        // renderVideo: videoTex null (getOrCreate fails), a VideoTexture with binkId -1 and with binkId 0
        Method rv = mss.getDeclaredMethod("renderVideo");
        rv.setAccessible(true);
        Field vt = field(mss, "videoTex");
        Field bink = field(VideoTexture.class, "binkId");
        int[][] sizes = {{1920, 1080}, {1280, 720}, {1366, 768}, {2560, 1080}, {1024, 768}, {800, 600}, {3840, 2160}, {1600, 900},
            {2560, 1600}, {1280, 1024}, {7, 1000}, {1000, 7}, {1, 1}, {0, 0}, {1921, 1081}, {3440, 1440}, {5120, 1440}, {1080, 1920}};
        String[] states = {"null", "invalid", "valid"};
        for (int[] s : sizes) {
            screenW = s[0];
            screenH = s[1];
            for (String state : states) {
                Object m = u.allocateInstance(mss);
                if (!state.equals("null")) {
                    VideoTexture v = (VideoTexture) u.allocateInstance(VideoTexture.class);
                    bink.setInt(v, state.equals("valid") ? 0 : -1);
                    names.put(v, "video");
                    vt.set(m, v);
                }
                rec.setLength(0);
                rv.invoke(m);
                sb.append("VIDEO ").append(s[0]).append(' ').append(s[1]).append(' ').append(state).append('\n');
                for (String line : rec.toString().split("\n")) {
                    if (!line.isEmpty() && !line.startsWith("getOrCreate")) sb.append(line).append('\n');
                }
            }
        }

        // render: the part after UIManager.render (the reloading-Lua box and the fadeAlpha quad)
        Method render = mss.getDeclaredMethod("render");
        Field fade = field(mss, "fadeAlpha");
        black = (Texture) u.allocateInstance(Texture.class);
        names.put(black, "black");
        int[][] rsizes = {{1920, 1080}, {1366, 768}, {801, 599}};
        int[][] fonts = {{75, 15}, {80, 19}, {0, 0}, {121, 24}};
        float[] fades = {0.0f, 0.004f, 0.37f, 1.0f, -0.5f};
        for (int[] s : rsizes) {
            screenW = s[0];
            screenH = s[1];
            for (int[] f : fonts) {
                measure = f[0];
                lineHeight = f[1];
                for (boolean rl : new boolean[]{false, true}) {
                    reloading = rl;
                    for (float fa : fades) {
                        Object m = u.allocateInstance(mss);
                        fade.setFloat(m, fa);
                        rec.setLength(0);
                        render.invoke(m);
                        String all = rec.toString();
                        int cut = all.indexOf("UIManager.render\n");
                        sb.append("RENDER ").append(s[0]).append(' ').append(s[1]).append(' ').append(f[0]).append(' ').append(f[1])
                            .append(' ').append(rl).append(' ').append(b(fa)).append('\n')
                            .append(cut < 0 ? "no UIManager.render\n" : all.substring(cut + "UIManager.render\n".length()));
                    }
                }
            }
        }
        // NinePatchTexture.render, the original on the real SpriteRenderer: the inner texture as setImageData makes it (its
        // TextureID and Texture allocated here, the GL upload they come from has no context), nearest and linear
        Field fid = field(NinePatchTexture.class, "textureId"), ftex = field(NinePatchTexture.class, "texture");
        Field spriteField = field(GenericSpriteRenderState.class, "sprite");
        float[][] rects = {{10, 10, 200, 200}, {3.25f, -7.5f, 137.5f, 61.25f}, {0, 0, 64, 64}, {1, 1, 2, 2}, {5, 5, 33.3f, 500}};
        float[][] colours = {{1, 1, 1, 1}, {0.25f, 0.5f, 0.75f, 0.5f}, {1, 1, 1, 0}};
        for (int i = 1; i <= 4; i++) {
            String p = "media/ui/NinePatch" + i + ".png";
            NinePatchTexture npt = shared.get(p);
            ImageData img;
            try (InputStream in = new BufferedInputStream(new FileInputStream(p))) {
                img = new ImageData(in, false);
            }
            int w = img.getWidth() - 1, h = img.getHeight() - 1;
            for (int filter : new int[]{9728, 9729}) {
                TextureID id = (TextureID) u.allocateInstance(TextureID.class);
                field(TextureID.class, "widthHw").setInt(id, PZMath.smallestEncompassingPowerOfTwo(w));
                field(TextureID.class, "heightHw").setInt(id, PZMath.smallestEncompassingPowerOfTwo(h));
                field(TextureID.class, "glMinFilter").setInt(id, filter);
                field(TextureID.class, "glMagFilter").setInt(id, filter);
                Texture inner = (Texture) u.allocateInstance(Texture.class);
                Field priv = field(zombie.asset.Asset.class, "priv"); // Texture.isReady reads it
                priv.set(inner, u.allocateInstance(priv.getType()));
                field(Texture.class, "dataid").set(inner, id);
                field(Texture.class, "width").setInt(inner, w);
                field(Texture.class, "height").setInt(inner, h);
                fid.set(npt, id);
                ftex.set(npt, inner);
                for (float[] rc : rects) {
                    for (float[] c : colours) {
                        GenericSpriteRenderState state = SpriteRenderer.instance.states.getPopulatingActiveState();
                        state.numSprites = 0;
                        npt.render(rc[0], rc[1], rc[2], rc[3], c[0], c[1], c[2], c[3]);
                        sb.append("NPRENDER ").append(i).append(' ').append(filter).append(' ').append(b(rc[2])).append(' ')
                            .append(b(rc[3])).append(' ').append(b(c[3])).append(' ').append(state.numSprites).append('\n');
                        TextureDraw[] sp = (TextureDraw[]) spriteField.get(state);
                        for (int k = 0; k < state.numSprites; k++) {
                            TextureDraw t = sp[k];
                            for (float v : new float[]{t.x0, t.x1, t.x2, t.x3, t.y0, t.y1, t.y2, t.y3, t.u0, t.u1, t.u2, t.u3, t.v0, t.v1, t.v2, t.v3}) {
                                sb.append(b(v)).append(' ');
                            }
                            sb.append(Integer.toHexString(t.col0)).append('\n');
                        }
                    }
                }
            }
        }
        out.print(sb);
        out.flush();
    }
}
