import java.io.File;
import java.io.PrintStream;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.util.TreeMap;
import zombie.iso.*;
import zombie.iso.objects.IsoJukebox;
import zombie.iso.objects.IsoMannequin;
import zombie.iso.sprite.IsoSpriteManager;

// Inside the booted original (dedicated server): IsoObject.save of mannequins and jukeboxes. First new ones, as
// CellLoader makes them and before addToWorld, one per mannequin sprite of getPropertiesFromSprite plus a jukebox;
// then every mannequin of the save's chunks (dressed by the game), loaded by the original and saved again, with `C` in
// place of its container's bytes (the original writes the old save's items again in the present format; the port keeps
// the bytes it read).
//   MannequinProbe <scratch> <save dir>
public class MannequinProbe {
    static void hex(StringBuilder sb, ByteBuffer b) {
        for (int i = 0; i < b.position(); i++) sb.append(String.format("%02x", b.get(i)));
    }

    static void print(PrintStream out, String head, IsoObject o) throws Exception {
        ByteBuffer b = ByteBuffer.allocate(1 << 20);
        o.save(b, false);
        StringBuilder sb = new StringBuilder(head).append('\t');
        hex(sb, b);
        if (o.getContainer() != null) {
            ByteBuffer c = ByteBuffer.allocate(1 << 20);
            o.getContainer().save(c);
            StringBuilder cs = new StringBuilder();
            hex(cs, c);
            int at = sb.indexOf(cs.toString());
            sb.replace(at, at + cs.length(), "C");
        }
        out.println(sb);
    }

    public static void main(String[] a) throws Exception {
        ServerHarness.run(a[0], new File[]{new File(a[1], "WorldDictionary.bin")}, out -> {
            ChunkSaveProbe.setUp(new File(a[1]));
            IsoCell cell = IsoWorld.instance.currentCell;
            for (int n : new int[]{65, 66, 67, 68, 69, 70, 73, 74, 75, 76, 77, 78}) {
                String name = "location_shop_mall_01_" + n;
                print(out, "new\t" + name, new IsoMannequin(cell, null, IsoSpriteManager.instance.getSprite(name)));
            }
            print(out, "new\trecreational_01_0", new IsoJukebox(cell, null, IsoSpriteManager.instance.getSprite("recreational_01_0")));
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            var ld = IsoChunk.class.getDeclaredMethod("LoadFromDiskOrBuffer", ByteBuffer.class);
            ld.setAccessible(true);
            TreeMap<Long, File> files = new TreeMap<>();
            for (File xd : new File(a[1], "map").listFiles()) for (File yf : xd.listFiles()) {
                long wx = Integer.parseInt(xd.getName()), wy = Integer.parseInt(yf.getName().replace(".bin", ""));
                files.put(wx << 32 | wy, yf);
            }
            ChunkSaveProbe.onStreamerThread(() -> {
                for (var e : files.entrySet()) {
                    IsoChunk ch = (IsoChunk) gp.invoke(null);
                    ch.wx = (int) (e.getKey() >> 32);
                    ch.wy = (int) (long) e.getKey();
                    ld.invoke(ch, ByteBuffer.wrap(Files.readAllBytes(e.getValue().toPath())));
                    for (int z = ch.getMinLevel(); z <= ch.getMaxLevel(); z++) for (int i = 0; i < 64; i++) {
                        IsoGridSquare sq = ch.getGridSquare(i % 8, i / 8, z);
                        if (sq == null) continue;
                        for (int n = 0; n < sq.getObjects().size(); n++) {
                            IsoObject o = sq.getObjects().get(n);
                            if (o instanceof IsoMannequin) print(out, sq.x + "," + sq.y + "," + sq.z + "\t" + n, o);
                        }
                    }
                }
            });
        });
    }
}
