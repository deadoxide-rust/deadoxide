import java.io.PrintStream;
import java.lang.reflect.Method;
import java.util.Map;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.ZomboidGlobals;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.characters.skills.PerkFactory;
import zombie.iso.IsoCell;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.characters.CharacterStat;
import zombie.scripting.objects.CharacterTrait;
import zombie.scripting.objects.MoodleType;

/** Isolated original IsoPlayer.updateEndurance, with explicit standing local-player inputs. */
public final class PlayerEnduranceProbe {
    static String f(float v) { return Integer.toHexString(Float.floatToRawIntBits(v)); }
    static String d(double v) { return Long.toHexString(Double.doubleToRawLongBits(v)); }
    static int b(boolean v) { return v ? 1 : 0; }

    static void moodle(IsoPlayer p, MoodleType type, int level) throws Exception {
        Object m = ((Map<?, ?>) BodyProbe.g(p.getMoodles(), "moodles")).get(type);
        BodyProbe.setField(m, "moodleLevel", level);
    }

    static void cases(PrintStream out, IsoPlayer p) throws Exception {
        Method update = IsoPlayer.class.getDeclaredMethod("updateEndurance");
        update.setAccessible(true);
        CharacterTrait[] traits = {CharacterTrait.OVERWEIGHT, CharacterTrait.ATHLETIC,
            CharacterTrait.ASTHMATIC, CharacterTrait.OBESE, CharacterTrait.VERY_UNDERWEIGHT,
            CharacterTrait.EMACIATED};
        out.println("GLOBALS " + d(ZomboidGlobals.runningEnduranceReduce) + " " +
            d(ZomboidGlobals.sprintingEnduranceReduce) + " " + d(ZomboidGlobals.imobileEnduranceReduce));
        for (int n = 0; n < 97; n++) {
            int fitness = 5, mask = 0, heavy = 0, end = 0, hyper = 0, regen = 3;
            boolean moving = false, running = false, sprinting = false, sneaking = false;
            float speed = 0f, fatigue = .25f, lipids = 0f, proteins = 0f, multiplier = 1f, before = .5f;
            if (n <= 10) fitness = n;
            else if (n <= 21) { fitness = n - 11; moving = running = true; }
            else if (n <= 26) heavy = n - 22;
            else if (n <= 31) { heavy = n - 27; moving = true; }
            else if (n <= 36) { heavy = n - 32; moving = running = true; }
            else if (n <= 41) { heavy = n - 37; moving = sprinting = true; }
            else if (n <= 46) { end = n - 42; moving = true; }
            else if (n <= 51) { hyper = n - 47; moving = running = true; }
            else if (n <= 56) regen = n - 51;
            else if (n <= 63) mask = new int[]{1, 2, 4, 8, 16, 32, 57}[n - 57];
            else if (n <= 70) { mask = new int[]{1, 2, 4, 8, 16, 32, 3}[n - 64]; moving = running = true; }
            else if (n <= 75) { fatigue = new float[]{0f, .5f, .75f, 1f, .99f}[n - 71]; moving = n == 75; }
            else if (n <= 81) {
                // The public nutrition setters clamp to -500. Inject exceptional values to exercise
                // the actual recovery modifier's otherwise unreachable threshold branches.
                lipids = new float[]{-1000f, -1001f, -1500f, -1501f, 0f, -1501f}[n - 76];
                proteins = new float[]{0f, 0f, 0f, 0f, -1001f, -1501f}[n - 76];
            } else if (n == 82) { moving = running = sneaking = true; }
            else if (n == 83) { moving = sneaking = true; end = 2; multiplier = 3f; }
            else if (n == 84) { moving = sneaking = true; heavy = 4; end = 2; }
            else if (n == 85) { moving = running = true; before = .00001f; }
            else if (n == 86) before = .99999f;
            else if (n == 87) { moving = running = true; multiplier = 3f; }
            else if (n == 88) { moving = running = true; end = 3; }
            else if (n == 89) { running = true; }
            else if (n == 90) { moving = true; }
            else if (n == 91) { moving = sprinting = sneaking = true; heavy = 4; hyper = 4; mask = 5; }
            // sitting on the ground: IsoPlayer.updateEnduranceWhileSitting
            else if (n == 93) fatigue = .9f;
            else if (n == 94) { heavy = 4; multiplier = 3f; }
            else if (n == 95) { mask = 5; regen = 1; }
            else if (n == 96) before = .99999f;
            p.setSitOnGround(n >= 92);
            if (moving) speed = .05f;
            if (n == 90) speed = 0f;

            for (CharacterTrait trait : traits) p.getCharacterTraits().set(trait, false);
            for (int i = 0; i < traits.length; i++) if ((mask & (1 << i)) != 0) p.getCharacterTraits().set(traits[i], true);
            p.setPerkLevelDebug(PerkFactory.Perks.Fitness, fitness);
            moodle(p, MoodleType.HEAVY_LOAD, heavy);
            moodle(p, MoodleType.ENDURANCE, end);
            moodle(p, MoodleType.HYPERTHERMIA, hyper);
            p.setRunning(running);
            p.setSprinting(sprinting);
            p.setSneaking(sneaking);
            BodyProbe.setField(p, "isPlayerMoving", moving);
            p.currentSpeed = speed;
            p.getStats().set(CharacterStat.FATIGUE, fatigue);
            p.getStats().set(CharacterStat.ENDURANCE, before);
            BodyProbe.setField(p.getNutrition(), "lipids", lipids);
            BodyProbe.setField(p.getNutrition(), "proteins", proteins);
            SandboxOptions.instance.endRegen.setValue(regen);
            GameTime.instance.setMultiplier(multiplier);

            // Report effective getter values, since running/sprinting may be blocked by moodles.
            String input = "END " + n + " " + p.getPerkLevel(PerkFactory.Perks.Fitness) + " " + mask + " " +
                heavy + " " + end + " " + hyper + " " + regen + " " + b(p.isPlayerMoving()) + " " +
                b(p.isRunning()) + " " + b(p.isSprinting()) + " " + b(p.isSneaking()) + " " + f(p.currentSpeed) + " " +
                f(p.getStats().get(CharacterStat.FATIGUE)) + " " + f(p.getNutrition().getLipids()) + " " +
                f(p.getNutrition().getProteins()) + " " + f(GameTime.instance.getMultiplier()) + " " +
                f(p.getStats().get(CharacterStat.ENDURANCE)) + " " + f(p.getPacingMod()) + " " +
                f(p.getHyperthermiaMod()) + " " + f(p.getRecoveryMod());
            update.invoke(p);
            out.println(input + " " + f(p.getStats().get(CharacterStat.ENDURANCE)));
        }
    }

    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            IsoCell cell = IsoWorld.instance.currentCell;
            BodyProbe.load(cell);
            IsoPlayer p = new IsoPlayer(cell, new SurvivorDesc(), 8280, 11670, 0);
            GameServer.server = false;
            p.setCurrent(null);
            p.setAsleep(false);
            p.setSitOnGround(false);
            p.setSittingOnFurniture(false);
            p.setIsResting(false);
            cases(out, p);
        });
    }
}
