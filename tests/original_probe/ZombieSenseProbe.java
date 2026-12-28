import java.io.PrintStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import zombie.GameTime;
import zombie.SandboxOptions;
import zombie.WorldSoundManager;
import zombie.ai.ZombieGroupManager;
import zombie.characters.IsoPlayer;
import zombie.characters.IsoZombie;
import zombie.characters.SurvivorDesc;
import zombie.characters.ZombieGroup;
import zombie.characters.skills.PerkFactory;
import zombie.core.random.RandAbstract;
import zombie.core.random.RandStandard;
import zombie.core.skinnedmodel.population.OutfitRNG;
import zombie.iso.IsoCamera;
import zombie.iso.IsoCell;
import zombie.iso.IsoChunk;
import zombie.iso.IsoChunkMap;
import zombie.iso.IsoGridSquare;
import zombie.iso.IsoMovingObject;
import zombie.iso.IsoUtils;
import zombie.iso.IsoWorld;
import zombie.iso.Vector2;
import zombie.iso.weather.ClimateManager;
import zombie.network.GameServer;
import zombie.network.ServerLOS;
import zombie.network.ServerMap;
import zombie.scripting.objects.CharacterTrait;

/**
 * Oracle probe (tools/oracle.sh zombiesense): differential check of:
 * - WorldSoundManager (addSound, addSoundRepeating, getSoundZomb, getBiggestSoundZomb,
 *   getSoundAttract, getStressFromSounds, update, room muffling 1.2x/1.4x)
 * - IsoZombie.RespondToSound (sound attraction, react delay, turn alerted, pathToSound,
 *   repeating sound stop/ignore, shouldStopThumpingToRespondToSound)
 * - IsoZombie.setTurnAlertedValues & ZombieTurnAlerted full animation state cycle
 * - IsoZombie.spotted / spottedNew / spottedOld (updateVisionRadius, closeSneakBonusCoeff,
 *   getObstacleMod, getSneakSpotMod, checkIsNearWall, traits, Sneak/Lightfoot XP rolls)
 * - ZombieGroupManager & ZombieGroup (formation, freeGroups recycling, leader spread-out,
 *   member rallying, preupdate expiry)
 * - GameTime.isZombieInactivityPhase & IsoZombie.makeInactive (ActiveOnly=1/2/3, DayNightCycle=1/2/3)
 */
public class ZombieSenseProbe {
    static final int BLOCK_X = 1034;
    static final int BLOCK_Y = 1458;

    static void setupChunks(IsoCell cell) throws Exception {
        if (!ActionContextProbe.chunksLoaded) {
            ActionContextProbe.loadChunks(cell);
            ActionContextProbe.chunksLoaded = true;
            ServerLOS.init();
        }
        ZombieAiProbe.loadBlock(cell, BLOCK_X, BLOCK_Y);
    }

    static void setupSinglePlayerChunkMap(IsoCell cell) throws Exception {
        IsoPlayer.numPlayers = 1;
        IsoChunkMap cm = new IsoChunkMap(cell);
        cm.playerId = 0;
        cm.ignore = false;
        cm.worldX = BLOCK_X + 1;
        cm.worldY = BLOCK_Y;
        IsoChunk[] arr = (IsoChunk[]) ActionContextProbe.g(cm, "chunksSwapA");
        int w = IsoChunkMap.chunkGridWidth;
        ServerMap sm = ServerMap.instance;
        for (int wx = BLOCK_X; wx <= BLOCK_X + 1; wx++) {
            for (int wy = BLOCK_Y; wy <= BLOCK_Y + 1; wy++) {
                IsoChunk ch = null;
                for (Object o : sm.loadedCells) {
                    ServerMap.ServerCell sc = (ServerMap.ServerCell) o;
                    int cx = wx - sc.wx * 8, cy = wy - sc.wy * 8;
                    if (cx >= 0 && cx < 8 && cy >= 0 && cy < 8 && sc.chunks[cx][cy] != null) ch = sc.chunks[cx][cy];
                }
                arr[w * (wy - (cm.worldY - w / 2)) + (wx - (cm.worldX - w / 2))] = ch;
            }
        }
        cell.chunkMap[0] = cm;
    }

    static void resetRand(long seed) throws Exception {
        Field rf = RandAbstract.class.getDeclaredField("rand");
        rf.setAccessible(true);
        rf.set(RandStandard.INSTANCE, new Random(seed));
        Field idf = RandAbstract.class.getDeclaredField("id");
        idf.setAccessible(true);
        idf.set(RandStandard.INSTANCE, 0);
        OutfitRNG.setSeed(seed);
    }

    // Math.random draws from this holder's java.util.Random
    static void seedMathRandom(long seed) throws Exception {
        Field f = Class.forName("java.lang.Math$RandomNumberGeneratorHolder").getDeclaredField("randomNumberGenerator");
        f.setAccessible(true);
        ((Random) f.get(null)).setSeed(seed);
    }

    static int draws() throws Exception {
        return (Integer) ActionContextProbe.g(RandStandard.INSTANCE, "id");
    }

    static void setClimate(float rain, float fog, float daylight, float ambient, float viewDist, float renderAmbient) throws Exception {
        ClimateManager cm = ClimateManager.getInstance();
        BodyProbe.setField(cm.getClimateBool(ClimateManager.BOOL_IS_SNOW), "finalValue", false);
        BodyProbe.setField(cm.getClimateFloat(ClimateManager.FLOAT_PRECIPITATION_INTENSITY), "finalValue", rain);
        BodyProbe.setField(cm.getClimateFloat(ClimateManager.FLOAT_FOG_INTENSITY), "finalValue", fog);
        BodyProbe.setField(cm.getClimateFloat(ClimateManager.FLOAT_DAYLIGHT_STRENGTH), "finalValue", daylight);
        BodyProbe.setField(cm.getClimateFloat(ClimateManager.FLOAT_AMBIENT), "finalValue", ambient);
        BodyProbe.setField(cm.getClimateFloat(ClimateManager.FLOAT_VIEW_DISTANCE), "finalValue", viewDist);
        var rs = zombie.core.opengl.RenderSettings.getInstance().getPlayerSettings(0);
        ZombieProbe.set(rs, rs.getClass(), "ambient", renderAmbient);
    }

    static void setSquareLight(IsoGridSquare sq, float r, float g, float b, boolean canSee, boolean couldSee) throws Exception {
        if (sq == null) return;
        sq.lighting[0] = new IsoGridSquare.Lighting();
        sq.lighting[0].lightInfo().set(r, g, b, 1.0f);
        sq.setLightInfoServerGUIOnly(new zombie.core.textures.ColorInfo(r, g, b, 1.0f));
        sq.setCanSee(0, canSee);
        sq.setCouldSee(0, couldSee);
    }

    static void clearSounds(IsoCell cell) {
        WorldSoundManager.instance.KillCell();
        for (int wx = BLOCK_X; wx <= BLOCK_X + 1; wx++) {
            for (int wy = BLOCK_Y; wy <= BLOCK_Y + 1; wy++) {
                IsoChunk ch = cell.chunkMap[0].getChunk(
                    wx - (cell.chunkMap[0].worldX - IsoChunkMap.chunkGridWidth / 2),
                    wy - (cell.chunkMap[0].worldY - IsoChunkMap.chunkGridWidth / 2));
                if (ch != null) ch.soundList.clear();
            }
        }
    }

    static void removeMob(IsoCell cell, IsoMovingObject m) {
        if (m == null) return;
        m.removeFromSquare();
        cell.getObjectList().remove(m);
        if (m instanceof IsoZombie z) cell.getZombieList().remove(z);
    }

    static IsoPlayer makePlayer(IsoCell cell, float x, float y) {
        IsoMovingObject.setIDCount(0);
        int px = (int) Math.floor(x), py = (int) Math.floor(y);
        IsoPlayer pl = new IsoPlayer(cell, new SurvivorDesc(), px, py, 0);
        IsoGridSquare sq = cell.getGridSquare(px, py, 0);
        pl.setCurrent(sq);
        pl.setMovingSquareNow();
        pl.setX(x);
        pl.setY(y);
        pl.setZ(0);
        IsoPlayer.players[0] = pl;
        IsoPlayer.setInstance(pl);
        cell.getObjectList().add(pl);
        IsoCamera.setCameraCharacter(pl);
        return pl;
    }

    static IsoZombie makeZombie(IsoCell cell, float x, float y) {
        IsoZombie z = new IsoZombie(cell);
        IsoGridSquare sq = cell.getGridSquare((int) Math.floor(x), (int) Math.floor(y), 0);
        z.setCurrent(sq);
        z.setMovingSquareNow();
        z.setX(x);
        z.setY(y);
        z.setZ(0);
        cell.getObjectList().add(z);
        return z;
    }

    static String f(float v) { return Float.toString(v); }

    static String zombieSnap(IsoZombie z) throws Exception {
        Object pfb = z.getPathFindBehavior2();
        String ai = z.getCurrentState() == null ? "null" : z.getCurrentState().getClass().getSimpleName();
        String tv = z.getVariableString("turnalertedvalue");
        var lhs = z.getLastHeardSound();
        String lhsStr = (lhs == null || (lhs.x == -1 && lhs.y == -1 && lhs.z == -1)) ? "-" : (lhs.x + "," + lhs.y + "," + lhs.z);
        return "ai=" + ai
            + " ctx=" + z.getActionContext().getCurrentStateName()
            + " x=" + f(z.getX()) + " y=" + f(z.getY())
            + " dir=" + z.getDir()
            + " look=" + f(z.getLookAngleRadians())
            + " alerted=" + z.alerted
            + " tv=" + (tv == null || tv.isEmpty() ? "-" : tv)
            + " target=" + (z.getTarget() == null ? "-" : "player")
            + " goal=" + ActionContextProbe.g(pfb, "goal")
            + " pt=" + f((Float) ActionContextProbe.g(pfb, "targetX")) + "," + f((Float) ActionContextProbe.g(pfb, "targetY"))
            + " lhs=" + lhsStr
            + " sa=" + f((Float) ActionContextProbe.g(z, "soundAttract"))
            + " sat=" + f((Float) ActionContextProbe.g(z, "soundAttractTimeout"))
            + " srd=" + f((Float) ActionContextProbe.g(z, "soundReactDelay"))
            + " tsrs=" + f((Float) ActionContextProbe.g(z, "timeSinceRespondToSound"))
            + " repath=" + f(z.allowRepathDelay)
            + " inactive=" + z.inactive
            + " speed=" + z.speedType + ":" + ActionContextProbe.g(z, "walkType") + ":" + f(z.speedMod);
    }

    /** Section 1: WorldSoundManager attenuation, room muffling, life decay & RespondToSound full ticks. */
    static void runSoundScenarios(PrintStream out, IsoCell cell) throws Exception {
        out.println("SECTION sound");
        // Clear any leftover sounds
        clearSounds(cell);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.activeOnly, 1);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.hearing, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.sight, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.speed, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.strength, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.cognition, 3);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.memory, 2);
        setClimate(0.0f, 0.0f, 1.0f, 1.0f, 20.0f, 1.0f);

        // 1a: Sound attraction matrix across distances, rooms, hearing levels, weather, zombieIgnoreDist
        IsoPlayer pl = makePlayer(cell, 8280.5f, 11670.5f);
        resetRand(1001L);
        IsoZombie z = makeZombie(cell, 8280.5f, 11670.5f);
        Object srcA = new Object();
        Object srcB = new Object();
        // Outdoor square (8280,11670) vs indoor room square (8285,11668)
        IsoGridSquare sqOut = cell.getGridSquare(8280, 11670, 0);
        IsoGridSquare sqIn = cell.getGridSquare(8285, 11668, 0);
        out.println("ROOMS out=" + (sqOut.getRoom() != null) + " in=" + (sqIn.getRoom() != null));
        WorldSoundManager.WorldSound s1 = WorldSoundManager.instance.addSound(pl, 8282, 11670, 0, 20, 40, true, 0.0f, 1.0f);
        WorldSoundManager.WorldSound s2 = WorldSoundManager.instance.addSound(srcA, 8285, 11668, 0, 25, 60, false, 2.0f, 1.0f);
        WorldSoundManager.WorldSound s3 = WorldSoundManager.instance.addSoundRepeating(srcB, 8283, 11670, 0, 15, 30, false);
        for (int hearing : new int[]{1, 2, 3}) {
            z.hearing = hearing;
            for (float[] wf : new float[][]{{0.0f, 0.0f}, {0.6f, 0.2f}, {1.0f, 0.5f}}) {
                setClimate(wf[0], wf[1], 1.0f, 1.0f, 20.0f, 1.0f);
                float a1 = WorldSoundManager.instance.getSoundAttract(s1, z);
                float a2 = WorldSoundManager.instance.getSoundAttract(s2, z);
                float a3 = WorldSoundManager.instance.getSoundAttract(s3, z);
                WorldSoundManager.ResultBiggestSound big = WorldSoundManager.instance.getBiggestSoundZomb(8280, 11670, 0, true, z);
                int bigIdx = big.sound == s1 ? 1 : (big.sound == s2 ? 2 : (big.sound == s3 ? 3 : 0));
                float stress = WorldSoundManager.instance.getStressFromSounds(8280, 11670, 0);
                out.println("ATTRACT h=" + hearing + " r=" + f(wf[0]) + " f=" + f(wf[1])
                    + " a1=" + f(a1) + " a2=" + f(a2) + " a3=" + f(a3)
                    + " big=" + bigIdx + ":" + f(big.attract) + " stress=" + f(stress));
            }
        }
        // Life decay check: 17 updates
        for (int u = 1; u <= 17; u++) {
            WorldSoundManager.instance.update();
            out.println("DECAY u=" + u + " list=" + WorldSoundManager.instance.soundList.size()
                + " life1=" + s1.life + " chunk=" + sqOut.chunk.soundList.size());
        }
        removeMob(cell, z);
        removeMob(cell, pl);

        // 1b: Full RespondToSound + ZombieTurnAlerted + WalkTowardState ticks (clear LOS, repeating stop, turn directions)
        String[] soundCases = {
            // seed:ticks:zx,zy:sx,sy:rad:vol:rep:hearing:rain:fog
            "2001:140:8280.5,11670.5:8282,11670:25:50:0:2:0.0:0.0",
            "2002:140:8280.5,11670.5:8278,11670:25:50:0:2:0.0:0.0",
            "2003:140:8280.5,11670.5:8280,11668:25:50:0:2:0.0:0.0",
            "2004:140:8280.5,11670.5:8280,11673:25:50:0:1:0.5:0.2",
            "2005:140:8280.5,11670.5:8283,11670:25:50:1:2:0.0:0.0",
            "2006:140:8280.5,11670.5:8275,11670:30:80:1:2:0.0:0.0",
            // a wall in between: the heard position is off by Math.random
            "2007:140:8280.5,11670.5:8285,11668:25:50:0:2:0.0:0.0",
            "2008:140:8280.5,11670.5:8285,11668:40:50:0:2:0.8:0.0",
            "2009:140:8280.5,11670.5:8285,11668:40:50:0:1:0.8:0.0",
            "2010:140:8280.5,11670.5:8285,11668:60:50:0:3:0.8:0.0",
        };
        for (String sc : soundCases) {
            String[] p = sc.split(":");
            long seed = Long.parseLong(p[0]);
            int ticks = Integer.parseInt(p[1]);
            String[] zp = p[2].split(",");
            float zx = Float.parseFloat(zp[0]), zy = Float.parseFloat(zp[1]);
            String[] sp = p[3].split(",");
            int sx = Integer.parseInt(sp[0]), sy = Integer.parseInt(sp[1]);
            int rad = Integer.parseInt(p[4]), vol = Integer.parseInt(p[5]);
            boolean rep = p[6].equals("1");
            int hearing = Integer.parseInt(p[7]);
            float rain = Float.parseFloat(p[8]), fog = Float.parseFloat(p[9]);
            clearSounds(cell);
            ActionContextProbe.setOption(SandboxOptions.instance.lore.hearing, hearing);
            setClimate(rain, fog, 1.0f, 1.0f, 20.0f, 1.0f);
            IsoPlayer p2 = makePlayer(cell, 8290.5f, 11675.5f);
            resetRand(seed);
            seedMathRandom(seed);
            IsoZombie z2 = makeZombie(cell, zx, zy);
            Object soundSource = new Object();
            out.println("SOUNDCASE " + sc + " initDraws=" + draws());
            int prev = draws();
            for (int t = 1; t <= ticks; t++) {
                if (t == 10 || (rep && t % 15 == 10)) {
                    if (rep) WorldSoundManager.instance.addSoundRepeating(soundSource, sx, sy, 0, rad, vol, false);
                    else WorldSoundManager.instance.addSound(p2, sx, sy, 0, rad, vol, false);
                }
                WorldSoundManager.instance.update();
                z2.preupdate();
                z2.update();
                z2.postupdate();
                int d = draws();
                out.println("T " + t + " d=" + (d - prev) + " " + zombieSnap(z2));
                prev = d;
            }
            removeMob(cell, z2);
            removeMob(cell, p2);
        }
        clearSounds(cell);
    }

    /** Section 1c: what addSound starts elsewhere: the OnWorldSound event, and the noise on fish points (read from the
     *  chum placed east of the sound: every one of them within the noise radius is closed). */
    static void runSoundEffectScenarios(PrintStream out, IsoCell cell) throws Exception {
        out.println("SECTION soundeffects");
        clearSounds(cell);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.hearing, 2);
        IsoPlayer pl = makePlayer(cell, 8280.5f, 11670.5f);
        IsoZombie z = makeZombie(cell, 8280.5f, 11670.5f);
        se.krka.kahlua.vm.JavaFunction fn = (frame, n) -> {
            Object s = frame.get(5);
            out.println("EVENT " + ((Double) frame.get(0)).intValue() + " " + ((Double) frame.get(1)).intValue()
                + " " + ((Double) frame.get(2)).intValue() + " " + ((Double) frame.get(3)).intValue()
                + " " + ((Double) frame.get(4)).intValue()
                + " " + (s == null ? "null" : s instanceof IsoZombie ? "zombie" : s instanceof IsoPlayer ? "player" : "object"));
            return 0;
        };
        zombie.Lua.LuaManager.env.rawset("__on_world_sound", fn);
        Object[] r = zombie.Lua.LuaManager.thread.pcall(se.krka.kahlua.luaj.compiler.LuaCompiler.loadstring(
            "Events.OnWorldSound.Add(function(x, y, z, r, v, s) __on_world_sound(x, y, z, r, v, s) end)",
            "world_sound", zombie.Lua.LuaManager.env), new Object[0]);
        if (!Boolean.TRUE.equals(r[0])) throw new IllegalStateException(java.util.Arrays.toString(r));
        zombie.iso.FishSchoolManager fish = zombie.iso.FishSchoolManager.getInstance();
        for (int i = 0; i <= 20; i++) fish.addChum(8280 + i, 11670, 200);
        Field nf = zombie.iso.FishSchoolManager.class.getDeclaredField("noiseFishPointDisabler");
        nf.setAccessible(true);
        Object noise = nf.get(null);
        java.lang.reflect.Method hash = zombie.iso.FishSchoolManager.class.getDeclaredMethod("coordsToHash", int.class, int.class);
        hash.setAccessible(true);
        for (Object source : new Object[]{pl, z, null}) {
            String name = source == pl ? "player" : source == z ? "zombie" : "null";
            for (int radius : new int[]{0, 5, 13, 60}) {
                noise.getClass().getMethod("clear").invoke(noise);
                // the event prints while addSound runs: the ADD line is printed by it first
                out.println("ADD " + name + " r=" + radius + " made=" + (radius > 0));
                WorldSoundManager.WorldSound s = WorldSoundManager.instance.addSound(source, 8280, 11670, 0, radius, 40, false);
                if ((s != null) != (radius > 0)) throw new IllegalStateException("addSound radius " + radius);
                int closed = -1;
                for (int i = 0; i <= 20; i++) {
                    Object key = hash.invoke(fish, 8280 + i, 11670);
                    if ((Boolean) noise.getClass().getMethod("containsKey", long.class).invoke(noise, key)) closed = i;
                }
                if (closed >= 0) out.println("FISH 8280 11670 " + closed);
            }
        }
        zombie.Lua.LuaEventManager.AddEvent("OnWorldSound").callbacks.clear();
        clearSounds(cell);
        removeMob(cell, z);
        removeMob(cell, pl);
    }

    /** Section 2: spotted / spottedNew / spottedOld across angles, distances, lighting, sneak, traits, shelter, XP. */
    static void runSpottedScenarios(PrintStream out, IsoCell cell) throws Exception {
        out.println("SECTION spotted");
        ActionContextProbe.setOption(SandboxOptions.instance.lore.activeOnly, 1);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.sight, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.speed, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.strength, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.cognition, 3);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.memory, 2);
        // Test both spottedLogic=true (spottedNew) and spottedLogic=false (spottedOld)
        for (boolean logicNew : new boolean[]{true, false}) {
            SandboxOptions.instance.lore.spottedLogic.setValue(logicNew);
            // Case definitions: seed, zx, zy, px, py, sight, light, rain, fog, sneak, sneakLvl, run, aim, justMoved, movLen, trait(0/1/2), forced
            Object[][] cases = {
                {3001L, 8280.5f, 11670.5f, 8284.5f, 11670.5f, 2, 0.8f, 0.0f, 0.0f, false, 0, false, false, false, 0.0f, 0, false},
                {3002L, 8280.5f, 11670.5f, 8282.5f, 11670.5f, 1, 1.0f, 0.0f, 0.0f, false, 0, true,  false, true,  1.0f, 2, false},
                {3003L, 8280.5f, 11670.5f, 8285.5f, 11670.5f, 3, 0.3f, 0.7f, 0.4f, true,  5, false, false, true,  0.5f, 1, false},
                {3004L, 8280.5f, 11670.5f, 8276.5f, 11670.5f, 2, 0.5f, 0.0f, 0.0f, true, 10, false, false, true,  0.05f,1, false},
                {3005L, 8280.5f, 11670.5f, 8285.5f, 11668.5f, 2, 0.5f, 0.0f, 0.0f, true,  3, false, true,  true,  0.02f,0, false},
                {3006L, 8280.5f, 11670.5f, 8283.5f, 11670.5f, 2, 0.2f, 0.0f, 0.0f, false, 0, false, false, false, 0.0f, 0, true},
                // Sneaking next to a wall / bush / fence for obstacle/near-wall bonus
                {3007L, 8280.5f, 11670.5f, 8284.5f, 11669.5f, 2, 0.7f, 0.0f, 0.0f, true,  4, false, false, true,  0.05f,0, false},
            };
            for (int ci = 0; ci < cases.length; ci++) {
                Object[] c = cases[ci];
                long seed = (Long) c[0];
                float zx = (Float) c[1], zy = (Float) c[2];
                float px = (Float) c[3], py = (Float) c[4];
                int sight = (Integer) c[5];
                float light = (Float) c[6], rain = (Float) c[7], fog = (Float) c[8];
                boolean sneak = (Boolean) c[9];
                int sneakLvl = (Integer) c[10];
                boolean run = (Boolean) c[11], aim = (Boolean) c[12], justMoved = (Boolean) c[13];
                float movLen = (Float) c[14];
                int trait = (Integer) c[15];
                boolean forced = (Boolean) c[16];

                ActionContextProbe.setOption(SandboxOptions.instance.lore.sight, sight);
                setClimate(rain, fog, 0.8f, 0.6f, 20.0f, 0.7f);
                IsoPlayer pl = makePlayer(cell, px, py);
                pl.setSneaking(sneak);
                pl.setRunning(run);
                pl.setIsAiming(aim);
                ZombieProbe.set(pl, IsoPlayer.class, "justMoved", justMoved);
                pl.getMovementLastFrame().set(movLen, 0.0f);
                for (int l = 0; l < sneakLvl; l++) pl.LevelPerk(PerkFactory.Perks.Sneak, false);
                if (trait == 1) pl.getCharacterTraits().add(CharacterTrait.INCONSPICUOUS);
                if (trait == 2) pl.getCharacterTraits().add(CharacterTrait.CONSPICUOUS);
                setSquareLight(pl.getCurrentSquare(), light, light, light, true, true);
                resetRand(seed);
                IsoZombie z = makeZombie(cell, zx, zy);
                setSquareLight(z.getCurrentSquare(), light, light, light, true, true);
                // Tick 5 times so AnimationPlayer exists and look angle is initialized
                z.preupdate();
                z.update();
                z.postupdate();
                out.println("SPOTCASE logic=" + (logicNew ? "new" : "old") + " ci=" + ci + " initDraws=" + draws());
                int prev = draws();
                for (int call = 1; call <= 12; call++) {
                    pl.setbSeenThisFrame(false);
                    ZombieProbe.set(pl, IsoPlayer.class, "couldBeSeenThisFrame", false);
                    pl.targetedByZombie = false;
                    float sxp0 = pl.getXp().getXP(PerkFactory.Perks.Sneak);
                    float lxp0 = pl.getXp().getXP(PerkFactory.Perks.Lightfoot);
                    z.spotted(pl, forced);
                    int d = draws();
                    float vr = (Float) ActionContextProbe.g(z, "visionRadiusResult");
                    float sxp = pl.getXp().getXP(PerkFactory.Perks.Sneak) - sxp0;
                    float lxp = pl.getXp().getXP(PerkFactory.Perks.Lightfoot) - lxp0;
                    out.println("S " + call + " d=" + (d - prev)
                        + " vr=" + f(vr)
                        + " seen=" + pl.isbSeenThisFrame()
                        + " could=" + pl.isbCouldBeSeenThisFrame()
                        + " targ=" + pl.targetedByZombie
                        + " sxp=" + (sxp > 0 ? 1 : 0) + " lxp=" + (lxp > 0 ? 1 : 0)
                        + " ztarg=" + (z.getTarget() != null)
                        + " canSee=" + ActionContextProbe.g(z, "canSeeTarget")
                        + " bonus=" + f((Float) ActionContextProbe.g(z, "bonusSpotTime"))
                        + " tseen=" + f((Float) ActionContextProbe.g(z, "targetSeenTime"))
                        + " ltx=" + ActionContextProbe.g(z, "lastTargetSeenX")
                        + "," + ActionContextProbe.g(z, "lastTargetSeenY")
                        + "," + ActionContextProbe.g(z, "lastTargetSeenZ")
                        + " repath=" + f(z.allowRepathDelay)
                        + " ssd=" + ActionContextProbe.g(z, "spotSoundDelay")
                        + " goal=" + ActionContextProbe.g(z.getPathFindBehavior2(), "goal"));
                    prev = d;
                }
                removeMob(cell, z);
                removeMob(cell, pl);
            }
        }
        SandboxOptions.instance.lore.spottedLogic.setValue(true);
    }

    /** Section 3: ZombieGroupManager & ZombieGroup formation, freeGroups recycling, spread-out and rallying. */
    static void runGroupScenarios(PrintStream out, IsoCell cell) throws Exception {
        out.println("SECTION groups");
        ActionContextProbe.setOption(SandboxOptions.instance.lore.activeOnly, 1);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.speed, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.zombieConfig.rallyGroupSize, 4);
        ActionContextProbe.setOption(SandboxOptions.instance.zombieConfig.rallyGroupSizeVariance, 25);
        ActionContextProbe.setOption(SandboxOptions.instance.zombieConfig.rallyTravelDistance, 20);
        ActionContextProbe.setOption(SandboxOptions.instance.zombieConfig.rallyGroupSeparation, 10);
        ActionContextProbe.setOption(SandboxOptions.instance.zombieConfig.rallyGroupRadius, 3);
        ZombieGroupManager.instance.Reset();
        // Also clear freeGroups to start clean
        ((java.util.ArrayDeque<?>) ActionContextProbe.g(ZombieGroupManager.instance, "freeGroups")).clear();
        ZombieProbe.set(ZombieGroupManager.instance, ZombieGroupManager.class, "tickCount", 30.0f);

        IsoPlayer pl = makePlayer(cell, 8295.5f, 11678.5f);
        pl.setHoursSurvived(5.0);
        GameTime.getInstance().setNightsSurvived(0);
        GameTime.getInstance().setTimeOfDay(17.0f);
        resetRand(4001L);

        // 5 outdoor zombies in 2 clusters so groups form, fill to idealSize, create group 2, rally & spread out
        float[][] pos = {
            {8276.5f, 11670.5f},
            {8281.5f, 11670.5f},
            {8277.5f, 11674.5f},
            {8282.5f, 11674.5f},
            {8275.5f, 11675.5f},
        };
        List<IsoZombie> zs = new ArrayList<>();
        for (float[] xy : pos) {
            IsoZombie z = makeZombie(cell, xy[0], xy[1]);
            // Tick 6 times so all zombies enter ZombieIdleState (FrameDelay=4 -> tick 5)
            for (int initTick = 0; initTick < 6; initTick++) {
                z.preupdate();
                z.update();
                z.postupdate();
            }
            ZombieProbe.set(z, IsoZombie.class, "timeSinceSeenFlesh", 3000.0f);
            ZombieProbe.set(z, IsoZombie.class, "timeSinceRespondToSound", 3000.0f);
            zs.add(z);
        }
        out.println("GROUPINIT draws=" + draws());
        int prev = draws();
        @SuppressWarnings("unchecked")
        ArrayList<ZombieGroup> groups = (ArrayList<ZombieGroup>) ActionContextProbe.g(ZombieGroupManager.instance, "groups");
        for (int step = 1; step <= 65; step++) {
            // Advance world age slightly every 30 ticks to allow leader spread-out
            if (step == 35) GameTime.getInstance().setTimeOfDay(17.5f);
            // Make zombie 0 and zombie 4 temporarily have a target on step 20 so g0 changes leader and g1 recycles via freeGroups
            if (step == 20) {
                zs.get(0).setTarget(pl);
                zs.get(4).setTarget(pl);
            }
            if (step == 22) {
                zs.get(0).setTarget(null);
                zs.get(4).setTarget(null);
            }
            ZombieGroupManager.instance.preupdate();
            for (int i = 0; i < zs.size(); i++) {
                ZombieGroupManager.instance.update(zs.get(i));
            }
            int d = draws();
            StringBuilder sb = new StringBuilder("G " + step + " d=" + (d - prev)
                + " tc=" + f((Float) ActionContextProbe.g(ZombieGroupManager.instance, "tickCount"))
                + " ng=" + groups.size());
            for (int gi = 0; gi < groups.size(); gi++) {
                ZombieGroup g = groups.get(gi);
                sb.append(" [g").append(gi).append(" sz=").append(g.size())
                  .append(" fac=").append(f(g.idealSizeFactor))
                  .append(" spr=").append(f(g.lastSpreadOutTime)).append(']');
            }
            for (int i = 0; i < zs.size(); i++) {
                IsoZombie z = zs.get(i);
                int gi = z.group == null ? -1 : groups.indexOf(z.group);
                Object pfb = z.getPathFindBehavior2();
                sb.append(" z").append(i).append("=g").append(gi)
                  .append(':').append(ActionContextProbe.g(pfb, "goal"))
                  .append(':').append(f((Float) ActionContextProbe.g(pfb, "targetX")))
                  .append(',').append(f((Float) ActionContextProbe.g(pfb, "targetY")));
            }
            out.println(sb);
            prev = d;
        }
        for (IsoZombie z : zs) removeMob(cell, z);
        removeMob(cell, pl);
        ZombieGroupManager.instance.Reset();
    }

    /** Section 4: GameTime.isZombieInactivityPhase and IsoZombie.makeInactive transitions. */
    static void runActivePhaseScenarios(PrintStream out, IsoCell cell) throws Exception {
        out.println("SECTION activephase");
        ClimateManager cm = ClimateManager.getInstance();
        float dawn = cm.getSeason().getDawn();
        float dusk = cm.getSeason().getDusk();
        // Print season parameters so Rust constructs the identical season day
        GameTime gt = GameTime.getInstance();
        out.println("SEASON year=" + gt.getYear() + " month=" + gt.getMonth() + " day=" + gt.getDay()
            + " dawn=" + f(dawn) + " dusk=" + f(dusk));
        for (int activeOnly : new int[]{1, 2, 3}) {
            ActionContextProbe.setOption(SandboxOptions.instance.lore.activeOnly, activeOnly);
            for (int cycle : new int[]{1, 2, 3}) {
                ActionContextProbe.setOption(SandboxOptions.instance.dayNightCycle, cycle);
                for (float tod : new float[]{2.0f, dawn - 0.1f, dawn, 12.0f, dusk, dusk + 0.1f, 23.0f}) {
                    gt.setTimeOfDay(tod);
                    out.println("PHASE ao=" + activeOnly + " cy=" + cycle + " tod=" + f(tod)
                        + " day=" + gt.isDay() + " night=" + gt.isNight()
                        + " act=" + gt.isZombieActivityPhase() + " inact=" + gt.isZombieInactivityPhase());
                }
            }
        }
        // Test live makeInactive transition across day -> night -> day with ActiveOnly=2 (Night) and Speed=4 (Random)
        ActionContextProbe.setOption(SandboxOptions.instance.dayNightCycle, 1);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.activeOnly, 2);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.speed, 4);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.sprinterPercentage, 50);
        gt.setTimeOfDay(12.0f); // Day -> inactive for ActiveOnly=2
        IsoPlayer pl = makePlayer(cell, 8290.5f, 11675.5f);
        resetRand(5001L);
        IsoZombie z = makeZombie(cell, 8280.5f, 11670.5f);
        out.println("INACT init d=" + draws() + " " + zombieSnap(z));
        int prev = draws();
        float[] tods = {12.0f, 22.0f, 22.5f, 10.0f, 10.5f, 23.0f};
        for (int i = 0; i < tods.length; i++) {
            gt.setTimeOfDay(tods[i]);
            z.preupdate();
            z.update();
            z.postupdate();
            int d = draws();
            out.println("INACT step=" + i + " tod=" + f(tods[i]) + " d=" + (d - prev) + " " + zombieSnap(z));
            prev = d;
        }
        removeMob(cell, z);
        removeMob(cell, pl);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.activeOnly, 1);
        ActionContextProbe.setOption(SandboxOptions.instance.dayNightCycle, 1);
        ActionContextProbe.setOption(SandboxOptions.instance.lore.speed, 2);
    }

    public static void main(String[] a) throws Exception {
        java.util.TimeZone.setDefault(java.util.TimeZone.getTimeZone("UTC"));
        ServerHarness.run(a[0], out -> {
            IsoCell cell = IsoWorld.instance.currentCell;
            setupChunks(cell);
            boolean wasServer = GameServer.server;
            GameServer.server = false;
            setupSinglePlayerChunkMap(cell);
            try {
                runSoundScenarios(out, cell);
                runSoundEffectScenarios(out, cell);
                runSpottedScenarios(out, cell);
                runGroupScenarios(out, cell);
                runActivePhaseScenarios(out, cell);
            } finally {
                GameServer.server = wasServer;
            }
        });
    }
}
