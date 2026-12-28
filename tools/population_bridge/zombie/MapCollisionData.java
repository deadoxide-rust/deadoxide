package zombie;

import java.nio.ByteBuffer;

/** JNI host for the original native MapCollisionData; no game classes are loaded. */
public final class MapCollisionData {
    public static native void n_init(int x, int y, int w, int h);
    public static native void n_initMetaGrid(int x, int y, int w, int h);
    public static native void n_initMetaCell(int x, int y, String path);
    public static native void n_initMetaChunk(int x, int y, int cx, int cy, int intensity);
    public static native void n_setGameState(String key, boolean value);
    public static native void n_setGameState(String key, int value);
    public static native void n_setGameState(String key, String value);
    public static native void n_chunkUpdateTask(int x, int y, byte[] bits);
    public static native void n_squareUpdateTask(int count, ByteBuffer buffer);
    public static native void n_update();
    public static native boolean n_hasDataForThread();
    public static native boolean n_shouldWait();
    public static native void n_save();
    public static native void n_stop();

    private static void writeToStdErr(String message) {
        System.err.println(message);
    }
    private static void writeToLog(int severity, String message) {
        System.err.println("PZPopMan[" + severity + "]: " + message);
    }
}
