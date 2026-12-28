import java.io.FileOutputStream;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import sun.misc.Unsafe;
import zombie.core.textures.VideoTexture;

/** Oracle probe (tools/oracle.sh bink): the game's own Bink decoder (natives/libBink2x64.so through libbink64.so, the
 * JNI methods of zombie.core.textures.VideoTexture) on a video of media/videos, synchronously as VideoTexture.RenderFrame
 * does without async (processFrame, then nextFrame): per decoded frame, the RGBA buffer getCurrentFrameData points at
 * (getFrameDataSize bytes), printed as its size and FNV-1a 64 digest. No window: the VideoTexture object is allocated
 * without its constructor (which only sets Texture fields), so only the class's static initialiser (the libraries) runs.
 * Args: <video file> <frames> [<frame to dump> <raw RGBA out file>]. Run from the game root. */
public class BinkProbe {
    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new FileOutputStream(java.io.FileDescriptor.out), false, StandardCharsets.UTF_8);
        Field uf = Unsafe.class.getDeclaredField("theUnsafe");
        uf.setAccessible(true);
        Unsafe u = (Unsafe) uf.get(null);
        Class.forName("zombie.core.textures.VideoTexture", true, BinkProbe.class.getClassLoader());
        Object vt = u.allocateInstance(VideoTexture.class);
        Method open = m("openVideo", String.class);
        Method process = m("processFrame", int.class);
        Method next = m("nextFrame", int.class);
        Method data = m("getCurrentFrameData", int.class);
        Method size = m("getFrameDataSize", int.class);
        Method end = m("isEndOfVideo", int.class);
        int id = (Integer) open.invoke(vt, a[0]);
        out.println("open " + id);
        if (id < 0) { out.flush(); return; }
        int frames = Integer.parseInt(a[1]);
        int dump = a.length > 2 ? Integer.parseInt(a[2]) : -1;
        for (int f = 0; f < frames; f++) {
            process.invoke(vt, id);
            long p = (Long) data.invoke(vt, id);
            int n = (Integer) size.invoke(vt, id);
            byte[] b = new byte[n];
            u.copyMemory(null, p, b, Unsafe.ARRAY_BYTE_BASE_OFFSET, n);
            long h = 0xcbf29ce484222325L;
            for (byte x : b) { h ^= (x & 0xff); h *= 0x100000001b3L; }
            out.println("frame " + f + " size=" + n + " fnv=" + String.format("%016x", h) + " end=" + end.invoke(vt, id));
            if (f == dump) try (FileOutputStream o = new FileOutputStream(a[3])) { o.write(b); }
            next.invoke(vt, id);
        }
        out.flush();
    }

    static Method m(String name, Class<?> arg) throws Exception {
        Method r = VideoTexture.class.getDeclaredMethod(name, arg);
        r.setAccessible(true);
        return r;
    }
}
