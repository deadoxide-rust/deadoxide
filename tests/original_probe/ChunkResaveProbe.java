import java.io.File;
import java.io.PrintStream;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.util.TreeMap;
import java.util.zip.CRC32;
import zombie.core.random.RandStandard;
import zombie.iso.IsoChunk;
import zombie.iso.IsoMetaCell;
import zombie.iso.IsoMetaGrid;
import zombie.iso.IsoWorld;
import zombie.iso.RoomDef;
import zombie.network.GameServer;

// Inside the booted original: every chunk of a save read by IsoChunk.LoadFromDiskOrBuffer and written again, unchanged,
// by IsoChunk.Save(ByteBuffer, CRC32, true), as bytes, to stdout; then the same for the files the port wrote for those
// chunks (pz-dump chunkresave), to <port out>. The original must make the same of both. GameServer.server is false
// around both calls, as in a game of one player (a server neither reads nor writes the seen flags).
//   ChunkResaveProbe <scratch> <save dir> <port dir> <port out>
public class ChunkResaveProbe {
    public static void main(String[] a) throws Exception {
        ServerHarness.run(a[0], new File[]{new File(a[1], "WorldDictionary.bin")}, out -> {
            ChunkSaveProbe.setUp(new File(a[1]));
            // the boot draws lightsActive, which a light switch takes from its room: the field default
            IsoMetaGrid g = IsoWorld.instance.metaGrid;
            for (int x = g.minX; x <= g.maxX; x++) for (int y = g.minY; y <= g.maxY; y++) {
                IsoMetaCell cell = g.getCellData(x, y);
                if (cell != null && cell.info != null) for (RoomDef r : cell.roomList) r.lightsActive = false;
            }
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            var ld = IsoChunk.class.getDeclaredMethod("LoadFromDiskOrBuffer", ByteBuffer.class);
            ld.setAccessible(true);
            var rand = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
            rand.setAccessible(true);
            TreeMap<Long, File> files = new TreeMap<>();
            for (File xd : new File(a[1], "map").listFiles()) for (File yf : xd.listFiles()) {
                long wx = Integer.parseInt(xd.getName()), wy = Integer.parseInt(yf.getName().replace(".bin", ""));
                files.put(wx << 32 | wy, yf);
            }
            try (PrintStream port = new PrintStream(a[3], "UTF-8")) {
                ChunkSaveProbe.onStreamerThread(() -> {
                    ByteBuffer bb = ByteBuffer.allocate(1 << 22);
                    for (var e : files.entrySet()) {
                        int wx = (int) (e.getKey() >> 32), wy = (int) (long) e.getKey();
                        File ours = new File(a[2], "map/" + wx + "/" + wy + ".bin");
                        for (File f : new File[]{e.getValue(), ours}) {
                            IsoChunk ch = (IsoChunk) gp.invoke(null);
                            ch.wx = wx;
                            ch.wy = wy;
                            StringBuilder sb = new StringBuilder(wx + "," + wy + "\t");
                            GameServer.server = false;
                            try {
                                // Key.setKeyId(-1) draws the id of a key saved without one
                                rand.set(RandStandard.INSTANCE, new java.util.Random(1));
                                ld.invoke(ch, ByteBuffer.wrap(Files.readAllBytes(f.toPath())));
                                bb = ch.Save(bb, new CRC32(), true);
                                for (int i = 0; i < bb.position(); i++) sb.append(String.format("%02x", bb.get(i)));
                            } catch (Exception x) {
                                sb.append("FAIL\t").append(x.getCause() == null ? x : x.getCause());
                            } finally {
                                GameServer.server = true;
                            }
                            (f == ours ? port : out).println(sb);
                        }
                    }
                });
            }
        });
    }
}
