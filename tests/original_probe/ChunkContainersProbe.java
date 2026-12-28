import java.io.PrintStream;
import java.lang.reflect.Field;
import zombie.core.random.RandStandard;
import zombie.inventory.ItemContainer;
import zombie.iso.*;

// Inside the booted original: the item containers CellLoader.LoadCellBinaryChunk gives the map objects of the chunks
// [x1..x2] x [y1..y2] (IsoObject.createContainersFromSpriteProperties, the IsoBarbecue / IsoFireplace constructors), then
// the ones a second createContainersFromSpriteProperties adds, which is what IsoObject.addToWorld calls: an object
// DoTileObjectCreation returned early for (a wall overlay without its wall) gets its container only there.
// Rand is java.util.Random(12345) before each chunk; the meta grid is built by Create() alone (see ChunkObjectsProbe).
// One line per object with a container (or a line "+" when the second call made it):
//   O|+ x y z <index among the square's objects> <class> <sprite> outline=<outlineOnMouseover> then per container
//   [type capacity explored containerPosition freezerPosition sourceGrid-is-the-square parent-is-the-object items]
// Args: <scratch dir> x1 y1 x2 y2
public class ChunkContainersProbe {
    static Object field(Object o, Class<?> c, String n) throws Exception {
        Field f = c.getDeclaredField(n);
        f.setAccessible(true);
        return f.get(o);
    }

    static void line(StringBuilder sb, String tag, IsoGridSquare sq, int i, IsoObject o) throws Exception {
        sb.append(tag).append(' ').append(sq.x).append(' ').append(sq.y).append(' ').append(sq.z).append(' ').append(i).append(' ')
            .append(o.getClass().getSimpleName()).append(' ').append(o.sprite == null ? "null" : o.sprite.name).append(" outline=").append(field(o, IsoObject.class, "outlineOnMouseover"));
        for (int k = 0; k < o.getContainerCount(); k++) {
            ItemContainer c = o.getContainerByIndex(k);
            sb.append(" [").append(c.getType()).append(' ').append(c.capacity).append(' ').append(c.isExplored()).append(' ')
                .append(c.getContainerPosition()).append(' ').append(c.getFreezerPosition()).append(' ').append(c.getSourceGrid() == sq).append(' ')
                .append(c.getParent() == o).append(' ').append(c.getItems().size()).append(']');
        }
        sb.append('\n');
    }

    /** The meta grid by Create() alone (no basements), as ChunkObjectsProbe installs it. */
    static IsoMetaGrid plainMetaGrid() throws Exception {
        IsoMetaGrid g = new IsoMetaGrid();
        g.Create();
        Field mg = IsoWorld.class.getDeclaredField("metaGrid");
        mg.setAccessible(true);
        mg.set(IsoWorld.instance, g);
        return g;
    }

    public static void main(String[] a) throws Exception {
        int x1 = Integer.parseInt(a[1]), y1 = Integer.parseInt(a[2]), x2 = Integer.parseInt(a[3]), y2 = Integer.parseInt(a[4]);
        ServerHarness.run(a[0], out -> {
            plainMetaGrid();
            Field rf = zombie.core.random.RandAbstract.class.getDeclaredField("rand");
            rf.setAccessible(true);
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            IsoCell cell = IsoWorld.instance.currentCell;
            for (int wx = x1; wx <= x2; wx++) for (int wy = y1; wy <= y2; wy++) {
                rf.set(RandStandard.INSTANCE, new java.util.Random(12345L));
                IsoChunk ch = (IsoChunk) gp.invoke(null);
                ch.wx = wx; ch.wy = wy;
                boolean r = CellLoader.LoadCellBinaryChunk(cell, wx, wy, ch);
                StringBuilder sb = new StringBuilder("C " + wx + " " + wy + " " + r + "\n");
                for (int z = ch.getMinLevel(); z <= ch.getMaxLevel(); z++) for (int x = 0; x < 8; x++) for (int y = 0; y < 8; y++) {
                    IsoGridSquare sq = ch.getGridSquare(x, y, z);
                    if (sq == null) continue;
                    for (int i = 0; i < sq.getObjects().size(); i++) {
                        IsoObject o = sq.getObjects().get(i);
                        boolean had = o.getContainerCount() > 0;
                        if (had) line(sb, "O", sq, i, o);
                        o.createContainersFromSpriteProperties();
                        if (!had && o.getContainerCount() > 0) line(sb, "+", sq, i, o);
                    }
                }
                out.print(sb);
            }
        });
    }
}
