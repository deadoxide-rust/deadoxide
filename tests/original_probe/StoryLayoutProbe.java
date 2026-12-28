import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Random;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.iso.IsoWorld;
import zombie.iso.Vector2;
import zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase;
import zombie.randomizedWorld.randomizedVehicleStory.VehicleStorySpawner;

// Inside the booted original (ServerHarness), the ORIGINAL layout of every vehicle story: initVehicleStorySpawner with a
// seeded Rand, the parameters it leaves in VehicleStorySpawner, the next draw (so the number of draws is checked), and
// each element as VehicleStorySpawner.spawn hands it to the story. The element spawner here only prints: nothing is
// put in the world.
// Args: <scratch dir>
public class StoryLayoutProbe {
    static Object get(Object o, Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void set(Object o, Class<?> c, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    static String bits(Object f) {
        return Integer.toHexString(Float.floatToRawIntBits((Float) f));
    }

    public static void main(String[] a) throws Exception {
        ServerHarness.run(a[0], out -> {
            List<RandomizedVehicleStoryBase> stories = new ArrayList<>();
            for (Object o : IsoWorld.instance.getRandomizedVehicleStoryList())
                stories.add((RandomizedVehicleStoryBase) o.getClass().getDeclaredConstructor().newInstance());
            VehicleStorySpawner spawner = VehicleStorySpawner.getInstance();
            for (RandomizedVehicleStoryBase story : stories) {
                for (int seed = 0; seed < 40; seed++) {
                    int width = 6 + seed % 9;
                    set(story, RandomizedVehicleStoryBase.class, "zoneWidth", width);
                    set(RandStandard.INSTANCE, RandAbstract.class, "rand", new Random(seed));
                    spawner.clear();
                    boolean ok = story.initVehicleStorySpawner(null, null, false);
                    StringBuilder b = new StringBuilder(story.getClass().getSimpleName() + " " + seed + " " + ok);
                    Map<String, Object> p = spawner.storyParams;
                    for (String k : new String[] {"smashed", "east", "burnt", "removeRightWheel", "damageRightWheel"})
                        b.append(' ').append(p.getOrDefault(k, false));
                    b.append(" script=").append(p.getOrDefault("script", ""));
                    Object breed = p.get("breed");
                    b.append(" breed=").append(breed == null ? "" : breed);
                    if (story.getClass().getSimpleName().equals("RVSUtilityVehicle")) {
                        Object q = get(story, story.getClass(), "params");
                        for (String k : new String[] {"zoneName", "scriptName", "outfits", "femaleChance", "vehicleDistrib",
                            "nbrOfItem", "addTrailer"})
                            b.append(' ').append(k).append('=').append(get(q, q.getClass(), k));
                        b.append(" items=").append(get(q, q.getClass(), "items") != null);
                    }
                    b.append(" next=").append(RandStandard.INSTANCE.Next(1000000));
                    out.println(b);
                    spawner.spawn(10000.5F + seed, 11000.25F - seed, 0.0F, seed * 0.37F - 5.0F, (s, e) -> {
                        try {
                            Class<?> c = e.getClass();
                            Vector2 at = (Vector2) get(e, c, "position");
                            out.println("  " + get(e, c, "id") + " " + bits(at.x) + " " + bits(at.y) + " "
                                + bits(get(e, c, "direction")) + " " + bits(get(e, c, "width")) + " "
                                + bits(get(e, c, "height")) + " " + bits(get(e, c, "z")));
                        } catch (Exception x) {
                            throw new RuntimeException(x);
                        }
                    });
                }
            }
        });
    }
}
