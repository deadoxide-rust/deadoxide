import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;

/** Oracle probe (tools/oracle.sh zextents): the ORIGINAL zombie.iso.IsoChunkMap.calculateZExtentsForChunkMap (and the
 * getChunk it calls) over the scripted chunk maps of tests/zextents_cases.txt: the map and its chunks are allocated
 * without their constructors and only the fields the method reads are set (chunksSwapA / chunksSwapB, readBufferA,
 * the static chunkGridWidth, each chunk's minLevel / maxLevel; maxHeight / minHeight before the call). Prints the
 * fields after the call, or the exception's text and the fields left as they were. Then the ORIGINAL
 * IsoCell.setCacheChunk(IsoChunk) on such a chunk, single player (GameServer.server
 * false), and the chunk's levels after them. Arg: the cases file. */
public class ZExtentsProbe {
    static sun.misc.Unsafe unsafe;

    static void set(Object o, Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }
    static Object get(Object o, Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    public static void main(String[] a) throws Throwable {
        Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        unsafe = (sun.misc.Unsafe) uf.get(null);
        Class<?> mapC = Class.forName("zombie.iso.IsoChunkMap");
        Class<?> chunkC = Class.forName("zombie.iso.IsoChunk");
        StringBuilder out = new StringBuilder();
        int n = 0;
        Object last = null;
        for (String line : Files.readAllLines(Path.of(a[0]))) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] t = line.split("\\s+");
            int arrayWidth = Integer.parseInt(t[0]);
            set(null, mapC, "chunkGridWidth", Integer.parseInt(t[1]));
            Object map = unsafe.allocateInstance(mapC);
            Object[] sa = (Object[]) java.lang.reflect.Array.newInstance(chunkC, arrayWidth * arrayWidth);
            Object[] sb = (Object[]) java.lang.reflect.Array.newInstance(chunkC, arrayWidth * arrayWidth);
            set(map, mapC, "chunksSwapA", sa);
            set(map, mapC, "chunksSwapB", sb);
            set(map, mapC, "readBufferA", t[2].equals("1"));
            set(map, mapC, "maxHeight", Integer.parseInt(t[3]));
            set(map, mapC, "minHeight", Integer.parseInt(t[4]));
            for (int i = 5; i < t.length; i++) {
                String[] c = t[i].split(":");
                Object chunk = unsafe.allocateInstance(chunkC);
                set(chunk, chunkC, "minLevel", Integer.parseInt(c[2]));
                set(chunk, chunkC, "maxLevel", Integer.parseInt(c[3]));
                (c[0].equals("a") ? sa : sb)[Integer.parseInt(c[1])] = chunk;
                last = chunk;
            }
            out.append("case ").append(n++);
            try {
                mapC.getMethod("calculateZExtentsForChunkMap").invoke(map);
            } catch (java.lang.reflect.InvocationTargetException e) {
                out.append(" exception ").append(e.getCause());
            }
            out.append(" max=").append(get(map, mapC, "maxHeight")).append(" min=").append(get(map, mapC, "minHeight")).append('\n');
        }
        // IsoCell.setCacheChunk(IsoChunk) on the last case's chunk
        Class<?> cellC = Class.forName("zombie.iso.IsoCell");
        Object cell = unsafe.allocateInstance(cellC);
        cellC.getMethod("setCacheChunk", chunkC).invoke(cell, last);
        out.append("setCacheChunk levels ").append(get(last, chunkC, "minLevel")).append(' ')
            .append(get(last, chunkC, "maxLevel")).append('\n');
        System.out.print(out);
        System.out.flush();
        System.exit(0);
    }
}
