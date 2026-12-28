import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import org.uncommons.maths.random.CellularAutomatonRNG;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.GameTime;
import zombie.Lua.LuaManager;
import zombie.SandboxOptions;
import zombie.ZomboidFileSystem;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandLua;
import zombie.core.random.RandStandard;
import zombie.erosion.ErosionGlobals;
import zombie.gameStates.GameLoadingState;
import zombie.iso.IsoWorld;
import zombie.iso.sprite.IsoSpriteManager;
import zombie.iso.weather.ClimateManager;

/**
 * forageinit: forageSystem.init (Foraging/forageSystem.lua, the handler of OnLoadedMapZones). The ORIGINAL loads the
 * save's sandbox options, tile definitions, game time and erosion in the order of IsoWorld.init (as LuaSpritesProbe),
 * makes the meta grid's bounds (IsoMetaGrid.CreateStep1, then CreateStep2, which waits for the loader threads) and ClimateManager.init, stands for the loader thread (so
 * that new items run their OnCreate) and runs the script args[2] with RandStandard and RandLua on fixed seeds.
 * ZomboidRadio.Init is NOT run: no radio channel is registered on either side.
 */
public final class ForageInitProbe {
    static void seed(RandAbstract rand, int last) throws Exception {
        Field r = RandAbstract.class.getDeclaredField("rand");
        r.setAccessible(true);
        r.set(rand, new CellularAutomatonRNG(new byte[] {0, 0, 0, (byte) last}));
        Field id = RandAbstract.class.getDeclaredField("id");
        id.setAccessible(true);
        id.setInt(rand, 0);
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        setup(args);

        StringBuilder out = new StringBuilder();
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        var script = LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "forageinit", LuaManager.env);
        seed(RandStandard.INSTANCE, 1);
        seed(RandLua.INSTANCE, 2);
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, script);
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }

    /** The save's player and world, as far as the class comment says; stands for the loader thread. */
    static zombie.characters.IsoPlayer setup(String[] args) throws Exception {
        zombie.core.Core.soundDisabled = true;
        var player = SavePlayerProbe.load(args);
        Path save = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir());
        for (String name : new String[] {"map_sand.bin", "map_t.bin", "erosion.ini", "map_ver.bin"})
            Files.copy(Path.of(args[1]).resolve(name), save.resolve(name),
                java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        SandboxOptions.instance.load();
        // GameLoadingState.enter: the server Lua too (its worldgen table is what CreateStep1 reads)
        LuaManager.LoadDirBase("server");
        LuaSpritesProbe.tiles();
        IsoWorld.instance.metaGrid.CreateStep1();
        IsoWorld.instance.metaGrid.CreateStep2();
        GameTime.getInstance().init();
        GameTime.getInstance().load();
        ErosionGlobals.Boot(IsoSpriteManager.instance);
        ClimateManager.getInstance().init(IsoWorld.instance.metaGrid);
        // IsoPuddles.instance by its server constructor: the client's asks OpenGL first, then the same setup()
        zombie.network.GameServer.server = true;
        zombie.iso.IsoPuddles.getInstance();
        zombie.network.GameServer.server = false;
        Field loader = GameLoadingState.class.getDeclaredField("loader");
        loader.setAccessible(true);
        loader.set(null, Thread.currentThread());
        return player;
    }
}
