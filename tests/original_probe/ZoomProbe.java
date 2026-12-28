import java.io.PrintStream;
import java.lang.reflect.Field;
import zombie.GameTime;
import zombie.characters.IsoPlayer;
import zombie.core.textures.MultiTextureFBO2;

/** zombie.core.textures.MultiTextureFBO2: the levels of the option, the wheel's steps and the glide between them. */
public final class ZoomProbe {
    static final String[] OPTIONS = {
        "", ";;", "50;100;150;200", "200;50", "75", "25;250;25;33;x;100", "150;;125", "-100;+75", "999"
    };
    static final int[] WHEEL = { 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, 0, -1, -1, -1, -1, -1, -1, -1, -1, 1 };

    static String f(float v) { return Integer.toHexString(Float.floatToRawIntBits(v)); }

    public static void main(String[] args) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        Field u = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        IsoPlayer.players[0] = (IsoPlayer) ((sun.misc.Unsafe) u.get(null)).allocateInstance(IsoPlayer.class);
        for (float fps : new float[] { 0.25F, 1.0F, 3.0F }) {
            GameTime.instance.fpsMultiplier = fps;
            float ratio = GameTime.instance.getMultiplier() / GameTime.instance.getTrueMultiplier();
            for (String option : OPTIONS) {
                MultiTextureFBO2 z = new MultiTextureFBO2();
                z.setZoomLevelsFromOption(option);
                out.println("option '" + option + "' " + f(ratio) + " min " + f(z.getMinZoom()) + " max " + f(z.getMaxZoom()));
                for (int del : WHEEL) {
                    z.doZoomScroll(0, del);
                    StringBuilder s = new StringBuilder("wheel " + del + " " + f(z.getTargetZoom(0)));
                    for (int i = 0; i < 7; i++) {
                        z.update();
                        s.append(' ').append(f(z.getZoom(0)));
                    }
                    out.println(s);
                }
                z.zoomEnabled = false;
                z.doZoomScroll(0, 1);
                z.update();
                out.println("off " + f(z.getTargetZoom(0)) + " " + f(z.getZoom(0)) + " " + f(z.getMinZoom()) + " " + f(z.getMaxZoom()));
            }
        }
        out.flush();
        System.exit(0);
    }
}
