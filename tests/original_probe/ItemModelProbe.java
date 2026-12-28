import java.io.PrintStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.TreeMap;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import zombie.asset.Asset;
import zombie.core.skinnedmodel.ModelManager;
import zombie.core.skinnedmodel.model.ItemModelRenderer;
import zombie.core.skinnedmodel.model.Model;
import zombie.core.skinnedmodel.model.ModelMesh;
import zombie.inventory.InventoryItem;
import zombie.inventory.InventoryItemFactory;
import zombie.inventory.types.Clothing;
import zombie.inventory.types.Food;
import zombie.inventory.types.HandWeapon;
import zombie.iso.CellLoader;
import zombie.iso.IsoChunk;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.scripting.ScriptManager;
import zombie.scripting.objects.Item;

// Inside the booted original (dedicated server): zombie.core.skinnedmodel.model.ItemModelRenderer.renderMain of every
// item type that has a model on the ground, as it is made and, for a food, cooked, burnt and rotten. The models are not
// read (that needs GL): ModelManager.modelMap answers every key with one ready model whose mesh has no transform, and
// the key it was asked for is what the item chose. Left out: clothing and whatever has a ClothingItem (its look is
// drawn at random) and fluid containers.
// Per case: type, state, the key, angle, tint, blood, cullFace, fluidLevel and `transform` column by column.
public class ItemModelProbe {
    static String asked;

    static final class Models extends HashMap<String, Model> {
        final Model model;
        Models(Model model) { this.model = model; }
        @Override
        public Model get(Object key) { asked = (String) key; return model; }
    }

    static <T extends Asset> T asset(Class<T> c) throws Exception {
        Field u = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        T a = c.cast(((sun.misc.Unsafe) u.get(null)).allocateInstance(c));
        var priv = Asset.class.getDeclaredField("priv");
        priv.setAccessible(true);
        var made = priv.getType().getDeclaredConstructors()[0];
        made.setAccessible(true);
        priv.set(a, made.getParameterCount() == 0 ? made.newInstance() : made.newInstance(a));
        BodyProbe.set(a, Asset.class, "isDefered", true);
        return a;
    }

    static String f(float v) { return Integer.toHexString(Float.floatToRawIntBits(v)); }

    static void one(PrintStream out, String state, InventoryItem item, IsoGridSquare sq) throws Exception {
        ItemModelRenderer r = new ItemModelRenderer();
        asked = null;
        var status = r.renderMain(item, sq, sq, sq.x + 0.5F, sq.y + 0.5F, sq.z, 0.0F, -1.0F, false);
        StringBuilder sb = new StringBuilder(item.getFullType() + " " + state + " " + status + " " + asked + " angle");
        for (float v : new float[]{r.angle.x, r.angle.y, r.angle.z}) sb.append(' ').append(f(v));
        sb.append(" tint");
        for (String n : new String[]{"tintR", "tintG", "tintB", "hue", "bloodLevel", "fluidLevel"}) sb.append(' ').append(f((Float) BodyProbe.g(r, n)));
        sb.append(" cull ").append(BodyProbe.g(r, "cullFace")).append(" xfrm");
        float[] m = ((Matrix4f) BodyProbe.g(r, "transform")).get(new float[16]);
        for (float v : m) sb.append(' ').append(f(v == 0.0F ? 0.0F : v));
        out.println(sb);
    }

    public static void main(String[] a) throws Exception {
        ServerHarness.run(a[0], out -> {
            ChunkContainersProbe.plainMetaGrid();
            var gp = IsoChunk.class.getDeclaredMethod("getFromPool");
            gp.setAccessible(true);
            ChunkLootProbe.seed(12345L);
            IsoChunk ch = (IsoChunk) gp.invoke(null);
            ch.wx = 1036; ch.wy = 1460;
            CellLoader.LoadCellBinaryChunk(IsoWorld.instance.currentCell, 1036, 1460, ch);
            ch.loaded = true;
            IsoGridSquare sq = null;
            for (int i = 0; i < 64 && sq == null; i++) {
                IsoGridSquare s = ch.getGridSquare(i / 8, i % 8, 0);
                if (s != null && s.getRoom() == null) sq = s;
            }
            ModelMesh mesh = asset(ModelMesh.class);
            BodyProbe.set(mesh, ModelMesh.class, "minXyz", new Vector3f());
            Model model = asset(Model.class);
            BodyProbe.set(model, Model.class, "mesh", mesh);
            BodyProbe.set(ModelManager.instance, ModelManager.class, "modelMap", new Models(model));
            var types = new TreeMap<String, Item>();
            for (Item i : ScriptManager.instance.getAllItems()) types.put(i.getFullName(), i);
            for (String type : types.keySet()) {
                // OnCreate draws the size of a fish, the colour of a toy, the picture of a certificate at random
                types.get(type).setLuaCreate(null);
                InventoryItem item = InventoryItemFactory.CreateItem(type);
                if (item == null || item instanceof Clothing || item.getClothingItem() != null || item.getFluidContainer() != null) continue;
                // the look by index is drawn at random when the item is made: the first of each
                if (item.getModelIndex() != -1) item.setModelIndex(0);
                item.worldXRotation = 10.0F;
                item.worldYRotation = 20.0F;
                item.worldZRotation = 30.0F;
                try {
                    if (!ItemModelRenderer.itemHasModel(item)) continue;
                } catch (NullPointerException e) {
                    // a weapon with neither a world model nor a static one: the original throws here and draws nothing
                    continue;
                }
                one(out, "new", item, sq);
                if (!(item instanceof Food food)) continue;
                food.setCooked(true);
                one(out, "cooked", item, sq);
                food.setBurnt(true);
                one(out, "burnt", item, sq);
                food.setAge(food.getOffAgeMax());
                one(out, "rotten", item, sq);
            }
        });
    }
}
