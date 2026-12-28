import java.io.File;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import zombie.ChunkMapFilenames;
import zombie.SandboxOptions;
import zombie.ZomboidFileSystem;
import zombie.audio.FMODAmbientWallLevelData;
import zombie.audio.FMODGlobalParameter;
import zombie.audio.MusicIntensityEvent;
import zombie.audio.MusicIntensityEvents;
import zombie.audio.MusicThreatConfig;
import zombie.audio.MusicThreatStatuses;
import zombie.audio.parameters.*;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

/**
 * What the ORIGINAL ambience parameters say on every square around the save's player: the chunk window of `chunkload` in
 * player 0's chunk map (CutawayProbe's setup), the player put on each square, then the `calculateCurrentValue` of
 * ParameterInside, ParameterClosestWallDistance, ParameterClosestExteriorWallDistance, ParameterRoomSize,
 * ParameterRoomTypeEx, ParameterZoneWaterSide and the seven ParameterZone, and FMODAmbientWallLevelData.isOutside /
 * passesSoundNorth / passesSoundWest. Then MusicIntensityEvents and MusicThreatStatuses over a script of random events.
 * Args: scratch, the save and window of cutaway, x0 y0 x1 y1, then the zones: type,name,x,y,w,h.
 */
public class AmbienceProbe {
    static Field find(Class<?> c, String n) throws Exception {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try {
                Field f = k.getDeclaredField(n);
                f.setAccessible(true);
                return f;
            } catch (NoSuchFieldException e) { }
        }
        throw new NoSuchFieldException(c + "." + n);
    }
    static Object g(Object o, String n) throws Exception { return find(o.getClass(), n).get(o); }
    static void s(Object o, String n, Object v) throws Exception { find(o.getClass(), n).set(o, v); }
    static void ss(Class<?> c, String n, Object v) throws Exception { find(c, n).set(null, v); }
    static int b(boolean v) { return v ? 1 : 0; }

    /** MusicIntensityEvents.update with `dt` ms since the one before; again from the same state when the clock ticked in it. */
    @SuppressWarnings("unchecked")
    static void updateAfter(MusicIntensityEvents e, long dt) throws Exception {
        ArrayList<MusicIntensityEvent> events = (ArrayList<MusicIntensityEvent>) g(e, "events");
        List<MusicIntensityEvent> before = List.copyOf(events);
        long[] elapsed = before.stream().mapToLong(MusicIntensityEvent::getElapsedTime).toArray();
        while (true) {
            long now = System.currentTimeMillis();
            s(e, "updateTimeMs", now - dt);
            e.update();
            if ((Long) g(e, "updateTimeMs") == now) return;
            events.clear();
            events.addAll(before);
            for (int i = 0; i < elapsed.length; i++) before.get(i).setElapsedTime(elapsed[i]);
        }
    }

    static void music(java.io.PrintStream out, File root) throws Exception {
        MusicIntensityEvents e = new MusicIntensityEvents();
        java.util.Random r = new java.util.Random(7L);
        String[] ids = {"A", "B", "C", "D", "E"};
        float[] intensity = {-10, 10, 30, -40, 20};
        long[] duration = {30000, 30000, 60000, -1, 5000};
        boolean[] multiple = {false, true, true, false, true};
        for (int i = 0; i < 400; i++) {
            StringBuilder line = new StringBuilder("M\t");
            for (int n = r.nextInt(3); n > 0; n--) {
                int k = r.nextInt(5);
                e.addEvent(ids[k], intensity[k], duration[k], multiple[k]);
                line.append(ids[k]);
            }
            long dt = r.nextInt(8000);
            updateAfter(e, dt);
            out.println(line + "\t" + dt + "\t" + e.getIntensity() + "\t" + e.getEventCount());
        }
        Class<?> st = Class.forName("zombie.audio.MusicThreatConfig$Status");
        java.lang.reflect.Constructor<?> c = st.getDeclaredConstructor();
        c.setAccessible(true);
        String[] names = {"MoodlePanic", "PlayerHealth", "ZombiesVisible", "ZombiesTargeting.DistantNotMoving",
            "ZombiesTargeting.NearbyNotMoving", "ZombiesTargeting.DistantMoving", "ZombiesTargeting.NearbyMoving"};
        float[] weight = {20, 20, 10, 10, 50, 500, 1000};
        @SuppressWarnings("unchecked")
        java.util.Map<String, Object> byId = (java.util.Map<String, Object>) find(MusicThreatConfig.class, "statusById").get(MusicThreatConfig.getInstance());
        for (int i = 0; i < names.length; i++) {
            Object status = c.newInstance();
            s(status, "id", names[i]);
            s(status, "intensity", weight[i]);
            byId.put(names[i], status);
        }
        IsoPlayer p = IsoPlayer.players[0];
        MusicThreatStatuses t = new MusicThreatStatuses(p);
        String[] counters = {"musicZombiesVisible", "musicZombiesTargetingDistantNotMoving", "musicZombiesTargetingNearbyNotMoving",
            "musicZombiesTargetingDistantMoving", "musicZombiesTargetingNearbyMoving"};
        for (int i = 0; i < 200; i++) {
            StringBuilder line = new StringBuilder("T");
            for (String n : counters) {
                int v = r.nextInt(3) == 0 ? r.nextInt(130) : 0;
                s(p.getStats(), n, v);
                line.append('\t').append(v);
            }
            float health = r.nextInt(101) / 100.0F;
            p.setHealth(health);
            t.update();
            out.println(line + "\t" + health + "\t" + t.getIntensity());
        }
    }

    public static void main(String[] a) throws Throwable {
        File save = new File(a[1]);
        int xa = Integer.parseInt(a[2]), ya = Integer.parseInt(a[3]), width = Integer.parseInt(a[4]);
        String[] cl = Arrays.copyOfRange(a, 1, 9);
        // the original's job order (wx, wy, loadInWorldStreamerThread called)
        List<int[]> jobs = new ArrayList<>();
        for (String line : CellLoadProbe.run(cl).split("\n")) {
            String[] w = line.split(" ");
            if (w[0].equals("LoadChunk")) jobs.add(new int[]{Integer.parseInt(w[1]), Integer.parseInt(w[2]), 0});
            if (w[0].equals("loadInWorldStreamerThread")) {
                int[] last = jobs.get(jobs.size() - 1);
                if (last[0] != Integer.parseInt(w[1]) || last[1] != Integer.parseInt(w[2])) throw new IllegalStateException(line);
                last[2] = 1;
            }
        }
        ServerHarness.run(a[0], new File[0], out -> {
            ChunkSaveProbe.setUp(save);
            File copy = new File(ZomboidFileSystem.instance.getGameModeCacheDir(), "ambience");
            for (int[] j : jobs) {
                File src = new File(save, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                if (!src.exists()) continue;
                File dst = new File(copy, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                dst.getParentFile().mkdirs();
                Files.copy(src.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            Core.gameSaveWorld("ambience");
            ChunkMapFilenames.instance = new ChunkMapFilenames();
            Field rf = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
            rf.setAccessible(true);
            rf.set(RandStandard.INSTANCE, new java.util.Random(12345L));
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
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

            // the player of the Continue (PlayerAimProbe's way: a real IsoPlayer on the server's cell)
            IsoCell cell = IsoWorld.instance.currentCell;
            IsoPlayer p = new IsoPlayer(cell, new SurvivorDesc(), xa, ya, 0);
            UIManager.speedControls = new SpeedControls();
            GameServer.server = false;
            IsoPlayer.setInstance(p);
            IsoPlayer.players[0] = p;
            p.setCurrent(null);
            p.dirtyRecalcGridStack = false;

            // player 0's chunk map: IsoCell.getGridSquare reads it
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
            for (IsoChunk c : placed) for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) for (IsoGridSquare sq : c.getSquaresForLevel(z))
                if (sq != null) sq.doGridNav(IsoGridSquare.cellGetSquare);
            Method adj = IsoChunk.class.getDeclaredMethod("checkAdjacentChunks");
            adj.setAccessible(true);
            for (IsoChunk c : placed) adj.invoke(c);
            int[] box = new int[4];
            for (int i = 0; i < 4; i++) box[i] = Integer.parseInt(a[9 + i]);
            // the zones of the arguments instead of the map's
            zombie.iso.IsoMetaGrid grid = IsoWorld.instance.metaGrid;
            for (var z : grid.getZonesIntersecting(box[0] - 60, box[1] - 60, Integer.MAX_VALUE, box[2] - box[0] + 120, box[3] - box[1] + 120))
                grid.removeZone(z);
            for (int i = 13; i < a.length; i++) {
                String[] w = a[i].split(",");
                grid.registerZone(w[1], w[0], Integer.parseInt(w[2]), Integer.parseInt(w[3]), 0, Integer.parseInt(w[4]), Integer.parseInt(w[5]));
            }
            FMODGlobalParameter[] ps = {new ParameterInside(), new ParameterClosestWallDistance(), new ParameterClosestExteriorWallDistance(),
                new ParameterRoomSize(), new ParameterRoomTypeEx(), new ParameterZoneWaterSide(),
                new ParameterZone("ZoneDeepForest", "DeepForest"), new ParameterZone("ZoneFarm", "Farm"), new ParameterZone("ZoneForest", "Forest"),
                new ParameterZone("ZoneNav", "Nav"), new ParameterZone("ZoneVegetation", "Vegitation"), new ParameterZone("ZoneTown", "TownZone"),
                new ParameterZone("ZoneTrailerPark", "TrailerPark")};
            for (int z = 0; z <= 1; z++) for (int y = box[1]; y < box[3]; y++) for (int x = box[0]; x < box[2]; x++) {
                IsoGridSquare sq = cell.getGridSquare(x, y, z);
                if (sq == null) continue;
                p.setX(x + 0.25F);
                p.setY(y + 0.75F);
                p.setZ(z);
                p.setCurrent(sq);
                StringBuilder line = new StringBuilder("P\t" + x + "\t" + y + "\t" + z);
                for (FMODGlobalParameter q : ps) line.append('\t').append(q.calculateCurrentValue());
                line.append('\t').append(b(FMODAmbientWallLevelData.isOutside(sq)));
                for (int i = 0; i < 2; i++)
                    line.append(b(FMODAmbientWallLevelData.passesSoundNorth(sq, i == 1))).append(b(FMODAmbientWallLevelData.passesSoundWest(sq, i == 1)));
                out.println(line);
            }
            music(out, null);
        });
    }
}
