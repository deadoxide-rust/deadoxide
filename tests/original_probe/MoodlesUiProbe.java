import java.io.PrintStream;
import java.util.LinkedHashMap;
import java.util.Map;
import zombie.characters.IsoPlayer;
import zombie.characters.Moodles.Moodle;
import zombie.characters.Moodles.Moodles;
import zombie.core.Core;
import zombie.core.textures.Texture;
import zombie.scripting.objects.MoodleType;
import zombie.scripting.objects.Registries;
import zombie.ui.MoodlesUI;
import zombie.ui.UIManager;

/** Oracle probe (tools/oracle.sh moodlesui): zombie.ui.MoodlesUI (update, render, onMouseMove, wiggle) with a recording
 * SpriteRenderer over the menu's startup, the levels of the moodles set by hand. Its map of moodles is replaced by one in
 * the registry's order: the original's is ordered by identity hash, which changes from run to run.
 * Args: <scratch cache dir> <dir>... ; run from the game root with GlChecksAgent. */
public class MoodlesUiProbe {
    static void level(Moodles m, MoodleType t, int level) throws Exception {
        Map<MoodleType, Moodle> map = (Map<MoodleType, Moodle>) LuaLoadEnvProbe.field(m, Moodles.class, "moodles");
        LuaLoadEnvProbe.setField(map.get(t), Moodle.class, "moodleLevel", level);
        m.setMoodlesStateChanged(true);
    }

    static void state(StringBuilder sb, MoodlesUI ui) throws Exception {
        sb.append("STATE ").append(ui.getX()).append(' ').append(ui.getY()).append(' ').append(ui.getWidth()).append(' ').append(ui.isVisible());
        Map<MoodleType, MoodlesUI.MoodleUIData> map = (Map<MoodleType, MoodlesUI.MoodleUIData>) LuaLoadEnvProbe.field(ui, MoodlesUI.class, "moodleUiState");
        for (MoodlesUI.MoodleUIData d : map.values()) {
            if (d.slotsPos == 10000.0F && d.level == 0) continue;
            sb.append(" [").append(d.goodBadNeutral).append(' ').append(d.level).append(' ').append(OverheadTextProbe.b(d.oscillationLevel))
                .append(' ').append(OverheadTextProbe.b(d.slotsDesiredPos)).append(' ').append(OverheadTextProbe.b(d.slotsPos)).append(']');
        }
        sb.append('\n');
    }

    static void run(StringBuilder sb, IsoPlayer player) throws Exception {
        MoodleType[] types = Registries.MOODLE_TYPE.values().toArray(new MoodleType[0]);
        for (int size : new int[]{1, 2, 4, 7}) {
            Core.getInstance().setOptionMoodleSize(size);
            Moodles moodles = new Moodles(player);
            LuaLoadEnvProbe.setField(player, zombie.characters.IsoGameCharacter.class, "moodles", moodles);
            MoodlesUI ui = new MoodlesUI();
            Map<MoodleType, MoodlesUI.MoodleUIData> map = new LinkedHashMap<>();
            for (MoodleType t : types) map.put(t, new MoodlesUI.MoodleUIData());
            LuaLoadEnvProbe.setField(ui, MoodlesUI.class, "moodleUiState", map);
            ui.setX(Core.getInstance().getScreenWidth() - (10.0F + ui.width));
            ui.setCharacter(player);
            sb.append("SIZE ").append(size).append('\n');
            for (int step = 0; step < 60; step++) {
                if (step % 4 == 0) level(moodles, types[(step * 7 + size) % types.length], step / 4 % 6 % 5);
                if (step % 9 == 5) ui.wiggle(types[(step + size) % types.length]);
                if (step == 25) Core.getInstance().setOptionMoodleSize(size % 6 + 1);
                LuaLoadEnvProbe.setField(null, UIManager.class, "uiRenderIntervalMS", (long) (step % 5 * 13));
                if (step % 10 == 3) {
                    LuaLoadEnvProbe.setField(null, zombie.input.Mouse.class, "y", 130 + step * 9);
                    sb.append("OVER ").append(ui.onMouseMove(0, 0)).append('\n');
                }
                if (step % 10 == 8) ui.onMouseMoveOutside(0, 0);
                ui.update();
                state(sb, ui);
                OverheadTextProbe.draw(sb, ui::render);
            }
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        LuaGameProbe.init(a);
        LuaGameProbe.clock();
        LuaBootProbe.events(LuaGameProbe::enter);
        StringBuilder sb = new StringBuilder();
        LuaGameProbe.step("moodles ui", () -> {
            MoodlesUI any = new MoodlesUI();
            for (Object set : (Object[]) LuaLoadEnvProbe.field(any, MoodlesUI.class, "textureSets")) {
                for (java.lang.reflect.Field f : set.getClass().getDeclaredFields()) {
                    f.setAccessible(true);
                    Object v = java.lang.reflect.Modifier.isStatic(f.getModifiers()) ? null : f.get(set);
                    if (v instanceof Texture t) OverheadTextProbe.load(t);
                    if (v instanceof Map<?, ?> m) for (Object t : m.values()) if (t instanceof Texture x) OverheadTextProbe.load(x);
                }
            }
            java.lang.reflect.Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            IsoPlayer player = (IsoPlayer) ((sun.misc.Unsafe) uf.get(null)).allocateInstance(IsoPlayer.class);
            run(sb, player);
        });
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
