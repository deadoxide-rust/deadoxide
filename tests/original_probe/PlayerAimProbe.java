import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.Map;
import zombie.characters.IsoGameCharacter;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.characters.component.CharacterInputComponent;
import zombie.characters.skills.PerkFactory;
import zombie.core.Core;
import zombie.core.skinnedmodel.ModelManager;
import zombie.core.skinnedmodel.animation.AnimationPlayer;
import zombie.core.skinnedmodel.model.ModelInstance;
import zombie.input.Mouse;
import zombie.iso.IsoCamera;
import zombie.iso.IsoCell;
import zombie.iso.IsoDirections;
import zombie.iso.IsoWorld;
import zombie.iso.Vector2;
import zombie.network.GameServer;
import zombie.scripting.objects.MoodleType;
import zombie.ui.SpeedControls;
import zombie.ui.UIManager;

/** Actual mouse reticle projection, keyboard strafe and isolated movement rate methods. */
public final class PlayerAimProbe {
    static class Player extends IsoPlayer {
        PlayerMoveProbe.Input input=new PlayerMoveProbe.Input();
        Player(IsoCell cell) { super(cell,new SurvivorDesc(),8280,11670,0); }
        @Override public CharacterInputComponent getCharacterInputComponent() {
            return input==null?super.getCharacterInputComponent():input;
        }
    }
    static String f(float v){return PlayerMoveProbe.f(v);}
    static String v(Vector2 v){return PlayerMoveProbe.v(v);}
    static int b(boolean x){return PlayerMoveProbe.b(x);}
    static void mouse(int x,int y) throws Exception {
        BodyProbe.set(null,Mouse.class,"x",x);
        BodyProbe.set(null,Mouse.class,"y",y);
    }
    static void project(PrintStream out,Player p) throws Exception {
        // Camera placed over the actual player; fractional offsets exercise the
        // original PlayerCamera integer truncation, not a replacement formula.
        for(int n=0;n<12;n++) {
            p.input.aim=n!=0;
            p.setZ(n>=9?1f:0f);
            
            IsoCamera.cameras[0].offX=-216960.75f;
            IsoCamera.cameras[0].offY=638304.25f;
            IsoCamera.cameras[0].rightClickX=n==10?12.5f:0f;
            IsoCamera.cameras[0].rightClickY=n==10?-7.5f:0f;
            int[] xs={0,0,100,-100,0,0,100,-100,37,0,37,37};
            int[] ys={0,0,0,0,100,-100,100,-100,61,0,61,61};
            mouse(xs[n],ys[n]);
            if(n==11) {p.setX(8280.25f);p.setY(11670.75f);}
            out.println("PROJECT "+n+" "+b(p.input.aim)+" "+f(p.getAimOriginPosX())+" "+f(p.getAimOriginPosY())+" "+f(p.getAimOriginPosZ())+" "+
                f(IsoCamera.getOffX(0))+" "+f(IsoCamera.getOffY(0))+" "+Core.tileScale+" "+v(p.getAimVector(new Vector2())));
        }
        p.setZ(0);p.setX(8280f);p.setY(11670f);
        IsoCamera.cameras[0].offX=-216960.75f;IsoCamera.cameras[0].offY=638304.25f;
        IsoCamera.cameras[0].rightClickX=0;IsoCamera.cameras[0].rightClickY=0;
    }
    static void movement(PrintStream out,Player p) throws Exception {
        Method move=PlayerMoveProbe.method(IsoPlayer.class,"updateMovementFromInput",IsoPlayer.MoveVars.class);
        Constructor<AnimationPlayer> ctor=AnimationPlayer.class.getDeclaredConstructor();ctor.setAccessible(true);
        AnimationPlayer anim=ctor.newInstance();
        ModelInstance model=new ModelInstance();model.animPlayer=anim;
        p.legsSprite.modelSlot=new ModelManager.ModelSlot(0,model,p);
        int[] masks={0,1,2,4,8,5,9,6,10,15,1,1,1,1,0,1,4,0};
        float[] angles={0,0,0,0,0,0,0,0,0,0,-2f,5f,7f,-8f,1f,1f,2f,0};
        for(int n=0;n<masks.length;n++) {
            p.input.aim=n!=15&&n!=17;p.input.run=n==16;
            p.setIsAiming(p.input.aim);p.setJustMoved(false);
            p.setForwardIsoDirection(IsoDirections.W);
            p.setVariable("IPX",12f);p.setVariable("IPY",-13f);
            PlayerMoveProbe.keys(p.input,masks[n]);
            int[] mx={100,0,-100,0,100,-100,100,-100};
            int[] my={0,100,0,-100,100,-100,-100,100};
            mouse(mx[n%8],my[n%8]);
            anim.setAngle(angles[n]);
            IsoPlayer.MoveVars mv=new IsoPlayer.MoveVars();move.invoke(p,mv);
            out.println("MOVE "+n+" "+b(p.isAiming())+" "+b(p.isStrafing())+" "+b(p.isJustMoved())+" "+mv.newFacing.name()+" "+
                f(mv.moveX)+" "+f(mv.moveY)+" "+f(mv.strafeX)+" "+f(mv.strafeY)+" "+v(p.playerMoveDir)+" "+
                p.getForwardIsoDirection().name()+" "+v(p.getForwardDirection())+" "+f(p.getVariableFloat("IPX",0))+" "+f(p.getVariableFloat("IPY",0)));
        }
        p.legsSprite.modelSlot=null;
    }
    static void rates(PrintStream out,Player p) throws Exception {
        Method walk=PlayerMoveProbe.method(IsoPlayer.class,"calculateWalkSpeed");
        for(int n=0;n<18;n++) {
            p.setIsAiming(n!=17);p.setSneaking(n==15);p.setRunning(n==14);p.setSprinting(false);
            p.setPerkLevelDebug(PerkFactory.Perks.Nimble,n<=10?n:0);
            Object moodle=((Map<?,?>)BodyProbe.g(p.getMoodles(),"moodles")).get(MoodleType.ENDURANCE);
            BodyProbe.setField(moodle,"moodleLevel",n==11?3:n==12?4:0);
            p.setSlowFactor(n==13?.1f:0f);
            BodyProbe.setField(p.getBodyDamage().getBodyParts().get(15),"haveBullet",n==14||n==15);
            BodyProbe.setField(p,"runSpeedModifier",n==16?.85f:1f);
            BodyProbe.setField(p,"walkSpeedModifier",n==16?.85f:1f);
            walk.invoke(p);
            out.println("RATE "+n+" "+b(p.getVariableBoolean("aim"))+" "+b(p.getVariableBoolean("isStrafing"))+" "+
                f(p.getVariableFloat("WalkSpeed",0))+" "+f(p.getVariableFloat("RunSpeed",0))+" "+f(p.getVariableFloat("WalkInjury",0))+" "+
                f(p.getVariableFloat("StrafeSpeed",0))+" "+f(p.getVariableFloat("sneakLimpSpeedScale",0)));
        }
    }
    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0],out->{
            IsoCell cell=IsoWorld.instance.currentCell;BodyProbe.load(cell);
            Player p=new Player(cell);UIManager.speedControls=new SpeedControls();GameServer.server=false;
            IsoPlayer.setInstance(p);p.setCurrent(null);
            p.setX(8280f);p.setY(11670f);p.setZ(0f);
            project(out,p);movement(out,p);rates(out,p);
        });
    }
}
