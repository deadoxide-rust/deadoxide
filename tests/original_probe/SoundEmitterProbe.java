import fmod.fmod.FMODAudio;
import fmod.fmod.FMODManager;
import fmod.fmod.FMODSoundEmitter;
import fmod.fmod.FMOD_GUID;
import fmod.fmod.FMOD_STUDIO_EVENT_DESCRIPTION;
import fmod.fmod.FMOD_STUDIO_PARAMETER_DESCRIPTION;
import fmod.fmod.FMOD_STUDIO_PARAMETER_ID;
import fmod.fmod.SoundListener;
import fmod.javafmodJNI;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Random;
import zombie.AmbientStreamManager;
import zombie.DummyAmbientStreamManager;
import zombie.GameSounds;
import zombie.SoundManager;
import zombie.audio.BaseSoundBank;
import zombie.audio.FMODLocalParameter;
import zombie.audio.GameSound;
import zombie.audio.GameSoundClip;
import zombie.characters.CharacterSoundEmitter;
import zombie.characters.IsoPlayer;
import zombie.characters.SurvivorDesc;
import zombie.core.Core;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoWorld;
import zombie.network.GameServer;
import zombie.scripting.objects.AmmoType;

/**
 * The ORIGINAL FMODSoundEmitter, SoundManager, CharacterSoundEmitter and GameSounds over a recording native class
 * (fmodstub/fmod/javafmodJNI.java): every command prints its result and the native calls it made. Pairs with
 * `pz-dump soundemitter`. a[1] = the event and parameter tables `pz-dump fmodtable` printed (proven by `fmodevents`).
 */
public final class SoundEmitterProbe {
    static PrintStream out;
    static int n;

    static final class Param extends FMODLocalParameter {
        float next;
        Param(String name) { super(name); }
        @Override public float calculateCurrentValue() { return next; }
    }

    static void set(Class<?> c, Object o, String name, Object v) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        f.set(o, v);
    }

    static Object get(Class<?> c, Object o, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static void line(String cmd, Object result) {
        out.println(n++ + " " + cmd + " = " + result);
        for (String l : javafmodJNI.log) out.println("  " + l);
        javafmodJNI.log.clear();
    }

    static long lcg = 42;
    static int rnd(int k) {
        lcg = lcg * 6364136223846793005L + 1442695040888963407L;
        return (int) ((lcg >>> 33) % k);
    }

    static ArrayList<String> tables(String file) throws Exception {
        @SuppressWarnings("unchecked") HashMap<String, FMOD_STUDIO_EVENT_DESCRIPTION> events =
            (HashMap<String, FMOD_STUDIO_EVENT_DESCRIPTION>) get(FMODManager.class, FMODManager.instance, "eventDescriptionMap");
        @SuppressWarnings("unchecked") HashMap<String, FMOD_STUDIO_PARAMETER_DESCRIPTION> params =
            (HashMap<String, FMOD_STUDIO_PARAMETER_DESCRIPTION>) get(FMODManager.class, FMODManager.instance, "parameterDescriptionMap");
        events.clear();
        params.clear();
        ArrayList<FMOD_STUDIO_PARAMETER_DESCRIPTION> list = new ArrayList<>();
        for (String l : Files.readAllLines(Path.of(file))) {
            String[] p = l.split("\t", -1);
            if (p[0].equals("P")) {
                int ix = list.size();
                FMOD_STUDIO_PARAMETER_DESCRIPTION d = new FMOD_STUDIO_PARAMETER_DESCRIPTION(p[1], new FMOD_STUDIO_PARAMETER_ID(ix + 1), Integer.parseInt(p[2]), ix);
                list.add(d);
                params.put(p[1], d);
                javafmodJNI.parameterNames.put(ix + 1L, p[1]);
            } else {
                long address = events.size() + 1;
                FMOD_STUDIO_EVENT_DESCRIPTION d = new FMOD_STUDIO_EVENT_DESCRIPTION(address, p[1], new FMOD_GUID(0), p[2].equals("true"), Long.parseLong(p[3]));
                for (String s : p[4].split(" ")) if (!s.isEmpty()) d.parameters.add(list.get(Integer.parseInt(s)));
                events.put(p[1].toLowerCase(java.util.Locale.ENGLISH), d);
                javafmodJNI.eventNames.put(address, p[1]);
            }
        }
        // the sounds the scripts loaded, now with their events (GameSounds.initClipEvents)
        @SuppressWarnings("unchecked") ArrayList<GameSound> sounds = (ArrayList<GameSound>) get(GameSounds.class, null, "sounds");
        var init = GameSounds.class.getDeclaredMethod("initClipEvents", GameSound.class);
        init.setAccessible(true);
        for (GameSound s : sounds) init.invoke(null, s);
        ArrayList<String> names = new ArrayList<>();
        for (GameSound s : sounds) if (GameSounds.isKnownSound(s.getName())) names.add(s.getName());
        names.sort(String::compareTo);
        return names;
    }

    static boolean interesting(String name) {
        GameSound s = GameSounds.getSound(name);
        FMOD_STUDIO_PARAMETER_DESCRIPTION progress = FMODManager.instance.getParameterDescription("ActionProgressPercent");
        if (s.clips.size() > 1 || s.maxInstancesPerEmitter > 0) return true;
        for (GameSoundClip c : s.clips) if (c.hasSustainPoints(false) || c.hasParameter(false, progress)) return true;
        return false;
    }

    static boolean hasFile(String name) {
        for (GameSoundClip c : GameSounds.getSound(name).clips) if (c.file != null) return true;
        return false;
    }

    static void time(long t) throws Exception { set(FMODSoundEmitter.class, null, "currentTimeMs", t); }

    static void random(ArrayList<String> names, int commands) throws Exception {
        ArrayList<String> some = new ArrayList<>();
        names.removeIf(SoundEmitterProbe::hasFile);
        for (String s : names) if (interesting(s)) some.add(s);
        out.println("SOUNDS " + names.size() + " " + some.size());
        String[] paramNames = {"ShoeType", "CharacterMovementSpeed", "FootstepMaterial", "Inside", "RainIntensity", "ActionProgressPercent"};
        SoundManager owner = new SoundManager();
        Param[] params = new Param[paramNames.length];
        for (int i = 0; i < params.length; i++) params[i] = new Param(paramNames[i]);
        for (int i = 0; i < 4; i++) owner.getFMODParameters().add(params[i]);
        FMODSoundEmitter[] em = new FMODSoundEmitter[3];
        for (int i = 0; i < em.length; i++) em[i] = new FMODSoundEmitter();
        em[0].parameterUpdater = owner;
        em[1].parameterUpdater = owner;
        em[1].addParameter(params[4]);
        em[1].addParameter(params[1]);
        long[] refs = new long[8];
        long now = 1000;
        time(now);
        for (int k = 0; k < commands; k++) {
            int ei = rnd(3);
            FMODSoundEmitter e = em[ei];
            int op = rnd(40);
            long ref = refs[rnd(refs.length)];
            String name = rnd(3) == 0 ? names.get(rnd(names.size())) : some.get(rnd(Math.min(some.size(), 10)));
            String cmd = ei + " ";
            Object r = "";
            switch (op) {
                case 0, 1, 2, 3, 4, 5, 6, 7 -> { cmd += "play " + name; r = e.playSound(name); refs[rnd(refs.length)] = (Long) r; }
                case 8 -> { cmd += "playat " + name; r = e.playSound(name, 10 + rnd(5), 20 + rnd(5), rnd(3)); refs[rnd(refs.length)] = (Long) r; }
                case 9 -> { cmd += "playsquare " + name; r = e.playSound(name, new IsoGridSquare(IsoWorld.instance.currentCell, null, 30 + rnd(5), 40 + rnd(5), rnd(3))); refs[rnd(refs.length)] = (Long) r; }
                case 10 -> { cmd += "playimplsquare " + name; r = e.playSoundImpl(name, new IsoGridSquare(IsoWorld.instance.currentCell, null, 30 + rnd(5), 40 + rnd(5), rnd(3))); refs[rnd(refs.length)] = (Long) r; }
                case 11 -> { cmd += "stop " + ref; e.stopSound(ref); }
                case 12 -> { cmd += "stopdelay " + ref; e.stopSoundDelayRelease(ref); }
                case 13 -> { cmd += "stoplocal " + ref; e.stopSoundLocal(ref); }
                case 14, 15 -> { cmd += "stoptrigger " + ref; e.stopOrTriggerSound(ref); }
                case 16 -> { cmd += "stoptriggerlocal " + ref; e.stopOrTriggerSoundLocal(ref); }
                case 17 -> { cmd += "stopname " + name; e.stopSoundByName(name); }
                case 18 -> { cmd += "stoptriggername " + name; e.stopOrTriggerSoundByName(name); }
                case 19 -> { float v = rnd(11) / 10.0F; cmd += "setvolume " + ref + " " + v; e.setVolume(ref, v); }
                case 20 -> { cmd += "setvolumeall"; e.setVolumeAll(rnd(11) / 10.0F); }
                case 21 -> { cmd += "cue " + ref; e.triggerCue(ref); }
                case 22 -> { if (rnd(4) == 0) { cmd += "stopall"; e.stopAll(); } else cmd += "nothing"; }
                case 23, 24 -> { String p = paramNames[rnd(paramNames.length)]; float v = rnd(9); cmd += "param " + ref + " " + p + " " + v; e.setParameterValueByName(ref, p, v); }
                case 25 -> { cmd += "timeline " + ref; e.setTimelinePosition(ref, "Marker"); }
                case 26 -> { cmd += "restart " + ref; r = e.restart(ref); }
                case 27 -> { cmd += "query " + ref + " " + name; r = e.isPlaying(ref) + " " + e.isPlaying(name) + " " + e.hasSustainPoints(ref) + " " + e.isUsingParameter(ref, paramNames[rnd(paramNames.length)]) + " " + e.isEmpty() + " " + e.hasSoundsToStart(); }
                case 28 -> { e.setPos(rnd(20) / 4.0F, rnd(20) / 4.0F, rnd(4) / 2.0F); cmd += "positions"; e.updatePositionsOnly(); }
                case 29 -> { now += 100 + rnd(900); time(now); cmd += "time " + now; }
                case 30, 31, 32 -> { int s = rnd(5); cmd += "state " + ref + " " + s; javafmodJNI.states.put(ref, s); javafmodJNI.positions.put(ref, (long) rnd(20) * 1000); }
                case 33 -> { int p = rnd(params.length); params[p].next = rnd(5); cmd += "next " + p; if (p < 4) owner.getFMODParameters().update(); }
                case 34 -> { cmd += "clear"; if (e.isEmpty()) e.clearParameters(); if (ei == 1 && e.isEmpty()) { e.addParameter(params[4]); e.addParameter(params[1]); } }
                default -> { cmd += "tick"; e.tick(); }
            }
            line(cmd, r);
        }
    }

    static void manager() throws Exception {
        SoundManager sm = new SoundManager();
        SoundManager.instance = sm;
        AmbientStreamManager.instance = new DummyAmbientStreamManager();
        sm.setSoundVolume(0.7F); sm.setMusicVolume(0.3F); sm.setAmbientVolume(0.2F); sm.setVehicleEngineVolume(0.5F);
        line("volumes", sm.getSoundVolume() + " " + sm.getMusicVolume() + " " + sm.getAmbientVolume() + " " + sm.getVehicleEngineVolume());
        sm.Update(); line("update", "");
        sm.setMusicState("InGame"); sm.Update(); line("update ingame", "");
        for (String s : new String[] {"UIActivateButton", "UIToggleTickBox", "UISelectListItem", "NoSuchSound", "UIActivateButton"}) {
            long i = sm.playUISound(s);
            line("ui " + s, i + " " + sm.isPlayingUISound(s) + " " + sm.isPlayingUISound(i));
            if (s.equals("UIToggleTickBox")) { sm.stopUISound(i); line("stopui", ""); }
        }
        sm.setUiSoundMuted(true); line("ui muted", sm.playUISound("UIActivateButton")); sm.setUiSoundMuted(false);
        for (long i = 101; i < 140; i++) if (javafmodJNI.states.containsKey(i)) javafmodJNI.states.put(i, 2);
        sm.Update(); line("update after the ends", "");
        sm.pauseSoundAndMusic(); line("pause", GameSounds.soundIsPaused);
        sm.resumeSoundAndMusic(); line("resume", GameSounds.soundIsPaused);
        sm.playMusic("PlayerDied"); line("music", sm.isPlayingMusic() + " " + sm.getCurrentMusicName() + " " + sm.getCurrentMusicLibrary());
        sm.playMusic("PlayerDied"); line("music again", sm.isPlayingMusic());
        sm.stopMusic("other"); line("stopmusic other", sm.isPlayingMusic());
        sm.stopMusic("playerdied"); line("stopmusic", sm.isPlayingMusic() + " " + sm.getCurrentMusicName());
        sm.playNightAmbient("MetaOwl"); line("night", sm.getAmbientPieces().size());
        sm.playNightAmbient("MetaOwl"); line("night again", sm.getAmbientPieces().size());
        sm.Update(); line("update night", sm.getAmbientPieces().size());
        sm.allowMusic = false; sm.Update(); line("update no music", "");
        sm.allowMusic = true;
        IsoPlayer p = new IsoPlayer(IsoWorld.instance.currentCell, new SurvivorDesc(), 4000, 4000, 0);
        javafmodJNI.log.clear();
        p.setX(4000.25F); p.setY(4001.5F); p.setZ(1.0F);
        IsoPlayer.players[0] = p; IsoPlayer.setInstance(p);
        sm.Update(); line("update player", "");
        line("ui player", sm.playUISound("UIActivateButton"));
        GameSounds.fix3DListenerPosition(true); line("listener menu", "");
        GameSounds.fix3DListenerPosition(false); line("listener world", "");
        SoundListener l = new SoundListener(0); l.setPos(p.getX(), p.getY(), p.getZ()); l.tick(); line("listener tick", "");
        line("inrange", sm.isListenerInRange(4003.25F, 4005.5F, 5.0F) + " " + sm.isListenerInRange(4003.25F, 4005.5F, 5.01F));
        IsoGridSquare sq = new IsoGridSquare(IsoWorld.instance.currentCell, null, 4003, 4004, 1);
        FMODAudio a = (FMODAudio) sm.PlayWorldSound("WoodDoorOpen", sq, 0.0F, 10.0F, 1.0F, false);
        line("world sound", a.isPlaying());
        a.setVolume(0.5F); a.emitter.tick(); line("world tick", a.isPlaying()); a.stop(); line("world stop", a.isPlaying());
        line("play sound", sm.PlaySound("NoSuchSound2", false, 1.0F) == null);
        sm.PlayWorldSoundWav("Thunder", sq, 0.0F, 10.0F, 1.0F, 3, false); line("world wav choice", "");
        for (int k = 0; k < 3; k++) { sm.playImpactSound(sq, AmmoType.SHOTGUN_SHELLS, zombie.iso.enums.MaterialType.Metal); line("impact", ""); }
        GameSounds.previewSound("WoodDoorOpen"); line("preview", GameSounds.isPreviewPlaying());
        GameSounds.previewSound("PlayerDied"); line("preview music", GameSounds.isPreviewPlaying());
        GameSounds.stopPreview(); line("preview stop", GameSounds.isPreviewPlaying());
        // a `file =` sound without a position
        FMODSoundEmitter f = new FMODSoundEmitter();
        long c = f.playSound("TutorialZombie"); line("file", f.isPlaying(c));
        f.tick(); line("file tick", f.isPlaying(c));
        f.set3D(c, true); f.setPitch(c, 0.5F); f.tick(); line("file 3d", f.isPlaying(c));
        javafmodJNI.states.put(c, 2); f.tick(); line("file end", f.isPlaying(c));
        // the registered emitters are a HashSet: no order to compare
        sm.stop(); java.util.Collections.sort(javafmodJNI.log); line("stop", "");
    }

    static void character() throws Exception {
        IsoPlayer p = IsoPlayer.players[0];
        CharacterSoundEmitter ce = new CharacterSoundEmitter(p);
        for (String s : new String[] {"vocals", "footsteps", "extra"}) ((FMODSoundEmitter) get(CharacterSoundEmitter.class, ce, s)).parameterUpdater = null;
        ce.set(1.5F, 2.5F, 1.0F);
        for (int k = 0; k < 6; k++) {
            ce.playFootsteps("HumanFootstepsCombined", 1.0F);
            line("footstep", get(CharacterSoundEmitter.class, ce, "footstep1") + " " + get(CharacterSoundEmitter.class, ce, "footstep2"));
            if (k == 3) javafmodJNI.states.put((Long) get(CharacterSoundEmitter.class, ce, "footstep1"), 2);
            ce.tick(); line("tick", ce.isClear());
        }
        long v = ce.playVocals("VoiceMalePainFromLacerate"); line("vocals", ce.isPlaying(v) + " " + ce.isPlaying("VoiceMalePainFromLacerate") + " " + ce.hasSoundsToStart());
        long x = ce.playSound("EatingFruit"); line("extra", ce.isPlaying(x));
        ce.set(3.0F, 2.5F, 1.0F); ce.updatePositionsOnly(); line("positions", "");
        ce.tick(); line("tick", "");
        ce.set(4.0F, 2.5F, 1.0F); ce.updatePositionsOnly(); line("positions", "");
        ce.setVolume(x, 0.25F); ce.tick(); line("volume", "");
        ce.stopOrTriggerSound(x); line("stoptrigger", ce.isPlaying(x));
        ce.stopSound(v); line("stopsound", ce.isPlaying(v));
        ce.stopAll(); line("stopall", ce.isEmpty());
    }

    public static void main(String[] args) throws Exception {
        ServerHarness.run(args[0], o -> {
            out = o;
            Field rand = RandAbstract.class.getDeclaredField("rand");
            rand.setAccessible(true);
            GameServer.server = false;
            Core.soundDisabled = false;
            IsoPlayer.players[0] = null;
            IsoPlayer.setInstance(null);
            BaseSoundBank.instance = new fmod.fmod.FMODSoundBank();
            SoundManager.instance = new SoundManager();
            ArrayList<String> names = tables(args[1]);
            rand.set(RandStandard.INSTANCE, new Random(7));
            javafmodJNI.log.clear();
            random(names, Integer.parseInt(args[2]));
            out.println("MANAGER");
            rand.set(RandStandard.INSTANCE, new Random(8));
            manager();
            out.println("CHARACTER");
            rand.set(RandStandard.INSTANCE, new Random(9));
            character();
        });
    }
}
