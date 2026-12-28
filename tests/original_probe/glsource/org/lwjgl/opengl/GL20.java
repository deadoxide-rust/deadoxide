package org.lwjgl.opengl;

import java.nio.IntBuffer;
import java.util.ArrayList;
import java.util.List;

/**
 * worldshaders: GL20 with no driver behind it. It keeps what the game asks of it and answers that everything works; a
 * program has the active sampler2D uniforms named in ACTIVE.
 */
public final class GL20 {
    public static final List<String> LOG = new ArrayList<>();
    public static final List<String> ACTIVE = new ArrayList<>();
    static final List<String> NAMES = new ArrayList<>();
    static final List<Integer> TYPES = new ArrayList<>();
    static int programs;

    public static int glCreateProgram() { return ++programs; }

    public static int glCreateShader(int type) {
        TYPES.add(type);
        return TYPES.size();
    }

    public static void glShaderSource(int shader, CharSequence source) {
        LOG.add("SOURCE " + (TYPES.get(shader - 1) == 35633 ? "Vert" : "Frag") + "\n" + source);
    }

    public static int glGetUniformLocation(int program, CharSequence name) {
        LOG.add("UNIFORM " + name);
        NAMES.add(name.toString());
        return NAMES.size() - 1;
    }

    public static void glUniform1i(int location, int value) { LOG.add("UNIT " + NAMES.get(location) + " " + value); }

    public static int glGetProgrami(int program, int name) { return name == 35718 ? ACTIVE.size() : 1; }

    public static String glGetActiveUniform(int program, int index, int maxLength, IntBuffer size, IntBuffer type) {
        size.put(0, 1);
        type.put(0, 35678);
        return ACTIVE.get(index);
    }

    public static int glGetShaderi(int shader, int name) { return 0; }
    public static int glGetAttribLocation(int program, CharSequence name) { return 0; }
    public static void glCompileShader(int shader) {}
    public static void glAttachShader(int program, int shader) {}
    public static void glDetachShader(int program, int shader) {}
    public static void glDeleteShader(int shader) {}
    public static void glDeleteProgram(int program) {}
    public static void glLinkProgram(int program) {}
    public static void glValidateProgram(int program) {}
    public static void glUseProgram(int program) {}
}
