import fmod.fmod.FMODManager;
import fmod.javafmodJNI;
import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Random;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import zombie.AmbientStreamManager;
import zombie.ChunkMapFilenames;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.SoundManager;
import zombie.WorldSoundManager;
import zombie.ZomboidFileSystem;
import zombie.audio.BaseSoundBank;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.core.PerformanceSettings;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.debug.DebugOptions;
import zombie.iso.Alarm;
import zombie.iso.BuildingDef;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoMetaGrid;
import zombie.iso.IsoWorld;
import zombie.iso.RoomDef;
import zombie.iso.weather.ThunderStorm;
import zombie.network.GameServer;
import zombie.scripting.objects.CharacterTrait;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

/**
 * The sounds from beyond the player, on the ORIGINAL classes over the recording stand-in of FMOD: random commands on
 * GameTime.update (its clock held by the debug option), doMetaEvents, AmbientStreamManager's addRandomAmbient, doGunEvent,
 * updatePowerSupply, doAlarm, doOneShotAmbients and alarms (Alarm.update), ThunderStorm.enqueueThunderEvent and update,
 * getNearestBuilding, BuildingDef.getClosestPoint and IsoGridSquare.isRuralExtraFussy. The player stands on squares of the
 * save's window (AmbienceProbe's setup). Each command prints its result, the world sounds, the music events and every
 * native call.
 * Args: scratch, the save and window of cutaway, fmodtable, commands, x0 y0 x1 y1, then the zones: type,name,x,y,w,h.
 */
public class MetaSoundsProbe extends AmbienceProbe {
    static PrintStream out;
    static int n;
    static long lcg = 42, last = 100;
    static final List<String> music = new ArrayList<>();
    static final Pattern HANDLE = Pattern.compile(" -> (\\d+)$");

    static int rnd(int k) {
        lcg = lcg * 6364136223846793005L + 1442695040888963407L;
        return (int) ((lcg >>> 33) % k);
    }

    /** java.util.Random(7) with a seed that can be read and put back. */
    static final class Rng extends Random {
        long s = (7L ^ 0x5DEECE66DL) & ((1L << 48) - 1);
        @Override protected int next(int bits) {
            s = (s * 0x5DEECE66DL + 0xBL) & ((1L << 48) - 1);
            return (int) (s >>> (48 - bits));
        }
    }
    static final Rng RNG = new Rng();

    static void line(String cmd, Object result) {
        out.println(n++ + " " + cmd + " = " + result);
        for (String l : javafmodJNI.log) {
            out.println("  " + l);
            Matcher m = HANDLE.matcher(l);
            if (m.find()) last = Math.max(last, Long.parseLong(m.group(1)));
        }
        javafmodJNI.log.clear();
        for (String m : music) out.println("  music " + m);
        music.clear();
        for (var w : WorldSoundManager.instance.soundList)
            out.println("  world " + (w.source instanceof Alarm) + " " + w.x + " " + w.y + " " + w.z + " " + w.radius + " " + w.volume);
        WorldSoundManager.instance.soundList.clear();
    }

    static class Player extends IsoPlayer {
        boolean dead, deaf;
        Player(IsoCell c, int x, int y) { super(c, new SurvivorDesc(), x, y, 0); }
        @Override public boolean isDead() { return dead; }
        @Override public boolean hasTrait(CharacterTrait t) { return t == CharacterTrait.DEAF && deaf; }
        @Override public void triggerMusicIntensityEvent(String id) { music.add(id); }
    }

    static Method method(Class<?> c, String name, Class<?>... p) throws Exception {
        Method m = c.getDeclaredMethod(name, p);
        m.setAccessible(true);
        return m;
    }

    static void commands(int count, int[] box, Player p) throws Exception {
        GameTime gt = GameTime.instance;
        IsoCell cell = IsoWorld.instance.currentCell;
        IsoMetaGrid grid = IsoWorld.instance.metaGrid;
        AmbientStreamManager am = new AmbientStreamManager();
        AmbientStreamManager.instance = am;
        ThunderStorm storm = zombie.iso.weather.ClimateManager.getInstance().getThunderStorm();
        for (Object c : (Object[]) g(storm, "clouds")) s(c, "isRunning", false);
        DebugOptions.instance.freezeTimeOfDay.setValue(true);
        SandboxOptions.instance.helicopter.setValue(2);
        SandboxOptions.instance.metaEvent.setValue(2);
        SandboxOptions.instance.elecShutModifier.setValue(14);
        SandboxOptions.instance.timeSinceApo.setValue(1);
        s(gt, "helicopterDay1", -1);
        s(gt, "randomAmbientToday", true);
        s(gt, "gunFireEventToday", false);
        s(gt, "fpsMultiplier", 1.0F);
        s(gt, "multiplier", 1.0F);
        s(gt, "perObjectMultiplier", 1.0F);
        s(gt, "minutesPerDay", 60.0F);
        gt.setNightsSurvived(0);
        gt.setTimeOfDay(9.0F);
        Method metaEvents = method(GameTime.class, "doMetaEvents");
        Method power = method(AmbientStreamManager.class, "updatePowerSupply");
        PerformanceSettings.setLockFPS(60);
        s(IsoWorld.instance, "hydroPowerOn", false);
        for (int k = 0; k < count; k++) {
            int op = rnd(46);
            float day = gt.getTimeOfDay();
            String cmd;
            Object r = "";
            switch (op) {
                case 0, 1, 2, 3 -> {
                    float x = box[0] + rnd(box[2] - box[0]) + rnd(4) / 4.0F, y = box[1] + rnd(box[3] - box[1]) + rnd(4) / 4.0F;
                    p.setX(x); p.setY(y); p.setZ(0);
                    IsoGridSquare sq = cell.getGridSquare((int) x, (int) y, 0);
                    p.setCurrent(sq);
                    s(p, "square", sq);
                    cmd = "move " + x + " " + y;
                    if (sq != null) {
                        s(sq, "zone", grid.getZoneAt(sq.x, sq.y, 0));
                        r = sq.isRuralExtraFussy() + " " + sq.hasGridPower(3);
                    }
                }
                case 4, 5, 6, 7, 8 -> {
                    gt.lastLastTimeOfDay = day;
                    day += rnd(100) / 100.0F;
                    if (day >= 24.0F) { day -= 24.0F; gt.setNightsSurvived(gt.getNightsSurvived() + 1); }
                    gt.setTimeOfDay(day);
                    s(gt, "minutesMod", (int) ((day - (int) day) * 60.0F) / 10);
                    // a small chance: Rand.AdjustForFramerate of one frame per second
                    PerformanceSettings.setLockFPS(rnd(4) == 0 ? 60 : 0);
                    cmd = "time " + day;
                    gt.update(false);
                    r = g(gt, "randomAmbientToday");
                }
                case 9 -> { cmd = "meta events"; metaEvents.invoke(gt); r = g(gt, "gunFireEventToday") + " " + ((float[]) g(gt, "gunFireTimes"))[0]; }
                case 10, 11 -> { cmd = "ambient"; am.addRandomAmbient(); }
                case 12 -> { cmd = "gun"; am.doGunEvent(); }
                case 13, 14, 15 -> {
                    if (rnd(3) == 0) SandboxOptions.instance.elecShutModifier.setValue(rnd(2) == 0 ? -1 : 10000);
                    cmd = "power " + SandboxOptions.instance.getElecShutModifier();
                    Object event = g(am, "electricityShutOffEvent");
                    // power back: checkHaveElectricity lets every loaded object react, with draws of their own
                    boolean back = g(am, "electricityShutOffState").equals(0) && SandboxOptions.instance.doesPowerGridExist();
                    Field id = find(RandAbstract.class, "id");
                    long seed = RNG.s;
                    Object draws = id.get(RandStandard.INSTANCE);
                    power.invoke(am);
                    if (back) { RNG.s = seed; id.set(RandStandard.INSTANCE, draws); }
                    // the stand-in has no timeline: what its marker "ElectricityOff" does, at once
                    if (!event.equals(g(am, "electricityShutOffEvent"))) IsoWorld.instance.setHydroPowerOn(false);
                    r = IsoWorld.instance.isHydroPowerOn();
                }
                case 16, 17 -> {
                    cmd = "alarm";
                    IsoGridSquare sq = p.getCurrentSquare();
                    if (sq != null && sq.getRoom() != null) {
                        RoomDef room = sq.getRoom().def;
                        BuildingDef b = room.building;
                        b.alarmed = rnd(4) != 0;
                        b.alarmDecay = rnd(20) - 10;
                        b.setAllExplored(false);
                        SandboxOptions.instance.elecShutModifier.setValue(Math.max(-1, gt.getNightsSurvived() + rnd(10) - 5));
                        cmd += " " + room.x + " " + room.y + " " + b.alarmed + " " + b.alarmDecay;
                        am.doAlarm(room);
                        r = am.alarmList.size() + " " + b.alarmed + " " + room.isExplored();
                    }
                }
                case 18, 19, 20, 21, 22 -> {
                    cmd = "alarms";
                    for (int i = 0; i < am.alarmList.size(); i++) {
                        am.alarmList.get(i).update();
                        if (am.alarmList.get(i).finished) { am.alarmList.remove(i); i--; }
                    }
                    r = am.alarmList.size();
                }
                case 23, 24, 25, 26, 27 -> { cmd = "one shots"; am.doOneShotAmbients(); r = am.ambient.size(); }
                case 28, 29 -> {
                    int range = rnd(2) == 0 ? 400 : 16000;
                    int x = (int) p.getX() + rnd(range) - range / 2, y = (int) p.getY() + rnd(range) - range / 2;
                    boolean strike = rnd(2) == 0, rumble = rnd(2) == 0;
                    cmd = "thunder " + x + " " + y + " " + strike + " " + rumble;
                    storm.enqueueThunderEvent(x, y, strike, false, rumble);
                }
                case 30, 31, 32, 33, 34, 35 -> {
                    s(gt, "fpsMultiplier", 1.0F + rnd(40));
                    cmd = "storm";
                    storm.update(0.0);
                }
                case 36 -> { int v = 1 + rnd(3); cmd = "meta option " + v; SandboxOptions.instance.metaEvent.setValue(v); }
                case 37 -> { int v = 1 + rnd(5) / 4; cmd = "speed " + v; s(UIManager.getSpeedControls(), "currentSpeed", v); }
                case 38 -> { p.dead = rnd(4) == 0; p.deaf = rnd(4) == 0; cmd = "player " + p.dead + " " + p.deaf; }
                case 39, 40, 41, 42 -> {
                    long i = 101 + rnd((int) (last - 99));
                    int v = rnd(5);
                    cmd = "state " + i + " " + v;
                    javafmodJNI.states.put(i, v);
                }
                default -> {
                    float x = p.getX() + rnd(4000) / 4.0F - 500, y = p.getY() + rnd(4000) / 4.0F - 500;
                    BuildingDef b = AmbientStreamManager.getNearestBuilding(x, y);
                    cmd = "nearest " + x + " " + y;
                    if (b != null) {
                        org.joml.Vector2f c = new org.joml.Vector2f();
                        float d = b.getClosestPoint(x, y, c);
                        r = b.x + " " + b.y + " " + c.x + " " + c.y + " " + d;
                    }
                }
            }
            line(cmd, r + " r" + find(RandAbstract.class, "id").get(RandStandard.INSTANCE));
        }
    }

    public static void main(String[] a) throws Throwable {
        File save = new File(a[1]);
        int xa = Integer.parseInt(a[2]), ya = Integer.parseInt(a[3]), width = Integer.parseInt(a[4]);
        List<int[]> jobs = new ArrayList<>();
        for (String line : CellLoadProbe.run(Arrays.copyOfRange(a, 1, 9)).split("\n")) {
            String[] w = line.split(" ");
            if (w[0].equals("LoadChunk")) jobs.add(new int[]{Integer.parseInt(w[1]), Integer.parseInt(w[2]), 0});
            if (w[0].equals("loadInWorldStreamerThread")) jobs.get(jobs.size() - 1)[2] = 1;
        }
        ServerHarness.run(a[0], new File[0], o -> {
            out = o;
            ChunkSaveProbe.setUp(save);
            File copy = new File(ZomboidFileSystem.instance.getGameModeCacheDir(), "metasounds");
            for (int[] j : jobs) {
                File src = new File(save, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                if (!src.exists()) continue;
                File dst = new File(copy, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                dst.getParentFile().mkdirs();
                Files.copy(src.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            Core.gameSaveWorld("metasounds");
            ChunkMapFilenames.instance = new ChunkMapFilenames();
            find(RandAbstract.class, "rand").set(RandStandard.INSTANCE, new Random(12345L));
            Method gp = method(IsoChunk.class, "getFromPool");
            List<IsoChunk> placed = new ArrayList<>();
            ChunkSaveProbe.onStreamerThread(() -> {
                for (int[] j : jobs) {
                    IsoChunk ch = (IsoChunk) gp.invoke(null);
                    GameServer.server = false;
                    boolean loaded;
                    try {
                        loaded = ch.LoadChunk(j[0], j[1], null);
                        if (loaded && j[2] == 1) ch.loadInWorldStreamerThread();
                    } finally {
                        GameServer.server = true;
                    }
                    if (loaded && j[2] == 1) placed.add(ch);
                }
            });
            IsoCell cell = IsoWorld.instance.currentCell;
            Player p = new Player(cell, xa, ya);
            UIManager.speedControls = new SpeedControls();
            SpeedControls.instance = UIManager.speedControls;
            GameServer.server = false;
            IsoPlayer.setInstance(p);
            IsoPlayer.players[0] = p;
            p.setCurrent(null);
            ss(IsoChunkMap.class, "chunkGridWidth", width);
            ss(IsoChunkMap.class, "chunkWidthInTiles", width * 8);
            IsoChunkMap cm = cell.chunkMap[0];
            cm.ignore = false;
            int wx0 = (int) Math.floor(xa / 8.0F), wy0 = (int) Math.floor(ya / 8.0F);
            cm.setInitialPos(wx0, wy0);
            IsoChunk[] swap = new IsoChunk[width * width];
            s(cm, "chunksSwapA", swap);
            s(cm, "chunksSwapB", new IsoChunk[width * width]);
            s(cm, "readBufferA", true);
            for (IsoChunk c : placed) {
                int x = c.wx - wx0 + width / 2, y = c.wy - wy0 + width / 2;
                if (x < 0 || y < 0 || x >= width || y >= width) continue;
                swap[width * y + x] = c;
                c.loaded = true;
            }
            int[] box = new int[4];
            for (int i = 0; i < 4; i++) box[i] = Integer.parseInt(a[11 + i]);
            IsoMetaGrid grid = IsoWorld.instance.metaGrid;
            for (var z : grid.getZonesIntersecting(box[0] - 60, box[1] - 60, Integer.MAX_VALUE, box[2] - box[0] + 120, box[3] - box[1] + 120))
                grid.removeZone(z);
            for (int i = 15; i < a.length; i++) {
                String[] w = a[i].split(",");
                grid.registerZone(w[1], w[0], Integer.parseInt(w[2]), Integer.parseInt(w[3]), 0, Integer.parseInt(w[4]), Integer.parseInt(w[5]));
            }
            Core.soundDisabled = false;
            BaseSoundBank.instance = new fmod.fmod.FMODSoundBank();
            SoundManager.instance = new SoundManager();
            SoundEmitterProbe.tables(a[9]);
            // the scripts' handlers draw random numbers of their own
            Object events = find(zombie.Lua.LuaEventManager.class, "EventList").get(null);
            for (Object e : (List<?>) events) ((zombie.Lua.Event) e).callbacks.clear();
            WorldSoundManager.instance.soundList.clear();
            find(RandAbstract.class, "rand").set(RandStandard.INSTANCE, RNG);
            find(RandAbstract.class, "id").set(RandStandard.INSTANCE, 0);
            FMODManager.instance.tick();
            line("start", FMODManager.instance.getNumListeners());
            commands(Integer.parseInt(a[10]), box, p);
        });
    }
}
