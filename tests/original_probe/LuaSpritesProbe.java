import java.io.PrintStream;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.GameTime;
import zombie.Lua.LuaManager;
import zombie.SandboxOptions;
import zombie.ZomboidFileSystem;
import zombie.erosion.ErosionGlobals;
import zombie.iso.IsoWorld;
import zombie.iso.sprite.IsoSpriteManager;

/**
 * luasprites: what Lua reads and changes of the tile sprites and the erosion system. The ORIGINAL loads the save's
 * sandbox options, the tile definitions, the game time and ErosionGlobals.Boot in the order of IsoWorld.init, then runs
 * the script args[2]. pz-dump luasprites loads the same save in a Lua session and runs the same script.
 */
public final class LuaSpritesProbe {
    static final Object[][] TILES = {
        {"newtiledefinitions.tiles", 1}, {"tiledefinitions_erosion.tiles", 2}, {"tiledefinitions_overlays.tiles", 4},
        {"tiledefinitions_b42chunkcaching.tiles", 5}, {"tiledefinitions_noiseworks.patch.tiles", -1},
        {"jumbo_trees_big.tiles", 6}, {"jumbo_trees.tiles", 8}};

    static void call(String name, Object... args) throws Exception {
        for (Method m : IsoWorld.class.getDeclaredMethods())
            if (m.getName().equals(name) && m.getParameterCount() == args.length) {
                m.setAccessible(true);
                m.invoke(IsoWorld.instance, args);
                return;
            }
        throw new NoSuchMethodException(name);
    }

    /** The tile definitions of IsoWorld.init. */
    static void tiles() throws Exception {
        IsoSpriteManager sprites = IsoSpriteManager.instance;
        ZomboidFileSystem zfs = ZomboidFileSystem.instance;
        for (Object[] t : TILES)
            call("LoadTileDefinitionsPropertyStrings", sprites, zfs.getMediaPath("tile_definitions/" + t[0]), t[1]);
        call("SetCustomPropertyValues");
        call("GenerateTilePropertyLookupTables");
        for (Object[] t : TILES)
            call("LoadTileDefinitions", sprites, zfs.getMediaPath("tile_definitions/" + t[0]), t[1]);
        call("registerFakeJumboTree", sprites, 7);
        sprites.AddSprite("media/ui/missing-tile.png");
        zombie.scripting.ScriptManager.instance.PostTileDefinitions();
        var attachments = IsoWorld.class.getDeclaredField("attachmentsHandler");
        attachments.setAccessible(true);
        attachments.set(IsoWorld.instance, new zombie.iso.worldgen.attachments.AttachmentsHandler());
        call("loadedTileDefinitions");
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
        zombie.core.Core.soundDisabled = true;
        SavePlayerProbe.load(args);
        Path save = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir());
        for (String name : new String[] {"map_sand.bin", "map_t.bin", "erosion.ini", "map_ver.bin"})
            Files.copy(Path.of(args[1]).resolve(name), save.resolve(name),
                java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        SandboxOptions.instance.load();
        tiles();
        GameTime.getInstance().init();
        GameTime.getInstance().load();
        ErosionGlobals.Boot(IsoSpriteManager.instance);

        StringBuilder out = new StringBuilder();
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        var script = LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "luasprites", LuaManager.env);
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, script);
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
