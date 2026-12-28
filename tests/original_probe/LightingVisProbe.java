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

// Oracle probe (tools/oracle.sh lightingvis): the ORIGINAL native Lighting64.dll, driven headless by the ORIGINAL
// zombie.iso.LightingJNI (no GL: the DLL imports only KERNEL32). World: the chunk window of `chunkload`/`cutaway`
// (same loading code as CutawayProbe). Then, per walk position (tests/cutaway_walk.txt: x y z forwardX forwardY):
//   LightingJNI.stateBeginUpdate / playerSet / stateEndFrame / updateChunk (the ORIGINAL Java feed of every chunk,
//   lightCheck forced true) / chunkLightingDone / stateEndUpdate, then DoLightingUpdateNew on this thread until the
//   state counter moves, then getSquareLighting / getCouldSee / getCanSee / getSeen over the squares around the player.
// Inputs the Java side computes from the live game and the probe fixes: look vector = the forward vector normalised,
// vision cone = degreesToCone(144) (a rested player in daylight), perception distance 3.5, render settings (1,1,1,
// ambient 0.8, night 0, view distance 42), sky light level 0, nothing seen yet.
// Second half (tests/lighting_vis_players.txt): the player inputs of the library come from the ORIGINAL
// LightingJNI.updatePlayer over a live IsoPlayer whose stats, moodle levels, traits, the day light of the climate and
// the cached light of its square and of the square in front the probe sets; `S` lines print what updatePlayer hands
// to playerSet (re-derived from the same public methods, the cone from the lerp field), `P`/`Q` lines the result.
//   LightingVisProbe <scratch> <save dir> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file> <players file>
public class LightingVisProbe {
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
            int radius = Integer.parseInt(System.getenv().getOrDefault("LIGHTVIS_RADIUS", "12"));
            long nanos = 1_000_000_000L;
            for (CutawayProbe.Pos pos : walk) {
                p.setX(pos.x());
                p.setY(pos.y());
                p.setZ(pos.z());
                p.getForwardDirection().set(pos.fx(), pos.fy());
                IsoGridSquare sq = cell.getGridSquare((int) Math.floor(pos.x()), (int) Math.floor(pos.y()), (int) Math.floor(pos.z()));
                p.setCurrent(sq);
                float len = (float) Math.sqrt(pos.fx() * pos.fx() + pos.fy() * pos.fy());
                float lx = len == 0.0F ? 0.0F : pos.fx() / len, ly = len == 0.0F ? 0.0F : pos.fy() / len;
                for (int pass = 0; pass < 3; pass++) {
                    LightingJNI.stateBeginUpdate(0, cm.getWorldXMin(), cm.getWorldYMin(), width, width);
                    try {
                        LightingJNI.playerSet(pos.x(), pos.y(), pos.z() + 32.0F, lx, ly, false, false, false, false, 0.0F, 3.5F, (144.0F - 180.0F) / 180.0F);
                        LightingJNI.stateEndFrame(1.0F, 1.0F, 1.0F, 0.8F, 0.0F, 42.0F, 42.0F, pass == 0, pass == 0 ? 100.0F : 0.0F, 0);
                        if (pass == 0) {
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
                    int tries = 0;
                    while (tries < 200) {
                        LightingJNI.DoLightingUpdateNew(nanos += 33_000_000L, pass == 0);
                        Thread.sleep(2);
                        tries++;
                    }
                }
                out.println("P\t" + pos.name() + "\t" + pos.x() + "\t" + pos.y() + "\t" + pos.z() + "\t" + pos.fx() + "\t" + pos.fy());
                int[] arr = new int[64];
                int px = (int) Math.floor(pos.x()), py = (int) Math.floor(pos.y());
                for (int z = 0; z <= 3; z++) for (int y = py - radius; y <= py + radius; y++) for (int x = px - radius; x <= px + radius; x++) {
                    if (cell.getGridSquare(x, y, z) == null) continue;
                    boolean ok = LightingJNI.getSquareLighting(0, x, y, z + 32, arr);
                    if (!ok) continue;
                    out.println("Q\t" + x + "\t" + y + "\t" + z + "\t" + (arr[0] & 7) + "\t" + b(LightingJNI.getSeen(0, x, y, z + 32)) + b(LightingJNI.getCanSee(0, x, y, z + 32)) + b(LightingJNI.getCouldSee(0, x, y, z + 32)));
                    if (System.getenv("LIGHTVIS_FULL") != null) out.println("A\t" + Arrays.toString(arr));
                }
            }
            // second half: LightingJNI.updatePlayer over live character state
            CharacterTrait[] allTraits = {CharacterTrait.DEAF, CharacterTrait.EAGLE_EYED, CharacterTrait.HARD_OF_HEARING,
                CharacterTrait.KEEN_HEARING, CharacterTrait.NIGHT_VISION, CharacterTrait.SHORT_SIGHTED};
            String[] traitIds = {"Deaf", "EagleEyed", "HardOfHearing", "KeenHearing", "NightVision", "ShortSighted"};
            int sradius = 6;
            for (String line : scenarios) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#")) continue;
                String[] w = line.split("\\s+");
                CutawayProbe.Pos pos = null;
                for (CutawayProbe.Pos q : walk) if (q.name().equals(w[1])) pos = q;
                float fatigue = Float.parseFloat(w[2]), intox = Float.parseFloat(w[3]);
                int drunk = Integer.parseInt(w[4]), panic = Integer.parseInt(w[5]);
                float day = Float.parseFloat(w[7]);
                String[] lh = w[8].split(","), la = w[9].split(",");
                p.setX(pos.x());
                p.setY(pos.y());
                p.setZ(pos.z());
                p.getForwardDirection().set(pos.fx(), pos.fy());
                p.setForwardIsoDirection(IsoDirections.fromAngle(pos.fx(), pos.fy()));
                IsoGridSquare sq = cell.getGridSquare((int) Math.floor(pos.x()), (int) Math.floor(pos.y()), (int) Math.floor(pos.z()));
                p.setCurrent(sq);
                p.square = sq; // IsoGameCharacter.isInARoom reads the `square` field, which the game sets with `current`
                p.getStats().set(CharacterStat.FATIGUE, fatigue);
                p.getStats().set(CharacterStat.INTOXICATION, intox);
                Map<?, ?> moodles = (Map<?, ?>) CutawayProbe.g(p.getMoodles(), "moodles");
                CutawayProbe.s(moodles.get(MoodleType.DRUNK), "moodleLevel", drunk);
                CutawayProbe.s(moodles.get(MoodleType.PANIC), "moodleLevel", panic);
                java.util.Set<String> want = new java.util.HashSet<>(Arrays.asList(w[6].split(",")));
                for (int i = 0; i < allTraits.length; i++) p.getCharacterTraits().set(allTraits[i], want.contains(traitIds[i]));
                ClimateManager.getInstance().setDayLightStrength(day);
                IsoGridSquare ahead = sq == null ? null : sq.getAdjacentSquare(p.getDir());
                if (sq != null) ((ColorInfo[]) CutawayProbe.g(sq, "lightInfo"))[0] = new ColorInfo(Float.parseFloat(lh[0]), Float.parseFloat(lh[1]), Float.parseFloat(lh[2]), 1.0F);
                if (ahead != null) ((ColorInfo[]) CutawayProbe.g(ahead, "lightInfo"))[0] = new ColorInfo(Float.parseFloat(la[0]), Float.parseFloat(la[1]), Float.parseFloat(la[2]), 1.0F);
                for (int i = 0; i < 120; i++) LightingJNI.calculateVisionCone(p);
                for (int pass = 0; pass < 3; pass++) {
                    LightingJNI.stateBeginUpdate(0, cm.getWorldXMin(), cm.getWorldYMin(), width, width);
                    try {
                        LightingJNI.updatePlayer(0);
                        LightingJNI.stateEndFrame(1.0F, 1.0F, 1.0F, 0.8F, 0.0F, 42.0F, 42.0F, pass == 0, pass == 0 ? 100.0F : 0.0F, 0);
                        if (pass == 0) {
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
                        LightingJNI.DoLightingUpdateNew(nanos += 33_000_000L, pass == 0);
                        Thread.sleep(2);
                    }
                }
                Vector2 look = p.getLookVector(new Vector2());
                float cone = ((float) CutawayProbe.gs(LightingJNI.class, "visionConeLerp") - 180.0F) / 180.0F;
                out.println("S\t" + w[0] + "\t" + pos.name() + "\t" + p.getX() + "\t" + p.getY() + "\t" + (p.getZ() + 32.0F) + "\t" + look.x + "\t" + look.y
                    + "\t" + p.reanimatedCorpse + "\t" + p.isGhostMode() + "\t" + p.hasTrait(CharacterTrait.SHORT_SIGHTED) + "\t" + p.getEffectiveFatigue()
                    + "\t" + p.getDetectionRange() + "\t" + cone + "\t" + p.getDir().ordinal() + "\t" + (sq != null) + "\t" + (ahead != null) + "\t" + p.isInARoom());
                int[] arr = new int[64];
                int px = (int) Math.floor(pos.x()), py = (int) Math.floor(pos.y());
                for (int z = 0; z <= 1; z++) for (int y = py - sradius; y <= py + sradius; y++) for (int x = px - sradius; x <= px + sradius; x++) {
                    if (cell.getGridSquare(x, y, z) == null) continue;
                    if (!LightingJNI.getSquareLighting(0, x, y, z + 32, arr)) continue;
                    out.println("Q\t" + x + "\t" + y + "\t" + z + "\t" + (arr[0] & 7));
                }
            }
        }, true);
    }
}
