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

/** Probe configuration for the cutaway case (tools/oracle.sh passes it as -javaagent to CutawayProbe only): the wall
 * clock of zombie.iso.fboRenderChunk.FBORenderCutaways. doCutawayVisitSquares reads System.currentTimeMillis() once per
 * call and hands it to IsoGridSquare.setPlayerCutawayFlag, whose 750 ms lock decides whether a flag change takes effect.
 * Real time would make the locked flags depend on how long the probe took between two frames, so inside that one class
 * every call of System.currentTimeMillis() is replaced by a call of ClockAgent.now(), a value the probe sets before
 * each frame. The class is otherwise the original's bytes. */
public class ClockAgent {
    /** The clock of the probe, in milliseconds. */
    public static volatile long time;

    public static long now() {
        return time;
    }

    static final ClassDesc ME = ClassDesc.of("ClockAgent");
    static final MethodTypeDesc NOW = MethodTypeDesc.of(ConstantDescs.CD_long);

    public static void premain(String args, Instrumentation inst) {
        inst.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] bytes) {
                if (!"zombie/iso/fboRenderChunk/FBORenderCutaways".equals(name)) return null;
                ClassFile cf = ClassFile.of();
                ClassModel cm = cf.parse(bytes);
                return cf.transformClass(cm, ClassTransform.transformingMethods(MethodTransform.transformingCode((cb, ce) -> {
                    if (ce instanceof InvokeInstruction ii && ii.opcode() == Opcode.INVOKESTATIC
                            && ii.owner().asInternalName().equals("java/lang/System") && ii.name().stringValue().equals("currentTimeMillis")) {
                        cb.invokestatic(ME, "now", NOW);
                        return;
                    }
                    cb.with(ce);
                })));
            }
        });
    }
}
