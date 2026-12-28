import java.io.PrintStream;
import java.lang.reflect.Array;
import java.lang.reflect.Field;
import java.util.Map;
import java.util.Random;
import org.lwjgl.util.Rectangle;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.characters.IsoPlayer;
import zombie.core.Core;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.core.textures.Texture;
import zombie.iso.IsoCamera;
import zombie.iso.IsoWorld;
import zombie.iso.Vector2;
import zombie.iso.weather.fx.IsoWeatherFX;

// zombie.iso.weather.fx.IsoWeatherFX: init and update (the wind and the clouds, fog, snow and rain particles) with
// textures of fixed sizes, a seeded generator and a climate that changes, seen from outdoors and from a square without
// a mask.
public class WeatherFxProbe {
    static final float[] RAIN = {0.0F, 0.2F, 0.7F, 1.0F, 0.4F, 0.0F};
    static final float[] WIND = {0.0F, 0.3F, 0.9F, 0.5F, 1.0F, 0.1F};
    static final float[] ANGLE = {0.0F, 0.3F, 0.8F, -0.4F, -1.0F, 0.1F};
    static final float[] FOG = {0.0F, 0.6F, 1.0F, 0.0F, 0.2F, 0.9F};
    static final float[] CLOUD = {0.5F, 0.0F, 1.0F, 0.3F, 0.0F, 0.8F};
    static final float[] ZOOM = {1.0F, 0.5F, 2.5F, 1.75F, 1.0F, 2.0F};

    static String f(float v) { return Integer.toHexString(Float.floatToRawIntBits(v)); }

    @SuppressWarnings("unchecked")
    static void texture(String name, int w, int h) throws Exception {
        Texture t = new Texture();
        BodyProbe.set(t, Texture.class, "width", w);
        BodyProbe.set(t, Texture.class, "height", h);
        Field table = Texture.class.getDeclaredField("s_sharedTextureTable");
        table.setAccessible(true);
        ((Map<String, Texture>) table.get(null)).put("media/textures/weather/" + name + ".png", t);
    }

    public static void main(String[] a) throws Exception {
        ServerHarness.run(a[0], out -> {
            zombie.network.GameServer.server = false;
            for (int i = 0; i < 6; i++) {
                texture("clouds_" + i, 200 + i * 31, 100 + i * 17);
                texture("fog_" + i, 300 + i * 13, 150 + i * 11);
            }
            for (int i = 1; i < 4; i++) texture("snow_" + i, 4 + i, 5 + i);
            texture("fogwhite_tex", 32, 32);
            texture("fogcircle_tex", 512, 256);
            IsoPlayer pl = new IsoPlayer(IsoWorld.instance.currentCell, null, 8280, 11670, 0);
            IsoPlayer.players[0] = pl;
            IsoPlayer.setInstance(pl);
            IsoCamera.frameState.playerIndex = 0;
            IsoCamera.frameState.camCharacterSquare = null;
            Core.getInstance().offscreenBuffer.zoomEnabled = true;
            // WeatherFxMask.init, which a server skips: only what playerHasMaskToDraw reads
            zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask[] masks = (zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask[])
                BodyProbe.g(zombie.iso.weather.fx.WeatherFxMask.class, "playerMasks");
            for (int i = 0; i < masks.length; i++) masks[i] = new zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask();
            for (int limits = 1; limits <= 4; limits++) scenario(out, limits);
            zombie.network.GameServer.server = true;
        });
    }

    static void scenario(PrintStream out, int limits) throws Exception {
        SandboxOptions.instance.maxFogIntensity.setValue(limits);
        SandboxOptions.instance.maxRainFxIntensity.setValue(Math.min(limits, 3));
        Core.getInstance().setOptionPrecipitationSpeedMultiplier(limits == 2 ? 0.5F : 1.0F);
        BodyProbe.set(RandStandard.INSTANCE, RandAbstract.class, "rand", new Random(limits * 77L));
        BodyProbe.set(RandStandard.INSTANCE, RandAbstract.class, "id", 0);
        IsoWeatherFX fx = new IsoWeatherFX();
        fx.init();
        out.println("SCENARIO " + limits);
        dump(out, fx, -1);
        GameTime gt = GameTime.instance;
        for (int tick = 0; tick < 1200; tick++) {
            int at = tick / 200;
            if (tick % 200 == 0) {
                fx.setPrecipitationIntensity(RAIN[at]);
                fx.setWindIntensity(WIND[at]);
                fx.setWindPrecipIntensity(WIND[at] * WIND[at]);
                fx.setWindAngleIntensity(ANGLE[at]);
                fx.setFogIntensity(FOG[at]);
                fx.setCloudIntensity(CLOUD[at]);
                fx.setPrecipitationIsSnow(at == 1 || at == 4);
                float[] zoom = (float[]) BodyProbe.g(Core.getInstance().offscreenBuffer, "zoom");
                zoom[0] = ZOOM[at];
            }
            BodyProbe.setField(gt, "fpsMultiplier", limits == 3 ? 0.25F : 1.6F);
            fx.update();
            if (tick % 40 == 39) dump(out, fx, tick);
        }
    }

    static void dump(PrintStream out, IsoWeatherFX fx, int tick) throws Exception {
        out.println("TICK " + tick + " wind=" + f((Float) BodyProbe.g(fx, "windAngle")) + "," + f((Float) BodyProbe.g(fx, "windAngleClouds"))
            + " speed=" + f((Float) BodyProbe.g(fx, "windSpeed")) + "," + f((Float) BodyProbe.g(fx, "windSpeedFog"))
            + " draws=" + BodyProbe.g(RandStandard.INSTANCE, "id"));
        for (String name : new String[]{"cloudParticles", "fogParticles", "snowParticles", "rainParticles"}) {
            Object rect = BodyProbe.g(fx, name);
            Object parts = BodyProbe.g(rect, "particles");
            out.println(name + " render=" + BodyProbe.g(rect, "particlesToRender") + " alive=" + BodyProbe.g(rect, "particlesReqUpdCnt"));
            int n = Array.getLength(parts);
            for (int i = 0; i < n; i += n > 16 ? 64 : 1) {
                Object p = Array.get(parts, i);
                Vector2 at = (Vector2) BodyProbe.g(p, "position");
                Rectangle b = (Rectangle) BodyProbe.g(p, "bounds");
                out.println("  " + i + " at=" + f(at.x) + "," + f(at.y) + " bounds=" + b.getX() + "," + b.getY() + "," + b.getWidth() + "," + b.getHeight()
                    + " alpha=" + f((Float) BodyProbe.g(p, "renderAlpha")));
            }
        }
    }
}
