import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.List;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.inventory.InventoryItem;
import zombie.inventory.InventoryItemFactory;
import zombie.iso.*;
import zombie.iso.objects.IsoWorldInventoryObject;

// Inside the booted original (dedicated server): IsoGridSquare.AddWorldInventoryItem on an outdoor square of a real
// chunk. Args: <scratch dir> <case file>, see tests/world_item_cases.txt. Before each line the clock is 9:00 with the
// given nights survived, the sandbox at its defaults and Rand a java.util.Random(seed).
// Printed: the line, the draws of the whole call, how many objects and world objects the square gained, the item's own
// age and lastAged, and the bytes of IsoWorldInventoryObject.save.
public class WorldItemProbe {
    public static void main(String[] a) throws Exception {
        List<String> cases = Files.readAllLines(Paths.get(a[1]));
        ServerHarness.run(a[0], out -> {
            ChunkContainersProbe.plainMetaGrid();
            SandboxOptions.instance.resetToDefault();
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            ChunkLootProbe.seed(12345L);
            IsoChunk ch = (IsoChunk) gp.invoke(null);
            ch.wx = 1036; ch.wy = 1460;
            CellLoader.LoadCellBinaryChunk(IsoWorld.instance.currentCell, 1036, 1460, ch);
            ch.loaded = true;
            IsoGridSquare sq = null;
            for (int i = 0; i < 64 && sq == null; i++) {
                IsoGridSquare s = ch.getGridSquare(i / 8, i % 8, 0);
                if (s != null && s.getRoom() == null) sq = s;
            }
            GameTime gt = GameTime.getInstance();
            for (String line : cases) {
                String l = line.trim();
                if (l.isEmpty() || l.startsWith("#")) continue;
                String[] p = l.split("\\s+");
                gt.setTimeOfDay(9.0F);
                gt.setNightsSurvived(Integer.parseInt(p[6]));
                zombie.core.skinnedmodel.population.OutfitRNG.setSeed(0);
                ChunkLootProbe.seed(Long.parseLong(p[7]));
                float x = Float.parseFloat(p[2]), y = Float.parseFloat(p[3]), z = Float.parseFloat(p[4]);
                int objects = sq.getObjects().size(), world = sq.getWorldObjects().size();
                InventoryItem item;
                if (p[0].equals("type")) item = sq.AddWorldInventoryItem(p[1], x, y, z, p[5].equals("1"));
                else item = sq.AddWorldInventoryItem((InventoryItem) InventoryItemFactory.CreateItem(p[1]), x, y, z);
                StringBuilder sb = new StringBuilder(l + " draws=" + ChunkLootProbe.id() + " objects=" + (sq.getObjects().size() - objects) + " world=" + (sq.getWorldObjects().size() - world));
                if (item == null) {
                    out.println(sb + " null");
                    continue;
                }
                IsoWorldInventoryObject obj = (IsoWorldInventoryObject) sq.getWorldObjects().get(sq.getWorldObjects().size() - 1);
                sb.append(" last=").append(sq.getObjects().get(sq.getObjects().size() - 1) == obj);
                sb.append(" age=").append(Integer.toHexString(Float.floatToRawIntBits(item.getAge()))).append(" lastAged=").append(Integer.toHexString(Float.floatToRawIntBits(item.getLastAged())));
                sb.append(" key=").append(obj.getKeyId()).append(" name=").append(obj.getName().equals(item.getName()));
                ByteBuffer b = ByteBuffer.allocate(1 << 16);
                obj.save(b, false);
                sb.append(" save=");
                for (int i = 0; i < b.position(); i++) sb.append(String.format("%02x", b.get(i)));
                out.println(sb);
            }
        });
    }
}
