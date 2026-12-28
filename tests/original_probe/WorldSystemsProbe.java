import java.io.PrintStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.GregorianCalendar;
import java.util.HexFormat;
import java.util.TimeZone;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.GameTime;
import zombie.Lua.LuaEventManager;
import zombie.Lua.LuaManager;
import zombie.ZomboidFileSystem;
import zombie.core.random.RandStandard;
import zombie.globalObjects.CGlobalObjects;
import zombie.globalObjects.GlobalObjectLookup;
import zombie.globalObjects.SGlobalObjects;
import zombie.iso.BuildingDef;
import zombie.iso.FishSchoolManager;
import zombie.iso.IsoWorld;
import zombie.iso.SpawnPoints;
import zombie.spnetwork.SinglePlayerClient;
import zombie.spnetwork.SinglePlayerServer;
import zombie.util.PZCalendar;

/**
 * worldsystems: on ForageInitProbe's world, the global object systems with the game's own Lua on both sides (load, the
 * script args[2] in three phases with the single player messages between them, save), SpawnPoints.initSinglePlayer and
 * FishSchoolManager (init with and without the save's file, abundance, noise, chum, catches, updateFishingData, save).
 */
public final class WorldSystemsProbe {
    static final HexFormat HEX = HexFormat.of();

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
        ForageInitProbe.setup(args);
        Path save = Path.of(ZomboidFileSystem.instance.getCurrentSaveDir());
        try (var files = Files.list(Path.of(args[1]))) {
            for (Path p : (Iterable<Path>) files::iterator) {
                String n = p.getFileName().toString();
                if (n.startsWith("gos_") || n.equals("fishingData.bin"))
                    Files.copy(p, save.resolve(n), StandardCopyOption.REPLACE_EXISTING);
            }
        }
        StringBuilder out = new StringBuilder("== systems\n");
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        var grid = IsoWorld.instance.metaGrid;
        GlobalObjectLookup.init(grid);
        LuaEventManager.triggerEvent("OnSGlobalObjectSystemInit");
        SGlobalObjects.initSystems();
        LuaEventManager.triggerEvent("OnCGlobalObjectSystemInit");
        CGlobalObjects.initSystems();
        for (int phase = 1; phase <= 3; phase++) {
            LuaManager.env.rawset("phase", (double) phase);
            var script = LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "worldsystems", LuaManager.env);
            Object[] r = LuaManager.caller.pcall(LuaManager.thread, script);
            if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
            SinglePlayerServer.update();
            SinglePlayerClient.update();
        }
        SGlobalObjects.save();
        for (int i = 0; i < SGlobalObjects.getSystemCount(); i++) {
            String name = SGlobalObjects.getSystemByIndex(i).getName();
            out.append("SAVED ").append(name).append(' ')
                .append(HEX.formatHex(Files.readAllBytes(save.resolve("gos_" + name + ".bin")))).append('\n');
        }

        SpawnPoints.instance.initSinglePlayer(grid);
        for (var p : SpawnPoints.instance.getSpawnPoints())
            out.append("SPAWN ").append(p.x).append(',').append(p.y).append(',').append(p.z).append('\n');
        for (Object b : (ArrayList<?>) NewWorldStateProbe.get(SpawnPoints.instance, "spawnBuildings")) {
            BuildingDef d = (BuildingDef) b;
            // its south east corner: the session on the port's side also ran the basements, whose stairs widen a
            // building to the north or west
            out.append("BUILDING ").append(d.getX2()).append(',').append(d.getY2()).append('\n');
        }

        fishing(out, save);
        // the port's side runs in the same folder, and takes these from the save again
        try (var files = Files.list(save)) {
            for (Path p : (Iterable<Path>) files::iterator) {
                String n = p.getFileName().toString();
                if (n.startsWith("gos_") || n.equals("fishingData.bin")) Files.delete(p);
            }
        }
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }

    static void abundance(StringBuilder out, String name) {
        FishSchoolManager f = FishSchoolManager.getInstance();
        out.append("ABUNDANCE ").append(name);
        for (int y = 9000; y < 9060; y += 4)
            for (int x = 6400; x < 6460; x += 4)
                out.append(' ').append(f.getFishAbundance(x, y)).append('/').append(f.getTrashAbundance(x, y));
        out.append('\n');
    }

    static void saved(StringBuilder out, Path save) throws Exception {
        FishSchoolManager.getInstance().save();
        out.append("FISH ").append(HEX.formatHex(Files.readAllBytes(save.resolve("fishingData.bin")))).append('\n');
    }

    static void fishing(StringBuilder out, Path save) throws Exception {
        GameTime gt = GameTime.getInstance();
        gt.setCalender(new PZCalendar(new GregorianCalendar(TimeZone.getTimeZone("UTC"))));
        gt.setTimeOfDay(9.0F);
        int minutes = (int) (gt.getCalender().getTimeInMillis() / 60000L);
        out.append("MINUTES ").append(gt.getYear()).append(' ').append(gt.getMonth()).append(' ').append(gt.getDay())
            .append(' ').append(minutes).append('\n');
        FishSchoolManager f = FishSchoolManager.getInstance();
        ForageInitProbe.seed(RandStandard.INSTANCE, 7);
        f.init();
        saved(out, save);
        abundance(out, "loaded");
        Files.delete(save.resolve("fishingData.bin"));
        f.init();
        saved(out, save);
        f.updateSeed();
        saved(out, save);
        abundance(out, "new");
        f.addSoundNoise(6420, 9020, 9);
        f.addChum(6440, 9040, 60);
        f.addChum(6404, 9008, 200);
        abundance(out, "noise and chum");
        for (int i = 0; i < 9; i++) f.catchFish(6430 + i, 9030);
        abundance(out, "caught");
        for (float hour : new float[] {10.5F, 11.75F, 12.1F, 15.0F}) {
            gt.setTimeOfDay(hour);
            f.updateFishingData();
            abundance(out, "at " + hour);
            saved(out, save);
        }
        for (var z : IsoWorld.instance.metaGrid.getZonesAt(6430, 9030, 0, new ArrayList<>()))
            if ("Fishing".equals(z.type)) out.append("ZONE ").append(z.getName()).append(' ').append(z.getOriginalName())
                .append(' ').append(z.x).append(',').append(z.y).append(' ').append(z.w).append('x').append(z.h)
                .append(' ').append(z.getLastActionTimestamp()).append('\n');
    }
}
