import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.TreeMap;
import zombie.characters.IsoPlayer;
import zombie.chat.ChatBase;
import zombie.chat.ChatManager;
import zombie.chat.ChatSettings;
import zombie.chat.ChatUtility;
import zombie.core.Color;
import zombie.core.textures.Texture;

/**
 * chatinit: ChatUtility.InitAllowedChatIcons over the textures the save's items and args[3]'s names brought in,
 * ChatManager.init(true, player), and the lines of args[2] through ChatUtility's two parsers.
 */
public final class ChatInitProbe {
    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable failure) {
            failure.printStackTrace(System.err);
            System.exit(1);
        }
    }

    static Object get(Class<?> c, Object o, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void run(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        IsoPlayer player = ForageInitProbe.setup(args);
        IsoPlayer.setInstance(player);
        StringBuilder out = new StringBuilder("== chat\n");
        // GameWindow.enter's setTexturePackLookup: what the item scripts and the Lua brought in is forgotten
        Texture.onTexturePacksChanged();
        for (String name : args[3].split(","))
            out.append("TEXTURE ").append(name).append(' ').append(Texture.getSharedTexture(name) != null).append('\n');
        ChatUtility.InitAllowedChatIcons();
        for (String map : new String[] {"allowedChatIcons", "allowedChatIconsFull"})
            for (var e : new TreeMap<>((HashMap<String, String>) get(ChatUtility.class, null, map)).entrySet())
                out.append(map).append(' ').append(e.getKey()).append(" = ").append(e.getValue()).append('\n');
        ChatManager m = ChatManager.getInstance();
        m.init(true, player);
        out.append("MANAGER ").append(m.isSinglePlayerMode()).append(' ').append(m.isWorking()).append(' ')
            .append(get(ChatManager.class, m, "myNickname")).append(' ')
            .append(get(Class.forName("zombie.chat.defaultChats.RangeBasedChat"), null, "currentPlayerName")).append('\n');
        for (String name : new String[] {"generalChat", "sayChat", "shoutChat", "factionChat", "safehouseChat", "radioChat",
                "adminChat", "serverChat"}) {
            ChatBase c = (ChatBase) get(ChatManager.class, m, name);
            out.append("CHAT ").append(name);
            if (c == null) {
                out.append(" null\n");
                continue;
            }
            ChatSettings s = (ChatSettings) get(ChatBase.class, c, "settings");
            Color k = s.getFontColor();
            out.append(' ').append(c.getID()).append(' ').append(c.getTitleID()).append(' ').append(c.getMode());
            for (String f : new String[] {"unique", "font", "fontSize", "bold", "allowImages", "allowChatIcons", "allowColors",
                    "allowFonts", "allowBbcode", "equalizeLineHeights", "showAuthor", "showTimestamp", "showChatTitle",
                    "useOnlyActiveTab", "range"})
                out.append(' ').append(get(ChatSettings.class, s, f));
            out.append(' ').append(s.getZombieAttractionRange());
            out.append(' ').append(k.r).append(' ').append(k.g).append(' ').append(k.b).append(' ').append(k.a);
            Class<?> ranged = Class.forName("zombie.chat.defaultChats.RangeBasedChat");
            out.append(' ').append(ranged.isInstance(c) ? get(ranged, c, "customTag") : null).append('\n');
        }
        for (String line : Files.readAllLines(Path.of(args[2]))) {
            out.append("BUBBLE ").append(ChatUtility.parseStringForChatBubble(line)).append('\n');
            out.append("LOG ").append(ChatUtility.parseStringForChatLog(line)).append('\n');
        }
        result.write(out.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8));
        result.flush();
        Runtime.getRuntime().halt(0);
    }
}
