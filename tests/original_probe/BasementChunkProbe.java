import java.lang.reflect.Field;
import java.util.*;
import zombie.basements.*;
import zombie.core.random.RandStandard;
import zombie.iso.*;

// Inside the booted original (seed DeadOxideOracle, its own basements merged into the meta grid): the first placement of
// every basement and basement-access layout the world chose; each chunk that Basements.onNewChunkLoaded builds a part of
// it into is made by CellLoader.LoadCellBinaryChunk (no world generation) and then given to the ORIGINAL
// onNewChunkLoaded. Rand is java.util.Random(12345) before each chunk. Printed as ChunkObjectsProbe prints a chunk.
public class BasementChunkProbe {
    public static void main(String[] a) throws Exception {
        ServerHarness.run(a[0], out -> {
            Field pf = Basements.class.getDeclaredField("basementPlacements");
            pf.setAccessible(true);
            Field rf = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
            rf.setAccessible(true);
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            Class<?> pc = Class.forName("zombie.basements.BasementPlacement");
            Map<String, Field> f = new HashMap<>();
            for (Field x : pc.getDeclaredFields()) { x.setAccessible(true); f.put(x.getName(), x); }
            Set<String> seen = new HashSet<>();
            Set<Long> done = new HashSet<>();
            for (Object p : (List<?>) pf.get(Basements.getInstance())) {
                String name = (String) f.get("name").get(p);
                if (!seen.add(name)) continue;
                int x = f.get("x").getInt(p), y = f.get("y").getInt(p), z = f.get("z").getInt(p);
                int w = f.get("w").getInt(p), h = f.get("h").getInt(p);
                out.println("P " + name + " " + x + " " + y + " " + z + " " + w + " " + h);
                for (int wx = x / 8; wx <= (x + w) / 8; wx++) for (int wy = y / 8; wy <= (y + h) / 8; wy++) {
                    if (!done.add(((long) wx << 32) | wy)) continue;
                    // a water dispenser: its fluid amount is two draws of CreateComponentFromScript, not ported with the
                    // chunk's tiles
                    if (wx == 1038 && wy == 1445) continue;
                    if (System.getProperty("oracle.trace") != null) System.err.println("CHUNK " + wx + " " + wy);
                    rf.set(RandStandard.INSTANCE, ChunkObjectsProbe.random());
                    IsoChunk ch = (IsoChunk) gp.invoke(null);
                    boolean r = CellLoader.LoadCellBinaryChunk(IsoWorld.instance.currentCell, wx, wy, ch);
                    ch.wx = wx; ch.wy = wy;
                    Basements.getInstance().onNewChunkLoaded(ch);
                    StringBuilder sb = new StringBuilder();
                    ChunkObjectsProbe.dump(sb, ch, r);
                    out.print(sb);
                }
            }
        });
    }
}
