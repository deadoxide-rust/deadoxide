import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.Stack;
import zombie.ai.State;
import zombie.AttackType;
import zombie.characters.IsoGameCharacter;
import zombie.characters.IsoPlayer;
import zombie.core.skinnedmodel.animation.AnimationPlayer;
import zombie.core.skinnedmodel.animation.AnimationTrack;
import zombie.iso.Vector2;

/** What stays of the player's torso twist after aiming at a side and letting go of the aim key, standing still:
 * the original updateForwardDirection, shouldBeTurning, applyDeltas, doAnglesInternal and allowsTwist in the order of
 * IsoGameCharacter.postUpdateAnimating. The numbers are in the Rust test real_player_asset_leftover_twist. */
public final class LeftoverTwistProbe {
    /** The answers of a player on foot in the idle state; the ECS components behind them need a loaded world. */
    static final class Standing extends IsoPlayer {
        Standing() { super(null); }
        @Override public State getCurrentState() { return zombie.ai.states.IdleState.instance(); }
        @Override public boolean isNpc() { return false; }
        @Override public boolean hasPath() { return false; }
        @Override public boolean isPerformingHostileAnimation() { return false; }
        @Override public boolean isIgnoringAimingInput() { return false; }
    }

    static Method method(Class<?> c, String name, Class<?>... types) throws Exception {
        Method m = c.getDeclaredMethod(name, types);
        m.setAccessible(true);
        return m;
    }

    public static void main(String[] args) throws Exception {
        PrintStream out = System.out;
        System.setOut(System.err);
        Field u = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        u.setAccessible(true);
        sun.misc.Unsafe unsafe = (sun.misc.Unsafe) u.get(null);
        Method setTurning = method(IsoGameCharacter.class, "setTurning", boolean.class);
        Method applyDeltas = method(IsoGameCharacter.class, "applyDeltas", AnimationPlayer.class);
        Method doAngles = method(AnimationPlayer.class, "doAnglesInternal", float.class);
        Constructor<AnimationPlayer> ctor = AnimationPlayer.class.getDeclaredConstructor();
        ctor.setAccessible(true);
        for (float degrees : new float[]{5f, 10f, 15f, 20f, 40f}) {
            IsoPlayer p = (IsoPlayer) unsafe.allocateInstance(Standing.class);
            PlayerCameraProbe.field(IsoPlayer.class, "characterActions").set(p, new Stack<>());
            PlayerCameraProbe.field(IsoPlayer.class, "forwardDirection").set(p, new Vector2(1f, 0f));
            PlayerCameraProbe.field(IsoPlayer.class, "attackType").set(p, AttackType.NONE);
            PlayerCameraProbe.field(IsoPlayer.class, "moveDelta").setFloat(p, 1f);
            PlayerCameraProbe.field(IsoPlayer.class, "turnDeltaNormal").setFloat(p, 1f);
            AnimationPlayer a = ctor.newInstance();
            a.getMultiTrack().addTrack(AnimationTrack.alloc());
            PlayerCameraProbe.field(IsoPlayer.class, "animPlayer").set(p, a);
            a.setTargetAndCurrentDirection(1f, 0f);
            for (int tick = 0; tick < 120; tick++) {
                boolean aiming = tick < 60;
                PlayerCameraProbe.field(IsoPlayer.class, "isAiming").setBoolean(p, aiming);
                p.setMaxTwist(aiming ? 45f : 15f);
                double r = Math.toRadians(degrees);
                p.setForwardDirection((float) Math.cos(r), (float) Math.sin(r));
                a.updateForwardDirection(p);
                setTurning.invoke(p, p.shouldBeTurning());
                applyDeltas.invoke(p, a);
                a.updateForwardDirection(p);
                doAngles.invoke(a, 1f / 30f);
                if (tick == 59 || tick == 119)
                    out.printf(java.util.Locale.ROOT, "%.0f %s: target twist %.3f shoulder %.3f allowsTwist %b turning %b%n", degrees,
                        aiming ? "aiming" : "released", p.getTargetTwist(), p.getShoulderTwist(), p.allowsTwist(), p.isTurning());
            }
        }
        out.flush();
        System.exit(0);
    }
}
