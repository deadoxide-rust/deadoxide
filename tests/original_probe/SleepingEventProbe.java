import java.io.PrintStream;
import java.lang.reflect.Field;
import java.util.Random;
import java.util.TimeZone;
import zombie.GameTime;
import zombie.ai.sadisticAIDirector.SleepingEvent;
import zombie.characters.BodyDamage.BodyPart;
import zombie.characters.BodyDamage.BodyPartType;
import zombie.characters.CharacterStat;
import zombie.characters.IsoPlayer;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.iso.IsoCell;
import zombie.iso.IsoWorld;
import zombie.scripting.objects.CharacterTrait;
import zombie.scripting.objects.ResourceLocation;

// zombie.ai.sadisticAIDirector.SleepingEvent on a headless IsoPlayer in single player: setPlayerFallAsleep, update and
// wakeUp for every bed type, with and without the traits, the pain, the stress and the pills it reads.
public class SleepingEventProbe {
    static final String[] BEDS = {"goodBed", "goodBedPillow", "averageBed", "averageBedPillow", "badBed", "badBedPillow", "floor", "floorPillow"};
    static final String[] WHO = {"none", "base:insomniac", "base:nightowl", "base:desensitized", "pain", "stress", "pills"};

    static String f(float v) { return Integer.toHexString(Float.floatToRawIntBits(v)); }

    public static void main(String[] a) throws Exception {
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"));
        ServerHarness.run(a[0], out -> {
            zombie.network.GameServer.server = false;
            for (int bed = 0; bed < BEDS.length; bed++)
                for (int who = 0; who < WHO.length; who++)
                    for (int seed = 0; seed < 12; seed++) scenario(out, bed, who, seed);
            zombie.network.GameServer.server = true;
        });
    }

    static void scenario(PrintStream out, int bed, int who, int seed) throws Exception {
        IsoCell cell = IsoWorld.instance.currentCell;
        IsoPlayer pl = new IsoPlayer(cell, null, 8280, 11670, 0);
        // no square: isExposedToPrecipitation is false
        pl.setCurrent(null);
        GameTime gt = GameTime.instance;
        BodyProbe.setField(gt, "timeOfDay", 22.5F);
        int hours = seed % 6 + 2;
        String w = WHO[who];
        if (w.startsWith("base:")) pl.getCharacterTraits().set(CharacterTrait.get(ResourceLocation.of(w)), true);
        if (w.equals("pain")) pl.getStats().set(CharacterStat.PAIN, 60.0F);
        if (w.equals("stress")) pl.getStats().set(CharacterStat.STRESS, 0.8F);
        if (w.equals("pills")) BodyProbe.setField(pl, "sleepingTabletEffect", 2000.0F);
        pl.getMoodles().Update();
        pl.setBedType(BEDS[bed]);
        pl.getStats().set(CharacterStat.FATIGUE, 0.5F);
        BodyProbe.set(RandStandard.INSTANCE, RandAbstract.class, "rand", new Random(seed * 1000L + bed * 10L + who));
        BodyProbe.set(RandStandard.INSTANCE, RandAbstract.class, "id", 0);
        SleepingEvent.instance.setPlayerFallAsleep(pl, hours);
        Object data = pl.getOrCreateSleepingEventData();
        out.println("SLEEP " + BEDS[bed] + " " + w + " seed=" + seed + " hours=" + hours + " pain=" + pl.getMoodles().getMoodleLevel(zombie.scripting.objects.MoodleType.PAIN)
            + " stress=" + pl.getMoodles().getMoodleLevel(zombie.scripting.objects.MoodleType.STRESS)
            + " at=" + f((Float) BodyProbe.g(pl, "timeOfSleep")) + " delay=" + f((Float) BodyProbe.g(pl, "delayToActuallySleep"))
            + " night=" + BodyProbe.g(data, "nightmareWakeUp") + " draws=" + BodyProbe.g(RandStandard.INSTANCE, "id"));
        SleepingEvent.instance.wakeUp(pl);
        BodyPart neck = pl.getBodyDamage().getBodyPart(BodyPartType.Neck);
        out.println("WAKE fatigue=" + f(pl.getStats().get(CharacterStat.FATIGUE)) + " neck=" + f(neck.getHealth()) + " pain=" + f(neck.getAdditionalPain())
            + " time=" + BodyProbe.fv(data, "sleepingTime") + " draws=" + BodyProbe.g(RandStandard.INSTANCE, "id"));
    }
}
