import java.io.File;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import zombie.GameWindow;
import zombie.ZomboidFileSystem;
import zombie.core.Core;
import zombie.ui.TextManager;
import zombie.ui.UIManager;
import zombie.worldMap.UIWorldMap;
import zombie.worldMap.UIWorldMapV3;
import zombie.worldMap.WorldMapRenderer;
import zombie.worldMap.streets.StreetRenderData;
import zombie.worldMap.streets.WorldMapStreet;
import zombie.worldMap.streets.WorldMapStreets;

/** Oracle probe (tools/oracle.sh mapstreets): the streets of Muldraugh's streets.xml on the ORIGINAL classes,
 * headless. Printed: every street of the file (name, width, points, length, bounds); the combined streets after
 * checkForEdits (splits, intersections, connected streets); then for several views of a UIWorldMap the streets on
 * screen, pickStreet over a grid of UI points, and StreetRenderData.init's glyphs, outline lines and highlight
 * triangles of the street under the mouse. Floats as raw bits. Compared with `pz-dump mapstreets`.
 * Args: <scratch cache dir>; run from the game root. */
public class MapStreetsProbe {
    static final StringBuilder out = new StringBuilder();

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static Object get(Object o, String name) throws Exception {
        for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) {
            try {
                Field fl = c.getDeclaredField(name);
                fl.setAccessible(true);
                return fl.get(o);
            } catch (NoSuchFieldException e) {
            }
        }
        throw new NoSuchFieldException(name);
    }

    static Object call(Object o, String name, Class<?>[] types, Object... args) throws Exception {
        Method m = o.getClass().getDeclaredMethod(name, types);
        m.setAccessible(true);
        return m.invoke(o, args);
    }

    static String point(Object xy) {
        double[] p = (double[]) xy;
        return f((float) p[0]) + "," + f((float) p[1]);
    }

    public static void main(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir(args[0]);
        ZomboidFileSystem.instance.init();
        zombie.vehicles.Clipper.init();
        GameWindow.gameThreadExited = true; // TextManager.Init ends by queueing an SDF shader for the render thread
        Core.height = 720;
        Core.getInstance().setOptionFontSize(1);
        TextManager.instance.Init();

        String rel = "media/maps/Muldraugh, KY/streets.xml";
        WorldMapStreets data = WorldMapStreets.getOrCreateData(rel, new File(rel).getAbsolutePath());
        out.append("STREETS ").append(data.getStreetCount()).append('\n');
        for (int i = 0; i < data.getStreetCount(); i++) {
            WorldMapStreet s = data.getStreetByIndex(i);
            out.append("S ").append(i).append(' ').append(s.getUntranslatedText()).append(" w=").append(s.getWidth())
                .append(" n=").append(s.getNumPoints()).append(" len=").append(f(s.getPoints().calculateLength()))
                .append(" b=").append(f(s.getMinX())).append(',').append(f(s.getMinY())).append(',')
                .append(f(s.getMaxX())).append(',').append(f(s.getMaxY())).append('\n');
        }

        String zip = new File("media/maps/Muldraugh, KY/spawnSelectImagePyramid.zip").getAbsolutePath();
        UIWorldMap ui = new UIWorldMap(null);
        ui.setX(0.0);
        ui.setY(0.0);
        ui.setWidth(1280.0);
        ui.setHeight(800.0);
        UIWorldMapV3 api = ui.getAPIv3();
        api.setBoolean("ImagePyramid", true);
        api.setBoolean("Isometric", false);
        api.addImagePyramid(zip);
        api.setBoundsInSquares(0, 0, api.getImagePyramidWidthInSquares(zip), api.getImagePyramidHeightInSquares(zip));
        api.resetView();

        ArrayList<WorldMapStreets> list = (ArrayList<WorldMapStreets>) get(ui.getWorldMap(), "streetData");
        WorldMapStreets combined = (WorldMapStreets) get(ui.getWorldMap(), "combinedStreets");
        list.add(data);
        combined.combine(data);
        combined.checkForEdits();
        out.append("COMBINED ").append(combined.getStreetCount()).append('\n');
        ArrayList<WorldMapStreet> streets = new ArrayList<>(combined.getStreets());
        for (int i = 0; i < streets.size(); i++) {
            WorldMapStreet s = streets.get(i);
            out.append("C ").append(i).append(' ').append(s.getUntranslatedText()).append(" n=").append(s.getNumPoints())
                .append(" splits=").append(((ArrayList<?>) get(s, "splitStreets")).size())
                .append(" ends=").append(streets.indexOf(get(s, "connectedToStart"))).append(',')
                .append(streets.indexOf(get(s, "connectedToEnd"))).append(" x=");
            for (Object x : s.getIntersections()) {
                out.append(streets.indexOf(get(x, "street"))).append(':').append(get(x, "segment")).append(':')
                    .append(f((float) get(x, "worldX"))).append(':').append(f((float) get(x, "worldY"))).append(':')
                    .append(f((float) get(x, "distanceFromStart"))).append(' ');
            }
            out.append('\n');
        }

        Object v1 = api.getStreetsAPI();
        WorldMapRenderer r = api.getRenderer();
        float[][] views = {{10600, 9800, 14.0F, 0, 0}, {10600, 9800, 16.0F, 0, 0}, {8100, 11500, 17.5F, 1, 0},
            {10600, 9800, 15.0F, 0, 1}, {12000, 6900, 13.5F, 1, 1}};
        Field changed = WorldMapRenderer.class.getDeclaredField("viewChangeTime");
        changed.setAccessible(true);
        for (float[] view : views) {
            api.setBoolean("Isometric", view[3] != 0);
            api.setBoolean("OutlineStreets", view[4] != 0);
            api.centerOn(view[0], view[1]);
            api.setZoom(view[2]);
            UIManager.uiRenderIntervalMS = 1000L;
            for (int i = 0; i < 4; i++) {
                r.updateView();
                changed.setLong(r, 0L); // the 175 ms slerp to the new view reads the wall clock: end it
            }
            out.append("VIEW ").append((int) view[0]).append(' ').append(f(view[2])).append(" ws=")
                .append(f(api.getWorldScale())).append('\n');
            Object picked = null;
            StringBuilder sb = new StringBuilder("PICK");
            for (int y = 40; y < 800; y += 60) {
                for (int x = 40; x < 1280; x += 60) {
                    Object street = combined.pickStreet(ui, x, y, 20.0F, false);
                    sb.append(' ').append(street == null ? -1 : streets.indexOf(street));
                    if (picked == null) {
                        picked = street;
                    }
                }
            }
            out.append(sb).append('\n');
            Class<?> sv = Class.forName("zombie.worldMap.streets.WorldMapStreetV1");
            Object streetV1 = picked == null ? null
                : call(v1, "getStreetV1", new Class<?>[] {WorldMapStreet.class}, picked);
            call(v1, "setMouseOverStreet", new Class<?>[] {sv, float.class, float.class}, streetV1, view[0], view[1]);
            StreetRenderData rd = new StreetRenderData();
            rd.init(ui, r);
            ArrayList<?> chars = (ArrayList<?>) get(rd, "characters");
            out.append("CHARS ").append(chars.size()).append('\n');
            for (Object c : chars) {
                out.append("G ").append((int) get(get(c, "charDef"), "id"))
                    .append(' ').append(point(get(c, "leftTop"))).append(' ').append(point(get(c, "rightTop")))
                    .append(' ').append(point(get(c, "rightBottom"))).append(' ').append(point(get(c, "leftBottom")))
                    .append(" t=").append(f((float) get(c, "sdfThreshold"))).append(" a=").append(f((float) get(c, "a")))
                    .append(" o=").append(f((float) get(c, "outlineThickness"))).append(',')
                    .append(f((float) get(c, "outlineA"))).append('\n');
            }
            line(out, "LINES", (gnu.trove.list.array.TFloatArrayList) get(rd, "lines"), 9, false);
            line(out, "TRIS", (gnu.trove.list.array.TFloatArrayList) get(rd, "triangles"), 6, true);
        }
        result.print(out);
        result.flush();
        System.exit(0);
    }

    /** The list in records of `size` floats; `sorted` for the highlight, whose street order is by identity hash. */
    static void line(StringBuilder out, String name, gnu.trove.list.array.TFloatArrayList v, int size, boolean sorted) {
        ArrayList<String> records = new ArrayList<>();
        for (int i = 0; i + size <= v.size(); i += size) {
            StringBuilder sb = new StringBuilder();
            for (int j = 0; j < size; j++) {
                sb.append(' ').append(f(v.get(i + j)));
            }
            records.add(sb.toString());
        }
        if (sorted) {
            Collections.sort(records);
        }
        out.append(name).append(' ').append(records.size()).append('\n');
        for (String s : records) {
            out.append(s).append('\n');
        }
    }
}
