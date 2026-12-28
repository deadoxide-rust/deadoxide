import java.lang.reflect.Field;
import zombie.GameTime;
import zombie.iso.SearchMode;

/** Oracle probe (tools/oracle.sh searchmode): zombie.iso.SearchMode driven by a fixed script (enable, fade in and out
 * through update() with GameTime.setMultiplier fixing getTimeDelta, override, the floats' setters, equalise, and reset). After each step every player's state is printed, floats as raw bits. Compared with
 * `pz-dump searchmode`. */
public class SearchModeProbe {
    static final float[] MULTS = {1.0F, 1.5F, 0.25F, 3.0F};
    static StringBuilder sb = new StringBuilder();

    static String f(float v) {
        return Integer.toHexString(Float.floatToIntBits(v));
    }

    static Object field(Object o, String name) throws Exception {
        Field fd = o.getClass().getDeclaredField(name);
        fd.setAccessible(true);
        return fd.get(o);
    }

    static void fl(String name, SearchMode.SearchModeFloat x) {
        sb.append(' ').append(name).append(' ').append(f(x.getExterior())).append(' ').append(f(x.getTargetExterior()))
            .append(' ').append(f(x.getInterior())).append(' ').append(f(x.getTargetInterior())).append(' ')
            .append(f(x.getMin())).append(' ').append(f(x.getMax())).append(' ').append(f(x.getStepsize()));
    }

    static void dump(String step) throws Exception {
        SearchMode sm = SearchMode.getInstance();
        sb.append("STEP ").append(step).append(" fade ").append(f(sm.getFadeTime())).append('\n');
        for (int i = 0; i < 4; i++) {
            SearchMode.PlayerSearchMode p = sm.getSearchModeForPlayer(i);
            sb.append(" P").append(i).append(' ').append(sm.isOverride(i)).append(' ').append(sm.isOverrideSearchManager(i))
                .append(' ').append(sm.isEnabled(i)).append(' ').append(p.isShaderEnabled()).append(' ')
                .append(f((Float) field(p, "timer"))).append(' ').append(field(p, "doFadeIn")).append(' ')
                .append(field(p, "doFadeOut"));
            fl("radius", p.getRadius());
            fl("gradientWidth", p.getGradientWidth());
            fl("blur", p.getBlur());
            fl("desat", p.getDesat());
            fl("darkness", p.getDarkness());
            sb.append('\n');
        }
    }

    static void update(int k) {
        GameTime.getInstance().setMultiplier(MULTS[k % MULTS.length]);
        sb.append("DELTA ").append(f(GameTime.getInstance().getTimeDelta())).append('\n');
        SearchMode.getInstance().update();
    }

    public static void main(String[] args) throws Exception {
        // GameTime.getMultiplier reads GameClient, whose static init draws from Rand
        // 42.23: RandStandard builds its generator in its constructor (no init())
        SearchMode sm = SearchMode.getInstance();
        dump("new");
        sm.setEnabled(0, true);
        sm.setEnabled(2, true);
        dump("enable 0 2");
        for (int k = 0; k < 90; k++) {
            update(k);
            dump("fadein " + k);
        }
        sm.setFadeTime(0.5F);
        sm.setEnabled(0, false);
        sm.setEnabled(2, true);
        for (int k = 0; k < 50; k++) {
            update(k);
            dump("fadeout " + k);
        }
        sm.setOverride(1, true);
        sm.setOverrideSearchManager(1, true);
        sm.setEnabled(1, true);
        update(1);
        dump("override 1");
        sm.setEnabled(3, true);
        sm.setEnabled(3, false);
        sm.setEnabled(3, true);
        update(2);
        dump("toggle 3");
        SearchMode.SearchModeFloat r = sm.getRadius(2);
        r.set(10.0F, 3.5F, -2.0F, 7.25F);
        sm.getBlur(2).setAll(0.3F);
        sm.getDarkness(2).setTargets(0.9F, 0.1F);
        sm.getDesat(2).setExterior(0.123F);
        sm.getDesat(2).setTargetInterior(0.456F);
        dump("set 2");
        for (int k = 0; k < 400; k++) {
            r.equalise();
            sm.getDarkness(2).equalise();
        }
        dump("equalise 2");
        r.update(0.37F);
        sm.getGradientWidth(2).reset();
        sm.getBlur(2).resetAll();
        dump("update reset 2");
        SearchMode.reset();
        dump("reset");
        System.out.print(sb);
    }
}
