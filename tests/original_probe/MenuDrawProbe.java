import java.io.PrintStream;
import zombie.core.SpriteRenderer;
import zombie.core.sprite.GenericSpriteRenderState;
import zombie.core.sprite.SpriteRenderState;
import zombie.core.textures.TextureDraw;

/** Oracle probe (tools/oracle.sh menudraw): the main menu LuaGameProbe builds (same steps, same pinned clock), then one
 * frame of zombie.ui.UIManager.render() without a window, and the sprites it queued in SpriteRenderer's populating
 * state: the UI state's list, then the main one. One line per TextureDraw:
 *   DRAW <list> <i> <type> <texture name or -> x0..x3 y0..y3 u0..u3 v0..v3 (raw float bits) col0..col3 a b c d (hex)
 *        <the sprite's Style class or ->
 * Args: <scratch cache dir> <dir>... ; run from the game root with GlChecksAgent. */
public class MenuDrawProbe {
    static String b(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }

    static void dump(StringBuilder sb, String list, GenericSpriteRenderState s) throws Exception {
        TextureDraw[] sp = (TextureDraw[]) LuaLoadEnvProbe.field(s, GenericSpriteRenderState.class, "sprite");
        Object[] st = (Object[]) LuaLoadEnvProbe.field(s, GenericSpriteRenderState.class, "style");
        for (int i = 0; i < s.numSprites; i++) {
            TextureDraw d = sp[i];
            sb.append("DRAW ").append(list).append(' ').append(i).append(' ').append(d.type).append(' ')
                .append(d.tex == null ? "-" : d.tex.getName());
            for (float f : new float[]{d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3, d.u0, d.u1, d.u2, d.u3, d.v0, d.v1, d.v2, d.v3})
                sb.append(' ').append(b(f));
            for (int c : new int[]{d.col0, d.col1, d.col2, d.col3, d.a, d.b, d.c, d.d}) sb.append(' ').append(Integer.toHexString(c));
            sb.append(' ').append(st[i] == null ? "-" : st[i].getClass().getSimpleName());
            sb.append('\n');
        }
    }

    public static void main(String[] a) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, "UTF-8");
        System.setOut(System.err);
        LuaGameProbe.init(a);
        LuaGameProbe.clock();
        LuaBootProbe.events(LuaGameProbe::enter);
        StringBuilder sb = new StringBuilder();
        // UIManager.update's first lines only (the rest reads the mouse, the keyboard and the wall clock)
        LuaGameProbe.step("UIManager.update lists", () -> {
            java.util.List<Object> ui = (java.util.List<Object>) LuaLoadEnvProbe.field(null, zombie.ui.UIManager.class, "UI");
            java.util.List<Object> toAdd = (java.util.List<Object>) LuaLoadEnvProbe.field(null, zombie.ui.UIManager.class, "toAdd");
            java.util.List<Object> toRemove = (java.util.List<Object>) LuaLoadEnvProbe.field(null, zombie.ui.UIManager.class, "toRemove");
            if (!toRemove.isEmpty()) ui.removeAll(toRemove);
            toRemove.clear();
            if (!toAdd.isEmpty()) ui.addAll(toAdd);
            toAdd.clear();
        });
        LuaGameProbe.step("UIManager.render", () -> zombie.ui.UIManager.render());
        SpriteRenderState st = SpriteRenderer.instance.states.getPopulating();
        dump(sb, "ui", st.stateUi);
        dump(sb, "main", st);
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
