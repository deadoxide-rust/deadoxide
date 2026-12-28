import java.io.File;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;

/** Oracle probe (tools/oracle.sh cellload): the ORIGINAL zombie.iso.CellLoader.LoadCellBinaryChunk(IsoSpriteManager,
 * int, int) as IsoWorld.init calls it on a single-player Continue, then the World Streamer's jobs and the part of
 * IsoWorld.init that takes the loaded chunks (IsoChunk.loadGridSquare.copyTo, IsoChunkMap.setChunkDirect).
 * Real: `new IsoCell(256, 256)` (its four IsoChunkMaps), IsoChunkMap.setInitialPos / LoadChunk / setChunkDirect,
 * IsoMetaGrid.isValidChunk (the grid's bounds from the arguments), `new IsoChunk(cell)`, assignLoadID,
 * WorldStreamer.addJob, its private threadLoop (jobQueue → jobList, the ChunkComparator sort, the pick from the end),
 * DoChunk / DoChunkAlways, IsoChunk.loadGridSquare, ConnectMultitileObjects. Every other class is loaded child-first
 * from the jar with the same bytes. Redirected to the probe, and logged: the chunk's data load (IsoChunk.LoadChunk,
 * answering true; `disk` when the save has map/<wx>/<wy>.bin, as LoadOrCreate tests, else `new`),
 * VehiclesDB2.loadChunk, IsoChunk.loadInWorldStreamerThread, IsoChunk.setCache, the
 * OnPostMapLoad event; made no-ops: Thread.sleep, ChunkSaveWorker.Update, WorldReuserThread.run (a thread),
 * PlayerDB.isAvailable (false), VehiclesDB2.updateWorldStreamer. The streamer thread is modelled as polling once the
 * main thread has queued every job (it sleeps 140 ms while its list is empty).
 * Args: <save dir> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>: the player's square as
 * IsoWorld.init leaves IsoChunkMap.worldXa / worldYa (the chunk is PZMath.fastfloor(square / 8.0F), as init computes
 * IsoWorld.worldX / worldY), the chunk map width IsoChunkMap.CalcChunkWidth left, the meta grid's bounds in cells. */
public class CellLoadProbe extends SaveProbeBase {
    // the redirected calls (receiver first, as Object)
    public static boolean loadChunk(Object c, int wx, int wy, ByteBuffer b) throws Exception {
        boolean disk = new File(save, "map" + File.separator + wx + File.separator + wy + ".bin").exists();
        log("LoadChunk " + chunk(c) + " " + (disk ? "disk" : "new") + (b == null ? "" : " buffer"));
        return true;
    }
    public static void vehiclesLoadChunk(Object db, Object c) throws Exception { log("VehiclesDB2.loadChunk " + chunk(c)); }
    public static void loadInWorldStreamerThread(Object c) throws Exception { log("loadInWorldStreamerThread " + chunk(c)); }
    public static void setCache(Object c) throws Exception { log("setCache " + chunk(c)); }
    public static void triggerEvent(String name, Object a, Object b, Object c) { log("event " + name + " " + b + " " + c); }
    public static void sleep(long ms) { }
    public static void saveWorkerUpdate(Object w, Object c) { }
    public static void reuserRun(Object t) { }
    public static boolean playerDbAvailable() { return false; }
    public static void vehiclesUpdate(Object db) { }

    static final Redirects R = new Redirects("CellLoadProbe");
    static final MethodTypeDesc OBJ_V = MethodTypeDesc.of(ConstantDescs.CD_void, OBJ);
    static {
        R.add("zombie/iso/IsoChunk.LoadChunk", "loadChunk", MethodTypeDesc.of(ConstantDescs.CD_boolean, OBJ, ConstantDescs.CD_int, ConstantDescs.CD_int, ClassDesc.of("java.nio.ByteBuffer")));
        R.add("zombie/vehicles/VehiclesDB2.loadChunk", "vehiclesLoadChunk", MethodTypeDesc.of(ConstantDescs.CD_void, OBJ, OBJ));
        R.add("zombie/iso/IsoChunk.loadInWorldStreamerThread", "loadInWorldStreamerThread", OBJ_V);
        R.add("zombie/iso/IsoChunk.setCache", "setCache", OBJ_V);
        R.add("zombie/Lua/LuaEventManager.triggerEvent", "triggerEvent", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_String, OBJ, OBJ, OBJ));
        R.add("java/lang/Thread.sleep", "sleep", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_long));
        R.add("zombie/iso/ChunkSaveWorker.Update", "saveWorkerUpdate", MethodTypeDesc.of(ConstantDescs.CD_void, OBJ, OBJ));
        R.add("zombie/iso/WorldReuserThread.run", "reuserRun", OBJ_V);
        R.add("zombie/savefile/PlayerDB.isAvailable", "playerDbAvailable", MethodTypeDesc.of(ConstantDescs.CD_boolean));
        R.add("zombie/vehicles/VehiclesDB2.updateWorldStreamer", "vehiclesUpdate", OBJ_V);
    }
    static final Set<String> TRANSFORMED = Set.of("zombie.iso.CellLoader", "zombie.iso.IsoCell", "zombie.iso.IsoChunkMap",
        "zombie.iso.WorldStreamer");

    public static void main(String[] a) throws Throwable {
        System.out.print(run(a));
        System.out.flush();
        System.exit(0);
    }

    /** The probe's whole output for the arguments of main (ChunkLoadProbe takes the original's chunk order from it). */
    static String run(String[] a) throws Throwable {
        save = new File(a[0]);
        int xa = Integer.parseInt(a[1]), ya = Integer.parseInt(a[2]), width = Integer.parseInt(a[3]);
        int wx = (int) Math.floor(xa / 8.0F), wy = (int) Math.floor(ya / 8.0F);
        gameLoader(CellLoadProbe.class, TRANSFORMED, R);
        Object world = bootWorld(xa, ya, width, Integer.parseInt(a[4]), Integer.parseInt(a[5]), Integer.parseInt(a[6]), Integer.parseInt(a[7]));

        Object cell = loadCell(wx, wy);
        log("cell " + get(cell, "zombie.iso.IsoCell", "width") + " " + get(cell, "zombie.iso.IsoCell", "height")
            + " current=" + (get(world, "zombie.iso.IsoWorld", "currentCell") == cell)
            + " instance=" + (get(null, "zombie.iso.IsoCell", "instance") == cell)
            + " assumedPlayer=" + get(null, "zombie.characters.IsoPlayer", "assumedPlayer"));
        Object[] maps = (Object[]) get(cell, "zombie.iso.IsoCell", "chunkMap");
        String m = "zombie.iso.IsoChunkMap";
        for (Object cm : maps) {
            log("chunkMap " + get(cm, m, "playerId") + " ignore=" + get(cm, m, "ignore") + " world=" + get(cm, m, "worldX")
                + "," + get(cm, m, "worldY") + " tiles=" + get(cm, m, "xMinTiles") + "," + get(cm, m, "xMaxTiles") + ","
                + get(cm, m, "yMinTiles") + "," + get(cm, m, "yMaxTiles") + " swap=" + ((Object[]) get(cm, m, "chunksSwapA")).length);
        }

        // the World Streamer: threadLoop until it is not busy (single player: jobQueue and jobList empty)
        int loops = drainStreamer();
        log("streamer loops " + loops);

        // IsoWorld.init: IsoChunk.loadGridSquare.copyTo(loaded); chunkMap[0].setChunkDirect(chunk, false) for each
        ArrayList<Object> loaded = new ArrayList<>();
        Object queue = get(null, "zombie.iso.IsoChunk", "loadGridSquare");
        call(queue, "zombie.util.CappedConcurrentQueue", "copyTo", new Class<?>[]{java.util.Collection.class}, loaded);
        log("loadGridSquare " + loaded.size());
        for (Object c : loaded) {
            boolean set = (Boolean) call(maps[0], m, "setChunkDirect", new Class<?>[]{game.loadClass("zombie.iso.IsoChunk"), boolean.class}, c, false);
            log("setChunkDirect " + chunk(c) + " " + set + " loaded=" + get(c, "zombie.iso.IsoChunk", "loaded")
                + " refs=" + ((List<?>) get(c, "zombie.iso.IsoChunk", "refs")).size());
        }
        Object[] swap = (Object[]) get(maps[0], m, "chunksSwapA");
        int filled = 0;
        for (int i = 0; i < swap.length; i++) {
            if (swap[i] != null) {
                filled++;
                log("slot " + i % width + " " + i / width + " " + chunk(swap[i]));
            }
        }
        log("slots " + filled + "/" + swap.length);
        Map<?, ?> shared = (Map<?, ?>) get(null, m, "SharedChunks");
        TreeMap<Integer, Object> sorted = new TreeMap<>((Map<Integer, Object>) shared);
        for (var e : sorted.entrySet()) log("shared " + e.getKey() + " " + chunk(e.getValue()));
        log("nextLoadID " + get(null, "zombie.iso.IsoChunk", "nextLoadID"));
        return out.toString();
    }
}
