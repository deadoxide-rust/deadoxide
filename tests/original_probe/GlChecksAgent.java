import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.MethodModel;
import java.lang.classfile.TypeKind;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.AccessFlag;
import java.security.ProtectionDomain;

/** Probe configuration for luagame (tools/oracle.sh passes it as -javaagent to LuaGameProbe only): LWJGL's own
 * capability check in front of the OpenGL functions that skip it. LWJGL calls a GL function one of two ways: through
 * GL.getICD() (the array variants), which with LWJGL's checks on (Checks.CHECKS, the default) throws
 * IllegalStateException("No GLCapabilities instance set for the current thread. ...") when no context is current, or
 * through a native nglXxx that reads the function from the thread's capability table and, without a context, calls
 * LWJGL's "function missing" handler, which aborts the JVM ("FATAL ERROR in native method: No context is current or a
 * function that is not available in the current context was called"). The probe has no window, so every GL call is
 * the second case and the whole run is lost. This agent wraps each static native method of the GL function classes in org.lwjgl.opengl (not WGL, GLX, CGL) with
 * the check the first path does: the wrapper calls GL.getCapabilities() (the same checkCapabilities) and then the
 * original native, kept under a JVM native-method prefix (Instrumentation.setNativeMethodPrefix, so it still binds to
 * LWJGL's JNI symbol). With a context nothing changes; without one, the call throws LWJGL's exception instead of
 * aborting, and the game's own code handles it as it would any exception (e.g. RenderContextQueueItem.invoke logs it,
 * a Lua pcall reports it). No GL state, texture or return value is made up. */
public class GlChecksAgent {
    static final String PREFIX = "glchecks$";
    static final ClassDesc GL = ClassDesc.of("org.lwjgl.opengl.GL");
    static final MethodTypeDesc GET_CAPABILITIES = MethodTypeDesc.of(ClassDesc.of("org.lwjgl.opengl.GLCapabilities"));

    public static void premain(String args, Instrumentation inst) {
        ClassFileTransformer t = new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] bytes) {
                // the GL function classes only: WGL/GLX/CGL create contexts and run before any GLCapabilities exist
                if (name == null || !name.startsWith("org/lwjgl/opengl/") || name.startsWith("org/lwjgl/opengl/WGL")
                    || name.startsWith("org/lwjgl/opengl/GLX") || name.startsWith("org/lwjgl/opengl/CGL")) return null;
                try {
                    return wrap(bytes);
                } catch (Throwable e) {
                    e.printStackTrace();
                    return null;
                }
            }
        };
        inst.addTransformer(t);
        inst.setNativeMethodPrefix(t, PREFIX);
    }

    static byte[] wrap(byte[] bytes) {
        ClassFile cf = ClassFile.of();
        ClassModel cm = cf.parse(bytes);
        if (cm.methods().stream().noneMatch(m -> m.flags().has(AccessFlag.NATIVE))) return null;
        ClassDesc self = cm.thisClass().asSymbol();
        return cf.transformClass(cm, (cb, ce) -> {
            if (!(ce instanceof MethodModel m) || !m.flags().has(AccessFlag.NATIVE)) {
                cb.with(ce);
                return;
            }
            if (!m.flags().has(AccessFlag.STATIC)) throw new IllegalStateException("instance native " + m.methodName());
            String name = m.methodName().stringValue();
            MethodTypeDesc type = m.methodTypeSymbol();
            cb.withMethod(PREFIX + name, type, ClassFile.ACC_PRIVATE | ClassFile.ACC_STATIC | ClassFile.ACC_NATIVE, mb -> {});
            cb.withMethodBody(name, type, m.flags().flagsMask() & ~ClassFile.ACC_NATIVE, code -> {
                code.invokestatic(GL, "getCapabilities", GET_CAPABILITIES).pop();
                int slot = 0;
                for (ClassDesc p : type.parameterList()) {
                    TypeKind k = TypeKind.from(p);
                    code.loadLocal(k, slot);
                    slot += k.slotSize();
                }
                code.invokestatic(self, PREFIX + name, type);
                code.return_(TypeKind.from(type.returnType()));
            });
        });
    }
}
