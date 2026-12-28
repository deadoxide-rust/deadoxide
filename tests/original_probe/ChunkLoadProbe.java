import java.io.File;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import zombie.ChunkMapFilenames;
import zombie.ZomboidFileSystem;
import zombie.core.Core;
import zombie.core.random.RandStandard;
import zombie.iso.IsoChunk;
import zombie.iso.IsoGridSquare;
import zombie.iso.SpriteDetails.IsoFlagType;
import zombie.network.GameServer;

// Oracle probe (tools/oracle.sh chunkload): the chunk DATA a single-player Continue loads, by the ORIGINAL
// IsoChunk.LoadChunk(wx, wy, null) (LoadOrCreate: LoadFromDisk when the save has map/<wx>/<wy>.bin, else LoadBrandNew:
// CellLoader.LoadCellBinaryChunk over the 2x2 generation block, WorldGenChunk.generateChunks, Basements.onNewChunkLoaded;
// then ZoneGenerator.genForaging) and IsoChunk.loadInWorldStreamerThread, inside the booted original (ServerHarness: a
// fresh dedicated server, seed DeadOxideOracle).
//
// Order: the World Streamer's own. CellLoadProbe.run (the ORIGINAL CellLoader.LoadCellBinaryChunk(IsoSpriteManager, int,
// int) + WorldStreamer.threadLoop in a child-first class loader, the same code the `cellload` case proves) is run first in
// this JVM, before the server boots, and its log gives the order of the `LoadChunk wx wy` jobs and which of them got a
// `loadInWorldStreamerThread` (a job whose chunk still has a chunk map). The chunks are then loaded in that order by the
// server's own classes.
//
// Files: the window's map/<wx>/<wy>.bin of the save are copied into <server cache>/Sandbox-or-Multiplayer/chunkload/map
// and Core.gameSaveWorld is set to "chunkload" with a fresh ChunkMapFilenames, so the original reads the save's bytes
// but anything it writes (getFilename creates map/<wx> folders; BackupBlam copies a chunk that failed) stays in the
// scratch folder.
//
// Rand: RandStandard's generator is java.util.Random(12345) before the first load and never reset (the real game's Rand
// state at that point of IsoWorld.init is UNKNOWN). The port seeds its Rand the same way.
//
// GameServer.server: the harness is a dedicated server; a Continue is single player. Reads of GameServer.server /
// GameClient.client reached from IsoChunk.LoadChunk and loadInWorldStreamerThread (tools/Reach.java --depth 30, then the
// getstatic reads in each reached method; virtual calls are resolved statically, so subclass loads such as Food.load are
// NOT in this list):
//   IsoChunk.LoadOrCreate / LoadFromBuffer   server: an exception is also written to the "map" logger
//   IsoChunk.LoadFromDiskOrBufferInternal    client only (vehicles, lootRespawnHour, spawnedRooms read when !client)
//   IsoChunk.LoadBrandNew                    client only (addZombies when !client && Core.addZombieOnCellLoad)
//   IsoGridSquare.<init>                     server: ServerLOS.ServerLighting instead of LightingJNI.JNILighting
//   IsoGridSquare.load                       !client && !server: setIsSeen(player, vis bit) (not printed here)
//   IsoGridSquare.RecalcProperties           !server: getPuddles().recalc = true (allocates the square's puddles)
//   IsoObject.<init>                         !server: highlight/outline/render-info arrays
//   IsoCell.getGridSquare / getChunkForGridSquare   server: ServerMap.instance (RecalcAllWithNeighbour with dz != 0)
//   CellLoader.DoTileObjectCreation          !server: a texture-less sprite is logged as a missing tile
//   Texture.getSharedTexture*, IsoObject.setAlpha/reset, InventoryItem sounds, network sync/transmit methods
//   Food.load (found by hand, ChunkSaveProbe): on a server lastAged -1 becomes the world age
// None of those that change printed state is about the dumped fields except Food.load's lastAged; so the probe sets
// GameServer.server = false around each LoadChunk / loadInWorldStreamerThread call (the server's main thread is inside
// this probe, its other threads are idle: no players), which makes the loads take the single-player branches.
//
// Lua: the probe runs before the game's own OnServerStarted handlers (ServerHarness.run(.., first = true)):
// CustomTileProps.lua sets sprite properties (waterPiped of fixtures_bathroom_01_52..55, ...) on OnServerStarted and on
// OnGameStart, which in single player fires after IsoWorld.init has loaded the first chunks.
//
// Output per chunk, in load order: the chunksave dump (ChunkSaveProbe.dumpChunk: K, B, Q, O/A/W/X/I/J..., D lines), then
// one M line per square in the same order (z, then y*8+x): the square's property flags and properties, hasTypes and the
// collide/path/vision matrices as loadInWorldStreamerThread left them. A chunk that LoadChunk did not load prints
// "K wx wy NOTLOADED"; a throw prints "K wx wy FAIL <exception>".
//   ChunkLoadProbe <scratch> <save dir> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>
public class ChunkLoadProbe {
    static void squares(StringBuilder sb, IsoChunk ch) {
        for (int z = ch.getMinLevel(); z <= ch.getMaxLevel(); z++) for (int i = 0; i < 64; i++) {
            IsoGridSquare sq = ch.getGridSquare(i % 8, i / 8, z);
            if (sq == null) continue;
            sb.append("M\t").append(sq.x).append('\t').append(sq.y).append('\t').append(sq.z).append('\t');
            boolean first = true;
            for (IsoFlagType f : sq.getProperties().getFlagsList()) { if (!first) sb.append(','); first = false; sb.append(f.name()); }
            sb.append('\t');
            for (String k : sq.getProperties().getPropertyNames()) sb.append(k).append('=').append(sq.getProperties().get(k)).append(';');
            sb.append('\t').append(Long.toHexString(sq.hasTypes)).append('\t').append(Integer.toHexString(sq.collideMatrix)).append('\t')
                .append(Integer.toHexString(sq.pathMatrix)).append('\t').append(Integer.toHexString(sq.visionMatrix)).append('\n');
        }
    }

    public static void main(String[] a) throws Throwable {
        File save = new File(a[1]);
        // the original's job order (wx, wy, loadInWorldStreamerThread called)
        List<int[]> jobs = new ArrayList<>();
        for (String line : CellLoadProbe.run(Arrays.copyOfRange(a, 1, 9)).split("\n")) {
            String[] w = line.split(" ");
            if (w[0].equals("LoadChunk")) jobs.add(new int[]{Integer.parseInt(w[1]), Integer.parseInt(w[2]), 0});
            if (w[0].equals("loadInWorldStreamerThread")) {
                int[] last = jobs.get(jobs.size() - 1);
                if (last[0] != Integer.parseInt(w[1]) || last[1] != Integer.parseInt(w[2])) throw new IllegalStateException(line);
                last[2] = 1;
            }
        }
        ServerHarness.run(a[0], new java.io.File[]{new java.io.File(a[1], "WorldDictionary.bin")}, out -> {
            ChunkSaveProbe.setUp(save);
            File copy = new File(ZomboidFileSystem.instance.getGameModeCacheDir(), "chunkload");
            for (int[] j : jobs) {
                File src = new File(save, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                if (!src.exists()) continue;
                File dst = new File(copy, "map" + File.separator + j[0] + File.separator + j[1] + ".bin");
                dst.getParentFile().mkdirs();
                Files.copy(src.toPath(), dst.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
            Core.gameSaveWorld("chunkload");
            ChunkMapFilenames.instance = new ChunkMapFilenames();
            Field rf = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
            rf.setAccessible(true);
            rf.set(RandStandard.INSTANCE, new java.util.Random(12345L));
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            // the loads run on a worker thread, as the real game's World Streamer runs them (ChunkSaveProbe.onStreamerThread)
            ChunkSaveProbe.onStreamerThread(() -> {
            for (int[] j : jobs) {
                StringBuilder sb = new StringBuilder();
                IsoChunk ch = (IsoChunk) gp.invoke(null);
                boolean loaded;
                GameServer.server = false;
                try {
                    loaded = ch.LoadChunk(j[0], j[1], null);
                    if (loaded && j[2] == 1) ch.loadInWorldStreamerThread();
                } catch (Throwable t) {
                    GameServer.server = true;
                    out.println("K\t" + j[0] + "\t" + j[1] + "\tFAIL\t" + t);
                    continue;
                }
                GameServer.server = true;
                if (!loaded) {
                    out.println("K\t" + j[0] + "\t" + j[1] + "\tNOTLOADED");
                    continue;
                }
                ChunkSaveProbe.dumpChunk(sb, ch);
                squares(sb, ch);
                out.print(sb);
            }
            });
        }, true);
    }
}
