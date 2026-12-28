import java.lang.reflect.Constructor;
import org.lwjgl.util.vector.Matrix4f;
import zombie.core.PerformanceSettings;
import zombie.core.skinnedmodel.animation.*;
import zombie.core.skinnedmodel.model.SkinningData;
import zombie.core.skinnedmodel.model.jassimp.JAssImpImporter;

/** The exercise clips on the real Human skeleton with the bone bindings of IsoGameCharacter/IsoPlayer.onAnimPlayerCreated,
 * frame by frame, without a twist and with a leftover twist of 10 degrees (what isTwisting() lets through). */
public final class ExercisePoseProbe {
    public static void main(String[] args) throws Exception {
        System.setOut(System.err);
        JAssImpImporter.Init();
        PerformanceSettings.interpolateAnims = true;
        SkinningData data = ProcessedSceneProbe.skinOf(HumanPoseProbe.HUMAN);
        int n = data.numBones();
        Constructor<AnimationPlayer> ctor = AnimationPlayer.class.getDeclaredConstructor();
        ctor.setAccessible(true);
        for (String name : new String[]{"Bob_Burpees", "Bob_PushUp_Loop", "Bob_SitUp_Loop", "Bob_SquatLoop"}) {
            AnimationClip c = HumanPoseProbe.clip(data, name);
            for (float degrees : new float[]{0f, 10f}) {
                AnimationPlayer player = ctor.newInstance();
                BonePoseProbe.field(player, "skinningData", data);
                AnimatorsBoneTransform[] bones = new AnimatorsBoneTransform[n];
                Matrix4f[] model = new Matrix4f[n];
                for (int i = 0; i < n; i++) { bones[i] = AnimatorsBoneTransform.alloc(); model[i] = new Matrix4f(); }
                player.boneTransforms = bones;
                BonePoseProbe.field(player, "modelTransforms", model);
                player.setTwistBones("Bip01_Pelvis", "Bip01_Spine", "Bip01_Spine1", "Bip01_Neck", "Bip01_Head");
                player.setCounterRotationBone("Bip01");
                player.addBoneReparent("Bip01_L_Thigh", "Bip01");
                player.addBoneReparent("Bip01_R_Thigh", "Bip01");
                player.addBoneReparent("Bip01_L_Clavicle", "Bip01_Spine1");
                player.addBoneReparent("Bip01_R_Clavicle", "Bip01_Spine1");
                player.addBoneReparent("Bip01_Prop1", "Bip01_R_Hand");
                player.addBoneReparent("Bip01_Prop2", "Bip01_L_Hand");
                BonePoseProbe.field(player, "characterAllowsTwist", degrees != 0f);
                BonePoseProbe.field(player, "shoulderTwistWeight", 0.75f);
                BonePoseProbe.field(player, "shoulderTwistAngle", (float) (Math.PI / 180.0) * degrees);
                AnimationTrack t = AnimationTrack.alloc();
                t.startClip(c, true, 5f);
                t.setBlendWeight(1f);
                player.getMultiTrack().addTrack(t);
                for (int frame = 0; frame / 30f < c.getDuration(); frame++) {
                    t.moveCurrentTimeValueTo(frame / 30f);
                    t.UpdateKeyframes(0f);
                    BonePoseProbe.invoke(player, "updateMultiTrackBoneTransformsInternal", new Class<?>[]{float.class}, 0f);
                    BonePoseProbe.invoke(player, "updateTwistBoneInternal", new Class<?>[]{});
                    BonePoseProbe.invoke(player, "applyBoneReParentingInternal", new Class<?>[]{});
                    BonePoseProbe.invoke(player, "updateModelTransformsInternal", new Class<?>[]{});
                    ProcessedSceneProbe.out.println("POSE " + name + " " + HumanPoseProbe.hex(degrees) + " " + frame);
                    for (int i = 0; i < n; i++) HumanPoseProbe.print("model", i, model[i]);
                }
            }
        }
        ProcessedSceneProbe.out.flush();
    }
}
