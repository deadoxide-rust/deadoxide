import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.TreeSet;
import zombie.ZomboidFileSystem;
import zombie.iso.IsoLot;
import zombie.iso.IsoMetaCell;
import zombie.iso.IsoMetaGrid;
import zombie.iso.IsoWorld;
import zombie.iso.LotHeader;
import zombie.iso.MapFiles;
import zombie.iso.sprite.IsoSpriteManager;

// The tile names of one map's lot headers against the sprites the game can place (the "tile names found" measure).
// The vanilla tile definitions are loaded as TileDefsProbe loads them (IsoWorld.init's sequence), every .lotheader of
// the map folder is read as LotHeadersProbe reads it (MetaGridLoaderThread.loadCell), and every distinct name of the
// headers' tilesUsed is looked up in IsoSpriteManager.namedMap, which is what IsoCell.PlaceLot does with it (a name not
// there is logged "Missing tile definition" and not placed). Prints the sorted names with 1/0, then the totals.
// Run from the game root: TileNamesProbe "Muldraugh, KY"
public class TileNamesProbe {
    static Method m(String name, Class<?>... a) throws Exception {
        Method x = IsoWorld.class.getDeclaredMethod(name, a);
        x.setAccessible(true);
        return x;
    }

    static void set(Object o, String name, Object v) throws Exception {
        Field x = o.getClass().getDeclaredField(name);
        x.setAccessible(true);
        x.set(o, v);
    }

    public static void main(String[] args) throws Exception {
        java.io.PrintStream out = new java.io.PrintStream(new java.io.BufferedOutputStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), 1 << 20), false, "UTF-8");
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir("/tmp/pz-tilenames-probe");
        ZomboidFileSystem.instance.init();
        zombie.network.GameServer.server = true;
        // 42.23: RandStandard builds its generator in its constructor (no init())
        IsoWorld w;
        try {
            w = new IsoWorld();
        } catch (Throwable t) {
            System.err.println("PROBE ctor-failed " + t);
            Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
            uf.setAccessible(true);
            w = (IsoWorld) ((sun.misc.Unsafe) uf.get(null)).allocateInstance(IsoWorld.class);
        }
        IsoSpriteManager sm = IsoSpriteManager.instance;
        String[] files = {"tile_definitions/newtiledefinitions.tiles", "tile_definitions/tiledefinitions_erosion.tiles", "tile_definitions/tiledefinitions_overlays.tiles",
            "tile_definitions/tiledefinitions_b42chunkcaching.tiles", "tile_definitions/tiledefinitions_noiseworks.patch.tiles", "tile_definitions/jumbo_trees_big.tiles", "tile_definitions/jumbo_trees.tiles"};
        int[] nums = {1, 2, 4, 5, -1, 6, 8};
        Method strings = m("LoadTileDefinitionsPropertyStrings", IsoSpriteManager.class, String.class, int.class);
        Method load = m("LoadTileDefinitions", IsoSpriteManager.class, String.class, int.class);
        for (int i = 0; i < files.length; i++) strings.invoke(w, sm, ZomboidFileSystem.instance.getMediaPath(files[i]), nums[i]);
        m("SetCustomPropertyValues").invoke(w);
        m("GenerateTilePropertyLookupTables").invoke(w);
        for (int i = 0; i < files.length; i++) load.invoke(w, sm, ZomboidFileSystem.instance.getMediaPath(files[i]), nums[i]);
        m("registerFakeJumboTree", IsoSpriteManager.class, int.class).invoke(w, sm, 7);

        String dir = args[0];
        String path = ZomboidFileSystem.instance.getDirectoryString("media/maps/" + dir + "/");
        java.io.File file = new java.io.File(path);
        MapFiles mf = new MapFiles(dir, path, file.getAbsolutePath(), 0);
        IsoLot.MapFiles.add(mf);
        if (!mf.load()) throw new RuntimeException("MapFiles.load false");
        mf.postLoad();
        w.setZombieVoronois(new ArrayList<>());
        IsoMetaGrid grid = w.getMetaGrid();
        grid.minX = mf.minX; grid.minY = mf.minY; grid.maxX = mf.maxX; grid.maxY = mf.maxY;
        set(grid, "grid", new IsoMetaCell[mf.maxX - mf.minX + 1][mf.maxY - mf.minY + 1]);
        set(grid, "width", mf.maxX - mf.minX + 1);
        set(grid, "height", mf.maxY - mf.minY + 1);
        Class<?> tc = Class.forName("zombie.iso.IsoMetaGrid$MetaGridLoaderThread");
        Constructor<?> ctor = tc.getDeclaredConstructor(IsoMetaGrid.class, int.class);
        ctor.setAccessible(true);
        Object thread = ctor.newInstance(grid, mf.minY);
        Method loadCell = tc.getDeclaredMethod("loadCell", MapFiles.class, int.class, int.class);
        loadCell.setAccessible(true);
        TreeSet<String> used = new TreeSet<>();
        int headers = 0;
        for (int x = mf.minX; x <= mf.maxX; x++) {
            for (int y = mf.minY; y <= mf.maxY; y++) {
                if (!mf.hasCell(x, y)) continue;
                loadCell.invoke(thread, mf, x, y);
                LotHeader h = mf.getLotHeader(x, y);
                used.addAll(h.tilesUsed);
                headers++;
            }
        }
        int found = 0;
        StringBuilder sb = new StringBuilder();
        for (String t : used) {
            boolean f = sm.namedMap.containsKey(t);
            if (f) found++;
            sb.append(f ? "1 " : "0 ").append(t).append('\n');
        }
        sb.append("headers ").append(headers).append(" distinct ").append(used.size()).append(" found ").append(found)
          .append(" missing ").append(used.size() - found).append(" sprites ").append(sm.namedMap.size()).append('\n');
        out.print(sb);
        out.flush();
    }
}
