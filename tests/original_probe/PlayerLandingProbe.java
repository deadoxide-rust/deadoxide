import zombie.SandboxOptions;
import zombie.characterTextures.BloodBodyPartType;
import zombie.characters.CharacterStat;
import zombie.characters.FallDamage;
import zombie.characters.FallingConstants;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.characters.BodyDamage.BodyDamage;
import zombie.characters.BodyDamage.BodyPart;
import zombie.characters.skills.PerkFactory;
import zombie.core.Core;
import zombie.core.random.Rand;
import zombie.iso.IsoCell;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.scripting.objects.CharacterTrait;

/** Real DoLand/handleLandingImpact, with controlled inventory weight and
 * Update restricted to the actual calculateOverallHealth method. Full
 * environmental body ticks are deliberately outside this differential. */
public final class PlayerLandingProbe {
    static final class Player extends IsoPlayer {
        float weight;
        int splats;
        Player(IsoCell cell) { super(cell,new SurvivorDesc(),8280,11670,0); }
        @Override public float getInventoryWeight() { return weight; }
        @Override public void splatBloodFloorBig() {
            splats++;
            super.splatBloodFloorBig();
        }
    }
    static float reduction;
    public static void reduce(BodyDamage body,float damage) {
        reduction=damage;
        body.ReduceGeneralHealth(damage);
    }
    static final CharacterTrait[] TRAITS = {
        CharacterTrait.FAST_HEALER, CharacterTrait.SLOW_HEALER,
        CharacterTrait.OBESE, CharacterTrait.EMACIATED,
        CharacterTrait.OVERWEIGHT, CharacterTrait.VERY_UNDERWEIGHT
    };
    static final float[] HEIGHTS = { 0f, .34f, .35f, .49f, .5f, 1f, 1.5f, 2f, 2.5f, 3f, 3.5f, 4f };
    static final float[] WEIGHTS = { 0f, 4f, 11f, 12f, 24f };
    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            IsoCell cell = IsoWorld.instance.currentCell;
            BodyProbe.load(cell);
            IsoGridSquare[] squares = new IsoGridSquare[2];
            for(int y=1458*8;y<1462*8;y++) for(int x=1034*8;x<1038*8;x++) {
                IsoGridSquare square=cell.getGridSquare(x,y,0);
                if(square==null || square.getChunk()==null || square.getFloor()==null ||
                   square.getFloor().getSprite()==null || square.getFloor().getSprite().getName()==null ||
                   !square.isSolidFloor()) continue;
                int kind=square.getFloor().getSprite().getName().startsWith("blends_natural")?1:0;
                if(squares[kind]==null) squares[kind]=square;
            }
            if(squares[0]==null || squares[1]==null) throw new IllegalStateException("missing landing floor fixture");
            Player p=new Player(cell);
            GameServer.server=false;
            IsoPlayer.setInstance(p);
            IsoPlayer.setLocalPlayer(0,p);
            Core.getInstance().setGameMode("Apocalypse");
            p.setMaxWeight(12);
            if(!PlayerLandingProbeAgent.installed) throw new IllegalStateException("probe agent was not installed");
            BodyDamage body=p.getBodyDamage();
            for(int h=0;h<HEIGHTS.length;h++){
                float speed=FallingConstants.getIsoImpactSpeedFromHeight(HEIGHTS[h]);
                FallDamage fall=new FallDamage();
                fall.setLandingImpact(speed);
                out.println("THRESHOLD "+h+" "+BodyProbe.f(speed)+" "+fall.getFallImpactSeverity()+" "+PlayerDrinkProbe.b(fall.isDamagingFall()));
                for(int i=0;i<128;i++){
                    long seed=i*2654435761L;
                    int natural=i%2, trait=i%7, severity=i%3+1, weight=i%WEIGHTS.length;
                    boolean fracture=(i%4)!=1, injured=(i%5)==1;
                    IsoGridSquare square=squares[natural];
                    p.setCurrent(square);
                    p.setX(square.getX()+.5f);
                    p.setY(square.getY()+.5f);
                    p.setZ(0);
                    p.weight=WEIGHTS[weight];
                    p.setPerkLevelDebug(PerkFactory.Perks.Nimble,i%11);
                    p.setPerkLevelDebug(PerkFactory.Perks.Fitness,(i/3)%11);
                    for(int j=0;j<TRAITS.length;j++) p.getCharacterTraits().set(TRAITS[j],trait==j+1);
                    SandboxOptions.instance.injurySeverity.setValue(severity);
                    SandboxOptions.instance.boneFracture.setValue(fracture);
                    for(BodyPart part:body.getBodyParts()) part.RestoreToFullHealth();
                    body.setOverallBodyHealth(100f);
                    p.setHealth(100f);
                    p.setKilledByFall(false);
                    p.getHumanVisual().clear();
                    p.getStats().set(CharacterStat.BOREDOM,50f);
                    if(injured) body.getBodyParts().get(11).setFractureTime(25f);
                    p.clearFallDamage();
                    p.splats=0;
                    reduction=0f;
                    PlayerDrinkProbe.seed(seed);
                    p.DoLand(speed);
                    StringBuilder b=new StringBuilder("LAND "+h+" "+i+" "+seed);
                    b.append(" ").append(BodyProbe.f(reduction));
                    b.append(" ").append(BodyProbe.f(body.getHealth()));
                    b.append(" ").append(BodyProbe.f(p.getStats().get(CharacterStat.BOREDOM)));
                    b.append(" ").append(PlayerDrinkProbe.b(p.isKilledByFall())).append(" ").append(p.splats);
                    for(BodyPart part:body.getBodyParts()){
                        BloodBodyPartType t=BloodBodyPartType.FromIndex(part.getIndex());
                        b.append(PlayerDrinkProbe.fields(part.getHealth(),part.getScratchTime(),part.getDeepWoundTime(),part.getBleedingTime(),part.getFractureTime(),part.getStiffness()));
                        b.append(" ").append(PlayerDrinkProbe.b(part.scratched())).append(" ").append(PlayerDrinkProbe.b(part.isDeepWounded()));
                        b.append(PlayerDrinkProbe.fields(p.getHumanVisual().getHole(t),p.getHumanVisual().getBlood(t),p.getHumanVisual().getDirt(t)));
                    }
                    b.append(" ").append(PlayerDrinkProbe.draws()).append(" ").append(Rand.Next(1000000));
                    out.println(b);
                }
            }
        });
    }
}
