import java.io.File;
import java.lang.reflect.Field;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.HexFormat;
import zombie.characters.Faction;
import zombie.core.random.RandStandard;
import zombie.core.stash.StashSystem;
import zombie.iso.*;
import zombie.iso.areas.DesignationZone;
import zombie.iso.areas.DesignationZoneAnimal;
import zombie.network.GameServer;

// IsoMetaGrid.load, then IsoMetaGrid.save, both of the ORIGINAL in a single-player state (GameServer.server false during
// the calls) inside the booted server (ServerHarness), whose save folder was seeded with the save's map_basements.bin.
// Prints the bytes written: for the save's own map_meta.bin (its hash and the lists after the rooms and buildings), the
// lists again once every second building of each cell was visited (BuildingDef.setHasBeenVisited), and for the made-up files of <cases> ("<version> <hex>" per line; no cell, filled lists), with the drawn tag colours, the
// draws made and the animal zones. SafeHouse.load replaces a zero creation time with the clock and an empty location
// with a spawn region: the cases have neither, and the version 222 and 215 files, which lack both, print from the
// factions on.
// Args: <scratch dir> <save dir> <cases>
public class MapMetaSaveProbe {
    static void set(Object o, Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    static byte[] part(IsoMetaGrid g, int part) {
        ByteBuffer out = ByteBuffer.allocate(64 << 20);
        if (part < 0) g.save(out); else g.savePart(out, part, false);
        return Arrays.copyOf(out.array(), out.position());
    }

    static String sha(byte[] b) throws Exception {
        return HexFormat.of().formatHex(java.security.MessageDigest.getInstance("SHA-256").digest(b));
    }

    public static void main(String[] a) throws Exception {
        File save = new File(a[1]);
        ServerHarness.run(a[0], new File[]{new File(save, "map_basements.bin")}, out -> {
            IsoMetaGrid g = IsoWorld.instance.getMetaGrid();
            // what the file does not cover was drawn at boot: back to the field defaults (as MapMetaProbe)
            for (int x = g.minX; x <= g.maxX; x++) for (int y = g.minY; y <= g.maxY; y++) {
                IsoMetaCell cell = g.getCellData(x, y);
                if (cell == null || cell.info == null) continue;
                for (RoomDef r : cell.roomList) { r.explored = false; r.lightsActive = false; r.doneSpawn = false; r.setRoofFixed(false); }
                for (BuildingDef d : cell.buildings) { d.alarmed = false; d.setKeyId(-1); d.seen = false; d.hasBeenVisited = false; d.lootRespawnHour = -1; d.alarmDecay = 10000000; }
            }
            GameServer.server = false;
            byte[] data = Files.readAllBytes(new File(save, "map_meta.bin").toPath());
            g.load(ByteBuffer.wrap(data));
            byte[] all = part(g, -1);
            byte[] lists = part(g, 1);
            out.println("save " + all.length + " " + sha(all));
            out.println("save lists " + HexFormat.of().formatHex(lists));
            for (int x = g.minX; x <= g.maxX; x++) for (int y = g.minY; y <= g.maxY; y++) {
                IsoMetaCell cell = g.getCellData(x, y);
                if (cell == null || cell.info == null) continue;
                for (int i = 0; i < cell.buildings.size(); i += 2) cell.buildings.get(i).setHasBeenVisited(true);
            }
            out.println("visited " + HexFormat.of().formatHex(part(g, 1)));
            for (String line : Files.readAllLines(new File(a[2]).toPath())) {
                String[] c = line.split(" ");
                int version = Integer.parseInt(c[0]);
                Class<?> rand = Class.forName("zombie.core.random.RandAbstract");
                set(RandStandard.INSTANCE, rand, "rand", new java.util.Random(version));
                set(RandStandard.INSTANCE, rand, "id", 0);
                DesignationZone.Reset();
                DesignationZoneAnimal.designationAnimalZoneList.clear();
                ByteBuffer in = ByteBuffer.wrap(HexFormat.of().parseHex(c[1]));
                g.load(in);
                out.println("case " + version + " rest " + in.remaining());
                for (Faction f : Faction.getFactions())
                    out.println("F " + f.getTag() + " " + Float.floatToIntBits(f.getTagColor().r) + " "
                        + Float.floatToIntBits(f.getTagColor().g) + " " + Float.floatToIntBits(f.getTagColor().b));
                Field id = rand.getDeclaredField("id");
                id.setAccessible(true);
                out.println("draws " + id.getInt(RandStandard.INSTANCE) + " zones " + DesignationZoneAnimal.designationAnimalZoneList.size());
                if (version < 223) zombie.iso.areas.SafeHouse.clearSafehouseList();
                out.println("saved " + HexFormat.of().formatHex(part(g, 1)));
            }
            // allStashes null: StashSystem.save writes nothing
            StashSystem.Reset();
            out.println("reset " + HexFormat.of().formatHex(part(g, 1)));
        });
    }
}
