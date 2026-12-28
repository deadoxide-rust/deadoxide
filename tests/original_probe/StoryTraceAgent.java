import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.Label;
import java.lang.classfile.MethodModel;
import java.lang.classfile.MethodTransform;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/** Probe configuration for the storyselect case (tools/oracle.sh passes it as -javaagent to StorySelectProbe only):
 * the story BODIES of zombie.randomizedWorld. Every `randomizeBuilding(BuildingDef)`, `randomizeDeadSurvivor(BuildingDef)`,
 * `randomizeVehicleStory(Zone, IsoChunk)` and `randomizeZoneStory(Zone)` declared in a class of that package gets, at
 * its start, `if (StoryTraceAgent.skip(this, "<method>")) return;`. While `tracing` is on, skip records
 * "<method> <class>" and the body does not run, so the probe sees which story the ORIGINAL selection runs on which
 * building / zone without the bodies (which need a loaded world). The classes are otherwise the original's bytes. */
public class StoryTraceAgent {
    public static volatile boolean tracing;
    public static final List<String> trace = new ArrayList<>();

    public static boolean skip(Object story, String method) {
        if (!tracing) return false;
        trace.add(method + " " + story.getClass().getSimpleName());
        return true;
    }

    static final ClassDesc ME = ClassDesc.of("StoryTraceAgent");
    static final MethodTypeDesc SKIP = MethodTypeDesc.of(ConstantDescs.CD_boolean, ConstantDescs.CD_Object, ConstantDescs.CD_String);
    static final Set<String> BODIES = Set.of(
        "randomizeBuilding(Lzombie/iso/BuildingDef;)V",
        "randomizeDeadSurvivor(Lzombie/iso/BuildingDef;)V",
        "randomizeVehicleStory(Lzombie/iso/zones/Zone;Lzombie/iso/IsoChunk;)V",
        "randomizeZoneStory(Lzombie/iso/zones/Zone;)V");

    public static void premain(String args, Instrumentation inst) {
        inst.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] bytes) {
                if (name == null || !name.startsWith("zombie/randomizedWorld/")) return null;
                try {
                    ClassFile cf = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(
                        ClassHierarchyResolver.ofResourceParsing(loader).orElse(ClassHierarchyResolver.defaultResolver())));
                    ClassModel cm = cf.parse(bytes);
                    boolean any = false;
                    for (MethodModel m : cm.methods())
                        if (BODIES.contains(m.methodName().stringValue() + m.methodType().stringValue()) && m.code().isPresent()) any = true;
                    if (!any) return null;
                    return cf.transformClass(cm, ClassTransform.transformingMethods(
                        m -> BODIES.contains(m.methodName().stringValue() + m.methodType().stringValue()),
                        (mb, me) -> {
                            if (me instanceof java.lang.classfile.CodeModel) {
                                // the method's name, from the element's parent
                                mb.transformCode((java.lang.classfile.CodeModel) me, new CodeTransform() {
                                    @Override
                                    public void accept(CodeBuilder cb, CodeElement ce) {
                                        cb.with(ce);
                                    }
                                    @Override
                                    public void atStart(CodeBuilder cb) {
                                        String method = ((java.lang.classfile.CodeModel) me).parent()
                                            .map(p -> p.methodName().stringValue()).orElse("?");
                                        Label run = cb.newLabel();
                                        cb.aload(0);
                                        cb.ldc(method);
                                        cb.invokestatic(ME, "skip", SKIP);
                                        cb.ifeq(run);
                                        cb.return_();
                                        cb.labelBinding(run);
                                    }
                                });
                            } else {
                                mb.with(me);
                            }
                        }));
                } catch (Throwable t) {
                    System.err.println("ORACLE: StoryTraceAgent failed on " + name + ": " + t);
                    return null;
                }
            }
        });
    }
}
