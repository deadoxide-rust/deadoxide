import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import se.krka.kahlua.vm.LuaClosure;
import zombie.Lua.Event;
import zombie.Lua.LuaEventManager;
import zombie.Lua.LuaManager;
import zombie.basements.Basements;
import zombie.characters.animals.AnimalZone;
import zombie.core.Core;
import zombie.iso.IsoMetaCell;
import zombie.iso.IsoMetaChunk;
import zombie.iso.IsoMetaGrid;
import zombie.iso.IsoWaterFlow;
import zombie.iso.IsoWorld;
import zombie.iso.objects.IsoMannequin;
import zombie.iso.worldgen.zones.WorldGenZone;
import zombie.iso.zones.RoomTone;
import zombie.iso.zones.VehicleZone;
import zombie.iso.zones.Zone;

/**
 * mapzones: what the vanilla OnLoadMapZones handlers register. The ORIGINAL client boots its Lua (shared, client,
 * server), makes the meta grid of "Muldraugh, KY" (CreateStep1 and CreateStep2) and calls every handler of
 * OnLoadMapZones; then it prints the zones, the zones of each meta chunk (hashed per cell), the vehicle, mannequin,
 * animal and world generator zones and room tones of each cell, the water flow, the spawn origins and the basements.
 * It fires the event again (every zone of the map is then cut out, cell by cell, and registered again) and prints the
 * same, and a third time after the script args[1], whose zones cross the edges of the map. The zones' random ids are
 * not printed.
 * Args: scratch dir, script.
 */
public final class MapZonesProbe {
    static final StringBuilder out = new StringBuilder();
    static long h;

    static void mix(int v) { for (int i = 0; i < 4; i++) { h ^= (v >>> (8 * i)) & 255; h *= 0x100000001b3L; } }
    static int b(boolean v) { return v ? 1 : 0; }
    static int bits(float f) { return Float.floatToIntBits(f); }

    static Object get(Object o, Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static String zone(Zone z) {
        h = 0xcbf29ce484222325L;
        for (int k = 0; k < z.points.size(); k++) mix(z.points.get(k));
        return z.type + " " + z.name + " " + z.getOriginalName() + " " + z.x + " " + z.y + " " + z.z + " " + z.w + " " + z.h + " "
            + z.geometryType + " " + z.polylineWidth + " " + z.points.size() + " " + Long.toHexString(h);
    }

    static void fire() {
        Event e = LuaEventManager.AddEvent("OnLoadMapZones");
        int failed = 0;
        for (int n = 0; n < e.callbacks.size(); n++) {
            LuaClosure c = e.callbacks.get(n);
            Object[] r = LuaManager.caller.pcall(LuaManager.thread, c);
            if (r[0] != Boolean.TRUE) { failed++; System.err.println("handler failed: " + r[1]); }
        }
        out.append("FIRED failed=").append(failed).append('\n');
    }

    static void dump() throws Exception {
        IsoMetaGrid g = IsoWorld.instance.getMetaGrid();
        out.append("GRID " + g.minX + " " + g.minY + " " + g.maxX + " " + g.maxY + " zones=" + g.zones.size() + " vehicles=" + g.vehiclesZones.size() + "\n");
        IdentityHashMap<Zone, Integer> index = new IdentityHashMap<>();
        for (int i = 0; i < g.zones.size(); i++) {
            index.put(g.zones.get(i), i);
            out.append("Z ").append(zone(g.zones.get(i))).append('\n');
        }
        for (VehicleZone z : g.vehiclesZones) out.append("VG ").append(zone(z)).append(' ').append(z.dir).append(' ').append(z.flags).append('\n');
        for (int x = g.minX; x <= g.maxX; x++) for (int y = g.minY; y <= g.maxY; y++) {
            IsoMetaCell cell = g.getCellData(x, y);
            if (cell == null) continue;
            String at = " " + x + " " + y + " ";
            int chunks = 0;
            long ch = 0xcbf29ce484222325L;
            h = ch;
            for (int i = 0; i < 1024; i++) {
                if (!cell.hasChunk(i)) continue;
                IsoMetaChunk c = cell.getChunk(i);
                if (c.getZonesSize() == 0) continue;
                chunks++;
                mix(i);
                mix(c.getZonesSize());
                for (int k = 0; k < c.getZonesSize(); k++) mix(index.get(c.getZone(k)));
            }
            if (chunks > 0) out.append("ZC" + at + chunks + " " + Long.toHexString(h) + "\n");
            for (VehicleZone z : cell.vehicleZones) out.append("V" + at + zone(z) + " " + z.dir + " " + z.flags + "\n");
            for (IsoMannequin.MannequinZone z : cell.mannequinZones)
                out.append("M" + at + zone(z) + " " + z.female + " " + z.dir + " " + z.mannequinScript + " " + z.pose + " " + z.skin + " " + z.outfit + "\n");
            for (Object o : (List<?>) get(cell, IsoMetaCell.class, "animalZones")) {
                AnimalZone z = (AnimalZone) o;
                out.append("A" + at + zone(z) + " " + z.getAction() + " " + get(z, AnimalZone.class, "animalType") + " "
                    + b((boolean) get(z, AnimalZone.class, "spawnAnimal")) + "\n");
            }
            if (cell.worldGenZones != null) {
                out.append("W" + at + cell.worldGenZones.size() + "\n");
                for (WorldGenZone z : cell.worldGenZones) out.append("W" + at + zone(z) + " " + b(z.getRocks()) + "\n");
            }
            for (RoomTone t : cell.roomTones) out.append("T" + at + t.x + " " + t.y + " " + t.z + " " + t.enumValue + " " + b(t.entireBuilding) + "\n");
        }
        List<?> points = (List<?>) get(null, IsoWaterFlow.class, "POINTS");
        IdentityHashMap<Object, Integer> pi = new IdentityHashMap<>();
        for (Object p : points) pi.put(p, pi.size());
        for (Object o : points) {
            zombie.iso.WaterFlowObject p = (zombie.iso.WaterFlowObject) o;
            out.append("F " + p.x + " " + p.y + " " + bits(p.radians) + " " + bits(p.speed) + " " + pi.get(p.kdLeft) + " " + pi.get(p.kdRight) + "\n");
        }
        for (Object o : (List<?>) get(null, IsoWaterFlow.class, "ZONES")) {
            org.joml.Matrix3f m = (org.joml.Matrix3f) o;
            out.append("S " + bits(m.m00) + " " + bits(m.m01) + " " + bits(m.m02) + " " + bits(m.m10) + " " + bits(m.m11) + " " + bits(m.m12) + "\n");
        }
        for (Object o : (List<?>) get(zombie.popman.ZombiePopulationManager.instance, zombie.popman.ZombiePopulationManager.class, "spawnOrigins")) {
            zombie.gameStates.ChooseGameInfo.SpawnOrigin s = (zombie.gameStates.ChooseGameInfo.SpawnOrigin) o;
            out.append("O " + s.x + " " + s.y + " " + s.w + " " + s.h + "\n");
        }
        TreeMap<String, Object> maps = new TreeMap<>();
        for (Field f : Basements.class.getDeclaredFields()) {
            f.setAccessible(true);
            Object v = f.get(Basements.getInstance());
            if (v instanceof Map<?, ?> m) for (var e : m.entrySet()) if (e.getValue() instanceof zombie.basements.BasementsPerMap p) maps.put((String) e.getKey(), p);
        }
        for (var e : maps.entrySet()) {
            Class<?> c = zombie.basements.BasementsPerMap.class;
            out.append("B ").append(e.getKey()).append('\n');
            for (String list : new String[] {"basementDefinitions", "basementAccessDefinitions"})
                for (Object o : (List<?>) get(e.getValue(), c, list)) {
                    zombie.basements.BasementDefinition d = (zombie.basements.BasementDefinition) o;
                    out.append((list.equals("basementDefinitions") ? "BD " : "BA ") + d.name + " " + d.width + " " + d.height + " " + d.stairx + " " + d.stairy + " " + b(d.north) + "\n");
                }
            for (Object o : (List<?>) get(e.getValue(), c, "basementSpawnLocations")) {
                zombie.basements.BasementSpawnLocation l = (zombie.basements.BasementSpawnLocation) o;
                out.append("BL " + l.x + " " + l.y + " " + l.z + " " + l.w + " " + l.h + " " + l.stairX + " " + l.stairY + " " + b(l.north) + " " + l.specificBasement + " " + l.access + "\n");
            }
        }
    }

    public static void main(String[] args) {
        PrintStream result = System.out;
        System.setOut(System.err);
        try {
            LuaGameProbe.init(new String[] {args[0], "shared", "client"});
            LuaBootProbe.fire("OnGameBoot");
            LuaManager.LoadDirBase("server");
            zombie.vehicles.Clipper.init(); // GameWindow.init
            Core.getInstance().setGameMode("Sandbox");
            Core.gameSaveWorld("mapzones");
            Field map = Core.class.getDeclaredField("gameMap");
            map.setAccessible(true);
            map.set(null, "Muldraugh, KY");
            IsoMetaGrid g = IsoWorld.instance.getMetaGrid();
            g.CreateStep1();
            g.CreateStep2();
            Basements.getInstance().beforeOnLoadMapZones();
            fire();
            dump();
            fire();
            dump();
            LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
                out.append(frame.get(0)).append('\n');
                return 0;
            });
            var script = LuaCompiler.loadstring(Files.readString(Path.of(args[1])), "mapzones", LuaManager.env);
            Object[] r = LuaManager.caller.pcall(LuaManager.thread, script);
            if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
            dump();
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
