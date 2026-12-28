import java.io.File;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.Locale;
import org.joml.Matrix4f;
import zombie.ui.UIManager;
import zombie.worldMap.ImagePyramid;
import zombie.worldMap.UIWorldMap;
import zombie.worldMap.UIWorldMapV3;
import zombie.worldMap.WorldMapImages;
import zombie.worldMap.WorldMapRenderer;

/** Oracle probe (tools/oracle.sh worldmapview): the spawn selection screen's map on the ORIGINAL classes, headless.
 * A UIWorldMap set up as MapSpawnSelectImage does (its booleans, addImagePyramid of Muldraugh's
 * spawnSelectImagePyramid.zip, setBoundsInSquares to the pyramid's size, resetView, centerOn + setZoom of a region's
 * zoomX/Y/S), then zoomAt, centerOn, transitionTo's end state and the zoom animation of updateView with a fixed
 * UIManager.uiRenderIntervalMS. Printed per step: the view (zoom, centre, base/max zoom, world scale), UI <-> world
 * conversions of fixed points, the pyramid level (getZoom of getZoomAdjustedForPyramidScale), its metres per tile and
 * the tiles WorldMapRenderer.Drawer.calcVisiblePyramidTiles rasterizes (the Drawer's fields are set as Drawer.init
 * sets them; init itself also lays out symbols and streets, which a headless probe has none of). Floats as raw bits;
 * the adjusted zoom as the float getZoom reads (its double differs in the last bit from fdlibm's log/pow for some views:
 * HotSpot's x86-64 libm intrinsics, see docs/COMPATIBILITY.md `fdlibm`).
 * Compared with `pz-dump worldmapview`. */
public class WorldMapViewProbe {
    static final StringBuilder out = new StringBuilder();

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static Object get(Object o, String name) throws Exception {
        Class<?> c = o.getClass();
        while (c != null) {
            try {
                Field fl = c.getDeclaredField(name);
                fl.setAccessible(true);
                return fl.get(o);
            } catch (NoSuchFieldException e) {
                c = c.getSuperclass();
            }
        }
        throw new NoSuchFieldException(name);
    }

    static void set(Object o, String name, Object v) throws Exception {
        Class<?> c = o.getClass();
        while (c != null) {
            try {
                Field fl = c.getDeclaredField(name);
                fl.setAccessible(true);
                fl.set(o, v);
                return;
            } catch (NoSuchFieldException e) {
                c = c.getSuperclass();
            }
        }
        throw new NoSuchFieldException(name);
    }

    static Object call(Object o, String name, Class<?>[] types, Object... args) throws Exception {
        Method m = o.getClass().getDeclaredMethod(name, types);
        m.setAccessible(true);
        return m.invoke(o, args);
    }

    static void view(String step, UIWorldMap ui, WorldMapRenderer r, WorldMapImages images) throws Exception {
        UIWorldMapV3 api = ui.getAPIv3();
        out.append(String.format(Locale.ROOT, "VIEW %s zoom=%d zoomF=%s disp=%s cx=%s cy=%s base=%s max=%s ws=%s api=%s,%s,%s,%s%n",
            step, r.getZoom(), f(r.getZoomF()), f(r.getDisplayZoomF()), f(r.getCenterWorldX()), f(r.getCenterWorldY()),
            f(r.getBaseZoom()), f(r.getMaxZoom()), f(r.getWorldScale(r.getDisplayZoomF())), f(api.getZoomF()),
            f(api.getWorldScale()), f(api.getCenterWorldX()), f(api.getCenterWorldY())));
        int w = r.getWidth();
        int h = r.getHeight();
        float[][] pts = {{0, 0}, {w, 0}, {w, h}, {0, h}, {w / 2.0F, h / 2.0F}, {17.5F, 301.25F}};
        StringBuilder sb = new StringBuilder("UI2W " + step);
        for (float[] p : pts) {
            sb.append(' ').append(f(api.uiToWorldX(p[0], p[1]))).append(',').append(f(api.uiToWorldY(p[0], p[1])));
        }
        out.append(sb).append('\n');
        float[][] wpts = {{0, 0}, {11181, 9725}, {8446, 11556}, {19800, 16085}, {r.getCenterWorldX() + 33.3F, r.getCenterWorldY() - 7.7F}};
        sb = new StringBuilder("W2UI " + step);
        for (float[] p : wpts) {
            sb.append(' ').append(f(api.worldToUIX(p[0], p[1]))).append(',').append(f(api.worldToUIY(p[0], p[1])));
        }
        out.append(sb).append('\n');
        // WorldMapRenderer.render -> Drawer.init (the fields renderImagePyramid reads) -> renderImagePyramid's tiles
        Class<?> dc = Class.forName("zombie.worldMap.WorldMapRenderer$Drawer");
        Constructor<?> ctor = dc.getDeclaredConstructor();
        ctor.setAccessible(true);
        Object drawer = ctor.newInstance();
        set(drawer, "renderer", r);
        set(drawer, "worldMap", ui.getWorldMap());
        set(drawer, "x", r.getAbsoluteX());
        set(drawer, "y", r.getAbsoluteY());
        set(drawer, "width", w);
        set(drawer, "height", h);
        set(drawer, "centerWorldX", r.getCenterWorldX());
        set(drawer, "centerWorldY", r.getCenterWorldY());
        set(drawer, "zoomF", r.getDisplayZoomF());
        set(drawer, "zoom", (int) r.getDisplayZoomF());
        float worldScale = r.getWorldScale(r.getDisplayZoomF());
        set(drawer, "worldScale", worldScale);
        set(drawer, "renderOriginX", (ui.getWorldMap().getMinXInSquares() - r.getCenterWorldX()) * worldScale);
        set(drawer, "renderOriginY", (ui.getWorldMap().getMinYInSquares() - r.getCenterWorldY()) * worldScale);
        ((Matrix4f) get(drawer, "projection")).set(r.getProjectionMatrix());
        ((Matrix4f) get(drawer, "modelView")).set(r.getModelViewMatrix());
        ((Matrix4f) get(drawer, "modelViewProjection")).set(r.getModelViewProjectionMatrix());
        double adj = (Double) call(drawer, "getZoomAdjustedForPyramidScale", new Class<?>[] {float.class, WorldMapImages.class},
            r.getDisplayZoomF(), images);
        int ptz = images.getZoom((float) adj);
        ImagePyramid pyramid = images.getPyramid();
        call(drawer, "calcVisiblePyramidTiles", new Class<?>[] {WorldMapImages.class, int.class}, images, ptz);
        gnu.trove.list.array.TIntArrayList xy = (gnu.trove.list.array.TIntArrayList) get(drawer, "rasterizePyramidXy");
        int[] bounds = (int[]) get(drawer, "rasterizeTileBounds");
        out.append(String.format(Locale.ROOT, "PTZ %s adj=%s ptz=%d mpt=%s n=%d bounds=%d,%d,%d,%d min=%s,%s max=%s,%s%n", step, f((float) adj), ptz,
            d(pyramid.calculateMetersPerTile(ptz)), xy.size() / 2, bounds[0], bounds[1], bounds[2], bounds[3],
            f((Float) get(drawer, "rasterizeMinTileX")), f((Float) get(drawer, "rasterizeMinTileY")),
            f((Float) get(drawer, "rasterizeMaxTileX")), f((Float) get(drawer, "rasterizeMaxTileY"))));
        sb = new StringBuilder("TILES " + step);
        for (int i = 0; i < xy.size() - 1; i += 2) {
            int x = xy.getQuick(i);
            int y = xy.getQuick(i + 1);
            sb.append(' ').append(x).append(',').append(y).append(pyramid.isValidTile(x, y, ptz) ? "" : "!");
        }
        out.append(sb).append('\n');
    }

    public static void main(String[] args) throws Exception {
        String zip = new File("media/maps/Muldraugh, KY/spawnSelectImagePyramid.zip").getAbsolutePath();
        WorldMapImages images = WorldMapImages.getOrCreateWithFileName(zip);
        ImagePyramid p = images.getPyramid();
        out.append(String.format(Locale.ROOT, "PYR bounds=%d,%d,%d,%d z=%d..%d res=%s clamp=%d,%d filter=%d,%d sq=%d,%d%n", p.getMinX(), p.getMinY(),
            p.getMaxX(), p.getMaxY(), p.getMinZ(), p.getMaxZ(), f(p.getResolution()), p.getClampS(), p.getClampT(), p.getMinFilter(),
            p.getMagFilter(), images.getWidthInSquares(), images.getHeightInSquares()));
        for (int z = -1; z <= 6; z++) {
            StringBuilder sb = new StringBuilder("Z " + z + " mpt=" + d(p.calculateMetersPerTile(z)) + " valid");
            for (int y = -1; y <= 34; y += 5) {
                for (int x = -1; x <= 41; x += 6) {
                    sb.append(p.isValidTile(x, y, z) ? '1' : '0');
                }
            }
            out.append(sb).append('\n');
        }
        for (float zf = 9.0F; zf <= 19.0F; zf += 0.25F) {
            out.append("GZ ").append(f(zf)).append(' ').append(images.getZoom(zf)).append('\n');
        }
        int[][] sizes = {{1265, 855}, {1000, 700}, {640, 900}, {2120, 1180}, {300, 200}};
        float[][] regions = {{11181, 9725, 13.5F}, {8446, 11556, 14.5F}, {0, 0, 0}};
        for (int[] size : sizes) {
            UIWorldMap ui = new UIWorldMap(null);
            ui.setX(37.0);
            ui.setY(112.0);
            ui.setWidth(size[0]);
            ui.setHeight(size[1]);
            UIWorldMapV3 api = ui.getAPIv3();
            api.setBoolean("ClampBaseZoomToPoint5", false);
            api.setBoolean("DebugInfo", false);
            api.setBoolean("ImagePyramid", true);
            api.setBoolean("InfiniteZoom", true);
            api.setBoolean("Isometric", false);
            WorldMapRenderer r = api.getRenderer();
            String s = size[0] + "x" + size[1];
            api.addImagePyramid(zip);
            out.append("ADDED " + s + " map=" + (r.getWorldMap() != null) + " images=" + api.getImagesCount() + "\n");
            api.setBoundsInSquares(0, 0, api.getImagePyramidWidthInSquares(zip), api.getImagePyramidHeightInSquares(zip));
            api.resetView();
            UIManager.uiRenderIntervalMS = 16L;
            r.updateView();
            view(s + ":reset", ui, r, images);
            for (float[] reg : regions) {
                if (reg[2] != 0.0F) {
                    api.centerOn(reg[0], reg[1]);
                    api.setZoom(reg[2]);
                } else {
                    api.resetView();
                }
                r.updateView();
                view(s + ":region" + (int) reg[0], ui, r, images);
            }
            api.zoomAt(size[0] * 0.3F, size[1] * 0.6F, -1.0F);
            for (int i = 0; i < 6; i++) {
                UIManager.uiRenderIntervalMS = 16L + 7L * i;
                r.updateView();
                view(s + ":zoomin" + i, ui, r, images);
            }
            api.zoomAt(size[0] * 0.8F, size[1] * 0.1F, 3.0F);
            for (int i = 0; i < 80; i++) {
                UIManager.uiRenderIntervalMS = 33L;
                r.updateView();
                if (i % 10 == 9) {
                    view(s + ":zoomout" + i, ui, r, images);
                }
            }
            api.zoomAt(5.0F, 5.0F, -40.0F);
            UIManager.uiRenderIntervalMS = 1000L;
            for (int i = 0; i < 20; i++) {
                r.updateView();
            }
            view(s + ":deep", ui, r, images);
            api.centerOn(-500.0F, 30000.0F);
            r.updateView();
            view(s + ":outside", ui, r, images);
            // transitionTo: the end state (its timing reads the wall clock)
            api.transitionTo(9000.5F, 7000.25F, 15.75F);
            set(r, "transitionToStartMs", 0L);
            r.updateView();
            view(s + ":transition", ui, r, images);
            // the 175 ms slerp between the flat and the isometric view, at chosen ages: again when the clock moved on
            for (int isometric = 1; isometric >= 0; isometric--) {
                api.setBoolean("Isometric", isometric == 1);
                r.updateView();
                for (long age : new long[] {0L, 40L, 90L, 150L, 175L}) {
                    long now;
                    do {
                        now = System.currentTimeMillis();
                        set(r, "viewChangeTime", now - age);
                        r.updateView();
                    } while (System.currentTimeMillis() != now);
                    view(s + ":isometric" + isometric + ":" + age, ui, r, images);
                }
                set(r, "viewChangeTime", 0L);
            }
        }
        System.out.print(out);
    }
}
