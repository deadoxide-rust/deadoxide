import java.io.BufferedReader;
import java.io.FileReader;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import sun.misc.Unsafe;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoWorld;
import zombie.iso.zones.Zone;
import zombie.network.GameServer;
import zombie.randomizedWorld.RandomizedWorldBase;
import zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase;
import zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase;
import zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase;

// Inside the booted original (ServerHarness), the ORIGINAL zombie.randomizedWorld stories:
//  - the classes the server's own IsoWorld.init put in randomizedBuildingList / randomizedVehicleStoryList /
//    randomizedZoneList, in order, IsoWorld.rbBasic and randomizedWorldBase;
//  - fresh objects of those classes (`newInstance`, so nothing the boot did to the world's own objects shows), a fresh
//    RBBasic, its dead survivor stories, and a fresh RandomizedWorldBase: every instance field, by reflection, from
//    RandomizedWorldBase down to the class (each class's fields sorted by name);
//  - the statics the selection reads, and RandomizedVehicleStoryBase.getMinZoneWidth/Height of each vehicle story;
//  - per `time` scenario, isTimeValid(false) and getChance() of every story, SandboxOptions.getCurrentRatIndex and
//    getCurrentLootedChance() (GameTime.instance's nightsSurvived / timeOfDay and the TimeSinceApo option set first);
//  - per `rbmap` scenario, RandomizedBuildingBase.initAllRBMapChance (the static total and the map, sorted by class);
//  - per `zone` scenario, RandomizedZoneStoryBase.isValidForStory on a new Zone, Rand (RandStandard.INSTANCE) seeded
//    with java.util.Random(seed), IsoWorld.instance.currentCell a cell with no chunk (every square/chunk null),
//    GameServer.server false (single player), IsoWorld's zone list the fresh zone stories.
//    The chance maps are HashMaps keyed by story objects without hashCode, so the iteration order getRandomStory
//    walks is the identity-hash order of this JVM run: the probe prints the picked story and spot only when that order
//    cannot matter (an always-do story, or a single candidate), else `picked=?` and the draw count.
// Args: <scratch dir> <scenario file>
public class RandomizedWorldProbe {
    static PrintStream out;

    static Object fresh(Object o) throws Exception {
        return o.getClass().getDeclaredConstructor().newInstance();
    }

    static Field field(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    static String fmt(Object v) {
        if (v == null) return "null";
        if (v instanceof String s) return "\"" + s + "\"";
        if (v instanceof Integer || v instanceof Boolean) return v.toString();
        if (v instanceof Float f) return "f:" + Integer.toHexString(Float.floatToRawIntBits(f));
        if (v instanceof RandomizedWorldBase) return "<" + v.getClass().getSimpleName() + ">";
        if (v instanceof List<?> l) {
            List<String> parts = new ArrayList<>();
            for (Object o : l) parts.add(fmt(o));
            return "[" + String.join(", ", parts) + "]";
        }
        if (v instanceof Map<?, ?> m) {
            List<String> parts = new ArrayList<>();
            for (Map.Entry<?, ?> e : m.entrySet()) parts.add(fmt(e.getKey()) + "=" + fmt(e.getValue()));
            Collections.sort(parts);
            return "{" + String.join(", ", parts) + "}";
        }
        return "?" + v.getClass().getName();
    }

    static void dump(String list, int i, Object story) throws Exception {
        out.println("story " + list + " " + i + " " + story.getClass().getSimpleName());
        List<Class<?>> chain = new ArrayList<>();
        for (Class<?> c = story.getClass(); c != Object.class; c = c.getSuperclass()) chain.add(0, c);
        for (Class<?> c : chain) {
            List<Field> fs = new ArrayList<>();
            for (Field f : c.getDeclaredFields()) if (!Modifier.isStatic(f.getModifiers())) fs.add(f);
            fs.sort((a, b) -> a.getName().compareTo(b.getName()));
            for (Field f : fs) {
                f.setAccessible(true);
                out.println("  " + c.getSimpleName() + "." + f.getName() + "=" + fmt(f.get(story)));
            }
        }
    }

    static String name(Object s) {
        return ((RandomizedWorldBase) s).getName();
    }

    static void setTime(int nights, float tod, int apo) {
        GameTime.instance.nightsSurvived = nights;
        GameTime.instance.timeOfDay = tod;
        SandboxOptions.instance.timeSinceApo.setValue(apo);
    }

    static int randId() throws Exception {
        return (Integer) field(RandAbstract.class, "id").get(RandStandard.INSTANCE);
    }

    static String classes(List<?> l) {
        List<String> n = new ArrayList<>();
        for (Object o : l) n.add(o.getClass().getSimpleName());
        return String.join(",", n);
    }

    public static void main(String[] a) throws Exception {
        String scenarios = a[1];
        ServerHarness.run(a[0], o -> {
            out = o;
            boolean server = GameServer.server;
            IsoCell keepCell = IsoWorld.instance.currentCell;
            GameServer.server = false;
            try {
                probe(scenarios);
            } finally {
                GameServer.server = server;
                IsoWorld.instance.currentCell = keepCell;
            }
        });
    }

    static void probe(String scenarios) throws Exception {
        IsoWorld w = IsoWorld.instance;
        out.println("# IsoWorld.init");
        out.println("randomizedBuildingList " + classes(w.getRandomizedBuildingList()));
        out.println("randomizedVehicleStoryList " + classes(w.getRandomizedVehicleStoryList()));
        out.println("randomizedZoneList " + classes(w.getRandomizedZoneList()));
        out.println("rbBasic " + w.getRBBasic().getClass().getSimpleName() + " randomizedWorldBase "
            + w.getRandomizedWorldBase().getClass().getSimpleName());
        List<Object> buildings = new ArrayList<>();
        List<Object> vehicles = new ArrayList<>();
        List<Object> zones = new ArrayList<>();
        for (Object o : w.getRandomizedBuildingList()) buildings.add(fresh(o));
        for (Object o : w.getRandomizedVehicleStoryList()) vehicles.add(fresh(o));
        for (Object o : w.getRandomizedZoneList()) zones.add(fresh(o));
        Object rbBasic = fresh(w.getRBBasic());
        Object worldBase = fresh(w.getRandomizedWorldBase());
        // the statics the selection keeps, as a new game starts them (what the boot rolled, if anything, is dropped)
        out.println("boot rbTotalChance=" + field(RandomizedBuildingBase.class, "totalChance").get(null)
            + " rzsTotalChance=" + RandomizedZoneStoryBase.totalChance);
        field(RandomizedBuildingBase.class, "totalChance").set(null, 0);
        ((Map<?, ?>) field(RandomizedBuildingBase.class, "rbMap").get(null)).clear();
        RandomizedZoneStoryBase.totalChance = 0;
        ((Map<?, ?>) field(RandomizedZoneStoryBase.class, "rzsMap").get(null)).clear();
        @SuppressWarnings("unchecked")
        List<Object> rds = (List<Object>) field(rbBasic.getClass(), "deadSurvivorsStory").get(rbBasic);

        out.println("# objects");
        for (int i = 0; i < buildings.size(); i++) dump("building", i, buildings.get(i));
        for (int i = 0; i < vehicles.size(); i++) dump("vehicle", i, vehicles.get(i));
        for (int i = 0; i < zones.size(); i++) dump("zone", i, zones.get(i));
        dump("rbBasic", 0, rbBasic);
        dump("randomizedWorldBase", 0, worldBase);
        for (int i = 0; i < rds.size(); i++) dump("rds", i, rds.get(i));

        out.println("# statics");
        out.println("maximumRoomCount=" + RandomizedBuildingBase.maximumRoomCount);
        out.println("KBBuilding=" + field(RandomizedBuildingBase.class, "KBBuildingX").get(null) + ","
            + field(RandomizedBuildingBase.class, "KBBuildingY").get(null));
        out.println("rvs.baseChance=" + RandomizedVehicleStoryBase.baseChance);
        out.println("rzs.baseChance=" + RandomizedZoneStoryBase.baseChance + " zoneStory=" + RandomizedZoneStoryBase.zoneStory);
        for (Object v : vehicles) {
            RandomizedVehicleStoryBase r = (RandomizedVehicleStoryBase) v;
            out.println("minZone " + v.getClass().getSimpleName() + " " + r.getMinZoneWidth() + " " + r.getMinZoneHeight());
        }

        List<Object> all = new ArrayList<>();
        all.addAll(buildings);
        all.addAll(vehicles);
        all.addAll(zones);
        all.add(rbBasic);
        all.add(worldBase);
        all.addAll(rds);

        // the world the selection reads: IsoWorld's lists and a cell with no chunk
        w.getRandomizedBuildingList().clear();
        for (Object o : buildings) w.getRandomizedBuildingList().add((RandomizedBuildingBase) o);
        w.getRandomizedZoneList().clear();
        for (Object o : zones) w.getRandomizedZoneList().add((RandomizedZoneStoryBase) o);
        Field uf = Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        Unsafe u = (Unsafe) uf.get(null);
        IsoCell cell = (IsoCell) u.allocateInstance(IsoCell.class);
        IsoChunkMap cm = (IsoChunkMap) u.allocateInstance(IsoChunkMap.class);
        cm.ignore = true;
        field(IsoCell.class, "chunkMap").set(cell, new IsoChunkMap[]{cm, cm, cm, cm});
        w.currentCell = cell;

        out.println("# scenarios");
        try (BufferedReader r = new BufferedReader(new FileReader(scenarios))) {
            String line;
            while ((line = r.readLine()) != null) {
                line = line.trim();
                if (line.isEmpty() || line.startsWith("#")) continue;
                String[] p = line.split(" ");
                out.println("> " + line);
                switch (p[0]) {
                    case "time" -> {
                        setTime(Integer.parseInt(p[1]), Float.parseFloat(p[2]), Integer.parseInt(p[3]));
                        out.println("rat=" + SandboxOptions.instance.getCurrentRatIndex()
                            + " looted=" + SandboxOptions.instance.getCurrentLootedChance());
                        StringBuilder valid = new StringBuilder("timeValid ");
                        for (Object o : all) valid.append(((RandomizedWorldBase) o).isTimeValid(false) ? '1' : '0');
                        out.println(valid);
                        List<String> ch = new ArrayList<>();
                        for (Object o : all) {
                            if (o instanceof RandomizedBuildingBase b) ch.add(Integer.toString(b.getChance()));
                            else if (o instanceof RandomizedVehicleStoryBase v) ch.add(Integer.toString(v.getChance()));
                            else if (o instanceof RandomizedZoneStoryBase z) ch.add(Integer.toString(z.chance));
                            else ch.add("-");
                        }
                        out.println("chance " + String.join(",", ch));
                    }
                    case "rbmap" -> {
                        setTime(Integer.parseInt(p[1]), Float.parseFloat(p[2]), 1);
                        RandomizedBuildingBase.initAllRBMapChance();
                        @SuppressWarnings("unchecked")
                        HashMap<Object, Integer> m = (HashMap<Object, Integer>) field(RandomizedBuildingBase.class, "rbMap").get(null);
                        List<String> parts = new ArrayList<>();
                        for (Map.Entry<Object, Integer> e : m.entrySet()) parts.add(e.getKey().getClass().getSimpleName() + "=" + e.getValue());
                        Collections.sort(parts);
                        out.println("totalChance=" + field(RandomizedBuildingBase.class, "totalChance").get(null)
                            + " map=" + String.join(",", parts));
                    }
                    case "zone" -> zone(p);
                    case "sandbox" -> {
                        zombie.config.ConfigOption opt = SandboxOptions.instance.getOptionByName(p[1]).asConfigOption();
                        opt.parse(p[2]);
                        out.println(p[1] + "=" + opt.getValueAsString());
                    }
                    default -> throw new IllegalArgumentException(line);
                }
            }
        }
    }

    static void zone(String[] p) throws Exception {
        field(RandAbstract.class, "rand").set(RandStandard.INSTANCE, new Random(Long.parseLong(p[1])));
        field(RandAbstract.class, "id").set(RandStandard.INSTANCE, 0);
        SandboxOptions.instance.zoneStoryChance.setValue(Integer.parseInt(p[2]));
        setTime(Integer.parseInt(p[3]), 9.0F, 1);
        Zone zone = new Zone(p[4], p[5], Integer.parseInt(p[6]), Integer.parseInt(p[7]), Integer.parseInt(p[8]),
            Integer.parseInt(p[9]), Integer.parseInt(p[10]));
        zone.hourLastSeen = Integer.parseInt(p[11]);
        zone.haveConstruction = Boolean.parseBoolean(p[12]);
        boolean force = Boolean.parseBoolean(p[13]);
        int calls = Integer.parseInt(p[14]);
        @SuppressWarnings("unchecked")
        HashMap<Object, Integer> m = (HashMap<Object, Integer>) field(RandomizedZoneStoryBase.class, "rzsMap").get(null);
        for (int c = 0; c < calls; c++) {
            boolean res = RandomizedZoneStoryBase.isValidForStory(zone, force);
            RandomizedZoneStoryBase picked = zone.pickedRzStory;
            String spot;
            if (picked == null) spot = "picked=null x=" + zone.pickedXForZoneStory + " y=" + zone.pickedYForZoneStory;
            else if (picked.alwaysDo || m.size() == 1) spot = "picked=" + picked.getName() + " x=" + zone.pickedXForZoneStory + " y=" + zone.pickedYForZoneStory;
            else spot = "picked=?";
            List<String> parts = new ArrayList<>();
            for (Map.Entry<Object, Integer> e : m.entrySet()) parts.add(e.getKey().getClass().getSimpleName() + "=" + e.getValue());
            Collections.sort(parts);
            out.println("call " + c + " result=" + res + " hourLastSeen=" + zone.hourLastSeen + " " + spot
                + " draws=" + randId() + " total=" + RandomizedZoneStoryBase.totalChance + " map=" + String.join(",", parts));
            if (m.size() > 1) {
                List<String> order = new ArrayList<>();
                for (Object k : m.keySet()) order.add(k.getClass().getSimpleName());
                System.err.println("order " + String.join(",", order));
            }
        }
    }
}
