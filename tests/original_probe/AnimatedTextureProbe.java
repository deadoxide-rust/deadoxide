import java.io.BufferedInputStream;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.zip.Adler32;
import java.util.zip.CRC32;
import zombie.asset.Asset;
import zombie.asset.AssetPath;
import zombie.core.textures.AnimatedTexture;
import zombie.core.textures.AnimatedTextureID;
import zombie.core.textures.AnimatedTextureIDFrame;
import zombie.core.textures.ImageData;
import zombie.core.textures.ImageDataFrame;
import zombie.core.textures.Texture;

// The animated textures of the loading screen (GameLoadingState.renderProgressIndicator's walking man): the ORIGINAL
// ImageData(InputStream) decode of an APNG (PNGDecoder.decodeFrame: the dispose and blend ops composited into one full
// frame each), then the ORIGINAL AnimatedTexture.render's frame selection over a fixed sequence of render times.
// Files: media/ui/Progress/MaleWalk2.png, MaleSprint06.png, MaleDoor.png (the three the loading screen picks) and three
// synthetic APNGs the probe builds (5x3 RGBA, four frames with every dispose op and both blend ops; uncompressed
// deflate so the bytes are the same in the port's case): delay 3/100, delay 0/100 (advance one frame per render) and
// delay 5/0 (a zero denominator means 100).
// Per file: "file <name> <w> <h> <wHw> <hHw> <frames>", one "frame <i> <seq> <w> <h> <x> <y> <num> <den> <dispose>
// <blend> <crc32 of the whole wHw x hHw x 4 buffer>" per ImageDataFrame, then for each render time "render <ms>" with the
// "draw <texture name> <x> <y> <w> <h> <r> <g> <b> <a>" the original's render issued (see AnimatedTextureAgent: GL draw
// and System.currentTimeMillis replaced inside AnimatedTexture only) and "next <frameNumber>" after it. Not covered:
// the GL texture upload (TextureID), the asset loader's threads, the error texture drawn while not ready.
// Args: <scratch dir> (unused)
public class AnimatedTextureProbe {
    static final StringBuilder sb = new StringBuilder();
    // render times as deltas from the start (the first render has no previous one: dt 0)
    static final long START = 1000000L;
    static final int[] DELTAS = {0, 16, 16, 17, 33, 100, 250, 500, 999, 1001, 20, 20, 20, 20, 2500, 7, 7, 7, 40, 40, 40, 40, 40, 40,
        40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 1, 1, 1, 1, 1};

    static Object get(Object o, String name) throws Exception {
        Class<?> c = o.getClass();
        while (c != null) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                return f.get(o);
            } catch (NoSuchFieldException e) {
                c = c.getSuperclass();
            }
        }
        throw new NoSuchFieldException(name);
    }

    static void set(Object o, String name, Object v) throws Exception {
        Class<?> c = o.getClass();
        while (c != null) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                f.set(o, v);
                return;
            } catch (NoSuchFieldException e) {
                c = c.getSuperclass();
            }
        }
        throw new NoSuchFieldException(name);
    }

    static void chunk(ByteArrayOutputStream o, String type, byte[] data) throws Exception {
        byte[] t = type.getBytes("US-ASCII");
        o.write(be(data.length));
        o.write(t);
        o.write(data);
        CRC32 crc = new CRC32();
        crc.update(t);
        crc.update(data);
        o.write(be((int) crc.getValue()));
    }

    static byte[] be(int v) {
        return new byte[] {(byte) (v >>> 24), (byte) (v >>> 16), (byte) (v >>> 8), (byte) v};
    }

    static byte[] cat(byte[]... parts) throws Exception {
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        for (byte[] p : parts) o.write(p);
        return o.toByteArray();
    }

    /** A zlib stream of stored (uncompressed) deflate blocks. */
    static byte[] zlibStored(byte[] raw) throws Exception {
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        o.write(0x78);
        o.write(0x01);
        int pos = 0;
        do {
            int n = Math.min(65535, raw.length - pos);
            boolean last = pos + n >= raw.length;
            o.write(last ? 1 : 0);
            o.write(n & 255);
            o.write(n >> 8);
            o.write(~n & 255);
            o.write((~n >> 8) & 255);
            o.write(raw, pos, n);
            pos += n;
        } while (pos < raw.length);
        Adler32 a = new Adler32();
        a.update(raw);
        o.write(be((int) a.getValue()));
        return o.toByteArray();
    }

    static byte[] rows(int f, int w, int h) {
        byte[] raw = new byte[h * (1 + w * 4)];
        int k = 0;
        for (int y = 0; y < h; y++) {
            raw[k++] = 0;
            for (int x = 0; x < w; x++) {
                raw[k++] = (byte) (f * 53 + x * 29 + y * 11);
                raw[k++] = (byte) (x * 71 + y * 37 + f * 5);
                raw[k++] = (byte) (x * 13 + y * 101 + f * 77);
                raw[k++] = (byte) (((x + y * 3 + f) % 4) * 85);
            }
        }
        return raw;
    }

    // {w, h, x, y, dispose, blend}
    static final int[][] SYNTH = {{5, 3, 0, 0, 0, 0}, {3, 2, 1, 1, 1, 1}, {2, 2, 2, 0, 2, 0}, {4, 3, 0, 0, 0, 1}};

    static byte[] synthetic(int num, int den) throws Exception {
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        o.write(new byte[] {(byte) 0x89, 'P', 'N', 'G', 13, 10, 26, 10});
        chunk(o, "IHDR", cat(be(5), be(3), new byte[] {8, 6, 0, 0, 0}));
        chunk(o, "acTL", cat(be(SYNTH.length), be(0)));
        int seq = 0;
        for (int f = 0; f < SYNTH.length; f++) {
            int[] s = SYNTH[f];
            chunk(o, "fcTL", cat(be(seq++), be(s[0]), be(s[1]), be(s[2]), be(s[3]),
                new byte[] {(byte) (num >> 8), (byte) num, (byte) (den >> 8), (byte) den, (byte) s[4], (byte) s[5]}));
            byte[] z = zlibStored(rows(f, s[0], s[1]));
            if (f == 0) {
                chunk(o, "IDAT", z);
            } else {
                chunk(o, "fdAT", cat(be(seq++), z));
            }
        }
        chunk(o, "IEND", new byte[0]);
        return o.toByteArray();
    }

    static void file(String name, byte[] bytes) throws Exception {
        sb.append("file ").append(name);
        ImageData d;
        try {
            d = new ImageData(new BufferedInputStream(new ByteArrayInputStream(bytes)), false);
        } catch (Throwable t) {
            sb.append(" ERROR ").append(t.getClass().getName()).append('\n');
            return;
        }
        @SuppressWarnings("unchecked")
        ArrayList<ImageDataFrame> frames = (ArrayList<ImageDataFrame>) get(d, "frames");
        sb.append(' ').append(d.getWidth()).append(' ').append(d.getHeight()).append(' ').append(d.getWidthHW()).append(' ')
          .append(d.getHeightHW()).append(' ').append(frames.size()).append('\n');
        AnimatedTextureID id = null;
        Constructor<AnimatedTextureID> ctor = AnimatedTextureID.class.getDeclaredConstructor(AssetPath.class,
            zombie.asset.AssetManager.class, AnimatedTextureID.AnimatedTextureIDAssetParams.class);
        ctor.setAccessible(true);
        id = ctor.newInstance(new AssetPath(name), null, null);
        Field deferred = Asset.class.getDeclaredField("isDefered");
        deferred.setAccessible(true);
        deferred.set(id, true);
        set(id, "width", d.getWidth());
        set(id, "height", d.getHeight());
        for (int i = 0; i < frames.size(); i++) {
            ImageDataFrame f = frames.get(i);
            Object a = f.apngFrame;
            sb.append("frame ").append(i);
            for (String field : new String[] {"sequenceNumber", "width", "height", "xOffset", "yOffset", "delayNum", "delayDen", "disposeOp", "blendOp"}) {
                sb.append(' ').append(get(a, field));
            }
            java.nio.ByteBuffer b = f.data.getBuffer();
            byte[] all = new byte[f.widthHw * f.heightHw * 4];
            b.position(0);
            b.get(all);
            CRC32 crc = new CRC32();
            crc.update(all);
            sb.append(' ').append(Long.toHexString(crc.getValue())).append('\n');
            AnimatedTextureIDFrame frame = new AnimatedTextureIDFrame();
            frame.apngFrame = f.apngFrame;
            id.frames.add(frame);
        }
        // the AnimatedTexture with its Texture list made by the probe (initTextures builds them from the GL TextureIDs)
        AnimatedTexture at = new AnimatedTexture(id);
        @SuppressWarnings("unchecked")
        ArrayList<Texture> textures = (ArrayList<Texture>) get(at, "textures");
        sun.misc.Unsafe unsafe = unsafe();
        for (int i = 0; i < frames.size(); i++) {
            Texture t = (Texture) unsafe.allocateInstance(Texture.class);
            set(t, "name", name + "#" + (i + 1));
            textures.add(t);
        }
        long time = START;
        for (int delta : DELTAS) {
            time += delta;
            AnimatedTextureAgent.time = time;
            AnimatedTextureAgent.log.setLength(0);
            at.render(10, 20, 196, 217, 1.0F, 1.0F, 1.0F, 0.66F);
            sb.append("render ").append(time).append('\n').append(AnimatedTextureAgent.log);
            sb.append("next ").append(get(at, "frameNumber")).append('\n');
        }
    }

    static sun.misc.Unsafe unsafe() throws Exception {
        Field f = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        f.setAccessible(true);
        return (sun.misc.Unsafe) f.get(null);
    }

    public static void main(String[] args) throws Exception {
        java.io.PrintStream out = new java.io.PrintStream(new java.io.BufferedOutputStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), 1 << 20), false, "UTF-8");
        System.setOut(System.err);
        for (String n : new String[] {"MaleWalk2.png", "MaleSprint06.png", "MaleDoor.png"}) {
            String path = "media/ui/Progress/" + n;
            byte[] bytes;
            try (InputStream in = new FileInputStream(new File(path))) {
                bytes = in.readAllBytes();
            }
            file(path, bytes);
        }
        file("synthetic/delay-3-100.png", synthetic(3, 100));
        file("synthetic/delay-0-100.png", synthetic(0, 100));
        file("synthetic/delay-5-0.png", synthetic(5, 0));
        out.print(sb);
        out.flush();
    }
}
