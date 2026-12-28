import java.io.PrintStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.function.Supplier;
import org.lwjgl.opengl.GLCapabilities;
import zombie.ZomboidFileSystem;
import zombie.core.SceneShaderStore;
import zombie.core.opengl.Shader;

/**
 * worldshaders: SceneShaderStore.initShaders and the shaders of the water, the puddles and the sky, compiled by the
 * original against a GL20 (glsource/) that only writes down what it is given.
 */
public final class WorldShadersProbe {
    static final StringBuilder OUT = new StringBuilder();
    static List<String> log;
    static List<String> active;

    @SuppressWarnings("unchecked")
    public static void main(String[] args) throws Exception {
        PrintStream result = System.out;
        System.setOut(System.err);
        ZomboidFileSystem.instance.setCacheDir(args[0]);
        ZomboidFileSystem.instance.init();
        Class<?> gl = Class.forName("org.lwjgl.opengl.GL20");
        log = (List<String>) gl.getField("LOG").get(null);
        active = (List<String>) gl.getField("ACTIVE").get(null);
        // Core.getUseOpenGL21 asks the window's driver: one with OpenGL 3.3
        Field unsafeField = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        unsafeField.setAccessible(true);
        var unsafe = (sun.misc.Unsafe) unsafeField.get(null);
        Object capabilities = unsafe.allocateInstance(GLCapabilities.class);
        unsafe.putBoolean(capabilities, unsafe.objectFieldOffset(GLCapabilities.class.getField("OpenGL33")), true);
        for (Field f : Class.forName("org.lwjglx.opengl.Display").getDeclaredFields())
            if (f.getType() == GLCapabilities.class) {
                f.setAccessible(true);
                f.set(null, capabilities);
            }

        SceneShaderStore.initShaders();
        // the order they were made in
        for (Shader s : new Shader[] {SceneShaderStore.cutawayAttachedShader, SceneShaderStore.opaqueDepthShader,
            SceneShaderStore.tileDepthShader, SceneShaderStore.tileSeamShader, SceneShaderStore.weatherShader,
            SceneShaderStore.blurShader, SceneShaderStore.chunkRenderShader}) {
            String name = s.getName();
            Class<?> type = s.getClass();
            // a program compiles once: a new one, alone, for the log
            show(name, () -> make(type, name));
        }
        show("default", () -> new zombie.core.DefaultShader("default"));
        for (String q : new String[] {"puddles_lq", "puddles_mq", "puddles_hq"})
            show(q, () -> new zombie.iso.PuddlesShader(q));
        for (String q : new String[] {"water", "water_hq"}) show(q, () -> new zombie.iso.WaterShader(q));
        for (String q : new String[] {"skybox", "skybox_hires"}) show(q, () -> make("zombie.iso.sprite.SkyBoxShader", q));
        for (String q : new String[] {"vehicle", "basicEffect", "missing"})
            show(q, () -> new zombie.tileDepth.TileDepthShader(q));
        result.write(OUT.toString().getBytes(StandardCharsets.UTF_8));
        result.flush();
        Runtime.getRuntime().halt(0);
    }

    static Shader make(Object type, String name) {
        try {
            Class<?> c = type instanceof Class<?> k ? k : Class.forName((String) type);
            Constructor<?> made = c.getDeclaredConstructor(String.class);
            made.setAccessible(true);
            return (Shader) made.newInstance(name);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    static void show(String name, Supplier<Shader> shader) {
        OUT.append("== ").append(name).append('\n');
        log.clear();
        active.clear();
        // ChunkRenderShader sets its units through the program's own list of uniforms
        if (name.equals("chunkShader")) active.addAll(List.of("DIFFUSE", "DEPTH"));
        if (!shader.get().isCompiled()) {
            OUT.append("not compiled\n");
            return;
        }
        // every program looks for these two groups itself: ShaderProgram.onCompileSuccess and invokeProgramCompiledEvent
        int own = log.lastIndexOf("UNIFORM UVScale9");
        for (int i = 0; i < log.size(); i++)
            if (log.get(i).startsWith("SOURCE")) OUT.append(log.get(i)).append('\n');
        for (String kind : new String[] {"UNIFORM", "UNIT"})
            for (int i = own + 1; i < log.size(); i++)
                if (log.get(i).startsWith(kind + " ")) OUT.append(log.get(i)).append('\n');
    }
}
