import java.io.PrintStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import sun.misc.Unsafe;
import zombie.GameTime;
import zombie.LoadGridsquarePerformanceWorkaround;
import zombie.SandboxOptions;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.core.stash.StashSystem;
import zombie.inventory.InventoryItem;
import zombie.inventory.ItemContainer;
import zombie.inventory.ItemPickerJava;
import zombie.inventory.types.InventoryContainer;
import zombie.iso.*;
import zombie.network.ServerMap;
import zombie.radio.ZomboidRadio;

// Inside the booted original (a dedicated server, so IsoPlayer.getInstance() is null): the loot of a map chunk that joins
// the world. The chunks [x1..x2] x [y1..y2] are loaded by CellLoader.LoadCellBinaryChunk and registered in ServerMap (what
// IsoCell.getGridSquare reads on a server), their objects get createContainersFromSpriteProperties as addToWorld does,
// then LoadGridsquarePerformanceWorkaround.LoadGridsquare runs on every square with objects in loadGridSquareIfNeeded's
// order (level, x, y). Rand is java.util.Random(12345) before each chunk loads and Random(<seed> + chunk number) before
// each chunk is filled.
// Fixed so that the port can start from the same state: the meta grid is Create()'s (no basements, no Lua zones) plus the
// zones given; every BuildingDef's keyId is its place in metaGrid.buildings + 1000; sandbox options at their defaults and
// the clock at 9:00 of the first day; no possible stash; no home tape given out; the radio channels below.
// Printed: C <wx> <wy> <draws of the chunk>, per square whose fill drew or left items: S x y z <draws>, then per first
// container K <object index> <type> explored=<> n=<items> and LootProbe's ITEM lines, with MEDIA <path> <index> for an
// item with recorded media. A radio's channel is printed as `rch=?`: the preset it picks follows a HashMap's order.
// Args: <scratch dir> x1 y1 x2 y2 <seed> [<zone type>,<name>,x,y,w,h]...
public class ChunkLootProbe {
    static Field field(Class<?> c, String n) throws Exception {
        Field f = c.getDeclaredField(n);
        f.setAccessible(true);
        return f;
    }

    static void seed(long s) throws Exception {
        field(RandAbstract.class, "rand").set(RandStandard.INSTANCE, new java.util.Random(s));
        field(RandAbstract.class, "id").set(RandStandard.INSTANCE, 0);
    }

    static int id() throws Exception { return field(RandAbstract.class, "id").getInt(RandStandard.INSTANCE); }

    static void register(Unsafe u, IsoChunk c) throws Exception {
        ServerMap m = ServerMap.instance;
        int cx = m.worldChunkToServerCellXY(c.wx), cy = m.worldChunkToServerCellXY(c.wy);
        int x = cx - m.getMinX(), y = cy - m.getMinY();
        ServerMap.ServerCell cell = m.getCell(x, y);
        if (cell == null) {
            cell = (ServerMap.ServerCell) u.allocateInstance(ServerMap.ServerCell.class);
            field(ServerMap.ServerCell.class, "chunks").set(cell, new IsoChunk[8][8]);
            cell.wx = cx;
            cell.wy = cy;
            m.cellMap[y * (Integer) field(ServerMap.class, "width").get(m) + x] = cell;
        }
        cell.isLoaded = true;
        cell.chunks[c.wx - cx * 8][c.wy - cy * 8] = c;
    }

    static void media(String prefix, ItemContainer c, PrintStream out) {
        int n = 0;
        for (InventoryItem i : c.getItems()) {
            String path = prefix.isEmpty() ? String.valueOf(n) : prefix + "." + n;
            n++;
            if (i.getRecordedMediaIndex() >= 0) out.println("MEDIA " + path + " " + i.getRecordedMediaIndex());
            if (i instanceof InventoryContainer ic) media(path, ic.getItemContainer(), out);
        }
    }

    static String lines(ItemContainer c) throws Exception {
        java.io.ByteArrayOutputStream b = new java.io.ByteArrayOutputStream();
        LootProbe.out = new PrintStream(b, false, "UTF-8");
        LootProbe.itemLines("", c);
        media("", c, LootProbe.out);
        LootProbe.out.flush();
        return b.toString("UTF-8").replaceAll(" rch=-?\\d+", " rch=?");
    }

    public static void main(String[] a) throws Exception {
        int x1 = Integer.parseInt(a[1]), y1 = Integer.parseInt(a[2]), x2 = Integer.parseInt(a[3]), y2 = Integer.parseInt(a[4]);
        long seed = Long.parseLong(a[5]);
        ServerHarness.run(a[0], out -> {
            Unsafe u = (Unsafe) field(Unsafe.class, "theUnsafe").get(null);
            IsoMetaGrid g = ChunkContainersProbe.plainMetaGrid();
            for (int i = 6; i < a.length; i++) {
                String[] p = a[i].split(",");
                g.registerZone(new zombie.iso.zones.Zone(p[1], p[0], Integer.parseInt(p[2]), Integer.parseInt(p[3]), 0, Integer.parseInt(p[4]), Integer.parseInt(p[5])));
            }
            for (int i = 0; i < g.buildings.size(); i++) g.buildings.get(i).setKeyId(1000 + i);
            SandboxOptions.instance.resetToDefault();
            ItemPickerJava.InitSandboxLootSettings();
            GameTime.getInstance().setNightsSurvived(0);
            GameTime.getInstance().setTimeOfDay(9.0F);
            GameTime.getInstance().setMinutesPerDay(30.0F);
            ((List<?>) field(StashSystem.class, "possibleStashes").get(null)).clear();
            ((java.util.Collection<?>) field(zombie.radio.media.RecordedMedia.class, "homeVhsSpawned").get(ZomboidRadio.getInstance().getRecordedMedia())).clear();
            Map<String, Map<Integer, String>> channels = new LinkedHashMap<>();
            channels.put("Emergency", Map.of(95000, "Emergency"));
            channels.put("Radio", Map.of(91200, "a", 93200, "b", 98000, "c", 101200, "d"));
            channels.put("Television", Map.of(200, "t", 203, "u"));
            channels.put("Amateur", Map.of(12000, "h", 100400, "i"));
            channels.put("Military", Map.of(105000, "m"));
            @SuppressWarnings("unchecked")
            Map<String, Map<Integer, String>> cats = (Map<String, Map<Integer, String>>) field(ZomboidRadio.class, "categorizedChannels").get(ZomboidRadio.getInstance());
            cats.clear();
            cats.putAll(channels);
            GameTime gt = GameTime.getInstance();
            System.err.println("CHUNKLOOT ageDays=" + gt.getWorldAgeDaysSinceBegin() + " hours=" + gt.getWorldAgeHours() + " apo=" + SandboxOptions.instance.getTimeSinceApo()
                + " elec=" + SandboxOptions.instance.getElecShutModifier() + " zombiesDisabled=" + IsoWorld.getZombiesDisabled() + " minutesPerDay=" + gt.getMinutesPerDay()
                + " reload=" + zombie.core.Core.getInstance().getOptionReloadDifficulty() + " forenames=" + zombie.characters.SurvivorFactory.FemaleForenames.size());

            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            IsoCell cell = IsoWorld.instance.currentCell;
            List<IsoChunk> chunks = new ArrayList<>();
            for (int wx = x1; wx <= x2; wx++) for (int wy = y1; wy <= y2; wy++) {
                seed(12345L);
                IsoChunk ch = (IsoChunk) gp.invoke(null);
                ch.wx = wx; ch.wy = wy;
                CellLoader.LoadCellBinaryChunk(cell, wx, wy, ch);
                ch.loaded = true;
                for (int z = ch.getMinLevel(); z <= ch.getMaxLevel(); z++) for (int x = 0; x < 8; x++) for (int y = 0; y < 8; y++) {
                    IsoGridSquare sq = ch.getGridSquare(x, y, z);
                    if (sq != null) for (IsoObject o : sq.getObjects()) o.createContainersFromSpriteProperties();
                }
                register(u, ch);
                chunks.add(ch);
            }
            int n = 0;
            for (IsoChunk ch : chunks) {
                seed(seed + n++);
                StringBuilder sb = new StringBuilder();
                int total = 0;
                for (int z = ch.getMinLevel(); z <= ch.getMaxLevel(); z++) for (int x = 0; x < 8; x++) for (int y = 0; y < 8; y++) {
                    IsoGridSquare sq = ch.getGridSquare(x, y, z);
                    if (sq == null || sq.getObjects().isEmpty()) continue;
                    int before = id();
                    String exc = "";
                    try {
                        LoadGridsquarePerformanceWorkaround.LoadGridsquare(sq);
                    } catch (RuntimeException e) {
                        exc = " EXC " + e.getClass().getName();
                        System.err.println("FILL " + sq.x + "," + sq.y + "," + sq.z);
                        e.printStackTrace();
                    }
                    int draws = (id() - before + 10000) % 10000;
                    total += draws;
                    boolean any = false;
                    for (IsoObject o : sq.getObjects()) any |= o.getContainer() != null;
                    if (!any && draws == 0) continue;
                    sb.append("S ").append(sq.x).append(' ').append(sq.y).append(' ').append(sq.z).append(' ').append(draws).append(exc).append('\n');
                    for (int i = 0; i < sq.getObjects().size(); i++) {
                        ItemContainer c = sq.getObjects().get(i).getContainer();
                        if (c == null) continue;
                        sb.append("K ").append(i).append(' ').append(c.getType()).append(" explored=").append(c.isExplored()).append(" n=").append(c.getItems().size()).append('\n');
                        sb.append(lines(c));
                    }
                }
                out.print("C " + ch.wx + " " + ch.wy + " " + total + "\n" + sb);
            }
        });
    }
}
