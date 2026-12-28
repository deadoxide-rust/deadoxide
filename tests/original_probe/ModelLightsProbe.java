import java.io.File;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import zombie.ChunkMapFilenames;
import zombie.GameTime;
import zombie.ZomboidFileSystem;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.core.skinnedmodel.model.ModelInstance;
import zombie.core.textures.ColorInfo;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoRoomLight;
import zombie.iso.IsoWorld;
import zombie.iso.areas.IsoRoom;
import zombie.network.GameServer;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

// Oracle probe (tools/oracle.sh modellights): the ORIGINAL zombie.core.skinnedmodel.model.ModelInstance.PlayerData.updateLights,
// the ambient colour and the five effect lights the character's model shader gets (ModelSlotRenderData.init copies them), over
// real squares of the `chunkload` window (the loading code of LightingColorProbe). The square's light (IsoGridSquare.ILighting:
// its four lower vertex colours and its result lights) comes from tests/model_lights_scenarios.txt through a scripted
// ILighting set on the square (and on the square above), so the original class is fed exactly what the scenario says:
//   S <name> <outside> <room> <above> <x> <y> <z> <fx> <fy> <multiplier>      (floats as Float.floatToRawIntBits hex)
//   F <name> <phase> <frame> <ambient x y z> | <effect light i: x y z r g b radius> x5
//   ModelLightsProbe <scratch> <save dir> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file> <scenario file>
public class ModelLightsProbe {
    static String h(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }

    /// IsoGridSquare.ILighting with scripted vertex colours and result lights; the rest is never read by updateLights.
    static final class Scripted implements IsoGridSquare.ILighting {
        final int[] verts = new int[8];
        final List<IsoGridSquare.ResultLight> lights = new ArrayList<>();
        final ColorInfo info = new ColorInfo();
        public int lightverts(int i) { return verts[i]; }
        public float lampostTotalR() { return 0; }
        public float lampostTotalG() { return 0; }
        public float lampostTotalB() { return 0; }
        public boolean bSeen() { return true; }
        public boolean bCanSee() { return true; }
        public boolean bCouldSee() { return true; }
        public float darkMulti() { return 1; }
        public float targetDarkMulti() { return 1; }
        public ColorInfo lightInfo() { return info; }
        public void lightverts(int i, int v) { verts[i] = v; }
        public void lampostTotalR(float f) {}
        public void lampostTotalG(float f) {}
        public void lampostTotalB(float f) {}
        public void bSeen(boolean b) {}
        public void bCanSee(boolean b) {}
        public void bCouldSee(boolean b) {}
        public void darkMulti(float f) {}
        public void targetDarkMulti(float f) {}
        public int resultLightCount() { return lights.size(); }
        public IsoGridSquare.ResultLight getResultLight(int i) { return lights.get(i); }
        public void reset() {}
    }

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

            Constructor<ModelInstance.PlayerData> newData = ModelInstance.PlayerData.class.getDeclaredConstructor();
            newData.setAccessible(true);
            Method update = ModelInstance.PlayerData.class.getDeclaredMethod("updateLights", zombie.characters.IsoGameCharacter.class, boolean.class);
            update.setAccessible(true);
            GameTime gt = GameTime.getInstance();
            gt.fpsMultiplier = 1.0F;
            gt.multiplierBias = 1.0F;
            gt.perObjectMultiplier = 1.0F;
            for (String line : scenarios) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#")) continue;
                String[] parts = line.split(";");
                String[] w = parts[0].trim().split("\\s+");
                CutawayProbe.Pos pos = null;
                for (CutawayProbe.Pos q : walk) if (q.name().equals(w[1])) pos = q;
                float x = pos.x() + Float.parseFloat(w[2]), y = pos.y() + Float.parseFloat(w[3]), z = pos.z() + Float.parseFloat(w[4]);
                p.remote = true;
                p.mpTorchStrength = Float.parseFloat(w[5]);
                gt.setMultiplier(Float.parseFloat(w[6]));
                p.setX(x);
                p.setY(y);
                p.setZ(z);
                // IsoGameCharacter.setForwardDirection: normalized (Vector2.normalize), the iso direction from the angle
                p.setForwardDirection(pos.fx(), pos.fy());
                IsoGridSquare sq = cell.getGridSquare((int) Math.floor(x), (int) Math.floor(y), (int) Math.floor(z));
                IsoGridSquare above = cell.getGridSquare((int) Math.floor(x), (int) Math.floor(y), (int) Math.floor(z) + 1);
                p.setCurrent(sq);
                p.square = sq;
                Scripted here = new Scripted(), up = new Scripted();
                IsoGridSquare.ILighting oldHere = sq.lighting[0], oldUp = above == null ? null : above.lighting[0];
                sq.lighting[0] = here;
                if (above != null) above.lighting[0] = up;
                IsoRoom room = sq.getRoom();
                List<IsoRoomLight> added = new ArrayList<>();
                out.println("S\t" + w[0] + "\t" + (sq.isOutside() ? 1 : 0) + "\t" + (room != null ? 1 : 0) + "\t" + (above != null ? 1 : 0)
                    + "\t" + h(p.getX()) + "\t" + h(p.getY()) + "\t" + h(p.getZ()) + "\t" + h(p.getForwardDirectionX()) + "\t" + h(p.getForwardDirectionY())
                    + "\t" + h(gt.getMultiplier()) + "\t" + h(p.getTorchStrength()));
                ModelInstance.PlayerData data = null;
                int phase = -1, frames = 0;
                List<IsoGridSquare.ResultLight> lights = new ArrayList<>();
                int[] hv = new int[4], uv = new int[4], runHv = new int[4], runUv = new int[4];
                for (int i = 1; i <= parts.length; i++) {
                    String[] l = i < parts.length ? parts[i].trim().split("\\s+") : new String[]{"P", "0"};
                    if (l[0].equals("V") || l[0].equals("U")) {
                        // the colours from the next phase on
                        int[] v = l[0].equals("V") ? hv : uv;
                        for (int k = 0; k < 4; k++) v[k] = Integer.parseInt(l[k + 1]);
                    } else if (l[0].equals("RL")) {
                        if (room != null) {
                            IsoRoomLight rl = new IsoRoomLight(room, sq.x, sq.y, sq.z, 1, 1);
                            rl.id = Integer.parseInt(l[1]);
                            room.roomLights.add(rl);
                            added.add(rl);
                        }
                    } else if (l[0].equals("L")) {
                        IsoGridSquare.ResultLight r = new IsoGridSquare.ResultLight();
                        r.id = Integer.parseInt(l[1]);
                        r.x = Integer.parseInt(l[2]);
                        r.y = Integer.parseInt(l[3]);
                        r.z = Integer.parseInt(l[4]);
                        r.radius = Integer.parseInt(l[5]);
                        r.r = Float.parseFloat(l[6]);
                        r.g = Float.parseFloat(l[7]);
                        r.b = Float.parseFloat(l[8]);
                        r.flags = Integer.parseInt(l[9]);
                        lights.add(r);
                    } else if (l[0].equals("P")) {
                        // the lights gathered so far belong to the phase that is ending
                        if (phase >= 0) {
                            here.lights.clear();
                            here.lights.addAll(lights);
                            for (int k = 0; k < 4; k++) { here.verts[k] = runHv[k]; up.verts[k] = runUv[k]; }
                            for (int f = 0; f < frames; f++) {
                                boolean neverDone = data == null;
                                if (data == null) data = newData.newInstance();
                                update.invoke(data, p, neverDone);
                                StringBuilder sb = new StringBuilder("F\t" + w[0] + "\t" + phase + "\t" + f + "\t" + h(data.currentAmbient.x) + "\t"
                                    + h(data.currentAmbient.y) + "\t" + h(data.currentAmbient.z) + "\t|");
                                for (ModelInstance.EffectLight e : data.effectLightsMain) {
                                    sb.append("\t").append(h(e.x)).append(" ").append(h(e.y)).append(" ").append(h(e.z)).append(" ").append(h(e.r))
                                        .append(" ").append(h(e.g)).append(" ").append(h(e.b)).append(" ").append(e.radius);
                                }
                                out.println(sb);
                            }
                        }
                        phase++;
                        frames = Integer.parseInt(l[1]);
                        runHv = hv.clone();
                        runUv = uv.clone();
                        lights.clear();
                    }
                }
                for (IsoRoomLight rl : added) room.roomLights.remove(rl);
                sq.lighting[0] = oldHere;
                if (above != null) above.lighting[0] = oldUp;
            }
        }, true);
    }
}
