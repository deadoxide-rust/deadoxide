import java.io.ByteArrayOutputStream;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.TreeSet;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.PersistentOutfits;
import zombie.ZomboidFileSystem;
import zombie.basements.Basements;
import zombie.characters.ZombiesZoneDefinition;
import zombie.core.random.RandStandard;
import zombie.core.stash.Stash;
import zombie.core.stash.StashAnnotation;
import zombie.core.stash.StashBuilding;
import zombie.core.stash.StashContainer;
import zombie.core.stash.StashSystem;
import zombie.debug.DebugLog;
import zombie.debug.DebugType;
import zombie.debug.LogSeverity;
import zombie.iso.BrokenFences;
import zombie.iso.BuildingDef;
import zombie.iso.IsoMetaGrid;
import zombie.iso.IsoWorld;
import zombie.iso.RoomDef;
import zombie.iso.worldgen.WorldGenParams;
import zombie.text.templating.TemplateText;
import zombie.vehicles.BaseVehicle;
import zombie.vehicles.VehicleIDMap;
import zombie.world.moddata.GlobalModData;

/**
 * newworldstate: what IsoWorld.init makes for a new world and keeps for it, on ForageInitProbe's world: the basements
 * drawn from a seed over the map's zones and the file they are written to, IsoMetaGrid.processZones,
 * BrokenFences.onTileDefinitionsLoaded, StashSystem.init, PersistentOutfits.init (fixed seed) with the zones of
 * ZombiesZoneDefinition, VehicleIDMap, then the script args[2] over the save's ModData, TemplateText and StashSystem.
 */
public final class NewWorldStateProbe {
    static final StringBuilder out = new StringBuilder();

    static Object get(Object o, String name) throws Exception {
        Class<?> c = o instanceof Class<?> k ? k : o.getClass();
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o instanceof Class<?> ? null : o);
    }

    static String file(String name) throws Exception {
        byte[] data = Files.readAllBytes(Path.of(ZomboidFileSystem.instance.getFileNameInCurrentSave(name)));
        long h = 0xcbf29ce484222325L;
        for (byte b : data) { h ^= b & 255; h *= 0x100000001b3L; }
        return "FILE " + name + " " + data.length + " " + Long.toHexString(h) + "\n";
    }

    interface Call { void run() throws Exception; }

    static void basements() throws Exception {
        MapZonesProbe.fire();
        out.append(MapZonesProbe.out);
        IsoMetaGrid g = IsoWorld.instance.getMetaGrid();
        WorldGenParams.INSTANCE.setSeedString("newworldstate");
        out.append("SEED ").append(WorldGenParams.INSTANCE.getSeed()).append('\n');
        Files.deleteIfExists(Path.of(ZomboidFileSystem.instance.getFileNameInCurrentSave("map_basements.bin")));
        Basements.getInstance().beforeLoadMetaGrid();
        for (Object p : (List<?>) get(Basements.getInstance(), "basementPlacements")) {
            out.append("P");
            for (String f : new String[] {"name", "x", "y", "z", "w", "h"}) out.append(' ').append(get(p, f));
            out.append('\n');
        }
        out.append(file("map_basements.bin"));
        Basements.getInstance().afterLoadMetaGrid();
        out.append("BUILDINGS ").append(g.buildings.size()).append('\n');
        for (BuildingDef b : g.buildings) {
            out.append("D ").append(b.getID()).append(' ').append(b.getX()).append(' ').append(b.getY()).append(' ').append(b.getX2())
                .append(' ').append(b.getY2()).append(' ').append(b.rooms.size());
            for (RoomDef r : b.rooms) if (r.level < 0) out.append(' ').append(r.name).append(' ').append(r.level);
            out.append('\n');
        }
        g.processZones();
        int max = 0;
        for (int x = g.minX; x <= g.maxX; x++) for (int y = g.minY; y <= g.maxY; y++) {
            var cell = g.getCellData(x, y);
            if (cell == null) continue;
            for (int i = 0; i < 1024; i++) if (cell.hasChunk(i)) max = Math.max(max, cell.getChunk(i).getZonesSize());
        }
        out.append("Max #ZONES on one chunk is ").append(max).append('\n');
    }

    static void stashes() throws Exception {
        StashSystem.Reset();
        StashSystem.init();
        for (Stash s : StashSystem.allStashes) {
            out.append("STASH ").append(s.name).append('|').append(s.type).append('|').append(s.item).append('|').append(s.customName)
                .append('|').append(s.buildingX).append('|').append(s.buildingY).append('|').append(s.spawnTable).append('|')
                .append(s.spawnOnlyOnZed).append('|').append(s.minDayToSpawn).append('|').append(s.maxDayToSpawn).append('|')
                .append(s.minTrapToSpawn).append('|').append(s.maxTrapToSpawn).append('|').append(s.zombies).append('|').append(s.barricades)
                .append('|').append(s.annotations == null ? -1 : s.annotations.size()).append('|')
                .append(s.containers == null ? -1 : s.containers.size()).append('\n');
            if (s.annotations != null) for (StashAnnotation a : s.annotations)
                out.append("  A ").append(a.symbol).append('|').append(a.text).append('|').append(a.x).append(' ').append(a.y).append(' ')
                    .append(a.r).append(' ').append(a.g).append(' ').append(a.b).append(' ').append(a.anchorX).append(' ').append(a.anchorY)
                    .append(' ').append(a.rotation).append('\n');
            if (s.containers != null) for (StashContainer c : s.containers)
                out.append("  C ").append(c.room).append('|').append(c.containerSprite).append('|').append(c.containerType).append('|')
                    .append(c.contX).append(' ').append(c.contY).append(' ').append(c.contZ).append('|').append(c.containerItem).append('\n');
        }
        for (StashBuilding b : StashSystem.possibleStashes)
            out.append("POSSIBLE ").append(b.stashName).append(' ').append(b.buildingX).append(' ').append(b.buildingY).append('\n');
        out.append("TODO ").append(StashSystem.buildingsToDo.size()).append('\n');
    }

    static String styles(Object list) throws Exception {
        if (list == null) return "null";
        StringBuilder sb = new StringBuilder();
        for (Object o : (List<?>) list) sb.append(get(o, "str")).append(':').append(get(o, "chance")).append(';');
        return sb.toString();
    }

    static void outfits() throws Exception {
        ZombiesZoneDefinition.dirty = true;
        ForageInitProbe.seed(RandStandard.INSTANCE, 6);
        PersistentOutfits po = PersistentOutfits.instance;
        po.init();
        out.append("rand ").append(zombie.core.random.Rand.Next(1000000)).append('\n');
        long[] seeds = (long[]) get(po, "seeds");
        for (int i = 0; i < seeds.length; i += 50) out.append("SEEDS ").append(i).append(' ').append(seeds[i]).append('\n');
        out.append("SEEDS ").append(seeds.length - 1).append(' ').append(seeds[seeds.length - 1]).append('\n');
        out.append("NAMES ").append(po.getOutfitNames()).append('\n');
        for (String list : new String[] {"all", "female", "male"}) {
            out.append(list);
            for (Object d : (List<?>) get(po, list)) out.append(' ').append(get(d, "index")).append((boolean) get(d, "useSeed") ? "s" : "");
            out.append('\n');
        }
        out.append(file("z_outfits.bin"));
        for (Object z : (List<?>) get(ZombiesZoneDefinition.class, "s_zoneList")) {
            out.append("ZONE ").append(get(z, "name")).append(' ').append(get(z, "femaleChance")).append(' ').append(get(z, "maleChance"))
                .append(' ').append(get(z, "chanceToSpawn")).append(' ').append(get(z, "toSpawn")).append('\n');
            for (Object o : (List<?>) get(z, "outfits"))
                out.append("  ").append(get(o, "customName")).append('|').append(get(o, "name")).append('|').append(get(o, "chance")).append('|')
                    .append(get(o, "toSpawn")).append('|').append(get(o, "gender")).append('|').append(get(o, "mandatory")).append('|')
                    .append(get(o, "room")).append('|').append(styles(get(o, "femaleHairStyles"))).append('|')
                    .append(styles(get(o, "maleHairStyles"))).append('|').append(styles(get(o, "beardStyles"))).append('\n');
        }
    }

    static void id(String label, Call call) {
        String result = "ok"; // the class name too, as the port writes it
        try { call.run(); } catch (Exception e) { result = e.toString(); }
        out.append(label).append(' ').append(result).append('\n');
    }

    static void vehicleIds() throws Exception {
        Field unsafe = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        unsafe.setAccessible(true);
        BaseVehicle v = (BaseVehicle) ((sun.misc.Unsafe) unsafe.get(null)).allocateInstance(BaseVehicle.class);
        VehicleIDMap m = VehicleIDMap.instance;
        out.append("IDS");
        for (int i = 0; i < 300; i++) {
            short id = m.allocateID();
            out.append(' ').append(id);
            if (i % 3 == 0) m.put(id, v);
        }
        out.append('\n');
        for (short id : new short[] {255, 254, -1, 5000, 253, 252, 511}) id("put " + id, () -> m.put(id, v));
        for (short id : new short[] {255, 254, 254, -1, 5000, 253, 100}) id("remove " + id, () -> m.remove(id));
        for (short id : new short[] {255, 252, -1, 5000}) out.append("has ").append(id).append(' ').append(m.containsKey(id)).append('\n');
        for (int round = 0; round < 2; round++) {
            out.append("NEXT");
            for (int i = 0; i < 6; i++) out.append(' ').append(m.allocateID());
            out.append('\n');
            m.Reset();
            out.append("has 252 ").append(m.containsKey((short) 252)).append('\n');
        }
        long h = 0;
        for (int i = 0; i < 32770; i++) h = h * 31 + m.allocateID();
        out.append("ALL ").append(h).append('\n');
    }

    static void fences() throws Exception {
        var bytes = new ByteArrayOutputStream();
        DebugType.Sound.setLogSeverity(LogSeverity.Trace);
        DebugLog.getInstance().setRecordingOut(new PrintStream(bytes, true));
        BrokenFences.getInstance().onTileDefinitionsLoaded();
        DebugLog.getInstance().setRecordingOut(null);
        var lines = new TreeSet<String>();
        for (String line : bytes.toString().split("\r?\n")) {
            int at = line.indexOf("Missing ThumpSound");
            if (at >= 0) lines.add(line.substring(at).replace("\"", "").trim()); // the recording quotes it
        }
        for (String line : lines) out.append(line).append('\n');
        out.append("FENCES ").append(lines.size()).append('\n');
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            Runtime.getRuntime().halt(1);
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        ForageInitProbe.setup(args);
        Files.copy(Path.of(args[1]).resolve("global_mod_data.bin"),
            Path.of(ZomboidFileSystem.instance.getFileNameInCurrentSave("global_mod_data.bin")));
        out.append("== state\n");
        fences();
        // two more "breakable" tiles: one of the map without the property, one the game does not have
        Object[] added = LuaManager.caller.pcall(LuaManager.thread, LuaCompiler.loadstring("BrokenFences.getInstance():addBrokenTiles({ "
            + "blends_natural_01_0 = {}, no_such_tile_7 = {}, carpentry_02_41 = {} })", "fences", LuaManager.env));
        if (added[0] != Boolean.TRUE) throw new IllegalStateException(String.valueOf(added[1]));
        fences();
        basements();
        stashes();
        outfits();
        vehicleIds();
        TemplateText.Initialize();
        GlobalModData.instance.init();
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        ForageInitProbe.seed(RandStandard.INSTANCE, 7);
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "newworldstate", LuaManager.env));
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
