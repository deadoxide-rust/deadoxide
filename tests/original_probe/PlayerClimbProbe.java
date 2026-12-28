import zombie.SandboxOptions;
import zombie.ai.states.ClimbOverWallState;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.characters.skills.PerkFactory;
import zombie.core.Core;
import zombie.core.random.Rand;
import zombie.iso.IsoCell;
import zombie.iso.IsoDirections;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.scripting.objects.CharacterTrait;
import zombie.scripting.objects.MoodleType;

/** Original chance, rope speed and local wall setParams, isolated from
 * geometry admission and full movement. Glove and zombie penalty getters
 * provide controlled leaf facts; the original methods perform all rolls. */
public final class PlayerClimbProbe {
    static final class Player extends IsoPlayer {
        int gloves;
        float zombiePenalty;
        Player(IsoCell cell) { super(cell, new SurvivorDesc(), 8280, 11670, 0); }
        @Override public boolean isWearingGloves() { return gloves != 0; }
        @Override public boolean isWearingAwkwardGloves() { return gloves == 2; }
        @Override public float nearbyZombieClimbPenalty() { return zombiePenalty; }
    }
    static final CharacterTrait[] TRAITS = {
        CharacterTrait.OBESE, CharacterTrait.OVERWEIGHT, CharacterTrait.CLUMSY,
        CharacterTrait.ALL_THUMBS, CharacterTrait.DEXTROUS, CharacterTrait.BURGLAR,
        CharacterTrait.GYMNAST
    };
    static final MoodleType[] MOODLES = {
        MoodleType.ENDURANCE, MoodleType.DRUNK, MoodleType.HEAVY_LOAD, MoodleType.PAIN
    };
    static final IsoDirections[] DIRECTIONS = {
        IsoDirections.N, IsoDirections.S, IsoDirections.W, IsoDirections.E
    };
    static final float[] PENALTIES = {0f, 7f, 25f, 32f, 57f};
    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            IsoCell cell = IsoWorld.instance.currentCell;
            BodyProbe.load(cell);
            IsoGridSquare square = cell.getGridSquare(8280,11670,0);
            if (square == null) throw new IllegalStateException("missing resident climb fixture square");
            Player p = new Player(cell);
            GameServer.server = false;
            IsoPlayer.setInstance(p);
            IsoPlayer.setLocalPlayer(0,p);
            p.setCurrent(square);
            p.setX(8280.5f);
            p.setY(11670.5f);
            p.setZ(0);
            if (!p.isLocalPlayer()) throw new IllegalStateException("climb fixture not local");
            ClimbOverWallState state = ClimbOverWallState.instance();
            for (int n=0;n<256;n++) {
                int strength=n%11, fitness=n<11?n:(n/3)%11, nimble=n<11?0:(n/7)%11;
                int mask=n<11?0:(n*37)%128;
                int gloves=n<11?0:(n/5)%3;
                int penalty=n<11?0:(n/11)%PENALTIES.length;
                int[] moodles=n<11?new int[4]:new int[]{n%5,(n/3)%5,(n/7)%5,(n/13)%5};
                p.setPerkLevelDebug(PerkFactory.Perks.Strength,strength);
                p.setPerkLevelDebug(PerkFactory.Perks.Fitness,fitness);
                p.setPerkLevelDebug(PerkFactory.Perks.Nimble,nimble);
                for(int i=0;i<TRAITS.length;i++) p.getCharacterTraits().set(TRAITS[i],(mask&(1<<i))!=0);
                for(int i=0;i<MOODLES.length;i++) PlayerEnduranceProbe.moodle(p,MOODLES[i],moodles[i]);
                p.gloves=gloves;
                p.zombiePenalty=PENALTIES[penalty];
                out.println("CHANCE "+n+" "+BodyProbe.f(p.getClimbingFailChanceFloat())+" "+
                    p.getClimbingFailChanceInt()+" "+BodyProbe.f(p.getClimbRopeSpeed(false))+" "+
                    BodyProbe.f(p.getClimbRopeSpeed(true)));
                // Every profile exercises normal and tutorial, easy and ordinary
                // rolls, all cardinal directions, with independent deterministic RNG.
                for(int mode=0;mode<4;mode++) {
                    boolean easy=(mode&2)!=0, tutorial=(mode&1)!=0;
                    SandboxOptions.instance.easyClimbing.setValue(easy);
                    Core.getInstance().setGameMode(tutorial?"Tutorial":"Apocalypse");
                    IsoDirections dir=DIRECTIONS[(n+mode)%4];
                    long seed=(n*4L+mode)*2654435761L;
                    PlayerDrinkProbe.seed(seed);
                    state.setParams(p,dir);
                    int draws=PlayerDrinkProbe.draws();
                    int next=Rand.Next(1000000);
                    out.println("WALL "+n+" "+mode+" "+seed+" "+
                        p.get(ClimbOverWallState.START_X)+" "+p.get(ClimbOverWallState.START_Y)+" "+
                        p.get(ClimbOverWallState.Z)+" "+p.get(ClimbOverWallState.END_X)+" "+
                        p.get(ClimbOverWallState.END_Y)+" "+p.get(ClimbOverWallState.DIR)+" "+
                        PlayerDrinkProbe.b(p.isClimbOverWallSuccess())+" "+
                        PlayerDrinkProbe.b(p.isClimbOverWallStruggle())+" "+
                        PlayerDrinkProbe.b(p.get(ClimbOverWallState.SUCCESS))+" "+
                        PlayerDrinkProbe.b(p.get(ClimbOverWallState.STRUGGLE))+" "+draws+" "+next);
                }
            }
        });
    }
}
