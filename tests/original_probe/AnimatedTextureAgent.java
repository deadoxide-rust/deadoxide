import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.MethodTransform;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import zombie.core.textures.Texture;

/** Probe configuration for the animatedtexture case (tools/oracle.sh passes it as -javaagent to AnimatedTextureProbe
 * only). Inside zombie.core.textures.AnimatedTexture, and nowhere else:
 *  - every System.currentTimeMillis() is replaced by AnimatedTextureAgent.now(), a value the probe sets before each
 *    render (the wall clock of the frame timing, injected);
 *  - every Texture.render(float x8, Consumer) (the GL draw, which needs the render
 *    thread) is replaced by AnimatedTextureAgent.draw, which logs the texture's name and the arguments.
 * The class is otherwise the original's bytes: AnimatedTexture.render's frame selection runs as is. */
public class AnimatedTextureAgent {
    /** The clock of the probe, in milliseconds. */
    public static volatile long time;
    /** The draws the original made, one line each. */
    public static final StringBuilder log = new StringBuilder();

    public static long now() {
        return time;
    }

    public static void draw(Texture t, float x, float y, float w, float h, float r, float g, float b, float a, java.util.function.Consumer<?> c) {
        log.append(String.format("draw %s %d %d %d %d %.2f %.2f %.2f %.2f\n", t.getName(), (int) x, (int) y, (int) w, (int) h, r, g, b, a));
    }

    static final ClassDesc ME = ClassDesc.of("AnimatedTextureAgent");
    static final ClassDesc TEXTURE = ClassDesc.of("zombie.core.textures.Texture");
    static final ClassDesc CONSUMER = ClassDesc.of("java.util.function.Consumer");
    static final MethodTypeDesc NOW = MethodTypeDesc.of(ConstantDescs.CD_long);
    static final MethodTypeDesc DRAW = MethodTypeDesc.of(ConstantDescs.CD_void, TEXTURE, ConstantDescs.CD_float, ConstantDescs.CD_float,
            ConstantDescs.CD_float, ConstantDescs.CD_float, ConstantDescs.CD_float, ConstantDescs.CD_float, ConstantDescs.CD_float,
            ConstantDescs.CD_float, CONSUMER);

    public static void premain(String args, Instrumentation inst) {
        inst.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] bytes) {
                if (!"zombie/core/textures/AnimatedTexture".equals(name)) return null;
                ClassFile cf = ClassFile.of();
                ClassModel cm = cf.parse(bytes);
                return cf.transformClass(cm, ClassTransform.transformingMethods(MethodTransform.transformingCode((cb, ce) -> {
                    if (ce instanceof InvokeInstruction ii && ii.opcode() == Opcode.INVOKESTATIC
                            && ii.owner().asInternalName().equals("java/lang/System") && ii.name().stringValue().equals("currentTimeMillis")) {
                        cb.invokestatic(ME, "now", NOW);
                        return;
                    }
                    if (ce instanceof InvokeInstruction ii && ii.opcode() == Opcode.INVOKEVIRTUAL
                            && ii.owner().asInternalName().equals("zombie/core/textures/Texture") && ii.name().stringValue().equals("render")
                            && ii.typeSymbol().descriptorString().equals("(FFFFFFFFLjava/util/function/Consumer;)V")) {
                        cb.invokestatic(ME, "draw", DRAW);
                        return;
                    }
                    cb.with(ce);
                })));
            }
        });
    }
}
