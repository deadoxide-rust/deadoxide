import java.io.BufferedInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.zip.CRC32;
import zombie.ZomboidFileSystem;
import zombie.core.textures.ImageData;
import zombie.core.textures.TexturePackPage;
import zombie.fileSystem.TexturePackDevice;

// Texture packs and UI textures (the "texture packs" and "UI textures" format families).
// Every media/texturepacks/*.pack (sorted by name) through the ORIGINAL TexturePackDevice.initMetaData: version, pages
// (name, hasAlpha, pngStart, sub-textures) and the submap size. For the packs named in args[1] ("all" or a comma list),
// every page's stream (TexturePackDevice.createStream, as FileTask_LoadPackImage opens it) decoded by
// new ImageData(stream, true): size, power-of-two size, CRC32 of the w x h RGBA pixels (row stride 4 * widthHw) and the
// PNGDecoder mask (count of set cells, CRC32 of the cells row by row as 0/1 bytes). Then every .png under args[2]
// (relative to the game root, sorted by path) the same way through a BufferedInputStream (FileTask_LoadImageData).
// Args: <scratch dir> <packs to decode> <png folder>
public class TexturePacksProbe {
    static Object get(Object o, String name) throws Exception {
        Field f = o.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void image(StringBuilder sb, String tag, String name, InputStream in) {
        sb.append(tag).append(' ').append(name);
        try {
            ImageData d = new ImageData(in, true);
            ByteBuffer b = d.getData().getBuffer();
            int w = d.getWidth(), h = d.getHeight(), whw = d.getWidthHW();
            byte[] row = new byte[w * 4];
            CRC32 crc = new CRC32();
            for (int y = 0; y < h; y++) {
                b.position(y * whw * 4);
                b.get(row);
                crc.update(row);
            }
            sb.append(' ').append(w).append(' ').append(h).append(' ').append(whw).append(' ').append(d.getHeightHW())
              .append(' ').append(Long.toHexString(crc.getValue()));
            if (d.mask == null) {
                sb.append(" -");
            } else {
                CRC32 mc = new CRC32();
                int set = 0;
                byte[] cells = new byte[w];
                for (int y = 0; y < h; y++) {
                    for (int x = 0; x < w; x++) {
                        boolean v = d.mask.getValue(x, y);
                        cells[x] = (byte) (v ? 1 : 0);
                        if (v) set++;
                    }
                    mc.update(cells);
                }
                sb.append(' ').append(set).append(' ').append(Long.toHexString(mc.getValue()));
            }
        } catch (Throwable t) {
            sb.append(" ERROR ").append(t.getClass().getName());
        }
        sb.append('\n');
    }

    static void walk(File dir, String rel, List<String> out) {
        File[] kids = dir.listFiles();
        if (kids == null) return;
        for (File k : kids) {
            String r = rel.isEmpty() ? k.getName() : rel + "/" + k.getName();
            if (k.isDirectory()) walk(k, r, out);
            else if (k.getName().endsWith(".png")) out.add(r);
        }
    }

    public static void main(String[] args) throws Exception {
        java.io.PrintStream out = new java.io.PrintStream(new java.io.BufferedOutputStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), 1 << 20), false, "UTF-8");
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir(args[0]);
        ZomboidFileSystem.instance.init();
        HashSet<String> decode = new HashSet<>();
        boolean all = args[1].equals("all");
        for (String s : args[1].split(",")) decode.add(s);
        File packDir = new File("media/texturepacks");
        ArrayList<String> packs = new ArrayList<>();
        for (File f : packDir.listFiles()) if (f.isFile() && f.getName().endsWith(".pack")) packs.add(f.getName().substring(0, f.getName().length() - 5));
        Collections.sort(packs);
        Method init = TexturePackDevice.class.getDeclaredMethod("initMetaData");
        init.setAccessible(true);
        StringBuilder sb = new StringBuilder();
        for (String name : packs) {
            TexturePackDevice dev = new TexturePackDevice(name, 0);
            sb.setLength(0);
            try {
                init.invoke(dev);
            } catch (java.lang.reflect.InvocationTargetException e) {
                out.print("P " + name + " ERROR " + e.getCause().getClass().getName() + "\n");
                continue;
            }
            @SuppressWarnings("unchecked")
            ArrayList<Object> pages = (ArrayList<Object>) get(dev, "pages");
            @SuppressWarnings("unchecked")
            HashMap<String, Object> submap = (HashMap<String, Object>) get(dev, "submap");
            sb.append("P ").append(name).append(' ').append(get(dev, "version")).append(' ').append(pages.size()).append(' ').append(submap.size()).append('\n');
            for (Object p : pages) {
                @SuppressWarnings("unchecked")
                ArrayList<TexturePackPage.SubTextureInfo> sub = (ArrayList<TexturePackPage.SubTextureInfo>) get(p, "sub");
                String pn = (String) get(p, "name");
                sb.append("G ").append(pn).append(' ').append((Boolean) get(p, "hasAlpha") ? 1 : 0).append(' ').append(get(p, "pngStart")).append(' ').append(sub.size()).append('\n');
                for (TexturePackPage.SubTextureInfo s : sub)
                    sb.append("S ").append(s.name).append(' ').append(s.x).append(' ').append(s.y).append(' ').append(s.w).append(' ').append(s.h)
                      .append(' ').append(s.ox).append(' ').append(s.oy).append(' ').append(s.fx).append(' ').append(s.fy).append('\n');
                if (all || decode.contains(name)) {
                    try (InputStream in = dev.createStream(pn, null)) {
                        image(sb, "I", pn, in);
                    }
                }
            }
            out.print(sb);
            out.flush();
        }
        ArrayList<String> pngs = new ArrayList<>();
        walk(new File(args[2]), "", pngs);
        Collections.sort(pngs);
        for (String r : pngs) {
            sb.setLength(0);
            try (InputStream in = new BufferedInputStream(new FileInputStream(new File(args[2], r)))) {
                image(sb, "F", r, in);
            }
            out.print(sb);
        }
        out.flush();
    }
}
