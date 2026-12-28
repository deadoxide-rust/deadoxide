import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.zip.CRC32;
import org.lwjgl.glfw.GLFWImage;
import zombie.ZomboidFileSystem;
import zombie.core.utils.NativeImage;
import zombie.gameStates.MainScreenState;

/** Oracle probe (tools/oracle.sh msstartup): the static startup helpers of zombie.gameStates.MainScreenState, the
 * original's, called by reflection (they are private) in a scratch cache dir (args[0]), as main() calls them.
 * The console: System.out/err are captured before DebugLog exists, so DebugLog's streams wrap the capture;
 * DebugType.General is set to LogSeverity.General as DebugLog.init does (no log-time, no server). The lines of an
 * exception's "Stack trace:" block (two tabs) are the JVM's call stack (reflection, this probe) and are dropped;
 * the rest of each record is printed as written.
 *   bullet: Bullet.init() then Bullet.getPZBulletVersion() (the game's PZBullet native)
 *   version: writeOutCurrentVersion into a cache dir, version.txt's bytes; then into a cache dir where version.txt
 *     is a directory (the IOException path)
 *   options: onExceptionThrown_TryDeleteOptionsFile(an LWJGLException with a fixed one-frame stack trace) with
 *     options2.bin a file, missing, an empty directory, a non-empty directory
 *   icons: loadIcons() with System.getProperty("os.name") set to each name (then restored): the GLFWImage buffer's
 *     capacity, each image's size and the CRC32 of its pixels, and the windowIconImage1/2 statics after the call;
 *     loadResizedWindowIcon of a 64 px icon and of a missing file
 *   wmic: wmic(component, get) against a fake WMIC.bat (args[1], put first on PATH by oracle.sh) that types
 *     <args[1]>/<component>.txt: what it prints and returns
 *   specs: printSpecs's format strings over fixed values (OSHI's are this machine's; JDK formatting only) */
public class MsStartupProbe {
    static ByteArrayOutputStream cap = new ByteArrayOutputStream();
    static StringBuilder out = new StringBuilder();

    static Method m(String name, Class<?>... types) throws Exception {
        Method x = MainScreenState.class.getDeclaredMethod(name, types);
        x.setAccessible(true);
        return x;
    }

    static Object invoke(Method x, Object... args) throws Exception {
        try {
            return x.invoke(null, args);
        } catch (InvocationTargetException e) {
            out.append("threw ").append(e.getCause()).append(" at ")
                .append(zombie.debug.DebugLogStream.getTopStackTraceString(e.getCause())).append('\n');
            return null;
        }
    }

    /** the captured console since the last call, without the stack trace frame lines */
    static void console() {
        String s = cap.toString(StandardCharsets.UTF_8);
        cap.reset();
        for (String line : s.split("\n", -1)) {
            if (line.isEmpty() || line.startsWith("\t\t")) continue;
            out.append("| ").append(line).append('\n');
        }
    }

    static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder();
        for (byte x : b) sb.append(String.format("%02x", x & 255));
        return sb.toString();
    }

    static String crc(ByteBuffer p, int n) {
        CRC32 c = new CRC32();
        for (int i = 0; i < n; i++) c.update(p.get(i) & 255);
        return Long.toHexString(c.getValue());
    }

    static String image(NativeImage im) {
        if (im == null) return "null";
        return im.width() + "x" + im.height() + " " + crc(im.pixels(), im.width() * im.height() * 4);
    }

    static void rm(File f) {
        File[] kids = f.listFiles();
        if (kids != null) for (File k : kids) rm(k);
        f.delete();
    }

    public static void main(String[] a) throws Exception {
        String scratch = a[0];
        // LWJGL extracts its natives (stb, core) next to the scratch dir, not in the user temp folder
        System.setProperty("org.lwjgl.system.SharedLibraryExtractPath", new File(scratch).getAbsoluteFile().getParent() + File.separator + "lwjgl-msstartup");
        new File(scratch).mkdirs();
        ZomboidFileSystem.instance.setCacheDir(scratch);
        PrintStream real = System.out;
        PrintStream ps = new PrintStream(cap, true, StandardCharsets.UTF_8);
        System.setOut(ps);
        System.setErr(ps);
        try {
            run(scratch, a[1]);
        } catch (Throwable t) {
            t.printStackTrace(real);
            System.exit(1);
        }
        real.print(out);
        real.flush();
    }

    static void run(String scratch, String wmicDir) throws Exception {
        // 42.23: RandStandard builds its generator in its constructor (no init())
        zombie.debug.DebugType.General.setLogSeverity(zombie.debug.LogSeverity.General);
        // LWJGL takes its platform from os.name once: load it before the icon cases change that property
        org.lwjgl.system.Library.initialize();
        zombie.core.physics.Bullet.init();
        console();
        out.append("== bullet ").append(zombie.core.physics.Bullet.getPZBulletVersion()).append('\n');

        // writeOutCurrentVersion
        Method wv = m("writeOutCurrentVersion");
        String dirOk = scratch + "/version_ok";
        ZomboidFileSystem.instance.setCacheDir(dirOk);
        out.append("== version ").append(ZomboidFileSystem.instance.getCacheDir()).append('\n');
        invoke(wv);
        console();
        File vf = new File(ZomboidFileSystem.instance.getCacheDirSub("version.txt"));
        out.append("version.txt ").append(vf.isFile() ? hex(java.nio.file.Files.readAllBytes(vf.toPath())) : "missing").append('\n');
        String dirBlocked = scratch + "/version_blocked";
        ZomboidFileSystem.instance.setCacheDir(dirBlocked);
        new File(dirBlocked, "version.txt").mkdirs();
        out.append("== version ").append(ZomboidFileSystem.instance.getCacheDir()).append('\n');
        invoke(wv);
        console();
        out.append("version.txt dir ").append(new File(dirBlocked, "version.txt").isDirectory()).append('\n');

        // onExceptionThrown_TryDeleteOptionsFile
        Method del = m("onExceptionThrown_TryDeleteOptionsFile", Throwable.class);
        String[] kinds = {"file", "missing", "emptydir", "fulldir"};
        for (String kind : kinds) {
            String dir = scratch + "/options_" + kind;
            ZomboidFileSystem.instance.setCacheDir(dir);
            File opt = new File(dir, "options2.bin");
            if (kind.equals("file")) {
                try (FileOutputStream f = new FileOutputStream(opt)) { f.write(new byte[]{1, 2, 3}); }
            } else if (kind.equals("emptydir")) {
                opt.mkdirs();
            } else if (kind.equals("fulldir")) {
                new File(opt, "x").mkdirs();
            }
            Throwable thrown = new org.lwjglx.LWJGLException("probe " + kind);
            thrown.setStackTrace(new StackTraceElement[]{new StackTraceElement("zombie.core.opengl.RenderThread", "init", "RenderThread.java", 77)});
            out.append("== options ").append(kind).append(' ').append(ZomboidFileSystem.instance.getCacheDir()).append('\n');
            invoke(del, thrown);
            console();
            out.append("options2.bin exists ").append(opt.exists()).append('\n');
        }
        ZomboidFileSystem.instance.setCacheDir(scratch);

        // loadIcons
        Field i1 = MainScreenState.class.getDeclaredField("windowIconImage1");
        Field i2 = MainScreenState.class.getDeclaredField("windowIconImage2");
        i1.setAccessible(true);
        i2.setAccessible(true);
        String osName = System.getProperty("os.name");
        String[] oses = {"Windows 11", "Linux", "Mac OS X", "FreeBSD", "Darwin"};
        for (String os : oses) {
            System.setProperty("os.name", os);
            GLFWImage.Buffer buf;
            try {
                buf = MainScreenState.loadIcons();
            } finally {
                System.setProperty("os.name", osName);
            }
            out.append("== icons ").append(os).append('\n');
            console();
            if (buf == null) {
                out.append("buffer null\n");
            } else {
                out.append("buffer ").append(buf.capacity()).append('\n');
                for (int k = 0; k < buf.capacity(); k++) {
                    GLFWImage g = buf.get(k);
                    out.append("image ").append(k).append(' ').append(g.width()).append('x').append(g.height()).append(' ')
                        .append(crc(g.pixels(g.width() * g.height() * 4), g.width() * g.height() * 4)).append('\n');
                }
            }
            out.append("windowIconImage1 ").append(image((NativeImage) i1.get(null))).append('\n');
            out.append("windowIconImage2 ").append(image((NativeImage) i2.get(null))).append('\n');
        }
        Method lr = m("loadResizedWindowIcon", String.class, int.class);
        String[][] icons = {{"zomboidIcon64.png", "64"}, {"zomboidIconMissing.png", "16"}};
        for (String[] ic : icons) {
            out.append("== resized ").append(ic[0]).append(' ').append(ic[1]).append('\n');
            NativeImage im = (NativeImage) invoke(lr, ic[0], Integer.parseInt(ic[1]));
            console();
            out.append("image ").append(image(im)).append('\n');
        }

        // wmic (fake WMIC.bat on PATH)
        Method wm = m("wmic", String.class, String[].class);
        String[][] calls = {
            {"cpu", "Name", "NumberOfCores"},
            {"gpu", "Name", "AdapterRAM"},
            {"bios", "Manufacturer"},
            {"board", "Product", "Manufacturer", "Version"},
            {"empty", "Name"},
            {"spaces", "Name", "Size"},
            {"three", "A", "B"},
        };
        for (String[] c : calls) {
            String[] get = java.util.Arrays.copyOfRange(c, 1, c.length);
            out.append("== wmic ").append(c[0]).append(' ').append(String.join(",", get)).append('\n');
            Object r = invoke(wm, c[0], get);
            console();
            out.append("returns ").append(r).append('\n');
        }

        // printSpecs's format strings (the values are OSHI's in the game; fixed here)
        out.append("== specs\n");
        long[] mems = {17179869184L, 34359738367L, 8000000000L, 0L, 1L, 524288L, 1572864L, 2621440L};
        for (long v : mems) {
            out.append(String.format("RAM: %.0f Mb%n", (float) v / 1048576.0F));
            out.append(String.format("GPU: %s, vendor: %s, video memory: %.0f Mb, driver: %s%n", "G", "V", (float) v / 1048576.0F, "D"));
        }
        long[] disks = {512110190592L, 1099511627776L, 123456789L, 0L, 5368709L, 1073741824L * 3 / 2};
        for (long v : disks) {
            out.append(String.format("Disk info: %.2f Gb, free space: %.2f Gb, usable space: %.2f Gb%n",
                (float) v / 1.0737418E9F, (float) (v / 2) / 1.0737418E9F, (float) (v / 3) / 1.0737418E9F));
        }
        long[] maxes = {Long.MAX_VALUE, 4294967296L, 3221225472L, 123456789L};
        for (long maxMemory : maxes) {
            out.append(String.format("JVM (free: %.0f Mb, max: %s Mb, total available: %.0f Mb)%n",
                (float) 104857600L / 1048576.0F,
                maxMemory == Long.MAX_VALUE ? "no limit" : "%.0f".formatted((float) maxMemory / 1048576.0F),
                (float) 268435456L / 1048576.0F));
        }
        out.append(String.format("CPU: %s, vendor: %s, cores: %d, threads: %d%n", "Probe CPU", "GenuineProbe", 8, 16));
        out.append(String.format("Base board: %s, vendor: %s%n", "B", "M"));
        out.append(String.format("OS: %s, version: %s, arch: %s, build: %s%n", "Windows 11", "10.0", "amd64", "26300"));
    }
}
