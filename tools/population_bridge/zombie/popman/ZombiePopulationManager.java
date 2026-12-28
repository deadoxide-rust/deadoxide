package zombie.popman;

import java.nio.ByteBuffer;

/** Exact native signatures from the installed game's ZombiePopulationManager. */
public final class ZombiePopulationManager {
    public static native void n_init(boolean client, boolean server, int x, int y, int w, int h);
    public static native void n_configFloat(String key, float value);
    public static native void n_configInt(String key, int value);
    public static native void n_setOutfitNames(String[] names);
    public static native void n_setSpawnOrigins(int[] rects);
    public static native void n_loadChunk(int x, int y, boolean loaded);
    public static native void n_loadedAreas(int count, int[] rects, boolean serverCells);
    public static native void n_updateMain(float multiplier, double worldAgeHours);
    public static native void n_updateThread();
    public static native boolean n_hasDataForThread();
    public static native boolean n_shouldWait();
    public static native int n_getAddZombieCount();
    public static native int n_getAddZombieData(int offset, ByteBuffer data);
    public static native int n_registerZombie(float x, float y, float z, byte dir, int outfit, int state, int id);
    public static native void n_releaseZombie(int id);
    public static native void n_addZombie(float x, float y, float z, byte dir, int outfit, int state, int tx, int ty, int id);
    public static native void n_updateRealZombies(int count, int[] idsAndStates, float[] xyz);
    public static native void n_worldSound(int x, int y, int radius, int volume);
    public static native void n_aggroTarget(int id, int x, int y);
    public static native void n_save();
    public static native void n_stop();
}
