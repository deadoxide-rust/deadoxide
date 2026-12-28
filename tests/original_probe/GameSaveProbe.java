import java.io.PrintStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HexFormat;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.ReanimatedPlayers;
import zombie.ZomboidFileSystem;
import zombie.inventory.types.MapItem;
import zombie.iso.InstanceTracker;
import zombie.iso.IsoWorld;
import zombie.iso.MetaTracker;
import zombie.iso.worldgen.WorldGenParams;
import zombie.statistics.StatisticCategory;
import zombie.statistics.StatisticType;
import zombie.statistics.StatisticsManager;
import zombie.world.moddata.GlobalModData;

/**
 * gamesave: the files GameWindow.save writes from the trackers, the world's Lua tables, the map's symbols and the players
 * come back as zombies: loaded from the save args[1], written back as they are, then changed (the script args[2] for the
 * Lua tables) and written again.
 */
public final class GameSaveProbe {
    static final String[] FILES = {"map_zone.bin", "map_worldgen.bin", "iTrack.bin", "metadata.bin", "statistics.bin", "reanimated.bin",
        "global_mod_data.bin", "map_symbols.bin"};

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static void save(StringBuilder out, String label, Path save) throws Exception {
        for (String name : FILES) Files.deleteIfExists(save.resolve(name));
        // IsoMetaGrid.save's zones, without the map_meta.bin it writes before them
        var zones = java.nio.ByteBuffer.allocate(64 << 20);
        IsoWorld.instance.metaGrid.saveZone(zones);
        Files.write(save.resolve("map_zone.bin"), java.util.Arrays.copyOf(zones.array(), zones.position()));
        WorldGenParams.INSTANCE.save();
        InstanceTracker.save();
        MetaTracker.save();
        StatisticsManager.getInstance().save();
        ReanimatedPlayers.instance.saveReanimatedPlayers();
        GlobalModData.instance.save();
        MapItem.SaveWorldMap();
        for (String name : FILES)
            out.append(label).append(' ').append(name).append(' ')
                .append(HexFormat.of().formatHex(Files.readAllBytes(save.resolve(name)))).append('\n');
        Path log = Path.of(ZomboidFileSystem.instance.getCacheDir(), "ItemTracker.log");
        out.append(label).append(" ItemTracker.log\n").append(Files.readString(log));
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        ForageInitProbe.setup(args);
        Path save = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir());
        for (String name : FILES) {
            Path from = Path.of(args[1]).resolve(name);
            if (Files.exists(from)) Files.copy(from, save.resolve(name), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        }
        StringBuilder out = new StringBuilder("== save\n");
        zombie.vehicles.Clipper.init(); // GameWindow.init
        IsoWorld.instance.metaGrid.loadZone(java.nio.ByteBuffer.wrap(Files.readAllBytes(save.resolve("map_zone.bin"))), -1);
        WorldGenParams.INSTANCE.load();
        InstanceTracker.load();
        // the client's: the probe's run without sound has the server's, which keeps no alarm
        zombie.AmbientStreamManager.instance = new zombie.AmbientStreamManager();
        MetaTracker.load();
        StatisticsManager.getInstance().load();
        ReanimatedPlayers.instance.loadReanimatedPlayers();
        GlobalModData.instance.reset();
        GlobalModData.instance.load();
        MapItem.LoadWorldMap();
        save(out, "loaded", save);

        WorldGenParams.INSTANCE.setSeedString("gamesave é");
        for (int i = 0; i < 90; i++) {
            InstanceTracker.adj(InstanceTracker.ITEMS, "Base.Item" + i * 37 % 91, i - 4);
            InstanceTracker.set("group" + i % 15, "key " + i, i);
        }
        InstanceTracker.inc(InstanceTracker.CONTAINERS, "crate");
        IsoWorld.instance.helicopter.load(java.nio.ByteBuffer.allocate(13).put((byte) 0).putInt(2).putFloat(8303.5F)
            .putFloat(-11689.25F).flip(), 253);
        var alarms = ((zombie.AmbientStreamManager) zombie.AmbientStreamManager.instance).alarmList;
        alarms.add(alarm(8300, 11690, 12.5F));
        alarms.add(alarm(-5, Integer.MAX_VALUE, -1.0F));
        // put, as StatisticsManager.load does: the setters, which add at the front of a bucket, are not ported
        for (int i = 0; i < 20; i++) {
            var s = new zombie.statistics.Statistic("Statistic " + i * i, StatisticType.values()[i % 5],
                StatisticCategory.values()[i % 12]);
            s.setValue(i / 7.0F);
            StatisticsManager.getInstance().getStatistics().put(s.getName(), s);
        }
        Object[] r = LuaManager.caller.pcall(LuaManager.thread,
            LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "gamesave", LuaManager.env));
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        save(out, "changed", save);
        // the port's side runs in the same folder, and takes these from the save again
        for (String name : FILES) Files.deleteIfExists(save.resolve(name));
        Files.deleteIfExists(Path.of(ZomboidFileSystem.instance.getCacheDir(), "ItemTracker.log"));
        result.write(out.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8));
        result.flush();
        Runtime.getRuntime().halt(0);
    }

    static zombie.iso.Alarm alarm(int x, int y, float end) {
        zombie.iso.Alarm a = new zombie.iso.Alarm(0, 0);
        a.load(java.nio.ByteBuffer.allocate(12).putInt(x).putInt(y).putFloat(end).flip(), 253);
        return a;
    }
}
