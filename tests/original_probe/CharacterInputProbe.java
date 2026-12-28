import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.HashMap;
import zombie.characters.IsoPlayer;
import zombie.characters.component.CharacterInputComponent;
import zombie.core.Core;
import zombie.core.skinnedmodel.advancedanimation.AnimationVariableSource;
import zombie.input.GameKeyboard;
import zombie.input.Mouse;

/** CharacterInputComponent.updateToggleButtons and IsoPlayer.UpdateInputState: aim, run and sprint under every option. */
public final class CharacterInputProbe {
    static Field field(Class<?> c, String name) throws Exception {
        for (Class<?> k = c; k != null; k = k.getSuperclass()) {
            try {
                Field r = k.getDeclaredField(name);
                r.setAccessible(true);
                return r;
            } catch (NoSuchFieldException e) { }
        }
        throw new NoSuchFieldException(name);
    }

    static int seed;
    static int rnd(int n) { seed = seed * 1103515245 + 12345; return (seed >>> 16) % n; }

    public static void main(String[] args) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        Field u = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) u.get(null);
        Method update = IsoPlayer.class.getDeclaredMethod("UpdateInputState", IsoPlayer.InputState.class);
        update.setAccessible(true);
        Core core = Core.getInstance();
        core.addKeyBinding("Run", 42, 0, false, false, false);
        core.addKeyBinding("Sprint", 56, 0, false, false, false);
        for (int mode = 0; mode < 10; mode++) {
            core.addKeyBinding("Aim", mode >= 5 ? 10002 : 30, 0, false, false, false);
            core.setToggleToAim(mode % 5 == 1 || mode % 5 == 4);
            core.setToggleToRun(mode % 5 == 2 || mode % 5 == 4);
            core.setToggleToSprint(mode % 5 == 2);
            core.setOptiondblTapJogToSprint(mode % 5 >= 3);
            IsoPlayer p = (IsoPlayer) unsafe.allocateInstance(IsoPlayer.class);
            field(IsoPlayer.class, "gameVariables").set(p, new AnimationVariableSource());
            field(IsoPlayer.class, "ecsComponentMap").set(p, new HashMap<>());
            field(IsoPlayer.class, "grappleable").set(p, unsafe.allocateInstance(zombie.core.skinnedmodel.BaseGrappleable.class));
            IsoPlayer.players[0] = p;
            CharacterInputComponent c = new CharacterInputComponent();
            p.setECSComponent(c);
            boolean[] down = new boolean[256], last = new boolean[256], mouse = new boolean[8];
            field(GameKeyboard.class, "down").set(null, down);
            field(GameKeyboard.class, "lastDown").set(null, last);
            field(Mouse.class, "buttonDownStates").set(null, mouse);
            IsoPlayer.InputState s = new IsoPlayer.InputState();
            seed = 77 + mode;
            boolean aim = false, run = false, sprint = false, climb = false;
            for (int frame = 0; frame < 160; frame++) {
                last[42] = run;
                if (rnd(5) == 0) aim = !aim;
                if (rnd(4) == 0) run = !run;
                if (rnd(6) == 0) sprint = !sprint;
                climb = rnd(25) == 0;
                boolean late = rnd(16) == 0;
                boolean fall = rnd(20) == 0;
                if (mode >= 5) mouse[2] = aim; else down[30] = aim;
                down[42] = run;
                down[56] = sprint;
                p.setVariable("ClimbFenceStarted", climb);
                p.setVariable("BumpFallType", fall ? "pushedFront" : "");
                if (late) Thread.sleep(450);
                c.updateToggleButtons();
                update.invoke(p, s);
                out.println(mode + " " + frame + " keys " + aim + " " + run + " " + sprint + " " + climb + " " + late
                    + " -> aim " + s.isAiming + " run " + s.isRunning() + " sprint " + s.sprinting);
            }
        }
        out.flush();
        System.exit(0);
    }
}
