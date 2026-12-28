import java.lang.reflect.Field;
import java.util.HashMap;
import zombie.asset.Asset;
import zombie.core.Core;
import zombie.core.textures.Texture;
import zombie.gameStates.GameStateMachine;
import zombie.gameStates.MainScreenState;

/** Oracle probe (tools/oracle.sh msstate): zombie.gameStates.MainScreenState's constructor, enter and update, and
 * ScreenElement's constructor, setY and update, the original's, over scripted runs. Textures are allocated without
 * their constructor (no render thread) with width/height set, a blank Asset.priv and isDefered true (so
 * getWidth/getHeight return the fields); the logo is put in Texture's shared table under "media/ui/PZ_Logo.png", where getSharedTexture finds it.
 * The offscreen size is the screen size (see size()). SoundManager.instance is a
 * DummySoundManager; LuaManager.env is null, so the OnMainMenuEnter/OnFETick events do nothing. enter's
 * total-memory check is the machine's: the probe asserts the doVideoEffects option is off after enter exactly when
 * getTotalMemorySize() < 8 GiB, and does not print it (the Rust side takes the memory as an argument).
 * Prints per step: run, frame (-2 after the constructor, -1 after enter), the update's StateAction (- for none),
 * totalScale, alpha, alphaStep, targetAlpha, fadeAlpha as raw float bits in hex, restartDebounceClickTimer, lastW,
 * lastH, showLogo, ShouldShowLogo(), the logo's index in elements, the element count, then per element: alpha,
 * alphaStep, sx, sy, targetAlpha, x, xVel, xVelO, y, yVel, yVelO (hex bits), jumpBack, ticksTillTargetAlpha, xCount,
 * tex width, tex height. */
public class MainScreenStateProbe {
    /** screen w, screen h, logo w, logo h, updates, script */
    static final int[][] RUNS = {
        {1920, 1080, 1024, 512, 40, 0},
        {1280, 720, 1024, 512, 40, 0},
        {2560, 1440, 1024, 512, 40, 0},
        {1366, 767, 1023, 511, 40, 0},
        {1920, 1080, 1024, 512, 160, 1},
        {1600, 900, 777, 333, 60, 2},
        {1281, 721, 3, 5, 120, 3},
    };

    static Field f(Class<?> c, String n) throws Exception {
        Field x = c.getDeclaredField(n);
        x.setAccessible(true);
        return x;
    }

    static sun.misc.Unsafe U;

    static Texture tex(int w, int h) throws Exception {
        Texture t = (Texture) U.allocateInstance(Texture.class);
        f(Texture.class, "width").setInt(t, w);
        f(Texture.class, "height").setInt(t, h);
        f(Asset.class, "isDefered").setBoolean(t, true);
        // Asset.priv (final, made by the skipped constructor): isReady reads priv.currentState before isDefered
        Object priv = U.allocateInstance(Class.forName("zombie.asset.Asset$PRIVATE"));
        U.putObject(t, U.objectFieldOffset(f(Asset.class, "priv")), priv);
        return t;
    }

    /** The screen size, and initialWidth/Height to it so MultiTextureFBO2's display zoom is zoom[0] (1): the
     * offscreen size getOffscreenWidth/Height return is then the screen size (checked). */
    static void size(int w, int h) {
        Core.width = w;
        Core.height = h;
        Core.initialWidth = w;
        Core.initialHeight = h;
        if (Core.getInstance().getOffscreenWidth(0) != w || Core.getInstance().getOffscreenHeight(0) != h)
            throw new IllegalStateException("offscreen size");
    }

    static String h(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static void line(StringBuilder sb, int r, int fr, Object act, MainScreenState s) throws Exception {
        Class<?> c = MainScreenState.class;
        Object logo = f(c, "logo").get(s);
        sb.append(r).append(' ').append(fr).append(' ').append(act == null ? "-" : act.toString()).append(' ')
            .append(h(MainScreenState.totalScale)).append(' ').append(h(s.alpha)).append(' ').append(h(s.alphaStep))
            .append(' ').append(h(s.targetAlpha)).append(' ').append(h(f(c, "fadeAlpha").getFloat(s))).append(' ')
            .append(f(c, "restartDebounceClickTimer").getInt(s)).append(' ').append(f(c, "lastW").getInt(s))
            .append(' ').append(f(c, "lastH").getInt(s)).append(' ').append(s.showLogo).append(' ')
            .append(s.ShouldShowLogo()).append(' ').append(logo == null ? -1 : s.elements.indexOf(logo)).append(' ')
            .append(s.elements.size());
        for (MainScreenState.ScreenElement e : s.elements) {
            sb.append(" |").append(' ').append(h(e.alpha)).append(' ').append(h(e.alphaStep)).append(' ')
                .append(h(e.sx)).append(' ').append(h(e.sy)).append(' ').append(h(e.targetAlpha)).append(' ')
                .append(h(e.x)).append(' ').append(h(e.xVel)).append(' ').append(h(e.xVelO)).append(' ')
                .append(h(e.y)).append(' ').append(h(e.yVel)).append(' ').append(h(e.yVelO)).append(' ')
                .append(e.jumpBack).append(' ').append(e.ticksTillTargetAlpha).append(' ').append(e.xCount)
                .append(' ').append(e.tex.getWidth()).append(' ').append(e.tex.getHeight());
        }
        sb.append('\n');
    }

    @SuppressWarnings("unchecked")
    public static void main(String[] a) throws Exception {
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        U = (sun.misc.Unsafe) uf.get(null);
        // 42.23: RandStandard builds its generator in its constructor (no init())
        zombie.SoundManager.instance = new zombie.DummySoundManager();
        HashMap<String, Texture> shared = (HashMap<String, Texture>) f(Texture.class, "s_sharedTextureTable").get(null);
        com.sun.management.OperatingSystemMXBean os =
            (com.sun.management.OperatingSystemMXBean) java.lang.management.ManagementFactory.getOperatingSystemMXBean();
        boolean lowMem = os.getTotalMemorySize() < 8589934592L;
        StringBuilder sb = new StringBuilder();
        for (int r = 0; r < RUNS.length; r++) {
            int[] run = RUNS[r];
            // 42.23: the doVideoEffects option and MainScreenState's 8 GB check are gone
            size(run[0], run[1]);
            shared.put("media/ui/PZ_Logo.png", tex(run[2], run[3]));
            MainScreenState s = new MainScreenState();
            line(sb, r, -2, null, s);
            s.enter();
            line(sb, r, -1, null, s);
            int script = run[5];
            if (script == 1) {
                // a scrolling strip: jumps back once it drifted a texture width left of its start
                MainScreenState.ScreenElement e = new MainScreenState.ScreenElement(tex(300, 200), 100, 900, -7.3f, 0.25f, 3);
                e.ticksTillTargetAlpha = 5;
                e.alphaStep = 0.07f;
                s.elements.add(e);
                // jumpBack off, moving right and up
                MainScreenState.ScreenElement e2 = new MainScreenState.ScreenElement(tex(64, 32), -20, 10, 2.5f, -0.75f, 1);
                e2.jumpBack = false;
                e2.ticksTillTargetAlpha = 0;
                s.elements.add(e2);
            } else if (script == 2) {
                MainScreenState.ScreenElement e = new MainScreenState.ScreenElement(tex(17, 9), 5, 7, -1.9f, 0.0f, 2);
                e.alpha = 1.0f;
                e.targetAlpha = 0.0f;
                e.ticksTillTargetAlpha = 25;
                e.alphaStep = 0.15f;
                s.elements.add(e);
            } else if (script == 3) {
                MainScreenState.ScreenElement e = new MainScreenState.ScreenElement(tex(3, 5), 0, 0, -0.33f, 0.1f, 4);
                e.ticksTillTargetAlpha = -3;
                s.elements.add(e);
            }
            int n = run[4];
            for (int fr = 0; fr < n; fr++) {
                if (script == 1 && fr == 40) {
                    MainScreenState.ScreenElement e = s.elements.get(1);
                    e.ticksTillTargetAlpha = 50;
                    e.targetAlpha = 0.0f;
                }
                if (script == 1 && fr == 70) s.elements.get(0).targetAlpha = 0.0f;
                if (script == 1 && fr == 100) s.elements.get(2).setY(333.5f);
                if (script == 2 && fr == 10) {
                    size(800, 600);
                }
                if (script == 2 && fr == 20) s.elements.get(0).setY(-12.25f);
                if (script == 2 && fr == 30) MainScreenState.totalScale = 0.37f;
                if (script == 3 && fr == 50) s.elements.get(1).alpha = 2.5f;
                GameStateMachine.StateAction act = s.update();
                line(sb, r, fr, act, s);
            }
        }
        System.out.print(sb);
    }
}
