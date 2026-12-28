import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.HexFormat;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.characters.animals.AnimalDefinitions;
import zombie.characters.animals.IsoAnimal;
import zombie.core.random.RandLua;
import zombie.core.random.RandStandard;
import zombie.core.skinnedmodel.ModelManager;
import zombie.core.skinnedmodel.model.Model;

/**
 * luaanimals: IsoAnimal, AnimalData, AnimalGene and AnimalAllele over their Lua API. args: a scratch cache dir, the save
 * folder, the script. The ORIGINAL loads player 1 and the clock of the save (ForageInitProbe.setup) and runs the script,
 * whose globals are emit(line), reseed() (both generators) and saved(animal), the hex of IsoAnimal.save.
 */
public final class LuaAnimalsProbe {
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
        // the models need a window: any name is a loaded one (as in LoadDefsProbe)
        Field unsafe = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        unsafe.setAccessible(true);
        Model model = (Model) ((sun.misc.Unsafe) unsafe.get(null)).allocateInstance(Model.class);
        Field models = ModelManager.class.getDeclaredField("modelMap");
        models.setAccessible(true);
        models.set(ModelManager.instance, new HashMap<String, Model>() {
            @Override
            public Model get(Object key) {
                return model;
            }
        });
        AnimalDefinitions.Reset();
        AnimalDefinitions.getAnimalDefs();

        // the seconds of the calendar are those of its creation (updateCalendar sets the year to the minute)
        long millis = zombie.GameTime.getInstance().getCalender().getTimeInMillis();
        zombie.GameTime.getInstance().getCalender().setTimeInMillis(millis - millis % 60000L);

        StringBuilder out = new StringBuilder();
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        LuaManager.env.rawset("reseed", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            try {
                ForageInitProbe.seed(RandStandard.INSTANCE, 1);
                ForageInitProbe.seed(RandLua.INSTANCE, 2);
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            return 0;
        });
        LuaManager.env.rawset("saved", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            ByteBuffer bytes = ByteBuffer.allocate(1 << 20);
            try {
                ((IsoAnimal) frame.get(0)).save(bytes, false);
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            frame.push(HexFormat.of().formatHex(bytes.array(), 0, bytes.position()));
            return 1;
        });
        // GameWindow.gameThread: what a script's OnCreate asks before it runs
        zombie.GameWindow.gameThread = Thread.currentThread();
        Object[] r = LuaManager.caller.pcall(LuaManager.thread,
            LuaCompiler.loadstring(Files.readString(Path.of(args[2])), "luaanimals", LuaManager.env));
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
        result.write(out.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8));
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
