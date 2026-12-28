import gnu.trove.list.array.TIntArrayList;
import java.io.BufferedReader;
import java.io.FileReader;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.Vector;
import sun.misc.Unsafe;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.characters.IsoPlayer;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.core.stash.StashBuilding;
import zombie.core.stash.StashSystem;
import zombie.iso.BuildingDef;
import zombie.iso.IsoChunk;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.iso.RoomDef;
import zombie.iso.SpawnPoints;
import zombie.iso.areas.IsoBuilding;
import zombie.iso.areas.IsoRoom;
import zombie.iso.zones.Zone;
import zombie.iso.zones.ZoneGeometryType;
import zombie.network.GameServer;
import zombie.network.ServerMap;
import zombie.randomizedWorld.RandomizedWorldBase;
import zombie.randomizedWorld.randomizedBuilding.RBBasic;
import zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase;
import zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase;
import zombie.randomizedWorld.randomizedVehicleStory.VehicleStorySpawnData;
import zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase;

// Inside the booted original (ServerHarness, a dedicated server: GameServer.server true), the ORIGINAL story SELECTION of
// zombie.randomizedWorld, with the story bodies skipped and recorded by StoryTraceAgent (the -javaagent of this case):
//  - per `rbvalid`, every building story's, IsoWorld.rbBasic's and RBBasic's dead survivor stories' isValid(def, false)
//    and isValid(def, true) (and the debugLine they leave) for the listed real BuildingDefs of IsoWorld.instance.metaGrid
//    (named by their corner; the scenarios name buildings no basement of the server's world touches);
//  - per `chunkloaded`, RandomizedBuildingBase.ChunkLoaded on an IsoBuilding of that def with one IsoRoom per room
//    (its overlapped chunks registered first as loaded and new / old / partly missing);
//  - per `rds`, RBBasic's private addRandomDeadSurvivorStory (initRDSMap and the pick);
//  - per `vehicle`, IsoChunk.canAddRandomCarCrash and RandomizedVehicleStoryBase.doRandomStory on a new Zone and a
//    registered chunk, the spawn data it leaves on the chunk, then every vehicle story's isValid.
// The world the selection reads: fresh story objects in IsoWorld's lists and rbBasic; StashSystem's stashes and
// SpawnPoints' spawn buildings as the scenario sets them; GameServer.Players `players` dummies without a square;
// chunks registered in ServerMap.instance as fake loaded IsoChunks without squares (so every square is null) whose
// hasWaterSquare is cached; Rand (RandStandard.INSTANCE) reseeded by `seed`. The four chance maps (rbMap, rdsMap,
// rvsMap, rzsMap) are replaced by LinkedHashMaps: the original's HashMaps iterate in identity-hash order, which no port
// can follow, so this case pins the iteration to insertion order (what the port does, PLACEHOLDER) and checks
// everything else of the pick.
// Args: <scratch dir> <scenario file>
public class StorySelectProbe {
    static PrintStream out;
    static Unsafe u;
    static List<Object> buildings = new ArrayList<>();
    static List<Object> vehicles = new ArrayList<>();
    static Object rbBasic;
    static List<Object> rds;
    static List<Object> all = new ArrayList<>();
    static final List<ServerMap.ServerCell> myCells = new ArrayList<>();

    static Field field(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    static void setStaticFinal(Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        u.putObject(u.staticFieldBase(f), u.staticFieldOffset(f), v);
    }

    static Object fresh(Object o) throws Exception {
        return o.getClass().getDeclaredConstructor().newInstance();
    }

    static String q(String s) {
        return s == null ? "null" : "\"" + s + "\"";
    }

    static String hex(float f) {
        return "f:" + Integer.toHexString(Float.floatToRawIntBits(f));
    }

    static int randId() throws Exception {
        return (Integer) field(RandAbstract.class, "id").get(RandStandard.INSTANCE);
    }

    static void seed(long s) throws Exception {
        field(RandAbstract.class, "rand").set(RandStandard.INSTANCE, new Random(s));
        field(RandAbstract.class, "id").set(RandStandard.INSTANCE, 0);
    }

    static void setTime(int nights, float tod, int apo) {
        GameTime.instance.nightsSurvived = nights;
        GameTime.instance.timeOfDay = tod;
        SandboxOptions.instance.timeSinceApo.setValue(apo);
    }

    static String sortedMap(Map<?, Integer> m) {
        List<String> parts = new ArrayList<>();
        for (Map.Entry<?, Integer> e : m.entrySet()) parts.add(e.getKey().getClass().getSimpleName() + "=" + e.getValue());
        Collections.sort(parts);
        return String.join(",", parts);
    }

    static String trace() {
        String t = "[" + String.join(", ", StoryTraceAgent.trace) + "]";
        StoryTraceAgent.trace.clear();
        return t;
    }

    public static void main(String[] a) throws Exception {
        String scenarios = a[1];
        ServerHarness.run(a[0], o -> {
            out = o;
            probe(scenarios);
        });
    }

    static void probe(String scenarios) throws Exception {
        Field uf = Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        u = (Unsafe) uf.get(null);
        IsoWorld w = IsoWorld.instance;
        for (Object o : w.getRandomizedBuildingList()) buildings.add(fresh(o));
        for (Object o : w.getRandomizedVehicleStoryList()) vehicles.add(fresh(o));
        rbBasic = fresh(w.getRBBasic());
        @SuppressWarnings("unchecked")
        List<Object> l = (List<Object>) field(RBBasic.class, "deadSurvivorsStory").get(rbBasic);
        rds = l;
        w.getRandomizedBuildingList().clear();
        for (Object o : buildings) w.getRandomizedBuildingList().add((RandomizedBuildingBase) o);
        w.getRandomizedVehicleStoryList().clear();
        for (Object o : vehicles) w.getRandomizedVehicleStoryList().add((RandomizedVehicleStoryBase) o);
        field(IsoWorld.class, "rbBasic").set(w, rbBasic);
        all.addAll(buildings);
        all.add(rbBasic);
        all.addAll(rds);
        // the statics as a new game starts them, the maps in insertion order
        field(RandomizedBuildingBase.class, "totalChance").set(null, 0);
        field(RandomizedVehicleStoryBase.class, "totalChance").set(null, 0);
        setStaticFinal(RandomizedBuildingBase.class, "rbMap", new LinkedHashMap<>());
        setStaticFinal(RBBasic.class, "rdsMap", new LinkedHashMap<>());
        setStaticFinal(RandomizedVehicleStoryBase.class, "rvsMap", new LinkedHashMap<>());
        setStaticFinal(RandomizedZoneStoryBase.class, "rzsMap", new LinkedHashMap<>());
        ((List<?>) field(RBBasic.class, "uniqueRDSSpawned").get(null)).clear();
        StashSystem.possibleStashes = new ArrayList<>();
        StashSystem.buildingsToDo = new ArrayList<>();
        ((List<?>) field(SpawnPoints.class, "spawnBuildings").get(SpawnPoints.instance)).clear();
        GameServer.Players.clear();
        out.println("# storyselect server=" + GameServer.server + " zombiesEnabled=" + IsoWorld.getZombiesEnabled()
            + " stories=" + all.size());
        StoryTraceAgent.tracing = true;
        try (BufferedReader r = new BufferedReader(new FileReader(scenarios))) {
            String line;
            while ((line = r.readLine()) != null) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#")) continue;
                String[] p = line.split(" ");
                out.println("> " + line);
                switch (p[0]) {
                    case "sandbox" -> {
                        zombie.config.ConfigOption opt = SandboxOptions.instance.getOptionByName(p[1]).asConfigOption();
                        opt.parse(p[2]);
                        out.println(p[1] + "=" + opt.getValueAsString());
                    }
                    case "time" -> setTime(Integer.parseInt(p[1]), Float.parseFloat(p[2]), Integer.parseInt(p[3]));
                    case "seed" -> seed(Long.parseLong(p[1]));
                    case "players" -> {
                        GameServer.Players.clear();
                        for (int i = 0; i < Integer.parseInt(p[1]); i++) GameServer.Players.add((IsoPlayer) u.allocateInstance(IsoPlayer.class));
                    }
                    case "stash" -> StashSystem.possibleStashes.add(new StashBuilding("oracle", Integer.parseInt(p[1]), Integer.parseInt(p[2])));
                    case "spawnb" -> {
                        @SuppressWarnings("unchecked")
                        List<BuildingDef> sb = (List<BuildingDef>) field(SpawnPoints.class, "spawnBuildings").get(SpawnPoints.instance);
                        sb.add(def(Integer.parseInt(p[1]), Integer.parseInt(p[2])));
                    }
                    case "rbvalid" -> {
                        for (int i = 1; i < p.length; i++) {
                            String[] xy = p[i].split(",");
                            rbvalid(def(Integer.parseInt(xy[0]), Integer.parseInt(xy[1])));
                        }
                    }
                    case "chunkloaded" -> chunkloaded(def(Integer.parseInt(p[1]), Integer.parseInt(p[2])), p[3]);
                    case "rds" -> rdsPick(def(Integer.parseInt(p[1]), Integer.parseInt(p[2])));
                    case "vehicle" -> vehicle(p);
                    default -> throw new IllegalArgumentException(line);
                }
            }
        }
        StoryTraceAgent.tracing = false;
    }

    static BuildingDef def(int x, int y) {
        for (BuildingDef d : IsoWorld.instance.metaGrid.buildings) if (d.x == x && d.y == y) return d;
        throw new IllegalArgumentException("no building at " + x + "," + y);
    }

    static String building(BuildingDef d) {
        List<String> names = new ArrayList<>();
        for (RoomDef r : d.rooms) names.add(r.name + ":" + r.area);
        List<String> chunks = new ArrayList<>();
        for (int i = 0; i < d.overlappedChunks.size(); i++) chunks.add(Short.toString(d.overlappedChunks.get(i)));
        return "building " + d.x + " " + d.y + " " + d.x2 + " " + d.y2 + " rooms=" + String.join(",", names)
            + " chunks=" + String.join(",", chunks);
    }

    static void rbvalid(BuildingDef d) throws Exception {
        out.println(building(d));
        for (boolean force : new boolean[]{false, true}) {
            StringBuilder bits = new StringBuilder();
            List<String> debug = new ArrayList<>();
            for (int i = 0; i < all.size(); i++) {
                RandomizedBuildingBase s = (RandomizedBuildingBase) all.get(i);
                bits.append(s.isValid(d, force) ? '1' : '0');
                String dl = (String) field(RandomizedWorldBase.class, "debugLine").get(s);
                if (dl != null && !dl.isEmpty()) debug.add("  debug " + i + " " + q(dl));
            }
            out.println("valid force=" + force + " " + bits + " draws=" + randId() + " trace=" + trace());
            for (String s : debug) out.println(s);
        }
    }

    static IsoChunk fakeChunk(int wx, int wy, boolean isNew, boolean water) throws Exception {
        IsoChunk c = (IsoChunk) u.allocateInstance(IsoChunk.class);
        c.wx = wx;
        c.wy = wy;
        c.loaded = true;
        c.minLevel = 0;
        c.maxLevel = 0;
        c.squares = new IsoGridSquare[1][64];
        field(IsoChunk.class, "vehicles").set(c, new ArrayList<>());
        field(IsoChunk.class, "addZombies").set(c, isNew);
        field(IsoChunk.class, "hasWaterSquareCached").set(c, true);
        field(IsoChunk.class, "hasWaterSquareCachedValue").set(c, water);
        ServerMap m = ServerMap.instance;
        int cx = m.worldChunkToServerCellXY(wx);
        int cy = m.worldChunkToServerCellXY(wy);
        int x = cx - m.getMinX();
        int y = cy - m.getMinY();
        ServerMap.ServerCell cell = m.getCell(x, y);
        if (cell == null) {
            cell = (ServerMap.ServerCell) u.allocateInstance(ServerMap.ServerCell.class);
            field(ServerMap.ServerCell.class, "chunks").set(cell, new IsoChunk[8][8]);
            cell.wx = cx;
            cell.wy = cy;
            int width = (Integer) field(ServerMap.class, "width").get(m);
            m.cellMap[y * width + x] = cell;
            myCells.add(cell);
        }
        cell.isLoaded = true;
        cell.chunks[(wx - cx * 8) % 8][(wy - cy * 8) % 8] = c;
        return c;
    }

    static void clearChunks() throws Exception {
        ServerMap m = ServerMap.instance;
        int width = (Integer) field(ServerMap.class, "width").get(m);
        for (ServerMap.ServerCell cell : myCells) m.cellMap[(cell.wy - m.getMinY()) * width + cell.wx - m.getMinX()] = null;
        myCells.clear();
    }

    static void chunkloaded(BuildingDef d, String mode) throws Exception {
        out.println(building(d));
        clearChunks();
        int n = d.overlappedChunks.size() / 2;
        for (int i = 0; i < n; i++) {
            if (mode.equals("partial") && i == n - 1) break;
            fakeChunk(d.overlappedChunks.get(i * 2), d.overlappedChunks.get(i * 2 + 1), !mode.equals("old"), false);
        }
        IsoBuilding b = (IsoBuilding) u.allocateInstance(IsoBuilding.class);
        field(IsoBuilding.class, "rooms").set(b, new Vector<IsoRoom>());
        b.def = d;
        for (RoomDef rd : d.rooms) {
            IsoRoom room = (IsoRoom) u.allocateInstance(IsoRoom.class);
            room.def = rd;
            b.rooms.add(room);
        }
        d.seen = false;
        RandomizedBuildingBase.ChunkLoaded(b);
        @SuppressWarnings("unchecked")
        Map<Object, Integer> m = (Map<Object, Integer>) field(RandomizedBuildingBase.class, "rbMap").get(null);
        out.println("trace=" + trace() + " seen=" + d.seen + " draws=" + randId() + " rbTotal="
            + field(RandomizedBuildingBase.class, "totalChance").get(null) + " rbMap=" + sortedMap(m));
        clearChunks();
    }

    static void rdsPick(BuildingDef d) throws Exception {
        out.println(building(d));
        Method add = RBBasic.class.getDeclaredMethod("addRandomDeadSurvivorStory", BuildingDef.class);
        add.setAccessible(true);
        add.invoke(rbBasic, d);
        @SuppressWarnings("unchecked")
        Map<Object, Integer> m = (Map<Object, Integer>) field(RBBasic.class, "rdsMap").get(null);
        out.println("total=" + field(RBBasic.class, "totalChanceRds").get(rbBasic) + " map=" + sortedMap(m)
            + " trace=" + trace() + " unique=" + field(RBBasic.class, "uniqueRDSSpawned").get(null) + " draws=" + randId());
    }

    // vehicle <seed> <VehicleStoryChance> <nights> <type> <x> <y> <z> <w> <h> <rect|polyline> <width> <points|-> <wx> <wy>
    //         <hourLastSeen> <haveConstruction> <water|dry>
    static void vehicle(String[] p) throws Exception {
        seed(Long.parseLong(p[1]));
        SandboxOptions.instance.vehicleStoryChance.setValue(Integer.parseInt(p[2]));
        setTime(Integer.parseInt(p[3]), 9.0F, 1);
        int x = Integer.parseInt(p[5]), y = Integer.parseInt(p[6]), z = Integer.parseInt(p[7]);
        int zw = Integer.parseInt(p[8]), zh = Integer.parseInt(p[9]);
        Zone zone;
        if (p[10].equals("polyline")) {
            TIntArrayList pts = new TIntArrayList();
            for (String s : p[12].split(",")) pts.add(Integer.parseInt(s));
            zone = new Zone("oracle", p[4], x, y, z, zw, zh, ZoneGeometryType.Polyline, pts, Integer.parseInt(p[11]));
        } else {
            zone = new Zone("oracle", p[4], x, y, z, zw, zh);
        }
        zone.hourLastSeen = Integer.parseInt(p[15]);
        zone.haveConstruction = Boolean.parseBoolean(p[16]);
        clearChunks();
        IsoChunk chunk = fakeChunk(Integer.parseInt(p[13]), Integer.parseInt(p[14]), true, p[17].equals("water"));
        out.println("canAdd=" + chunk.canAddRandomCarCrash(zone, false));
        boolean res = RandomizedVehicleStoryBase.doRandomStory(zone, chunk, false);
        VehicleStorySpawnData d = chunk.vehicleStorySpawnData;
        String spawn = d == null ? "null" : d.story.getClass().getSimpleName() + " " + hex(d.spawnX) + " " + hex(d.spawnY) + " "
            + hex(d.direction) + " " + d.x1 + " " + d.y1 + " " + d.x2 + " " + d.y2;
        @SuppressWarnings("unchecked")
        Map<Object, Integer> m = (Map<Object, Integer>) field(RandomizedVehicleStoryBase.class, "rvsMap").get(null);
        out.println("result=" + res + " spawn=" + spawn + " total=" + field(RandomizedVehicleStoryBase.class, "totalChance").get(null)
            + " map=" + sortedMap(m) + " draws=" + randId() + " trace=" + trace());
        StringBuilder bits = new StringBuilder();
        List<String> debug = new ArrayList<>();
        for (int i = 0; i < vehicles.size(); i++) {
            RandomizedVehicleStoryBase s = (RandomizedVehicleStoryBase) vehicles.get(i);
            bits.append(s.isValid(zone, chunk, false) ? '1' : '0');
            debug.add("  debug " + i + " " + q((String) field(RandomizedWorldBase.class, "debugLine").get(s)) + " horizontal="
                + field(RandomizedVehicleStoryBase.class, "horizontalZone").get(s) + " zoneWidth="
                + field(RandomizedVehicleStoryBase.class, "zoneWidth").get(s));
        }
        out.println("valid " + bits + " draws=" + randId());
        for (String s : debug) out.println(s);
        clearChunks();
    }
}
