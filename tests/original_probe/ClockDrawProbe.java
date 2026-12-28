import java.io.PrintStream;
import zombie.core.SpriteRenderer;
import zombie.core.sprite.GenericSpriteRenderState;
import zombie.core.sprite.SpriteRenderState;
import zombie.core.textures.TextureDraw;

/** Oracle probe (tools/oracle.sh clock): the original zombie.ui.Clock.render() with a recording SpriteRenderer, over the
 * menu's startup (LuaGameProbe, as MenuDrawProbe), for a fixed list of scenarios (clock size, 24 h, date format,
 * celsius, time of day, day, month, digital, alarm set / ringing, a clock player and the air temperature it reads).
 * One line per TextureDraw the scenario queued (the format of MenuDrawProbe), under a "SCENARIO n" line.
 * Args: <scratch cache dir> <dir>... ; run from the game root with GlChecksAgent. */
public class ClockDrawProbe {
    // size, 24h, format, celsius, time, day, month, digital, alarmSet, ringing, hasPlayer, airTemp
    static final Object[][] SCENARIOS = {
        {2, false, 1, true, 9.5f, 12, 6, false, false, false, false, 0f},
        {2, false, 2, true, 15.75f, 0, 0, true, true, false, false, 0f},
        {1, true, 1, true, 0.25f, 30, 11, true, false, true, false, 0f},
        {1, false, 1, true, 12.0f, 4, 1, false, false, false, false, 0f},
        {2, false, 1, true, 13.99f, 5, 2, true, false, false, true, -3.5f},
        {2, true, 2, false, 23.5f, 8, 9, true, true, false, true, 21.3f},
        {1, false, 1, false, 6.2f, 17, 3, true, false, false, true, 35.0f},
        {1, false, 1, true, 18.0f, 27, 7, true, false, false, true, 104.2f},
        {2, false, 1, true, 10.0f, 1, 1, true, false, false, false, 0f},
    };

    static String b(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }

    static void dump(StringBuilder sb, String list, GenericSpriteRenderState s, int from) throws Exception {
        TextureDraw[] sp = (TextureDraw[]) LuaLoadEnvProbe.field(s, GenericSpriteRenderState.class, "sprite");
        Object[] st = (Object[]) LuaLoadEnvProbe.field(s, GenericSpriteRenderState.class, "style");
        for (int i = from; i < s.numSprites; i++) {
            TextureDraw d = sp[i];
            sb.append("DRAW ").append(list).append(' ').append(i).append(' ').append(d.type).append(' ')
                .append(d.tex == null ? "-" : d.tex.getName());
            for (float f : new float[]{d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3, d.u0, d.u1, d.u2, d.u3, d.v0, d.v1, d.v2, d.v3})
                sb.append(' ').append(b(f));
            for (int c : new int[]{d.col0, d.col1, d.col2, d.col3, d.a, d.b, d.c, d.d}) sb.append(' ').append(Integer.toHexString(c));
            sb.append(' ').append(st[i] == null ? "-" : st[i].getClass().getSimpleName());
            sb.append('\n');
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        LuaGameProbe.init(a);
        LuaGameProbe.clock();
        LuaBootProbe.events(LuaGameProbe::enter);
        StringBuilder sb = new StringBuilder();
        LuaGameProbe.step("Clock.render scenarios", () -> {
            try {
                java.lang.reflect.Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
                uf.setAccessible(true);
                sun.misc.Unsafe unsafe = (sun.misc.Unsafe) uf.get(null);
                Object fakePlayer = unsafe.allocateInstance(zombie.characters.IsoPlayer.class);
                zombie.core.Core core = zombie.core.Core.getInstance();
                zombie.GameTime gt = zombie.GameTime.getInstance();
                zombie.iso.weather.ClimateManager cm = zombie.iso.weather.ClimateManager.getInstance();
                Object temperature = LuaLoadEnvProbe.field(cm, "temperature");
                java.lang.reflect.Field fv = temperature.getClass().getDeclaredField("finalValue");
                fv.setAccessible(true);
                // the textures the clock asks for, loaded before the frame as a renderer's load jobs would have
                java.util.List<zombie.core.textures.Texture> wanted = new java.util.ArrayList<>();
                for (String f : new String[]{"ClockLargeBackground", "ClockSmallBackground", "ClockDivideLarge", "ClockDivideMedium", "DateDivideMedium", "DateDivideSmall",
                        "ClockDigitsMediumMinus", "ClockDigitsSmallMinus", "ClockDigitsMediumDot", "ClockDigitsSmallDot", "ClockDigitsMediumC", "ClockDigitsSmallC",
                        "ClockDigitsMediumF", "ClockDigitsSmallF", "ClockDigitsMediumE", "ClockDigitsSmallE", "ClockAmLarge", "ClockAmMedium", "ClockPmLarge", "ClockPmMedium",
                        "ClockAlarmLargeSet", "ClockAlarmMediumSet", "ClockAlarmLargeSound", "ClockAlarmMediumSound"})
                    wanted.add(zombie.core.textures.Texture.getSharedTexture("media/ui/ClockAssets/" + f + ".png"));
                for (String sz : new String[]{"Large", "Medium", "Small"})
                    for (int d = 0; d < 10; d++)
                        wanted.add(zombie.core.textures.Texture.getSharedTexture("media/ui/ClockAssets/ClockDigits" + sz + d + ".png"));
                // no renderer here: what its load jobs do for a loose PNG, by hand (ImageData: its size and the smallest
                // encompassing powers of two, then Texture.onBeforeReady and READY)
                for (zombie.core.textures.Texture t : wanted) {
                    if (t == null) continue;
                    java.awt.image.BufferedImage img = javax.imageio.ImageIO.read(new java.io.File(t.getName()));
                    Object id = LuaLoadEnvProbe.field(t, zombie.core.textures.Texture.class, "dataid");
                    Class<?> idc = zombie.core.textures.TextureID.class;
                    int w = img.getWidth(), h = img.getHeight();
                    LuaLoadEnvProbe.setField(id, idc, "width", w);
                    LuaLoadEnvProbe.setField(id, idc, "height", h);
                    LuaLoadEnvProbe.setField(id, idc, "widthHw", zombie.core.math.PZMath.smallestEncompassingPowerOfTwo(w));
                    LuaLoadEnvProbe.setField(id, idc, "heightHw", zombie.core.math.PZMath.smallestEncompassingPowerOfTwo(h));
                    ((zombie.asset.Asset) id).onCreated(zombie.asset.Asset.State.READY);
                    t.onBeforeReady();
                    t.onCreated(zombie.asset.Asset.State.READY);
                }
                int notReady = 0;
                for (zombie.core.textures.Texture t : wanted) if (t == null || !t.isReady()) notReady++;
                System.err.println("DBG textures not ready: " + notReady + " of " + wanted.size());
                for (int n = 0; n < SCENARIOS.length; n++) {
                    Object[] s = SCENARIOS[n];
                    int size = (Integer) s[0];
                    core.setOptionClockSize(size);
                    core.setOptionClock24Hour((Boolean) s[1]);
                    core.setOptionClockFormat((Integer) s[2]);
                    core.setOptionDisplayAsCelsius((Boolean) s[3]);
                    gt.setTimeOfDay((Float) s[4]);
                    gt.setDay((Integer) s[5]);
                    gt.setMonth((Integer) s[6]);
                    fv.setFloat(temperature, (Float) s[11]);
                    zombie.ui.Clock clock = new zombie.ui.Clock(1280 - (size == 2 ? 166 : 91), 10);
                    LuaLoadEnvProbe.setField(clock, zombie.ui.UIElement.class, "visible", true);
                    LuaLoadEnvProbe.setField(clock, zombie.ui.Clock.class, "digital", s[7]);
                    LuaLoadEnvProbe.setField(clock, zombie.ui.Clock.class, "isAlarmSet", s[8]);
                    LuaLoadEnvProbe.setField(clock, zombie.ui.Clock.class, "isAlarmRinging", s[9]);
                    if ((Boolean) s[10]) LuaLoadEnvProbe.setField(clock, zombie.ui.Clock.class, "clockPlayer", fakePlayer);
                    SpriteRenderState st = SpriteRenderer.instance.states.getPopulating();
                    int fromUi = st.stateUi.numSprites, fromMain = st.numSprites;
                    clock.render();
                    sb.append("SCENARIO ").append(n).append('\n');
                    dump(sb, "ui", st.stateUi, fromUi);
                    dump(sb, "main", st, fromMain);
                }
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
        });
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
