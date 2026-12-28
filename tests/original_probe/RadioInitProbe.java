import java.io.PrintStream;
import java.io.StringWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.HexFormat;
import se.krka.kahlua.luaj.compiler.LuaCompiler;
import zombie.Lua.LuaManager;
import zombie.SandboxOptions;
import zombie.ZomboidFileSystem;
import zombie.core.random.RandLua;
import zombie.core.random.RandStandard;
import zombie.radio.ZomboidRadio;

/**
 * radioinit: ZomboidRadio.Init on ForageInitProbe's world with the game's own Lua (OnInitRecordedMedia,
 * OnLoadRadioScripts): the save's radio, a new game's, and a new game's three months after the start; the script args[2]
 * after each, recorded_media.bin and what RadioScriptManager.Save writes.
 */
public final class RadioInitProbe {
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
        Path media = save.resolve("recorded_media.bin");
        Path saved = Path.of(args[1]);
        Files.createDirectories(save.resolve("radio/data"));
        Files.copy(saved.resolve("radio/data/RADIO_SAVE.txt"), save.resolve("radio/data/RADIO_SAVE.txt"),
            StandardCopyOption.REPLACE_EXISTING);
        StringBuilder out = new StringBuilder("== radio\n");
        LuaManager.env.rawset("emit", (se.krka.kahlua.vm.JavaFunction) (frame, n) -> {
            out.append(frame.get(0)).append('\n');
            return 0;
        });
        String script = Files.readString(Path.of(args[2]));
        for (String phase : new String[] {"saved", "new", "months"}) {
            Files.copy(saved.resolve("recorded_media.bin"), media, StandardCopyOption.REPLACE_EXISTING);
            ZomboidRadio.getInstance().Reset();
            if (phase.equals("months")) SandboxOptions.instance.timeSinceApo.setValue(4);
            if (!phase.equals("saved"))
                lua("getGameTime():getModData().dynamicRadio = nil; DynamicRadio.channels[1].freq = {88000, 108000}", out);
            ForageInitProbe.seed(RandStandard.INSTANCE, 11);
            ForageInitProbe.seed(RandLua.INSTANCE, 12);
            ZomboidRadio.getInstance().Init(phase.equals("saved") ? 253 : -1);
            out.append("FILE ").append(HexFormat.of().formatHex(Files.readAllBytes(media))).append('\n');
            StringWriter w = new StringWriter();
            ZomboidRadio.getInstance().getScriptManager().Save(w);
            out.append("SAVE\n").append(w.toString().replace("\r", ""));
            lua("phase = \"" + phase + "\"", out);
            lua(script, out);
        }
        // the port's side runs in the same folder
        Files.copy(saved.resolve("recorded_media.bin"), media, StandardCopyOption.REPLACE_EXISTING);
        result.print(out);
        result.flush();
        Runtime.getRuntime().halt(0);
    }

    static void lua(String text, StringBuilder out) throws Exception {
        Object[] r = LuaManager.caller.pcall(LuaManager.thread, LuaCompiler.loadstring(text, "radioinit", LuaManager.env));
        if (r[0] != Boolean.TRUE) out.append("ERROR ").append(r[1]).append('\n');
    }
}
