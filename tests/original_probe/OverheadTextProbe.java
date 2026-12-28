import java.io.PrintStream;
import java.util.ArrayList;
import java.util.List;
import zombie.characters.IsoPlayer;
import zombie.chat.ChatElement;
import zombie.chat.ChatElementOwner;
import zombie.core.Core;
import zombie.core.SpriteRenderer;
import zombie.core.sprite.GenericSpriteRenderState;
import zombie.core.sprite.SpriteRenderState;
import zombie.core.textures.Texture;
import zombie.core.textures.TextureDraw;
import zombie.core.textures.TextureID;
import zombie.iso.IsoCamera;
import zombie.ui.ActionProgressBar;
import zombie.ui.TextDrawObject;
import zombie.ui.UIFont;

/** Oracle probe (tools/oracle.sh overheadtext): what is drawn over the player's head, with a recording SpriteRenderer over
 * the menu's startup (LuaGameProbe): zombie.ui.TextDrawObject (tags, line breaks, sizes, DrawRaw) set up as the halo
 * note and as a chat line, zombie.chat.ChatElement (addChatLine, update, RenderBatch) of the player's own lines, and
 * zombie.ui.ActionProgressBar (update, updateScreenPos, render). The queued TextureDraws are printed without their style,
 * and the blend changes are left out: the port draws this text into the UI's layer, which keeps the alpha.
 * Args: <scratch cache dir> <dir>... ; run from the game root with GlChecksAgent. */
public class OverheadTextProbe {
    static final String[] PICTURES = {
        "NineGridBlack_topleft", "NineGridBlack_topmid", "NineGridBlack_topright", "NineGridBlack_left", "NineGridBlack_mid",
        "NineGridBlack_right", "NineGridBlack_botleft", "NineGridBlack_botmid", "NineGridBlack_botright",
        "BuildBar_Bkg", "BuildBar_Bar", "Icon_music_notes", "Item_Axe", "Item_Hammer"};
    static final String[] TEXTS = {
        "Hello", "", "+1 Strength", "one two  three", "[col=255,0,0]red[/] plain [col=0,128,255]blue", "[br/]first[br/]second[br/][br/]last",
        "note [img=music] here", "[img=Axe] and [img=Hammer,10,200,30]", "[img=nothing_like_it]x", "[fnt=Large]big[/] small",
        "[cdt=2]timed", "a[b]c [col=1,2]bad [unknown=5] [", "Acentua\u00e7\u00e3o e \u20ac",
        "A long sentence that is cut in more than one line because the player keeps talking about the weather, the food and the zombies outside",
        "Averyveryverylongwordwithoutanyspacethatmustbecutbythemaximumnumberofcharactersofaline_and_then_some_more"};

    static String b(float f) { return Integer.toHexString(Float.floatToRawIntBits(f)); }

    static void draws(StringBuilder sb, GenericSpriteRenderState s, int from) throws Exception {
        TextureDraw[] sp = (TextureDraw[]) LuaLoadEnvProbe.field(s, GenericSpriteRenderState.class, "sprite");
        for (int i = from; i < s.numSprites; i++) {
            TextureDraw d = sp[i];
            if (d.type != TextureDraw.Type.glDraw) continue;
            sb.append("DRAW ").append(d.tex == null ? "-" : d.tex.getName());
            for (float f : new float[]{d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3, d.u0, d.u1, d.u2, d.u3, d.v0, d.v1, d.v2, d.v3})
                sb.append(' ').append(b(f));
            for (int c : new int[]{d.col0, d.col1, d.col2, d.col3}) sb.append(' ').append(Integer.toHexString(c));
            sb.append('\n');
        }
    }

    interface Run { void run() throws Exception; }

    static void draw(StringBuilder sb, Run r) throws Exception {
        SpriteRenderState st = SpriteRenderer.instance.states.getPopulating();
        int ui = st.stateUi.numSprites, main = st.numSprites;
        r.run();
        draws(sb, st.stateUi, ui);
        draws(sb, st, main);
    }

    /** What the renderer's load jobs do for a picture of a pack: the page's size, then Texture.onBeforeReady and READY */
    static void load(Texture t) throws Exception {
        Object id = LuaLoadEnvProbe.field(t, Texture.class, "dataid");
        String path = ((zombie.asset.Asset) id).getPath().getPath();
        java.io.InputStream in = path.startsWith("@pack@/")
            ? new zombie.fileSystem.TexturePackDevice(path.split("/")[1], 0).createStream(path.split("/")[2], null)
            : new java.io.FileInputStream(path);
        java.awt.image.BufferedImage img;
        try (in) { img = javax.imageio.ImageIO.read(in); }
        Class<?> c = TextureID.class;
        LuaLoadEnvProbe.setField(id, c, "width", img.getWidth());
        LuaLoadEnvProbe.setField(id, c, "height", img.getHeight());
        LuaLoadEnvProbe.setField(id, c, "widthHw", zombie.core.math.PZMath.smallestEncompassingPowerOfTwo(img.getWidth()));
        LuaLoadEnvProbe.setField(id, c, "heightHw", zombie.core.math.PZMath.smallestEncompassingPowerOfTwo(img.getHeight()));
        ((zombie.asset.Asset) id).onCreated(zombie.asset.Asset.State.READY);
        t.onBeforeReady();
        t.onCreated(zombie.asset.Asset.State.READY);
    }

    static void sizes(StringBuilder sb, TextDrawObject t) {
        sb.append("SIZE ").append(t.getWidth()).append(' ').append(t.getHeight()).append(' ').append(b(t.getInternalClock())).append(' ');
        LuaLoadEnvProbe.esc(sb, t.getUnformatted());
        sb.append('\n');
    }

    static void texts(StringBuilder sb) throws Exception {
        for (int n = 0; n < TEXTS.length; n++) {
            sb.append("HALO ").append(n).append('\n');
            TextDrawObject note = new TextDrawObject(255, 255, 255, true, true, true, true, true, false);
            note.setDefaultFont(UIFont.Small);
            note.setDefaultColors(0, 255, 0, 255);
            note.setDrawBackground(true);
            note.setAllowImages(true);
            note.setAllowAnyImage(true);
            note.setOutlineColors(0.0F, 0.0F, 0.0F, 0.33F);
            note.ReadString(TEXTS[n]);
            sizes(sb, note);
            float alpha = n % 2 == 0 ? 1.0F : 0.4F;
            draw(sb, () -> note.Draw(400 + 3 * 7, 300, true, alpha));
            sb.append("LINE ").append(n).append('\n');
            TextDrawObject line = new TextDrawObject(0, 0, 0, true, true, true, true, true, true);
            line.setSettings(n % 2 == 0, true, true, n % 3 != 0, true, n % 4 < 2);
            line.setDefaultColors(0.9F, 0.7F, 0.5F, 1.0F);
            line.ReadString(n % 2 == 0 ? UIFont.Dialogue : UIFont.Medium, TEXTS[n], n % 3 == 0 ? 20 : 75);
            sizes(sb, line);
            draw(sb, () -> line.Draw(-10.5, 90.25, n0(line), 1.0F));
        }
    }

    static boolean n0(TextDrawObject t) { return t.getDefaultFontEnum() != UIFont.Dialogue; }

    static void chat(StringBuilder sb, IsoPlayer player) throws Exception {
        ChatElement chat = new ChatElement((ChatElementOwner) player, 5, "player");
        for (int step = 0; step < 40; step++) {
            if (step % 6 == 0 && step < 30) {
                String s = TEXTS[(step / 6 * 4 + 2) % TEXTS.length];
                chat.addChatLine(s, 0.6F, 0.7F, 0.9F, step % 12 == 0 ? UIFont.Dialogue : UIFont.Medium, 30.0F, "default", true, true, true, true, true, false);
            }
            // ChatElement.update without the wall clock: updateChatLines and updateHistory
            for (String m : new String[]{"updateChatLines", "updateHistory"}) {
                java.lang.reflect.Method u = ChatElement.class.getDeclaredMethod(m);
                u.setAccessible(true);
                u.invoke(chat);
            }
            sb.append("CHAT ").append(step).append(' ').append(chat.IsSpeaking()).append(' ').append(chat.getHasChatToDisplay()).append('\n');
            if (step % 3 == 0) {
                draw(sb, () -> {
                    chat.renderBatched(0, 640, 360);
                    ChatElement.RenderBatch(0);
                });
            }
        }
    }

    static void bar(StringBuilder sb, IsoPlayer player) throws Exception {
        float[] values = {1.0F, 0.0F, 0.25F, 0.5F, 0.999F, 1.0F, 1.0F, 1.0F, Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY, 1.0F, 1.0F, 1.0F};
        for (int size = 1; size <= 4; size++) {
            Core.getInstance().setOptionActionProgressBarSize(size);
            ActionProgressBar bar = new ActionProgressBar(0, 0);
            bar.setValue(1.0F);
            bar.setVisible(false);
            for (int i = 0; i < values.length; i++) {
                if (values[i] == Float.POSITIVE_INFINITY)
                    LuaLoadEnvProbe.setField(bar, ActionProgressBar.class, "animationProgress", 0.3F * (i - 7));
                bar.setValue(values[i]);
                LuaLoadEnvProbe.setField(player, zombie.iso.IsoMovingObject.class, "x", 10800.25F + i * 0.37F);
                LuaLoadEnvProbe.setField(player, zombie.iso.IsoMovingObject.class, "z", (float) (i % 3));
                bar.update(0);
                sb.append("BAR ").append(size).append(' ').append(i).append(' ').append(bar.isVisible()).append(' ').append(bar.delayHide)
                    .append(' ').append(bar.getX()).append(' ').append(bar.getY()).append('\n');
                draw(sb, bar::render);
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
        LuaGameProbe.step("overhead text", () -> {
            for (String p : PICTURES) {
                Texture t = Texture.getSharedTexture(p);
                if (t == null) sb.append("NO PICTURE ").append(p).append('\n');
                else load(t);
            }
            java.lang.reflect.Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            sun.misc.Unsafe unsafe = (sun.misc.Unsafe) uf.get(null);
            IsoPlayer player = (IsoPlayer) unsafe.allocateInstance(IsoPlayer.class);
            LuaLoadEnvProbe.setField(player, zombie.characters.IsoGameCharacter.class, "characterTraits", new zombie.characters.traits.CharacterTraits());
            LuaLoadEnvProbe.setField(player, zombie.iso.IsoMovingObject.class, "x", 10800.25F);
            LuaLoadEnvProbe.setField(player, zombie.iso.IsoMovingObject.class, "y", 9700.5F);
            IsoPlayer.players[0] = player;
            IsoPlayer.numPlayers = 1;
            IsoPlayer.setInstance(player);
            // the multiplier of a frame at 30 FPS
            zombie.GameTime.getInstance().setMultiplier(1.0F);
            sb.append("MULTIPLIER ").append(b(zombie.GameTime.getInstance().getMultiplier())).append('\n');
            IsoCamera.cameras[0].offX = 69000.75F;
            IsoCamera.cameras[0].offY = 655600.5F;
            texts(sb);
            chat(sb, player);
            bar(sb, player);
        });
        out.print(sb);
        out.flush();
        Runtime.getRuntime().halt(0);
    }
}
