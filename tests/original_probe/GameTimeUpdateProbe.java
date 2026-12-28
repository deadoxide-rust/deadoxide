import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import se.krka.kahlua.vm.JavaFunction;
import zombie.AmbientStreamManager;
import zombie.BaseAmbientStreamManager;
import zombie.GameTime;
import zombie.Lua.LuaEventManager;
import zombie.Lua.LuaManager;
import zombie.SandboxOptions;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.core.PerformanceSettings;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.erosion.ErosionMain;
import zombie.iso.IsoWorld;
import zombie.iso.RoomDef;
import zombie.iso.sprite.IsoSpriteManager;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

/**
 * GameTime.update(false) of the ORIGINAL in single player, frame after frame with one living player (awake: SleepingEvent
 * is not part of it): random jumps of the clock, frame rates, speeds, pauses and sandbox options (MetaEvent, Helicopter,
 * ErosionDays), as IngameState.updateStuff calls it. Each frame prints the clock, the date, the stamps, the ambient, the
 * gunfire and helicopter fields, the player's hours, the erosion clock, how many numbers were drawn, and in order the Lua
 * events and the calls that make sounds. Args: scratch, frames.
 */
public class GameTimeUpdateProbe {
    static long lcg = 42;
    static final List<String> trace = new ArrayList<>();

    static int rnd(int k) {
        lcg = lcg * 6364136223846793005L + 1442695040888963407L;
        return (int) ((lcg >>> 33) % k);
    }

    static Field field(Class<?> c, String name) throws Exception {
        for (; c != null; c = c.getSuperclass())
            for (Field f : c.getDeclaredFields())
                if (f.getName().equals(name)) { f.setAccessible(true); return f; }
        throw new NoSuchFieldException(name);
    }
    static Object g(Object o, String name) throws Exception { return field(o.getClass(), name).get(o); }
    static void s(Object o, String name, Object v) throws Exception { field(o.getClass(), name).set(o, v); }
    static String h(float f) { return String.format("%08x", Float.floatToRawIntBits(f)); }

    static class Ambient extends BaseAmbientStreamManager {
        public void stop() {}
        public void doAlarm(RoomDef r) {}
        public void doAlarm(RoomDef r, boolean b) {}
        public void doGunEvent() { trace.add("gun"); }
        public void handleThunderEvent(int x, int y) {}
        public void init() {}
        public void addBlend(String n, float v, boolean a, boolean b, boolean c, boolean d) {}
        protected void addRandomAmbient() { trace.add("ambient"); }
        public void doOneShotAmbients() {}
        public void update() {}
        public void addAmbient(String n, int x, int y, int r, float v) {}
        public void addAmbientEmitter(float x, float y, int z, String n) {}
        public void addDaytimeAmbientEmitter(float x, float y, int z, String n) {}
        public void save(ByteBuffer b) {}
        public void load(ByteBuffer b, int v) {}
        public void checkHaveElectricity() {}
        public boolean isParameterInsideTrue() { return false; }
    }

    static class Player extends IsoPlayer {
        boolean dead;
        Player() { super(null); }
        @Override public boolean isDead() { return dead; }
        @Override public boolean isAlive() { return !dead; }
        @Override public boolean isAsleep() { return false; }
    }

    public static void main(String[] args) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir(args[0]);
        ZomboidFileSystem.instance.init();
        LuaManager.init();
        LuaManager.env.rawset("recordEvent", (JavaFunction) (frame, n) -> { trace.add((String) frame.get(0)); return 0; });
        for (String name : new String[]{"EveryOneMinute", "EveryTenMinutes", "EveryHours", "EveryDays"})
            LuaEventManager.AddEvent(name).callbacks.add(LuaCompiler.loadstring("recordEvent('" + name + "')", "probe", LuaManager.env));
        AmbientStreamManager.instance = new Ambient();
        UIManager.speedControls = (SpeedControls) unsafe().allocateInstance(SpeedControls.class);
        Player p = (Player) unsafe().allocateInstance(Player.class);
        IsoPlayer.players[0] = p;
        IsoPlayer.numPlayers = 1;
        IsoPlayer.setInstance(p);
        Field rand = RandAbstract.class.getDeclaredField("rand"), id = RandAbstract.class.getDeclaredField("id");
        rand.setAccessible(true);
        id.setAccessible(true);
        SandboxOptions o = SandboxOptions.instance;
        Method stamp = GameTime.class.getDeclaredMethod("setMinutesStamp");
        stamp.setAccessible(true);
        int frames = Integer.parseInt(args[1]);
        for (int run = 0; run < 4; run++) {
            o.erosionSpeed.setValue(3); // Normal, as the port's side
            o.erosionDays.setValue(new int[]{0, -1, 10, 1}[run]);
            GameTime t = new GameTime();
            GameTime.setInstance(t);
            t.setYear(1993); t.setMonth(run == 1 ? 1 : 11); t.setDay(26);
            t.setMinutesPerDay(new float[]{60, 90, 30, 1440}[run]);
            t.setTimeOfDay(9); t.setLastTimeOfDay(9);
            ErosionMain e = new ErosionMain(IsoSpriteManager.instance, false);
            s(e, "ticks", 0); s(e, "eTicks", 0); s(e, "epoch", 0);
            rand.set(RandStandard.INSTANCE, new Random(7 + run));
            id.set(RandStandard.INSTANCE, 0);
            s(UIManager.speedControls, "currentSpeed", 1);
            int fps = 60;
            PerformanceSettings.setLockFPS(fps);
            t.fpsMultiplier = 1;
            o.metaEvent.setValue(2);
            o.helicopter.setValue(2);
            for (int n = 0; n < frames; n++) {
                switch (rnd(40)) {
                    case 0 -> t.setTimeOfDay(rnd(24000) / 1000.0F);
                    case 1 -> t.setTimeOfDay(6.99F);
                    case 2 -> t.setTimeOfDay(23.99F);
                    case 3 -> { fps = new int[]{30, 60, 144}[rnd(3)]; PerformanceSettings.setLockFPS(fps); }
                    case 4 -> t.fpsMultiplier = Math.min((float) (60.0 / (10 + rnd(150))), 5.0F);
                    case 5 -> t.setMultiplier(new float[]{1, 5, 20, 40}[rnd(4)]);
                    case 6 -> s(UIManager.speedControls, "currentSpeed", rnd(4) == 0 ? 0 : 1);
                    case 7 -> o.metaEvent.setValue(1 + rnd(3));
                    case 8 -> o.helicopter.setValue(1 + rnd(4));
                    case 9 -> { // the helicopter is due
                        s(t, "helicopterDay1", t.getNightsSurvived());
                        s(t, "helicopterTime1Start", (int) t.getTimeOfDay() - 1);
                        s(t, "helicopterTime1End", (int) t.getTimeOfDay() + 3);
                        IsoWorld.instance.helicopter.deactivate();
                    }
                    case 10 -> p.dead = rnd(4) == 0;
                    case 11 -> t.setMultiplier(1);
                    default -> {}
                }
                trace.clear();
                boolean chopper = IsoWorld.instance.isHelicopterActive();
                t.lastLastTimeOfDay = t.getLastTimeOfDay();
                t.setLastTimeOfDay(t.getTimeOfDay());
                t.update(false);
                if (!chopper && IsoWorld.instance.isHelicopterActive()) trace.add("chopper");
                out.println(n + " " + h(t.getTimeOfDay()) + " " + t.getYear() + "-" + t.getMonth() + "-" + t.getDay()
                    + " n" + t.getNightsSurvived() + " s" + t.getMinutesStamp() + " m" + g(t, "minutesMod") + " a" + h((float) g(t, "ambient"))
                    + " g" + g(t, "gunFireEventToday") + ":" + h(((float[]) g(t, "gunFireTimes"))[0]) + " r" + g(t, "randomAmbientToday")
                    + " c" + g(t, "helicopterDay1") + ":" + g(t, "helicopterTime1Start") + ":" + g(t, "helicopterTime1End")
                    + " h" + String.format("%016x", Double.doubleToRawLongBits(p.getHoursSurvived()))
                    + " e" + g(e, "ticks") + ":" + g(e, "eTicks") + ":" + g(e, "epoch")
                    + " d" + id.get(RandStandard.INSTANCE) + " x" + h(t.getMultiplier()) + " " + String.join(",", trace));
            }
        }
        out.flush();
        Runtime.getRuntime().halt(0);
    }

    static sun.misc.Unsafe unsafe() throws Exception {
        Field f = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        f.setAccessible(true);
        return (sun.misc.Unsafe) f.get(null);
    }
}
