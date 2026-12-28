import java.io.*;
import java.nio.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import zombie.MapCollisionData;
import zombie.popman.ZombiePopulationManager;

/** Private, synchronous host for the original JNI library. All protocol integers are big-endian. */
public final class PopulationBridgeMain {
    private static final int MAGIC = 0x505a5031; // PZP1
    private static final int RECORD_SIZE = 33;
    private static final ByteBuffer RECORDS = ByteBuffer.allocateDirect(1024).order(ByteOrder.BIG_ENDIAN);
    // MapCollisionData.Sync: 10 fps, period 100_000_000 ns. The host is
    // synchronous, so worker passes are sampled at client main-tick boundaries.
    private static final long WORKER_PERIOD = 100_000_000L;
    private static long lastWorkerStart;
    private static boolean workerStarted;
    private static boolean firstThreadPass;
    private static String string(DataInputStream in) throws IOException {
        int size = in.readInt();
        if (size < 0 || size > 1048576) throw new IOException("invalid string size");
        byte[] bytes = new byte[size];
        in.readFully(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }
    private static int count(DataInputStream in, int limit) throws IOException {
        int n = in.readInt();
        if (n < 0 || n > limit) throw new IOException("invalid count: " + n);
        return n;
    }
    private static int[] ints(DataInputStream in, int n) throws IOException {
        int[] result = new int[n];
        for (int i = 0; i < n; ++i) result[i] = in.readInt();
        return result;
    }
    private static void init(DataInputStream in) throws IOException {
        if (in.readInt() != MAGIC) throw new IOException("bad protocol magic");
        int x = in.readInt(), y = in.readInt(), w = in.readInt(), h = in.readInt();
        String mode = string(in);
        MapCollisionData.n_setGameState("Core.GameMode", mode);
        // <save parent>/<save name>/{chunkdata,zpop}: the world's own folder, or a private one that is thrown away
        String parent = string(in), world = string(in);
        MapCollisionData.n_setGameState("Core.GameSaveWorld", world);
        MapCollisionData.n_setGameState("Core.bLastStand", in.readBoolean());
        MapCollisionData.n_setGameState("Core.noSave", in.readBoolean());
        String parentPath = parent + File.separator;
        MapCollisionData.n_setGameState("GameWindow.CacheDir", parentPath);
        MapCollisionData.n_setGameState("GameWindow.GameModeCacheDir", parentPath);
        MapCollisionData.n_setGameState("GameWindow.SaveDir", parentPath);
        MapCollisionData.n_setGameState("SandboxOptions.Distribution", in.readInt());
        MapCollisionData.n_setGameState("SandboxOptions.Zombies", in.readInt());
        MapCollisionData.n_setGameState("SavefileNaming.SUBDIR_CHUNKDATA", "chunkdata");
        MapCollisionData.n_setGameState("SavefileNaming.SUBDIR_ZPOP", "zpop");
        MapCollisionData.n_setGameState("World.ZombiesDisabled", in.readBoolean());
        MapCollisionData.n_setGameState("PAUSED", true);
        MapCollisionData.n_initMetaGrid(x, y, w, h);
        int cells = count(in, 1000000);
        for (int i = 0; i < cells; ++i) {
            int cx = in.readInt(), cy = in.readInt();
            String path = string(in);
            MapCollisionData.n_initMetaCell(cx, cy, path.isEmpty() ? null : path);
        }
        int chunks = count(in, 100000000);
        for (int i = 0; i < chunks; ++i) {
            MapCollisionData.n_initMetaChunk(in.readInt(), in.readInt(), in.readInt(), in.readInt(), in.readInt());
        }
        MapCollisionData.n_init(x, y, w, h);
        ZombiePopulationManager.n_init(false, false, x, y, w, h);
        for (String key : new String[] {"PopulationMultiplier", "PopulationStartMultiplier", "PopulationPeakMultiplier"})
            ZombiePopulationManager.n_configFloat(key, in.readFloat());
        ZombiePopulationManager.n_configInt("PopulationPeakDay", in.readInt());
        for (String key : new String[] {"RespawnHours", "RespawnUnseenHours", "RespawnMultiplier", "RedistributeHours"})
            ZombiePopulationManager.n_configFloat(key, in.readFloat());
        ZombiePopulationManager.n_configInt("FollowSoundDistance", in.readInt());
        for (String key : new String[] {"MinZombiesPerChunk", "MaxZombiesPerChunk"})
            ZombiePopulationManager.n_configFloat(key, in.readFloat());
        ZombiePopulationManager.n_configFloat("UniformZombiesPerChunk", 0.2f);
        String[] outfits = new String[count(in, 100000)];
        for (int i = 0; i < outfits.length; ++i) outfits[i] = string(in);
        ZombiePopulationManager.n_setOutfitNames(outfits);
        ZombiePopulationManager.n_setSpawnOrigins(ints(in, count(in, 100000) * 4));
        MapCollisionData.n_setGameState("PAUSED", false);
    }
    private static void mainPass(float multiplier, double age, ByteArrayOutputStream bytes) throws IOException {
        ZombiePopulationManager.n_updateMain(multiplier, age);
        drain(bytes);
        // Despite the name, both native hasDataForThread methods enqueue the
        // pending main-thread payload for the native worker (confirmed in ABI).
        ZombiePopulationManager.n_hasDataForThread();
        MapCollisionData.n_hasDataForThread();
    }
    private static void tick(DataInputStream in, DataOutputStream out, boolean startup) throws IOException {
        float multiplier = in.readFloat();
        double age = in.readDouble();
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        // IngameState.updateInternal calls the population main pass once.
        // The real MCDThread is asynchronous. Keep its cadence and native
        // wait predicate, without sleeping/blocking the client between passes.
        mainPass(multiplier, age, bytes);
        long now = System.nanoTime();
        if (startup || ((!workerStarted || now - lastWorkerStart >= WORKER_PERIOD)
                && (firstThreadPass || !MapCollisionData.n_shouldWait()
                    || !ZombiePopulationManager.n_shouldWait()))) {
            lastWorkerStart = now;
            workerStarted = true;
            firstThreadPass = false;
            MapCollisionData.n_update();
            ZombiePopulationManager.n_updateThread();
        }
        // Only MapCollisionData.startGame explicitly performs a second main
        // pass, making the initial native population available immediately.
        if (startup) {
            mainPass(multiplier, age, bytes);
            // The original starts MCDThread after this second main pass.
            firstThreadPass = true;
        }
        out.writeInt(bytes.size() / RECORD_SIZE);
        bytes.writeTo(out);
    }
    private static void drain(ByteArrayOutputStream bytes) throws IOException {
        int total = ZombiePopulationManager.n_getAddZombieCount();
        if (total < 0 || total > 10000000 - bytes.size() / RECORD_SIZE)
            throw new IOException("invalid native record count: " + total);
        for (int offset = 0; offset < total;) {
            RECORDS.clear();
            int n = ZombiePopulationManager.n_getAddZombieData(offset, RECORDS);
            if (n <= 0 || n > RECORDS.capacity() / RECORD_SIZE || n > total - offset)
                throw new IOException("invalid native batch: " + n);
            byte[] batch = new byte[n * RECORD_SIZE];
            RECORDS.position(0);
            RECORDS.get(batch);
            bytes.write(batch);
            offset += n;
        }
    }
    public static void main(String[] args) throws Exception {
        if (args.length != 1) throw new IllegalArgumentException("library required");
        DataOutputStream out = new DataOutputStream(new BufferedOutputStream(System.out));
        System.setOut(System.err);
        System.load(Path.of(args[0]).toAbsolutePath().toString());
        DataInputStream in = new DataInputStream(new BufferedInputStream(System.in));
        init(in);
        out.writeInt(MAGIC);
        out.flush();
        try {
            while (true) {
                int op = in.read();
                if (op < 0 || op == 0) break;
                switch (op) {
                    case 1 -> ZombiePopulationManager.n_loadChunk(in.readInt(), in.readInt(), in.readBoolean());
                    case 2 -> {
                        int x = in.readInt(), y = in.readInt();
                        byte[] bits = new byte[64];
                        in.readFully(bits);
                        MapCollisionData.n_chunkUpdateTask(x, y, bits);
                    }
                    case 3 -> {
                        int n = count(in, 64);
                        ZombiePopulationManager.n_loadedAreas(n, ints(in, n * 4), false);
                    }
                    case 4 -> tick(in, out, false);
                    case 5 -> out.writeInt(ZombiePopulationManager.n_registerZombie(
                        in.readFloat(), in.readFloat(), in.readFloat(), in.readByte(),
                        in.readInt(), in.readInt(), in.readInt()));
                    case 6 -> ZombiePopulationManager.n_releaseZombie(in.readInt());
                    case 7 -> ZombiePopulationManager.n_addZombie(in.readFloat(), in.readFloat(),
                        in.readFloat(), in.readByte(), in.readInt(), in.readInt(),
                        in.readInt(), in.readInt(), in.readInt());
                    case 8 -> {
                        int n = count(in, 1000000);
                        int[] ids = ints(in, n * 2);
                        float[] xyz = new float[n * 3];
                        for (int i = 0; i < xyz.length; ++i) xyz[i] = in.readFloat();
                        ZombiePopulationManager.n_updateRealZombies(n, ids, xyz);
                    }
                    case 9 -> ZombiePopulationManager.n_worldSound(in.readInt(), in.readInt(), in.readInt(), in.readInt());
                    case 10 -> ZombiePopulationManager.n_aggroTarget(in.readInt(), in.readInt(), in.readInt());
                    case 11 -> {
                        ByteBuffer b = ByteBuffer.allocateDirect(1024).order(ByteOrder.BIG_ENDIAN);
                        b.putInt(in.readInt()).putInt(in.readInt()).put(in.readByte());
                        MapCollisionData.n_squareUpdateTask(1, b);
                    }
                    case 12 -> tick(in, out, true);
                    case 13 -> {
                        // MapCollisionData.save
                        MapCollisionData.n_save();
                        ZombiePopulationManager.n_save();
                    }
                    default -> throw new IOException("unknown opcode: " + op);
                }
                out.writeByte(0);
                out.flush();
            }
        } finally {
            MapCollisionData.n_stop();
            ZombiePopulationManager.n_stop();
        }
    }
}
