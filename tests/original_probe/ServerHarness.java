import java.io.File;
import java.io.PrintStream;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import se.krka.kahlua.vm.JavaFunction;
import se.krka.kahlua.vm.LuaClosure;
import zombie.Lua.LuaEventManager;
import zombie.Lua.LuaManager;
import zombie.network.GameServer;

// Boots the ORIGINAL game as a headless dedicated server (the pinned jar plus natives for this OS on
// java.library.path) in a fresh scratch cache dir with a fixed world seed, then runs a probe on the server's main
// thread (the OnServerStarted event) and halts the JVM. Probes print to the PrintStream they are given (stdout);
// the game's own log goes to stderr.
//   java -Djava.library.path=<natives> -cp <probe classes>:projectzomboid.jar <Probe> <scratch dir> [args]
public final class ServerHarness {
    public interface Probe { void run(PrintStream out) throws Exception; }

    static void delete(File f) {
        File[] l = f.listFiles();
        if (l != null) for (File c : l) delete(c);
        f.delete();
    }

    static volatile boolean started;

    public static void run(String scratch, Probe probe) throws Exception {
        run(scratch, new File[0], probe);
    }

    // As run(scratch, probe), but the given files are copied into the server's own save folder
    // (<scratch>/Saves/Multiplayer/oracle/) before it boots, so the world loads them as its own (e.g. map_basements.bin).
    public static void run(String scratch, File[] preseed, Probe probe) throws Exception {
        run(scratch, preseed, probe, false);
    }

    // As run(scratch, preseed, probe); with `first`, the probe runs before the game's own OnServerStarted handlers
    // (e.g. CustomTileProps.lua, which a single-player game runs on OnGameStart, after IsoWorld.init has loaded the
    // first chunks).
    public static void run(String scratch, File[] preseed, Probe probe, boolean first) throws Exception {
        PrintStream out = new PrintStream(new java.io.BufferedOutputStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), 1 << 20), false, "UTF-8");
        // 42.23: GameServer.main starts with zombie.Bootstrap.bootstrap(), which points System.out back at the real stdout
        // (and the game log with it). Run it first (it only runs once), then send System.out to stderr.
        zombie.Bootstrap.bootstrap();
        System.setOut(System.err);
        File dir = new File(scratch);
        if (!dir.getName().startsWith("pz-oracle-")) throw new IllegalArgumentException("scratch dir must be named pz-oracle-*: " + scratch);
        delete(dir);
        // Windows can keep a previous server database delete-pending.
        if (dir.exists()) dir = java.nio.file.Files.createTempDirectory(
            dir.getParentFile().toPath(), dir.getName() + "-").toFile();
        if (preseed.length > 0) {
            File save = new File(dir, "Saves/Multiplayer/oracle");
            if (!save.mkdirs()) throw new java.io.IOException("cannot create " + save);
            for (File f : preseed) java.nio.file.Files.copy(f.toPath(), new File(save, f.getName()).toPath());
        }
        // Hard limit: the native network start-up has been seen to spin forever on a loaded machine.
        Thread limit = new Thread(() -> { try { Thread.sleep(600000); } catch (InterruptedException e) { } System.err.println("ORACLE: 600 s limit"); Runtime.getRuntime().halt(6); });
        limit.setDaemon(true);
        limit.start();
        Thread watcher = new Thread(() -> {
            try {
                // The world is ready once IsoWorld.init has made a cell; OnServerStarted fires on the main thread shortly after.
                while (zombie.iso.IsoWorld.instance == null || zombie.iso.IsoWorld.instance.currentCell == null || LuaManager.env == null) Thread.sleep(10);
                JavaFunction fn = (frame, n) -> {
                    int code = 0;
                    started = true;
                    try {
                        probe.run(out);
                    } catch (Throwable t) {
                        t.printStackTrace();
                        code = 3;
                    }
                    out.flush();
                    Runtime.getRuntime().halt(code);
                    return 0;
                };
                LuaManager.env.rawset("__oracle_probe", fn);
                LuaClosure closure = LuaCompiler.loadstring("__oracle_probe()", "oracle_probe", LuaManager.env);
                if (first) LuaEventManager.AddEvent("OnServerStarted").callbacks.add(0, closure);
                else LuaEventManager.AddEvent("OnServerStarted").callbacks.add(closure);
                // a probe that is running (a long one) is not "never called": the limit below covers a hang
                for (int i = 0; i < 6000 && !started; i++) Thread.sleep(20);
                if (started) { while (true) Thread.sleep(1000); }
                System.err.println("ORACLE: probe was never called");
                Runtime.getRuntime().halt(4);
            } catch (Throwable t) {
                t.printStackTrace();
                Runtime.getRuntime().halt(5);
            }
        });
        watcher.setDaemon(true);
        watcher.start();
        // two probes at once need two ports (the original's default is 16261)
        int port = Integer.getInteger("oracle.port", 16261);
        GameServer.main(new String[]{"-cachedir=" + dir.getAbsolutePath(), "-nosteam", "-adminpassword", "oracle", "-servername", "oracle", "-seed=DeadOxideOracle", "-port", String.valueOf(port), "-udpport", String.valueOf(port + 1)});
    }
}
