import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.EnumSet;
import jassimp.AiPostProcessSteps;
import jassimp.AiScene;
import jassimp.Jassimp;
import org.joml.Matrix4f;
import zombie.core.math.PZMath;
import zombie.core.physics.Bullet;
import zombie.core.skinnedmodel.model.VertexBufferObject;
import zombie.core.skinnedmodel.model.jassimp.JAssImpImporter;
import zombie.core.skinnedmodel.model.jassimp.ProcessedAiScene;
import zombie.core.skinnedmodel.model.jassimp.ProcessedAiSceneParams;
import zombie.scripting.objects.PhysicsShapeScript;

/** Oracle probe (tools/oracle.sh physicsmeshes): every physicsShape of the game's script file, its mesh imported as
 * FileTask_LoadPhysicsShape does (glTF), and the points Bullet.initPhysicsMeshes would hand definePhysicsMesh and, for
 * a vehicle of model scale 1.82, defineVehiclePhysicsMesh, made by the ORIGINAL transformPhysicsMeshPoints. Floats are
 * their bits. Run from the game root. */
public class PhysicsMeshesProbe {
    static final PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), false, StandardCharsets.UTF_8);

    static Object get(Object o, String name) throws Exception {
        Field f = o.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static String bits(float[] v) {
        StringBuilder sb = new StringBuilder();
        for (float f : v) sb.append(' ').append(Integer.toHexString(Float.floatToIntBits(f)));
        return sb.toString();
    }

    public static void main(String[] args) throws Exception {
        String text = Files.readString(Path.of("media/scripts/generated/models_isoobject_physicsShape.txt"));
        for (int at = text.indexOf("physicsShape "); at >= 0; at = text.indexOf("physicsShape ", at + 1)) {
            String body = text.substring(at, text.indexOf('}', at) + 1);
            String name = body.split("\\s+")[1];
            Constructor<PhysicsShapeScript> c = PhysicsShapeScript.class.getDeclaredConstructor();
            c.setAccessible(true);
            PhysicsShapeScript script = c.newInstance();
            script.Load(name, body);
            int bar = script.meshName.indexOf('|');
            String file = "media/models_X/" + script.meshName.substring(0, bar) + ".glb";
            EnumSet<AiPostProcessSteps> steps = EnumSet.of(AiPostProcessSteps.FIND_INSTANCES, AiPostProcessSteps.MAKE_LEFT_HANDED,
                AiPostProcessSteps.LIMIT_BONE_WEIGHTS, AiPostProcessSteps.TRIANGULATE, AiPostProcessSteps.OPTIMIZE_MESHES,
                AiPostProcessSteps.REMOVE_REDUNDANT_MATERIALS, AiPostProcessSteps.JOIN_IDENTICAL_VERTICES);
            if (script.postProcess != null) {
                for (String flag : script.postProcess.split(";")) {
                    if (flag.startsWith("+")) steps.add(AiPostProcessSteps.valueOf(flag.substring(1)));
                    else if (flag.startsWith("-")) steps.remove(AiPostProcessSteps.valueOf(flag.substring(1)));
                }
            }
            Jassimp.setLibraryLoader(new jassimp.JassimpLibraryLoader() {
                @Override
                public void loadLibrary() { System.loadLibrary("jassimp64"); }
            });
            AiScene scene = Jassimp.importFile(file, steps);
            ProcessedAiSceneParams params = ProcessedAiSceneParams.create();
            params.scene = scene;
            params.mode = JAssImpImporter.LoadMode.StaticMesh;
            params.meshName = script.meshName.substring(bar + 1);
            params.animBonesScaleModifier = 1.0F;
            params.allMeshes = script.allMeshes;
            ProcessedAiScene processed = ProcessedAiScene.process(params);
            for (Object m : (java.util.List<?>) get(processed, "staticMeshes")) {
                org.lwjgl.util.vector.Matrix4f t = (org.lwjgl.util.vector.Matrix4f) get(m, "transform");
                Matrix4f transform = t == null ? null : PZMath.convertMatrix(t, new Matrix4f());
                VertexBufferObject.VertexArray va = (VertexBufferObject.VertexArray) get(m, "verticesUnskinned");
                float[] points = new float[va.numVertices * 3];
                for (int j = 0; j < va.numVertices; j++) {
                    for (int k = 0; k < 3; k++) points[j * 3 + k] = va.getElementFloat(j, 0, k);
                }
                out.println(name + " mesh" + bits(Bullet.transformPhysicsMeshPoints(script.translate, script.rotate, script.scale, transform, points, false)));
                Matrix4f xfrm = new Matrix4f().scaling(1.82F);
                Bullet.postMultiplyTranslateRotateScale(script.translate, script.rotate, script.scale, xfrm);
                if (transform != null) {
                    transform.transpose();
                    xfrm.mul(transform);
                }
                out.println(name + " vehicle" + bits(Bullet.transformPhysicsMeshPoints(xfrm, points, false)));
            }
        }
        out.flush();
    }
}
