import java.lang.reflect.Method;
import zombie.SandboxOptions;
import zombie.characterTextures.BloodBodyPartType;
import zombie.characters.IsoPlayer;
import zombie.characters.IsoGameCharacter;
import zombie.characters.BodyDamage.BodyPart;
import zombie.characters.skills.PerkFactory;
import zombie.core.Core;
import zombie.core.random.Rand;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.scripting.objects.CharacterTrait;

/** Original naked-player tree damage and non-hard fallenOnKnees, including
 * gameplay RNG and quantized HumanVisual values. */
public final class PlayerCollisionInjuryProbe {
    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], out -> {
            BodyProbe.load(IsoWorld.instance.currentCell);
            IsoPlayer p=new PlayerWindowProbe.Player(IsoWorld.instance.currentCell);
            GameServer.server=false; IsoPlayer.setInstance(p); Core.getInstance().setGameMode("Apocalypse");
            Method tree=PlayerMoveProbe.method(IsoGameCharacter.class,"damageWhileInTrees");
            int n=0;
            for(int mode=0;mode<4;mode++) {
                p.setRunning(mode==1);
                p.setPerkLevelDebug(PerkFactory.Perks.Nimble,mode==3?5:0);
                for(int trait=0;trait<5;trait++){
                    p.getCharacterTraits().set(CharacterTrait.FAST_HEALER,trait==1);
                    p.getCharacterTraits().set(CharacterTrait.SLOW_HEALER,trait==2);
                    p.getCharacterTraits().set(CharacterTrait.THIN_SKINNED,trait==3);
                    p.getCharacterTraits().set(CharacterTrait.THICK_SKINNED,trait==4);
                    p.getCharacterTraits().set(CharacterTrait.OUTDOORSMAN,trait==4);
                    for(int severity=1;severity<=3;severity++){
                        SandboxOptions.instance.injurySeverity.setValue(severity);
                        for(int i=0;i<128;i++){
                            long seed=i*2654435761L;
                            for(BodyPart part:p.getBodyDamage().getBodyParts()){
                                part.RestoreToFullHealth();
                                if(mode==3){part.setScratched(true,true);part.setScratchTime(10f);}
                            }
                            p.getHumanVisual().clear();
                            PlayerDrinkProbe.seed(seed);
                            if(mode<2)tree.invoke(p);else p.fallenOnKnees(false);
                            StringBuilder b=new StringBuilder("COLLISION "+n+++" "+mode+" "+trait+" "+severity+" "+seed);
                            for(BodyPart part:p.getBodyDamage().getBodyParts()){
                                BloodBodyPartType t=BloodBodyPartType.FromIndex(part.getIndex());
                                b.append(" ").append(BodyProbe.f(part.getScratchTime())).append(" ").append(BodyProbe.f(part.getDeepWoundTime())).append(" ").append(BodyProbe.f(part.getBleedingTime()));
                                b.append(" ").append(PlayerDrinkProbe.b(part.scratched())).append(" ").append(PlayerDrinkProbe.b(part.isDeepWounded()));
                                b.append(" ").append(BodyProbe.f(p.getHumanVisual().getHole(t))).append(" ").append(BodyProbe.f(p.getHumanVisual().getBlood(t))).append(" ").append(BodyProbe.f(p.getHumanVisual().getDirt(t)));
                            }
                            b.append(" ").append(PlayerDrinkProbe.draws()).append(" ").append(Rand.Next(1000000));
                            out.println(b);
                        }
                    }
                }
            }
        });
    }
}
