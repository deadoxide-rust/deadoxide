import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import zombie.ChunkMapFilenames;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.iso.LightingJNI;
import zombie.iso.IsoDirections;
import zombie.iso.Vector2;
import zombie.iso.weather.ClimateManager;
import zombie.core.textures.ColorInfo;
import zombie.characters.CharacterStat;
import zombie.scripting.objects.CharacterTrait;
import zombie.scripting.objects.MoodleType;
import java.util.Map;
import zombie.network.GameServer;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

// Oracle probe (tools/oracle.sh lightingcolor): the colour half of the ORIGINAL native Lighting64.dll, driven headless by the
// ORIGINAL zombie.iso.LightingJNI over the chunk window of `chunkload` (the loading code of LightingVisProbe). Per scenario
// of tests/lighting_color_scenarios.txt (render settings, the player's walk position, lights): the original Java feed
// (stateBeginUpdate / updatePlayer / stateEndFrame / updateChunk of every chunk / stateEndUpdate) for a few frames, then
// getSquareLighting of the squares around the player: `A x y z <43 ints>` (vis, colour, darkMulti x 100000, target x 100000,
// light level, 8 corner colours, the lights that reach the square).
// A part `T x y z r g b angleX angleY dist strength cone dot focusing` of a scenario is a LightingJNI.updateTorch (lightingtorch).
//   LightingColorProbe <scratch> <save dir> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file> <scenario file>
public class LightingColorProbe {
    static int b(boolean v) { return v ? 1 : 0; }

    public static void main(String[] a) throws Throwable {
        File save = new File(a[1]);
        int xa = Integer.parseInt(a[2]), ya = Integer.parseInt(a[3]), width = Integer.parseInt(a[4]);
        List<CutawayProbe.Pos> walk = CutawayProbe.readWalk(a[a.length - 2]);
        List<String> scenarios = Files.readAllLines(new File(a[a.length - 1]).toPath());
        String[] cl = Arrays.copyOfRange(a, 1, 9);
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
            File copy = new File(ZomboidFileSystem.instance.getGameModeCacheDir(), "cutaway");
            for (int[] j : jobs) {
                File src = new File(save, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                if (!src.exists()) continue;
                File dst = new File(copy, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                dst.getParentFile().mkdirs();
                Files.copy(src.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            Core.gameSaveWorld("cutaway");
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
            IsoCell cell = IsoWorld.instance.currentCell;
            IsoPlayer p = new IsoPlayer(cell, new SurvivorDesc(), xa, ya, 0);
            UIManager.speedControls = new SpeedControls();
            GameServer.server = false;
            IsoPlayer.setInstance(p);
            IsoPlayer.players[0] = p;
            p.setCurrent(null);
            p.dirtyRecalcGridStack = false;
            CutawayProbe.ss(IsoChunkMap.class, "chunkGridWidth", width);
            CutawayProbe.ss(IsoChunkMap.class, "chunkWidthInTiles", width * 8);
            IsoChunkMap cm = cell.chunkMap[0];
            cm.ignore = false;
            int wx0 = (int) Math.floor(xa / 8.0F), wy0 = (int) Math.floor(ya / 8.0F);
            cm.setInitialPos(wx0, wy0);
            IsoChunk[] swap = new IsoChunk[width * width];
            CutawayProbe.s(cm, "chunksSwapA", swap);
            CutawayProbe.s(cm, "chunksSwapB", new IsoChunk[width * width]);
            CutawayProbe.s(cm, "readBufferA", true);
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
            for (int i = 0; i < 4; i++) cell.playerWindowPeekingRoomId[i] = -1L;

            // the native library through the original class
            LightingJNI.init();
            int seenFed = 0, total = 0;
            for (IsoChunk c : placed) for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) for (IsoGridSquare sq : c.getSquaresForLevel(z))
                if (sq != null) { total++; if (sq.isSeen(0)) seenFed++; }
            out.println("H\t" + placed.size() + "\t" + wx0 + "\t" + wy0 + "\t" + seenFed + "\t" + total);
            int radius = Integer.parseInt(System.getenv().getOrDefault("LIGHTCOLOR_RADIUS", "5"));
            long nanos = 1_000_000_000L;
            int[] arr = new int[64];
            int frames = Integer.parseInt(System.getenv().getOrDefault("LIGHTCOLOR_FRAMES", "3"));
            for (String line : scenarios) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#")) continue;
                String[] parts = line.split(";");
                String[] w = parts[0].trim().split("\\s+");
                CutawayProbe.Pos pos = null;
                for (CutawayProbe.Pos q : walk) if (q.name().equals(w[1])) pos = q;
                float rmod = Float.parseFloat(w[2]), gmod = Float.parseFloat(w[3]), bmod = Float.parseFloat(w[4]);
                float ambient = Float.parseFloat(w[5]), night = Float.parseFloat(w[6]);
                float viewDist = Float.parseFloat(w[7]), viewDistMax = Float.parseFloat(w[8]);
                int sky = Integer.parseInt(w[9]);
                float lsu = Float.parseFloat(w[10]);
                p.setX(pos.x());
                p.setY(pos.y());
                p.setZ(pos.z());
                p.getForwardDirection().set(pos.fx(), pos.fy());
                p.setForwardIsoDirection(IsoDirections.fromAngle(pos.fx(), pos.fy()));
                IsoGridSquare sq = cell.getGridSquare((int) Math.floor(pos.x()), (int) Math.floor(pos.y()), (int) Math.floor(pos.z()));
                p.setCurrent(sq);
                p.square = sq;
                for (int i = 0; i < 120; i++) LightingJNI.calculateVisionCone(p);
                int lightId = 1000;
                for (int i = 1; i < parts.length; i++) {
                    String[] l = parts[i].trim().split("\\s+");
                    if (l[0].equals("L")) {
                        LightingJNI.addLight(lightId + i, Integer.parseInt(l[1]), Integer.parseInt(l[2]), Integer.parseInt(l[3]) + 32, Integer.parseInt(l[4]),
                            Float.parseFloat(l[5]), Float.parseFloat(l[6]), Float.parseFloat(l[7]), -1, true);
                    }
                    if (l[0].equals("R")) {
                        LightingJNI.addRoomLight(lightId + i, 7L, 100L + i, Integer.parseInt(l[1]), Integer.parseInt(l[2]), Integer.parseInt(l[3]) + 32,
                            Integer.parseInt(l[4]), Integer.parseInt(l[5]), l[6].equals("1"));
                    }
                    if (l[0].equals("T")) {
                        float[] t = new float[14];
                        for (int k = 1; k < 14; k++) t[k] = Float.parseFloat(l[k]);
                        LightingJNI.updateTorch(lightId + i, t[1], t[2], t[3] + 32.0F, t[4], t[5], t[6], t[7], t[8], t[9], t[10], l[11].equals("1"), t[12], (int) t[13]);
                    }
                }
                out.println("S\t" + w[0] + "\t" + pos.name() + "\t" + line.substring(line.indexOf(w[2])));
                for (int frame = 0; frame < frames; frame++) {
                    LightingJNI.stateBeginUpdate(0, cm.getWorldXMin(), cm.getWorldYMin(), width, width);
                    try {
                        LightingJNI.updatePlayer(0);
                        LightingJNI.stateEndFrame(rmod, gmod, bmod, ambient, night, viewDist, viewDistMax, frame == 0, frame == 0 ? lsu : 0.0F, sky);
                        if (frame == 0) {
                            for (IsoChunk c : placed) {
                                if (!c.loaded) continue;
                                Arrays.fill(c.lightCheck, true);
                                for (int z = c.getMinLevel(); z <= c.getMaxLevel(); z++) Arrays.fill(c.getLevelData(z).lightCheck, true);
                                LightingJNI.updateChunk(0, c);
                                c.lightCheck[0] = false;
                                c.lightingNeverDone[0] = !LightingJNI.chunkLightingDone(c.wx, c.wy);
                            }
                        }
                    } finally {
                        LightingJNI.stateEndUpdate();
                    }
                    for (int tries = 0; tries < 60; tries++) {
                        LightingJNI.DoLightingUpdateNew(nanos += 33_000_000L, frame == 0);
                        Thread.sleep(2);
                    }
                }
                int px = (int) Math.floor(pos.x()), py = (int) Math.floor(pos.y());
                for (int z = 0; z <= 1; z++) for (int y = py - radius; y <= py + radius; y++) for (int x = px - radius; x <= px + radius; x++) {
                    if (cell.getGridSquare(x, y, z) == null) continue;
                    if (!LightingJNI.getSquareLighting(0, x, y, z + 32, arr)) continue;
                    out.println("A\t" + x + "\t" + y + "\t" + z + "\t" + Arrays.toString(Arrays.copyOf(arr, 43)));
                }
                for (int i = 1; i < parts.length; i++) {
                    String[] l = parts[i].trim().split("\\s+");
                    if (l[0].equals("L")) LightingJNI.removeLight(lightId + i);
                    if (l[0].equals("R")) LightingJNI.removeRoomLight(lightId + i);
                    if (l[0].equals("T")) LightingJNI.removeTorch(lightId + i);
                }
            }
        }, true);
    }
}
