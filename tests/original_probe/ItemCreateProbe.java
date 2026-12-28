import java.io.PrintStream;
import java.lang.reflect.Field;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.inventory.InventoryItem;
import zombie.inventory.InventoryItemFactory;
import zombie.network.GameServer;
import zombie.world.ItemInfo;
import zombie.world.WorldDictionary;

// Inside the booted original (dedicated server): the Rand draws of zombie.inventory.InventoryItemFactory.CreateItem(short),
// the creation an item load of a chunk, container or corpse starts with (InventoryItem.loadItem), for every registry id
// 0..32767 the server's WorldDictionary knows (the port reads the save's WorldDictionary.bin; a difference shows up as a
// different full type). Per id the generator of RandStandard is a fresh counting java.util.Random(id), so a mismatch stays
// on its line.
//
// Thread: the calls run on a worker thread, not the server's main thread, as the real game's chunk loads do (the "World
// Streamer" thread, WorldStreamer.threadLoop -> DoChunkAlways -> IsoChunk.LoadChunk): Item.InstanceItem runs
// InventoryItem.initialiseItem (the script's Lua OnCreate, which draws too) only on GameWindow.gameThread,
// GameLoadingState.loader or GameServer.mainThread. GameServer.server is false while they run (single player).
//
// Output: first the radio channel lists the Radio creations draw over (ZomboidRadio.GetChannelList per category: the
// count, then the sorted frequencies; the dynamic emergency channel, at a random frequency in 88000..108000 on every
// server start, prints as EBS):
//   R <category> <n> <frequencies>
// then one line per known id:
//   <id> <full type> <info: valid|invalid> <class or null> <next() calls> <item.id> <keyId> <modelIndex> <extra>
// extra: AlarmClock/AlarmClockClothing alarm hour:minute, Clothing palette, Radio "p<presets>" or, with no preset, its
// channel (a preset's frequency depends on the HashMap order of the channel lists), MapItem map id, else "-".
//   ItemCreateProbe <scratch> <save dir (read by the port side only)>
public class ItemCreateProbe {
    static final class CountingRandom extends java.util.Random {
        int n;
        CountingRandom(long seed) { super(seed); }
        @Override
        protected int next(int bits) {
            n++;
            return super.next(bits);
        }
    }

    static Object g(Object o, String name) throws Exception {
        for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                return f.get(o);
            } catch (NoSuchFieldException e) {
            }
        }
        throw new NoSuchFieldException(name);
    }

    static String extra(InventoryItem it) throws Exception {
        if (it instanceof zombie.inventory.types.AlarmClock || it instanceof zombie.inventory.types.AlarmClockClothing) {
            return g(it, "alarmHour") + ":" + g(it, "alarmMinutes");
        }
        if (it instanceof zombie.inventory.types.Clothing c) return String.valueOf(c.getPalette());
        if (it instanceof zombie.inventory.types.Radio r) {
            var d = r.getDeviceData();
            if (d == null) return "nodata";
            int n = d.getDevicePresets().getPresets().size();
            return n > 0 ? "p" + n : String.valueOf(d.getChannel());
        }
        if (it instanceof zombie.inventory.types.MapItem m) return String.valueOf(m.getMapID());
        return "-";
    }

    public static void main(String[] a) throws Throwable {
        ServerHarness.run(a[0], new java.io.File[]{new java.io.File(a[1], "WorldDictionary.bin")}, out -> {
            Field rf = RandAbstract.class.getDeclaredField("rand");
            rf.setAccessible(true);
            StringBuilder sb = new StringBuilder();
            for (String cat : new String[]{"Undefined", "Radio", "Television", "Military", "Amateur", "Bandit", "Emergency", "Other"}) {
                java.util.Map<Integer, String> m = zombie.radio.ZomboidRadio.getInstance().GetChannelList(cat);
                java.util.List<String> fs = new java.util.ArrayList<>();
                java.util.List<Integer> keys = new java.util.ArrayList<>(m == null ? java.util.List.of() : m.keySet());
                java.util.Collections.sort(keys);
                for (int k : keys) fs.add("Automated Emergency Broadcast System".equals(m.get(k)) ? "EBS" : String.valueOf(k));
                sb.append("R\t").append(cat).append('\t').append(fs.size()).append('\t').append(String.join(",", fs)).append('\n');
            }
            Throwable[] err = new Throwable[1];
            Thread t = new Thread(() -> {
                GameServer.server = false;
                try {
                    for (int id = 0; id <= Short.MAX_VALUE; id++) {
                        ItemInfo info = WorldDictionary.getItemInfoFromID((short) id);
                        if (info == null) continue;
                        CountingRandom r = new CountingRandom(id);
                        rf.set(RandStandard.INSTANCE, r);
                        sb.append(id).append('\t').append(info.getFullType()).append('\t').append(info.isValid() ? "valid" : "invalid").append('\t');
                        InventoryItem it;
                        try {
                            it = InventoryItemFactory.CreateItem((short) id);
                        } catch (Throwable e) {
                            sb.append("THROW ").append(e).append('\t').append(r.n).append('\n');
                            continue;
                        }
                        if (it == null) {
                            sb.append("null\t").append(r.n).append('\n');
                            continue;
                        }
                        sb.append(it.getClass().getSimpleName()).append('\t').append(r.n).append('\t').append(it.getID()).append('\t')
                            .append(it.getKeyId()).append('\t').append(it.getModelIndex()).append('\t').append(extra(it)).append('\n');
                    }
                } catch (Throwable e) {
                    err[0] = e;
                } finally {
                    GameServer.server = true;
                }
            }, "World Streamer");
            t.start();
            t.join();
            if (err[0] != null) throw new RuntimeException(err[0]);
            out.print(sb);
        });
    }
}
