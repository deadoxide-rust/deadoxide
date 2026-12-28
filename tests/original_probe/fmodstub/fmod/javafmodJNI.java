package fmod;

import fmod.fmod.FMOD_STUDIO_EVENT_CALLBACK;
import java.util.ArrayList;
import java.util.HashMap;

/**
 * A stand-in for the game's native FMOD class: every call is written to `log`, handles are counted, playback states and
 * timeline positions are what the probe set. It is compiled into its own folder and put in front of the original with
 * -Xbootclasspath/a, so that the ORIGINAL fmod.javafmod, FMODManager, FMODSoundEmitter and SoundManager run on it.
 * A method that is not here was not needed by a case (NoSuchMethodError).
 */
public class javafmodJNI {
    public static final ArrayList<String> log = new ArrayList<>();
    public static final HashMap<Long, String> eventNames = new HashMap<>();
    public static final HashMap<Long, String> parameterNames = new HashMap<>();
    public static final HashMap<Long, Integer> states = new HashMap<>();
    public static final HashMap<Long, Long> positions = new HashMap<>();
    static final HashMap<String, Long> paths = new HashMap<>();
    static long next = 100;

    static long add(String s) { log.add(s); return 0; }
    static String file(String f) { return f.replace('\\', '/').replaceFirst("^.*/media/", "media/"); }
    static long path(String p) { return paths.computeIfAbsent(p, k -> 1000000L + paths.size()); }
    static String pathOf(long h) {
        for (var e : paths.entrySet()) if (e.getValue() == h) return e.getKey();
        return "?" + h;
    }

    public static void init() { }
    public static long FMOD_Studio_CreateEventInstance(long d) { long i = ++next; add("create " + eventNames.get(d) + " -> " + i); return i; }
    public static int FMOD_Studio_LoadEventSampleData(long d) { add("samples " + eventNames.get(d)); return 0; }
    public static void FMOD_Studio_EventInstance_SetProperty(long i, int p, float v) { add("property " + i + " " + p + " " + v); }
    public static int FMOD_Studio_EventInstance_SetParameterByID(long i, long id, float v, boolean s) { add("param " + i + " " + parameterNames.get(id) + " " + v); return 0; }
    public static int FMOD_Studio_EventInstance_SetParameterByName(long i, String n, float v) { add("paramname " + i + " " + n + " " + v); return 0; }
    public static int FMOD_Studio_EventInstance_SetVolume(long i, float v) { add("volume " + i + " " + v); return 0; }
    public static int FMOD_Studio_EventInstance3D(long i, float x, float y, float z) { add("pos " + i + " " + x + " " + y + " " + z); return 0; }
    public static void FMOD_Studio_StartEvent(long i) { states.put(i, 0); add("start " + i); }
    public static int FMOD_Studio_EventInstance_Stop(long i, boolean im) { add("stop " + i + " " + im); return 0; }
    public static int FMOD_Studio_ReleaseEventInstance(long i) { add("release " + i); return 0; }
    public static int FMOD_Studio_EventInstance_KeyOff(long i) { add("keyoff " + i); return 0; }
    public static int FMOD_Studio_GetPlaybackState(long i) { return states.getOrDefault(i, 2); }
    public static long FMOD_Studio_GetTimelinePosition(long i) { return positions.getOrDefault(i, 0L); }
    public static int FMOD_Studio_EventInstance_SetTimelinePosition(long i, int p) { add("timeline " + i + " " + p); return 0; }
    // the timeline callbacks are not ported (see audio_system.rs)
    public static int FMOD_Studio_EventInstance_SetCallback(long i, FMOD_STUDIO_EVENT_CALLBACK c, int m) { return 0; }
    public static int FMOD_Studio_System_SetParameterByID(long id, float v, boolean s) { add("global " + parameterNames.get(id) + " " + v); return 0; }
    public static long FMOD_Studio_System_GetVCA(String p) { return path(p); }
    public static int FMOD_Studio_VCA_SetVolume(long h, float v) { add("vca " + pathOf(h) + " " + v); return 0; }
    public static long FMOD_Studio_System_GetBus(String p) { return path(p); }
    public static int FMOD_Studio_Bus_SetPaused(long h, boolean p) { add("bus " + pathOf(h) + " paused " + p); return 0; }
    public static int FMOD_Studio_SetNumListeners(int n) { add("listeners " + n); return 0; }
    public static void FMOD_Studio_Listener3D(int l, float x, float y, float z, float vx, float vy, float vz, float fx, float fy, float fz, float ux, float uy, float uz) {
        add("listener " + l + " " + x + " " + y + " " + z + " " + vx + " " + vy + " " + vz + " " + fx + " " + fy + " " + fz + " " + ux + " " + uy + " " + uz);
    }
    public static void FMOD_System_SetReverbDefault(int i, int p) { add("reverb " + i + " " + p); }
    public static long FMOD_System_GetMasterChannelGroup() { return 1; }
    public static int FMOD_ChannelGroup_Stop(long g) { add("master stop"); return 0; }
    public static int FMOD_ChannelGroup_SetPaused(long g, boolean p) { add("nonbank paused " + p); return 0; }
    public static int FMOD_ChannelGroup_SetVolume(long g, float v) { return 0; }
    public static int FMOD_System_Update() { add("update"); return 0; }
    public static long FMOD_System_CreateSound(String f, long m) { long i = ++next; add("sound " + file(f) + " " + m + " -> " + i); return i; }
    public static long FMOD_System_PlaySound(long s, long p) { long i = ++next; states.put(i, 0); add("play " + s + " " + (p != 0) + " -> " + i); return i; }
    public static int FMOD_Channel_SetVolume(long c, float v) { add("cvolume " + c + " " + v); return 0; }
    public static int FMOD_Channel_SetPitch(long c, float v) { add("cpitch " + c + " " + v); return 0; }
    public static int FMOD_Channel_SetPriority(long c, int p) { add("cpriority " + c + " " + p); return 0; }
    public static int FMOD_Channel_SetChannelGroup(long c, long g) { add("cgroup " + c); return 0; }
    public static int FMOD_Channel_SetMode(long c, long m) { add("cmode " + c + " " + m); return 0; }
    public static int FMOD_Channel_Set3DAttributes(long c, float x, float y, float z, float vx, float vy, float vz) { add("cpos " + c + " " + x + " " + y + " " + z + " " + vx + " " + vy + " " + vz); return 0; }
    // FMODManager.channelGroupInGameNonBankSounds is 0 in the probe
    public static int FMOD_Channel_SetPaused(long c, long p) { add((c == 0 ? "nonbank" : "cpaused " + c) + (c == 0 ? " paused " : " ") + (p != 0)); return 0; }
    public static boolean FMOD_Channel_IsPlaying(long c) { return states.getOrDefault(c, 2) != 2; }
    public static int FMOD_Channel_Stop(long c) { states.put(c, 2); add("cstop " + c); return 0; }
    public static int FMOD_Sound_Release(long s) { return 0; }
}
