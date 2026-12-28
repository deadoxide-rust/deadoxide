import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import zombie.GameWindow;
import zombie.ZomboidFileSystem;
import zombie.core.Core;
import zombie.core.Language;
import zombie.core.Translator;
import zombie.ui.TextManager;
import zombie.ui.UIManager;
import zombie.worldMap.UIWorldMap;
import zombie.worldMap.UIWorldMapV3;
import zombie.worldMap.symbols.WorldMapSymbols;

/** Oracle probe (tools/oracle.sh mapsymbols): the world map's text and texture symbols on the ORIGINAL classes,
 * headless: text layouts, the layout pass with its collisions, display scales and sizes, hit tests at several zooms,
 * with and without Isometric and MiniMapSymbols, and the save bytes. Floats as raw bits.
 * Compared with `pz-dump mapsymbols`. */
public class MapSymbolsProbe {
    static final StringBuilder out = new StringBuilder();

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static Method method(Class<?> c, String name, int params) throws Exception {
        for (; c != null; c = c.getSuperclass())
            for (Method m : c.getDeclaredMethods())
                if (m.getName().equals(name) && m.getParameterCount() == params) {
                    m.setAccessible(true);
                    return m;
                }
        throw new NoSuchMethodException(name);
    }

    static Object call(Object o, String name, Object... args) throws Exception {
        // getDisplayScale, widthScaled... have an overload with the renderer's Drawer
        for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass())
            for (Method m : c.getDeclaredMethods()) {
                Class<?>[] p = m.getParameterTypes();
                boolean fits = m.getName().equals(name) && p.length == args.length;
                for (int i = 0; fits && i < p.length; i++) fits = p[i].isPrimitive() || p[i].isInstance(args[i]);
                if (fits) {
                    m.setAccessible(true);
                    return m.invoke(o, args);
                }
            }
        throw new NoSuchMethodException(name);
    }

    static Field field(Class<?> c, String name) throws Exception {
        for (; c != null; c = c.getSuperclass()) {
            try {
                Field fl = c.getDeclaredField(name);
                fl.setAccessible(true);
                return fl;
            } catch (NoSuchFieldException e) {
                // the superclass
            }
        }
        throw new NoSuchFieldException(name);
    }

    static Object get(Object o, String name) throws Exception {
        return field(o.getClass(), name).get(o);
    }

    static final String[] TEXTS = {
        "", "a", "Muldraugh", "two words", "line one\nline two is longer", "\n\nx", "trailing\n",
        "[img=media/ui/x.png] bold <b>text</b>", "  spaced  out  ", "Ação à côté",
    };

    public static void main(String[] args) throws Exception {
        java.io.PrintStream stdout = System.out;
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir(args[0]);
        ZomboidFileSystem.instance.init();
        zombie.core.Languages.instance.init();
        Translator.setLanguage(zombie.core.Languages.instance.getByName("EN"));
        Core.height = 720;
        Core.getInstance().setOptionFontSize(1);
        GameWindow.gameThreadExited = true;
        TextManager.instance.Init();

        UIWorldMap ui = new UIWorldMap(null);
        ui.setWidth(1000.0);
        ui.setHeight(700.0);
        UIWorldMapV3 api = ui.getAPIv3();
        api.setBoolean("InfiniteZoom", true);
        api.setBoundsInSquares(0, 0, 19800, 16200);
        api.resetView();
        UIManager.uiRenderIntervalMS = 16L;
        api.getRenderer().updateView();
        // Texture.getErrorTexture, without the pixels it uploads
        field(zombie.core.textures.Texture.class, "errorTexture").set(null, new zombie.core.textures.Texture());
        WorldMapSymbols symbols = new WorldMapSymbols();
        field(UIWorldMap.class, "symbols").set(ui, symbols);
        for (int i = 0; i < TEXTS.length; i++) {
            symbols.addUntranslatedText(TEXTS[i], i % 2 == 0 ? "text-note" : "nowhere", 10000.0F + i * 40.0F,
                9000.0F + (i % 3) * 15.0F, 0.5F, 0.25F, 1.0F, 1.0F);
        }
        symbols.addTexture("nothing", 10005.0F, 9003.0F, 1.0F, 1.0F, 1.0F, 1.0F);
        symbols.addTexture("nothing", 10900.0F, 9500.0F, 0.0F, 0.0F, 0.0F, 1.0F);
        Object rotated = symbols.getSymbolByIndex(2);
        call(rotated, "setRotation", 37.5F);
        call(rotated, "setAnchor", 0.5F, 0.5F);
        Object perspective = symbols.getSymbolByIndex(4);
        call(perspective, "setMatchPerspective", true);
        call(perspective, "setRotation", -20.0F);
        Object fixed = symbols.getSymbolByIndex(7);
        call(fixed, "setApplyZoom", false);
        call(fixed, "setScale", 1.5F);
        int count = symbols.getSymbolCount();

        float[] zooms = {12.0F, 14.0F, 15.5F, 17.0F, 18.5F};
        for (int iso = 0; iso < 2; iso++) {
            for (int mini = 0; mini < 2; mini++) {
                for (float zoom : zooms) {
                    api.setBoolean("Isometric", iso == 1);
                    api.setBoolean("MiniMapSymbols", mini == 1);
                    api.centerOn(10200.0F, 9100.0F);
                    api.setZoom(zoom);
                    // the 175 ms slerp to the isometric view reads the wall clock: the option is seen first, then it ends
                    field(zombie.worldMap.WorldMapRenderer.class, "isIsometric").setBoolean(api.getRenderer(), iso == 1);
                    api.getRenderer().updateView();
                    ui.checkSymbolsLayout();
                    Object data = ui.getSymbolsLayoutData();
                    out.append("VIEW ").append(iso).append(' ').append(mini).append(' ').append(f(zoom)).append(" ws=")
                        .append(f((Float) get(data, "worldScale"))).append('\n');
                    for (int i = 0; i < count; i++) {
                        Object s = symbols.getSymbolByIndex(i);
                        Object layout = call(data, "getLayout", s);
                        out.append("S ").append(i).append(' ').append(f((Float) get(layout, "x"))).append(' ')
                            .append(f((Float) get(layout, "y"))).append(' ').append((Boolean) get(layout, "collided"))
                            .append(" scale=").append(f((Float) call(s, "getDisplayScale", ui)))
                            .append(" w=").append(f((Float) call(s, "widthScaled", ui)))
                            .append(" h=").append(f((Float) call(s, "heightScaled", ui)))
                            .append(" visible=").append(call(s, "isVisible", ui));
                        Object text = i < TEXTS.length ? get(layout, "textLayout") : null;
                        if (text != null) {
                            out.append(" lines=").append(get(text, "numLines")).append(" max=")
                                .append(get(text, "maxLineLength"));
                        }
                        out.append('\n');
                    }
                    out.append("HIT");
                    for (int y = 200; y <= 500; y += 20) {
                        for (int x = 250; x <= 750; x += 25) {
                            out.append(' ').append(call(symbols, "hitTest", ui, (float) x, (float) y));
                        }
                    }
                    out.append('\n');
                }
            }
        }
        ByteBuffer bb = ByteBuffer.allocate(65536);
        symbols.save(bb);
        out.append("SAVE ");
        for (int i = 0; i < bb.position(); i++) {
            out.append(String.format("%02x", bb.get(i) & 255));
        }
        out.append('\n');
        stdout.write(out.toString().getBytes("UTF-8"));
        stdout.flush();
        System.exit(0);
    }
}
