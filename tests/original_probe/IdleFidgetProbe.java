import java.lang.reflect.Method;
import java.util.ArrayList;
import zombie.characters.BodyDamage.BodyPart;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.random.Rand;
import zombie.inventory.InventoryItemFactory;
import zombie.iso.IsoCell;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.scripting.objects.MoodleType;

/** The original IsoPlayer.onIdlePerformFidgets: the variable Ext and the next draw, for each moodle, wound and weapon. */
public final class IdleFidgetProbe {
    static final MoodleType[] MOODLES = {MoodleType.HYPOTHERMIA, MoodleType.HYPERTHERMIA, MoodleType.SICK,
        MoodleType.ENDURANCE, MoodleType.TIRED};

    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            IsoCell cell = IsoWorld.instance.currentCell;
            BodyProbe.load(cell);
            Method fidget = IsoPlayer.class.getDeclaredMethod("onIdlePerformFidgets");
            fidget.setAccessible(true);
            IsoPlayer p = new IsoPlayer(cell, new SurvivorDesc(), 8280, 11670, 0);
            GameServer.server = false;
            ArrayList<BodyPart> parts = p.getBodyDamage().getBodyParts();
            for (int c = 0; c < 42; c++) {
                for (int i = 0; i < MOODLES.length; i++) PlayerEnduranceProbe.moodle(p, MOODLES[i], c == i + 1 || c == 41 ? 3 : 0);
                for (int i = 0; i < 17; i++) {
                    boolean bleeds = c == 23 + i || c == 41;
                    BodyProbe.setField(parts.get(i), "scratched", c == 6 + i || bleeds);
                    BodyProbe.setField(parts.get(i), "bleedingTime", bleeds ? 5f : 0f);
                }
                p.setPrimaryHandItem(c == 40 ? InventoryItemFactory.CreateItem("Base.BaseballBat") : null);
                for (int sit = 0; sit < 2; sit++) {
                    p.setSitOnGround(sit == 1);
                    for (int seed = 0; seed < 300; seed++) {
                        PlayerDrinkProbe.seed(seed);
                        fidget.invoke(p);
                        out.println("FIDGET " + c + " " + sit + " " + seed + " " + p.getVariableString("Ext") + " " + Rand.Next(1000000));
                    }
                }
            }
        });
    }
}
